//! Servers are never logged in to from here: they send their numbers themselves.

mod check;
mod containers;
mod guard;
mod notify;
mod push;
mod status;

use crate::store::{now, set_setting, setting};
use crate::{access, Error, Hub, Result};
use axum::extract::{Path, Query, State as Of};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use base64::{prelude::BASE64_URL_SAFE_NO_PAD as B64, Engine};
use check::{Certificate, Outcome};
use insight::{Reading, Sample, Sampler, ServerFacts};
use notify::{Message, Tone};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, Semaphore};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Every single check is kept for so long, and the hours for longer.
const CHECKS_KEPT: i64 = 8 * DAY;
const HOURS_KEPT: i64 = 800 * DAY;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Web {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// `200-299, 301`; empty for all that start with 2.
    pub expect: String,
    pub contains: String,
    pub lacks: String,
    pub follow: bool,
    pub ignore_certificate: bool,
    pub certificate_days: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Dns {
    pub host: String,
    pub record: String,
    /// Empty: the one the hub's machine uses.
    pub server: String,
    pub expect: String,
}
/// Percent; 0 switches one off.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub cpu: f64,
    pub memory: f64,
    pub disk: f64,
    /// Processor and memory count as busy after so many minutes above.
    pub minutes: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    Web(Web),
    Port { host: String, port: u16 },
    Ping { host: String },
    Dns(Dns),
    Heartbeat {
        /// Seconds it may be late.
        #[serde(default)]
        grace: i64,
    },
    Server {
        #[serde(default)]
        limits: Limits,
        /// Which saved host this is, so that the app can open it. Means nothing to anyone else.
        #[serde(default)]
        host: Option<String>,
        #[serde(default)]
        security: bool,
        /// Tells when a container that ran stops or fails its health check.
        #[serde(default)]
        containers: bool,
    },
}
/// Its fields and those of [`What`] are one object in JSON, so no name may be in both.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Monitor {
    pub name: String,
    #[serde(flatten)]
    pub what: What,
    /// Seconds between checks.
    pub every: i64,
    #[serde(default = "ten")]
    pub timeout: i64,
    /// Failed checks in a row until it counts as down.
    #[serde(default = "two")]
    pub tries: u32,
    /// Speak up again every so many hours while something is wrong. 0: only once.
    #[serde(default)]
    pub remind: i64,
    /// All of them unless some are chosen.
    #[serde(default)]
    pub channels: Option<Vec<i64>>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub quiet_until: i64,
}
fn ten() -> i64 {
    10
}
fn two() -> u32 {
    2
}
impl Monitor {
    fn calls(&self) -> bool {
        matches!(self.what, What::Heartbeat { .. } | What::Server { .. })
    }
    fn checked(mut self) -> Result<Self> {
        let bad = |t: &str| Err(Error::Invalid(t.into()));
        self.name = self.name.trim().chars().take(100).collect();
        if self.name.is_empty() {
            return bad("a name is missing");
        }
        self.every = self.every.clamp(5, 31 * DAY);
        self.timeout = self.timeout.clamp(1, 60);
        self.tries = self.tries.clamp(1, 20);
        match &mut self.what {
            What::Web(w) => {
                if !reqwest::Url::parse(&w.url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host()) {
                    return bad("the address must start with https:// or http://");
                }
                if w.method.is_empty() {
                    w.method = "GET".into();
                }
                w.headers.retain(|(k, _)| !k.trim().is_empty());
            }
            What::Port { host, port } if host.trim().is_empty() || *port == 0 => return bad("the address or the port is missing"),
            What::Ping { host } if host.trim().is_empty() => return bad("the address is missing"),
            What::Port { host, .. } | What::Ping { host } => *host = host.trim().to_owned(),
            What::Dns(d) if d.host.trim().is_empty() => return bad("the name is missing"),
            What::Dns(d) => {
                if d.record.is_empty() {
                    d.record = "A".into();
                }
            }
            What::Heartbeat { grace } => *grace = (*grace).clamp(0, 7 * DAY),
            What::Server { limits, .. } => {
                self.every = 60;
                limits.minutes = limits.minutes.clamp(1, 60);
            }
        }
        Ok(self)
    }
}

struct Live {
    config: Monitor,
    state: Now,
    since: i64,
    reason: String,
    fails: u32,
    /// The last sign of life of one that calls.
    heard: i64,
    certificate: Option<Certificate>,
    sampler: Sampler,
    facts: Option<ServerFacts>,
    sample: Option<Sample>,
    guessing: HashMap<String, (u64, i64)>,
    containers: containers::Containers,
    _task: Option<Task>,
    wake: Arc<Notify>,
}
struct Task(tokio::task::AbortHandle);
impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Now {
    Waiting,
    Up,
    Unsure,
    Down,
    Paused,
}

pub struct Watch {
    /// Locked before the database, never after it.
    live: Mutex<HashMap<i64, Live>>,
    /// So many checks at a time.
    room: Semaphore,
    keys: push::Keys,
    http: reqwest::Client,
    telegram: String,
}
impl Watch {
    pub fn new(db: &Connection) -> Result<Self> {
        let keys = match setting(db, "push_key")?.and_then(|t| push::Keys::from_text(&t)) {
            Some(k) => k,
            None => {
                let k = push::Keys::new();
                set_setting(db, "push_key", &k.text())?;
                k
            }
        };
        let http = check::client().timeout(Duration::from_secs(20)).redirect(reqwest::redirect::Policy::none()).build();
        Ok(Self {
            live: Default::default(),
            room: Semaphore::new(32),
            keys,
            http: http.map_err(|e| Error::Internal(e.to_string()))?,
            telegram: "https://api.telegram.org".into(),
        })
    }
}

pub fn duration(s: i64) -> String {
    let two = |a: i64, an: &str, b: i64, bn: &str| if b > 0 { format!("{a} {an} {b} {bn}") } else { format!("{a} {an}") };
    match s.max(0) {
        s if s < 60 => format!("{s} s"),
        s if s < HOUR => format!("{} min", s / 60),
        s if s < DAY => two(s / HOUR, "h", s % HOUR / 60, "min"),
        s => two(s / DAY, if s < 2 * DAY { "day" } else { "days" }, s % DAY / HOUR, "h"),
    }
}
fn upper(t: &str) -> String {
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn start(hub: &Arc<Hub>) -> Result<()> {
    let all: Vec<(i64, String)> = {
        let db = hub.db.lock();
        let mut q = db.prepare("SELECT id, config FROM monitors ORDER BY id")?;
        let r = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        r
    };
    for (i, (id, text)) in all.into_iter().enumerate() {
        match serde_json::from_str(&text) {
            Ok(m) => hub.run_monitor(id, m, Duration::from_millis(200 * (i as u64 % 100)))?,
            Err(e) => tracing::error!("monitor {id} cannot be read: {e}"),
        }
    }
    let hub = Arc::downgrade(hub);
    tokio::spawn(async move {
        let mut round = 0u32;
        while let Some(h) = hub.upgrade() {
            if let Err(e) = h.remind().and_then(|()| if round.is_multiple_of(60) { h.tidy() } else { Ok(()) }) {
                tracing::error!("{e:?}");
            }
            drop(h);
            round = round.wrapping_add(1);
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
    Ok(())
}

impl Hub {
    fn run_monitor(self: &Arc<Self>, id: i64, m: Monitor, delay: Duration) -> Result<()> {
        let mut live = self.watch.live.lock();
        let old = live.remove(&id);
        let (down, last): (Option<(i64, String)>, Option<i64>) = {
            let db = self.db.lock();
            if m.paused {
                db.execute("UPDATE incidents SET ended = ? WHERE monitor = ? AND ended IS NULL", params![now(), id])?;
            }
            (
                db.query_row("SELECT began, reason FROM incidents WHERE monitor = ? AND kind = 'down' AND ended IS NULL", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?,
                db.query_row("SELECT MAX(at) FROM checks WHERE monitor = ? AND state = 1", [id], |r| r.get(0))?,
            )
        };
        // Since it came back the last time, or since it is watched.
        let up_since = self.db.lock().query_row(
            "SELECT COALESCE((SELECT MAX(ended) FROM incidents WHERE monitor = ?1 AND kind = 'down'), (SELECT MIN(at) FROM hours WHERE monitor = ?1 AND at < ?2 - 604800), (SELECT MIN(at) FROM checks WHERE monitor = ?1), ?2)",
            params![id, now()],
            |r| r.get(0),
        )?;
        let (state, since, reason) = match (&down, last) {
            _ if m.paused => (Now::Paused, now(), String::new()),
            (Some((began, why)), _) => (Now::Down, *began, why.clone()),
            (None, Some(_)) => (Now::Up, up_since, String::new()),
            (None, None) => (Now::Waiting, now(), String::new()),
        };
        let wake = Arc::new(Notify::new());
        // One that calls is given its whole time again after the hub was away.
        let heard = if last.is_some() || down.is_some() { now() } else { 0 };
        let task = (!m.paused).then(|| Task(tokio::spawn(run(Arc::downgrade(self), id, m.clone(), wake.clone(), delay)).abort_handle()));
        let (certificate, sampler, facts, sample, guessing, containers) = old.map_or_else(Default::default, |mut o| (o.certificate.take(), std::mem::take(&mut o.sampler), o.facts.take(), o.sample.take(), std::mem::take(&mut o.guessing), std::mem::take(&mut o.containers)));
        live.insert(id, Live { config: m, state, since, reason, fails: 0, heard, certificate, sampler, facts, sample, guessing, containers, _task: task, wake });
        Ok(())
    }

    /// Writes down what a check found, and tells people if that changes something. The answer is
    /// whether to look again soon.
    fn record(self: &Arc<Self>, id: i64, o: &Outcome) -> Result<bool> {
        let at = now();
        let mut said = vec![];
        let mut live = self.watch.live.lock();
        let Some(l) = live.get_mut(&id) else { return Ok(false) };
        let was = l.state;
        let name = l.config.name.clone();
        let state = match &o.problem {
            None => {
                l.fails = 0;
                1
            }
            Some(_) if was == Now::Down => 0,
            Some(_) => {
                l.fails += 1;
                // Whoever calls had its time already.
                if l.fails >= l.config.tries || l.config.calls() { 0 } else { 2 }
            }
        };
        l.reason = o.problem.clone().unwrap_or_default();
        l.state = [Now::Down, Now::Up, Now::Unsure][state as usize];
        if (l.state == Now::Down) != (was == Now::Down) || was == Now::Waiting {
            l.since = at;
        }
        if o.certificate.is_some() {
            l.certificate = o.certificate.clone();
        }
        {
            let db = self.db.lock();
            db.execute("INSERT OR REPLACE INTO checks VALUES (?, ?, ?, ?)", params![id, at, state, o.ms])?;
            db.execute(
                "INSERT INTO hours VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?5) ON CONFLICT DO UPDATE SET
                 up = up + ?3, down = down + ?4, ms = ms + ?5, timed = timed + ?6, slowest = MAX(slowest, ?5)",
                params![id, at - at % HOUR, state == 1, state == 0, o.ms.filter(|_| state == 1).unwrap_or(0.0), state == 1 && o.ms.is_some()],
            )?;
            match (was == Now::Down, l.state == Now::Down) {
                (false, true) => {
                    open(&db, id, "down", &l.reason, at)?;
                    said.push((Tone::Down, format!("{name} is down"), format!("{}.", upper(&l.reason))));
                }
                (true, false) => {
                    let began = close(&db, id, "down", at)?.unwrap_or(at);
                    said.push((Tone::Fine, format!("{name} is back"), format!("It was down for {}.", duration(at - began))));
                }
                _ => {}
            }
            if let (Some(c), What::Web(w)) = (&o.certificate, &l.config.what) {
                let left = c.until - at;
                let soon = w.certificate_days > 0 && !w.ignore_certificate && left < w.certificate_days * DAY;
                let text = format!("The certificate of this site ends in {}. Whoever renews it did not do so yet.", duration(left));
                said.extend(trouble(&db, id, "certificate", soon.then(|| (format!("{name}: certificate ends soon"), text)), || (format!("{name}: certificate renewed"), format!("It is valid for another {}.", duration(left))), at)?);
            }
        }
        self.say(id, l, said);
        Ok(l.state == Now::Unsure)
    }
    fn say(self: &Arc<Self>, id: i64, l: &Live, said: Vec<(Tone, String, String)>) {
        if l.config.quiet_until > now() {
            return;
        }
        for (tone, title, text) in said {
            self.tell(Message { monitor: Some(id), tone, title, text, at: now() }, l.config.channels.as_deref());
        }
    }

    fn numbers(self: &Arc<Self>, id: i64, text: &[u8]) -> Result<()> {
        let at = now();
        let mut live = self.watch.live.lock();
        let Some(l) = live.get_mut(&id) else { return Ok(()) };
        let mut new = None;
        // The shell drops the last line's end.
        for r in l.sampler.feed(&[text, b"\n"].concat()) {
            match r {
                Reading::Facts(f) => l.facts = Some(f),
                Reading::Sample(s) => new = Some(*s),
                _ => {}
            }
        }
        let Some(s) = new else { return Ok(()) };
        let share = |used: u64, total: u64| if total == 0 { 0.0 } else { used as f64 / total as f64 * 100.0 };
        let memory = share(s.memory.used, s.memory.total);
        let fullest = s.volumes.iter().map(|v| (share(v.used, v.used + v.available), v)).max_by(|a, b| a.0.total_cmp(&b.0));
        let disk = fullest.as_ref().map_or(0.0, |f| f.0);
        let load = s.load.first().copied().unwrap_or(0.0);
        let mut said = vec![];
        if let What::Server { limits, .. } = &l.config.what {
            let name = &l.config.name;
            let db = self.db.lock();
            db.execute("INSERT OR REPLACE INTO numbers VALUES (?, ?, ?, ?, ?, ?, ?, ?)", params![id, at, s.cpu.used, memory, disk, load, s.received, s.sent])?;
            db.execute(
                "INSERT INTO number_hours VALUES (?1, ?2, 1, ?3, ?3, ?4, ?4, ?5, ?6, ?7, ?8) ON CONFLICT DO UPDATE SET
                 n = n + 1, cpu = cpu + ?3, cpu_top = MAX(cpu_top, ?3), memory = memory + ?4, memory_top = MAX(memory_top, ?4),
                 disk = MAX(disk, ?5), load = load + ?6, received = received + ?7, sent = sent + ?8",
                params![id, at - at % HOUR, s.cpu.used, memory, disk, load, s.received, s.sent],
            )?;
            let (n, cpu, mem): (i64, f64, f64) = db.query_row(
                "SELECT COUNT(*), COALESCE(AVG(cpu), 0), COALESCE(AVG(memory), 0) FROM numbers WHERE monitor = ? AND at > ?",
                params![id, at - limits.minutes * 60 - 5],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let enough = n >= limits.minutes.min((limits.minutes * 2 + 2) / 3);
            let place = fullest.as_ref().map_or("", |f| f.1.mount.as_str());
            let free = fullest.as_ref().map_or(0, |f| f.1.available / 1_000_000);
            let free = if free >= 1000 { format!("{:.1} GB", free as f64 / 1000.0) } else { format!("{free} MB") };
            for (kind, limit, value, enough, high, text) in [
                ("cpu", limits.cpu, cpu, enough, "processor is busy", format!("In use on average {cpu:.0}% over the last {}.", duration(limits.minutes * 60))),
                ("memory", limits.memory, mem, enough, "memory is nearly full", format!("In use on average {mem:.0}% over the last {}.", duration(limits.minutes * 60))),
                ("disk", limits.disk, disk, true, "disk is nearly full", format!("{place} is {disk:.0}% full, {free} are free.")),
            ] {
                let open = is_open(&db, id, kind)?;
                // A little below the limit, so that it does not go back and forth.
                let over = limit > 0.0 && if open { value > limit - 3.0 } else { enough && value >= limit };
                said.extend(trouble(&db, id, kind, over.then(|| (format!("{name}: {high}"), text)), || (format!("{name}: {} is fine again", if kind == "cpu" { "processor" } else { kind }), format!("Down to {value:.0}%.")), at)?);
            }
        }
        l.sample = Some(s);
        self.say(id, l, said);
        Ok(())
    }

    fn remind(self: &Arc<Self>) -> Result<()> {
        let live = self.watch.live.lock();
        let at = now();
        let mut due = vec![];
        {
            let db = self.db.lock();
            let mut q = db.prepare("SELECT id, monitor, kind, reason, began, told FROM incidents WHERE ended IS NULL")?;
            let all = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?)))?;
            for (incident, id, kind, reason, began, told) in all.flatten() {
                let Some(l) = live.get(&id) else { continue };
                if l.config.remind > 0 && at - told >= l.config.remind * HOUR {
                    db.execute("UPDATE incidents SET told = ? WHERE id = ?", params![at, incident])?;
                    let name = &l.config.name;
                    let for_ = duration(at - began);
                    due.push((id, if kind == "down" { (Tone::Down, format!("{name} is still down"), format!("For {for_} now. {}.", upper(&reason))) } else { (Tone::Warning, format!("{name}: still not fine"), format!("For {for_} now. {reason}")) }));
                }
            }
        }
        for (id, m) in due {
            self.say(id, &live[&id], vec![m]);
        }
        Ok(())
    }
    fn tidy(&self) -> Result<()> {
        let db = self.db.lock();
        for (table, kept) in [("checks", CHECKS_KEPT), ("numbers", CHECKS_KEPT), ("hours", HOURS_KEPT), ("number_hours", HOURS_KEPT)] {
            db.execute(&format!("DELETE FROM {table} WHERE at < ?"), [now() - kept])?;
        }
        db.execute("DELETE FROM incidents WHERE ended < ?", [now() - HOURS_KEPT])?;
        db.execute("DELETE FROM events WHERE at < ?", [now() - HOURS_KEPT])?;
        db.execute("DELETE FROM failed_logins WHERE at < ?", [now() - 100 * DAY])?;
        Ok(())
    }

    fn by_token(&self, token: &str) -> Result<i64> {
        self.db.lock().query_row("SELECT id FROM monitors WHERE token = ?", [token], |r| r.get(0)).optional()?.ok_or(Error::NotFound)
    }
}

fn open(db: &Connection, id: i64, kind: &str, reason: &str, at: i64) -> rusqlite::Result<()> {
    db.execute("INSERT INTO incidents (monitor, kind, reason, began, told) VALUES (?, ?, ?, ?, ?)", params![id, kind, reason, at, at]).map(|_| ())
}
/// When it began.
fn close(db: &Connection, id: i64, kind: &str, at: i64) -> rusqlite::Result<Option<i64>> {
    db.query_row("UPDATE incidents SET ended = ? WHERE monitor = ? AND kind = ? AND ended IS NULL RETURNING began", params![at, id, kind], |r| r.get(0)).optional()
}
fn is_open(db: &Connection, id: i64, kind: &str) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM incidents WHERE monitor = ? AND kind = ? AND ended IS NULL)", params![id, kind], |r| r.get(0))
}
type Said = (Tone, String, String);
/// Something that is not fine although it is up: speaks once when it begins and once when it ends.
fn trouble(db: &Connection, id: i64, kind: &str, wrong: Option<(String, String)>, fine: impl FnOnce() -> (String, String), at: i64) -> rusqlite::Result<Option<Said>> {
    Ok(match (is_open(db, id, kind)?, wrong) {
        (false, Some((title, text))) => {
            open(db, id, kind, &text, at)?;
            Some((Tone::Warning, title, text))
        }
        (true, None) => {
            close(db, id, kind, at)?;
            let (title, text) = fine();
            Some((Tone::Fine, title, text))
        }
        _ => None,
    })
}

async fn run(hub: std::sync::Weak<Hub>, id: i64, m: Monitor, wake: Arc<Notify>, delay: Duration) {
    tokio::time::sleep(delay).await;
    let limit = Duration::from_secs(m.timeout as u64);
    let client = match &m.what {
        What::Web(w) => check::web_client(w, limit),
        _ => Err(String::new()),
    };
    let mut told_late = 0;
    loop {
        let Some(h) = hub.upgrade() else { return };
        let mut wait = Duration::from_secs(m.every as u64);
        let outcome = match &m.what {
            What::Heartbeat { .. } | What::Server { .. } => {
                let grace = if let What::Heartbeat { grace } = m.what { grace } else { 150 };
                let heard = h.watch.live.lock().get(&id).map_or(0, |l| l.heard);
                wait = Duration::from_secs(5);
                let late = heard > 0 && now() > heard + m.every + grace;
                // Counted once per time it should have called.
                (late && now() >= told_late + m.every).then(|| {
                    told_late = now();
                    Outcome::down(if matches!(m.what, What::Server { .. }) { "the server sends nothing any more".to_owned() } else { format!("it did not call for {}", duration(now() - heard)) })
                })
            }
            what => {
                let _room = h.watch.room.acquire().await;
                Some(match (what, &client) {
                    (What::Web(w), Ok(c)) => check::web(c, w, limit).await,
                    (What::Web(_), Err(e)) => Outcome::down(e),
                    (What::Port { host, port }, _) => check::port(host, *port, limit).await,
                    (What::Ping { host }, _) => check::ping(host, limit).await,
                    (What::Dns(d), _) => check::dns(d, limit).await,
                    _ => return,
                })
            }
        };
        if let Some(o) = outcome {
            match h.record(id, &o) {
                Ok(true) => wait = wait.min(Duration::from_secs((m.every as u64 / 3).clamp(5, 20))),
                Ok(false) => {}
                Err(e) => tracing::error!("{e:?}"),
            }
        }
        drop(h);
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = wake.notified() => {}
        }
    }
}

type App = Of<Arc<Hub>>;

fn percent(up: i64, down: i64) -> Option<f64> {
    (up + down > 0).then(|| up as f64 / (up + down) as f64 * 100.0)
}
fn uptime(db: &Connection, id: i64, seconds: i64) -> rusqlite::Result<Option<f64>> {
    db.query_row("SELECT COALESCE(SUM(up), 0), COALESCE(SUM(down), 0) FROM hours WHERE monitor = ? AND at > ?", params![id, now() - seconds - HOUR], |r| Ok(percent(r.get(0)?, r.get(1)?)))
}
async fn list(_: access::User, Of(hub): App) -> Result<Json<Value>> {
    let live = hub.watch.live.lock();
    let db = hub.db.lock();
    let mut q = db.prepare("SELECT id, config, token FROM monitors ORDER BY id")?;
    let all: Vec<(i64, String, Option<String>)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (id, config, token) in all {
        let mut m: Value = serde_json::from_str(&config).unwrap_or_default();
        let mut q = db.prepare_cached("SELECT at, state, ms FROM checks WHERE monitor = ? ORDER BY at DESC LIMIT 60")?;
        let mut beats = q.query_map([id], |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<f64>>(2)?])))?.collect::<rusqlite::Result<Vec<_>>>()?;
        beats.reverse();
        let mut q = db.prepare_cached("SELECT kind, reason, began FROM incidents WHERE monitor = ? AND ended IS NULL AND kind != 'down'")?;
        let troubles = q.query_map([id], |r| Ok(json!({ "kind": r.get::<_, String>(0)?, "reason": r.get::<_, String>(1)?, "began": r.get::<_, i64>(2)? })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        m["id"] = id.into();
        m["token"] = token.into();
        m["beats"] = beats.into();
        m["troubles"] = troubles.into();
        m["day"] = json!(uptime(&db, id, DAY)?);
        m["month"] = json!(uptime(&db, id, 30 * DAY)?);
        if let Some(l) = live.get(&id) {
            m["state"] = json!(l.state);
            m["since"] = l.since.into();
            m["reason"] = l.reason.clone().into();
            m["certificate"] = json!(l.certificate);
            m["facts"] = json!(l.facts);
            m["sample"] = json!(l.sample);
            m["container_report"] = json!(l.containers.report);
        }
        out.push(m);
    }
    Ok(Json(json!({ "monitors": out, "address": hub.address(), "public": hub.config.public_url.is_some(), "now": now() })))
}

fn save(hub: &Arc<Hub>, id: Option<i64>, m: Monitor) -> Result<i64> {
    let m = m.checked()?;
    let text = serde_json::to_string(&m).map_err(|e| Error::Internal(e.to_string()))?;
    let id = {
        let db = hub.db.lock();
        match id {
            Some(id) => {
                if db.execute("UPDATE monitors SET config = ? WHERE id = ?", params![text, id])? == 0 {
                    return Err(Error::NotFound);
                }
                if m.calls() {
                    db.execute("UPDATE monitors SET token = ? WHERE id = ? AND token IS NULL", params![token(), id])?;
                }
                id
            }
            None => {
                db.execute("INSERT INTO monitors (config, token) VALUES (?, ?)", params![text, m.calls().then(token)])?;
                db.last_insert_rowid()
            }
        }
    };
    hub.run_monitor(id, m, Duration::ZERO)?;
    Ok(id)
}
fn token() -> String {
    let mut b = [0; 18];
    getrandom::fill(&mut b).expect("random numbers are available");
    B64.encode(b)
}
async fn create(_: access::User, Of(hub): App, Json(m): Json<Monitor>) -> Result<Json<Value>> {
    let id = save(&hub, None, m)?;
    let token: Option<String> = hub.db.lock().query_row("SELECT token FROM monitors WHERE id = ?", [id], |r| r.get(0))?;
    Ok(Json(json!({ "id": id, "token": token })))
}
async fn change(_: access::User, Of(hub): App, Path(id): Path<i64>, Json(m): Json<Monitor>) -> Result<StatusCode> {
    save(&hub, Some(id), m)?;
    Ok(StatusCode::NO_CONTENT)
}
async fn remove(_: access::User, Of(hub): App, Path(id): Path<i64>) -> Result<StatusCode> {
    hub.watch.live.lock().remove(&id);
    hub.db.lock().execute("DELETE FROM monitors WHERE id = ?", [id])?;
    Ok(StatusCode::NO_CONTENT)
}
async fn check_now(_: access::User, Of(hub): App, Path(id): Path<i64>) -> Result<StatusCode> {
    hub.watch.live.lock().get(&id).ok_or(Error::NotFound)?.wake.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Span {
    #[serde(default = "a_day")]
    hours: i64,
    /// Seconds east of UTC, for whole days.
    #[serde(default)]
    offset: i64,
}
fn a_day() -> i64 {
    24
}
async fn history(_: access::User, Of(hub): App, Path(id): Path<i64>, Query(s): Query<Span>) -> Result<Json<Value>> {
    let seconds = s.hours.clamp(1, HOURS_KEPT / HOUR) * HOUR;
    let from = now() - seconds;
    let fine = seconds <= 7 * DAY;
    let db = hub.db.lock();
    let every: i64 = db.query_row("SELECT config ->> 'every' FROM monitors WHERE id = ?", [id], |r| r.get(0)).optional()?.ok_or(Error::NotFound)?;
    // About 200 points, whole steps of what is there.
    let unit = if fine { every.clamp(5, HOUR) } else { HOUR };
    let step = (seconds / 200 + unit - 1).max(unit) / unit * unit;
    let sql = if fine {
        "SELECT at / ?3 * ?3 AS t, SUM(state = 1), SUM(state = 0), AVG(ms) FILTER (WHERE state = 1), MAX(ms) FILTER (WHERE state = 1) FROM checks WHERE monitor = ?1 AND at > ?2 GROUP BY t ORDER BY t"
    } else {
        "SELECT at / ?3 * ?3 AS t, SUM(up), SUM(down), SUM(ms) / NULLIF(SUM(timed), 0), NULLIF(MAX(slowest), 0) FROM hours WHERE monitor = ?1 AND at > ?2 GROUP BY t ORDER BY t"
    };
    let points = rows(&db, sql, params![id, from, step], &["at", "up", "down", "ms", "slowest"])?;
    let sql = if fine {
        "SELECT at / ?3 * ?3 AS t, AVG(cpu), MAX(cpu), AVG(memory), MAX(memory), MAX(disk), AVG(load), AVG(received), AVG(sent) FROM numbers WHERE monitor = ?1 AND at > ?2 GROUP BY t ORDER BY t"
    } else {
        "SELECT at / ?3 * ?3 AS t, SUM(cpu) / SUM(n), MAX(cpu_top), SUM(memory) / SUM(n), MAX(memory_top), MAX(disk), SUM(load) / SUM(n), SUM(received) / SUM(n), SUM(sent) / SUM(n) FROM number_hours WHERE monitor = ?1 AND at > ?2 GROUP BY t ORDER BY t"
    };
    let numbers = rows(&db, sql, params![id, from, step.max(60)], &["at", "cpu", "cpu_top", "memory", "memory_top", "disk", "load", "received", "sent"])?;
    let incidents = rows(&db, "SELECT kind, reason, began, ended FROM incidents WHERE monitor = ? ORDER BY began DESC LIMIT 100", params![id], &["kind", "reason", "began", "ended"])?;
    let spans = [("day", 1), ("week", 7), ("month", 30), ("quarter", 90), ("year", 365)];
    let uptimes: serde_json::Map<String, Value> = spans.iter().map(|(n, d)| Ok(((*n).to_owned(), json!(uptime(&db, id, d * DAY)?)))).collect::<rusqlite::Result<_>>()?;
    Ok(Json(json!({ "step": step, "points": points, "numbers": numbers, "incidents": incidents, "uptime": uptimes, "days": days(&db, id, s.offset)? })))
}
fn days(db: &Connection, id: i64, offset: i64) -> rusqlite::Result<Value> {
    let offset = offset.clamp(-14 * HOUR, 14 * HOUR);
    rows(db, "SELECT (at + ?3) / 86400 * 86400 - ?3 AS t, SUM(up), SUM(down) FROM hours WHERE monitor = ?1 AND at > ?2 GROUP BY t ORDER BY t", params![id, now() - 90 * DAY, offset], &["at", "up", "down"])
}
fn rows(db: &Connection, sql: &str, given: impl rusqlite::Params, names: &[&str]) -> rusqlite::Result<Value> {
    use rusqlite::types::ValueRef;
    let mut q = db.prepare_cached(sql)?;
    let all = q.query_map(given, |r| {
        let mut o = serde_json::Map::new();
        for (i, n) in names.iter().enumerate() {
            let v = match r.get_ref(i)? {
                ValueRef::Integer(v) => v.into(),
                ValueRef::Real(v) => json!((v * 100.0).round() / 100.0),
                ValueRef::Text(t) => String::from_utf8_lossy(t).into(),
                _ => Value::Null,
            };
            o.insert((*n).to_owned(), v);
        }
        Ok(Value::Object(o))
    })?;
    Ok(all.collect::<rusqlite::Result<Vec<_>>>()?.into())
}

/// Anyone with the address may call: it is as secret as the token in it.
async fn beat(Of(hub): App, Path(token): Path<String>) -> Result<&'static str> {
    let id = hub.by_token(&token)?;
    if let Some(l) = hub.watch.live.lock().get_mut(&id) {
        l.heard = now();
        if l.config.paused {
            return Ok("paused\n");
        }
    }
    hub.record(id, &Outcome::default())?;
    Ok("ok\n")
}
async fn agent(Of(hub): App, Path(token): Path<String>, body: axum::body::Bytes) -> Result<&'static str> {
    let done = beat(Of(hub.clone()), Path(token.clone())).await?;
    if done != "ok\n" {
        return Ok(done);
    }
    let id = hub.by_token(&token)?;
    hub.numbers(id, &body)?;
    hub.containers(id, &body)?;
    Ok(if hub.wants_containers(id) { "ok containers\n" } else { done })
}

async fn channels(_: access::User, Of(hub): App) -> Result<Json<Value>> {
    Ok(Json(json!({ "channels": hub.channels()?, "push_key": hub.watch.keys.public() })))
}
async fn add_channel(_: access::User, Of(hub): App, Json(c): Json<Value>) -> Result<Json<Value>> {
    Ok(Json(json!({ "id": hub.save_channel(None, c)? })))
}
async fn change_channel(_: access::User, Of(hub): App, Path(id): Path<i64>, Json(c): Json<Value>) -> Result<StatusCode> {
    hub.save_channel(Some(id), c)?;
    Ok(StatusCode::NO_CONTENT)
}
async fn remove_channel(_: access::User, Of(hub): App, Path(id): Path<i64>) -> Result<StatusCode> {
    hub.remove_channel(id)?;
    Ok(StatusCode::NO_CONTENT)
}
async fn try_channel(_: access::User, Of(hub): App, Path(id): Path<i64>) -> Result<StatusCode> {
    hub.try_channel(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/monitors", get(list).post(create))
        .route("/monitors/{id}", put(change).delete(remove))
        .route("/monitors/{id}/check", post(check_now))
        .route("/monitors/{id}/history", get(history))
        .route("/monitors/{id}/security", get(guard::show))
        .route("/channels", get(channels).post(add_channel))
        .route("/channels/{id}", put(change_channel).merge(delete(remove_channel)))
        .route("/channels/{id}/test", post(try_channel))
        .route("/beat/{token}", get(beat).post(beat))
        .route("/agent/{token}", post(agent))
        .route("/agent/{token}/security", post(guard::told))
        .route("/status", get(status::settings).put(status::set))
}
#[cfg(feature = "here")]
pub use check::client;
pub use status::page as status_page;
