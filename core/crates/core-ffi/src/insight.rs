use crate::connect::{ConnectionPrompts, Secret};
use crate::{fail, run, start, Core, CoreError, Result};
use ::insight::*;
use async_trait::async_trait;
use net_ssh::{ExecOutput, ExecStream, HostKeyInfo, KeyboardPrompt, StepKind};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

#[uniffi::export(with_foreign)]
pub trait SampleEvents: Send + Sync {
    /// Once, before the first sample.
    fn facts(&self, facts: ServerFacts);
    fn sample(&self, sample: Sample);
    /// With a reason unless it was stopped.
    fn ended(&self, problem: Option<String>);
}
#[uniffi::export(with_foreign)]
pub trait LogEvents: Send + Sync {
    fn lines(&self, lines: Vec<LogLine>);
    /// What the program that reads the log complains about.
    fn notice(&self, text: String);
    fn ended(&self, problem: Option<String>);
}

/// Something that goes on until it is stopped or dropped.
#[derive(uniffi::Object)]
pub struct Watch {
    stop: watch::Sender<Speed>,
}
#[derive(Clone, Copy, PartialEq)]
enum Speed {
    Every(Duration),
    Paused,
    Stopped,
}
#[uniffi::export]
impl Watch {
    pub fn stop(&self) {
        self.stop.send_replace(Speed::Stopped);
    }
    /// For live numbers: the time between two samples, or nothing to pause.
    pub fn set_interval(&self, seconds: Option<f64>) {
        let speed = seconds.map_or(Speed::Paused, |s| Speed::Every(Duration::from_secs_f64(s.clamp(1.0, 3600.0))));
        self.stop.send_if_modified(|s| *s != Speed::Stopped && std::mem::replace(s, speed) != speed);
    }
}

#[derive(Clone)]
pub(crate) enum Root {
    Already,
    Free,
    Password(String),
}

#[derive(uniffi::Object)]
pub struct Inspector {
    pub(crate) core: Arc<Core>,
    pub(crate) host: String,
    pub(crate) prompts: Arc<dyn ConnectionPrompts>,
    root: Mutex<Option<Root>>,
    /// How far the server's clock is ahead of ours, and its time zone.
    clock: Mutex<Option<(f64, i32)>>,
}

fn now() -> f64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}
pub(crate) struct Finished {
    code: Option<u32>,
    out: Vec<u8>,
    err: String,
}
impl Finished {
    pub(crate) fn new(code: Option<u32>, out: Vec<u8>, err: &[u8]) -> Self {
        Self { code, out, err: String::from_utf8_lossy(err).into_owned() }
    }
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
    pub(crate) fn check(self) -> Result<Self> {
        if self.code == Some(0) {
            return Ok(self);
        }
        let text = if self.err.trim().is_empty() { self.text() } else { self.err.clone() };
        problem(&text)
    }
}
pub(crate) fn problem<T>(text: &str) -> Result<T> {
    let text = text.trim();
    let low = text.to_lowercase();
    if ["permission denied", "access denied", "not permitted", "interactive authentication", "authentication is required", "cannot read"].iter().any(|t| low.contains(t)) {
        return Err(CoreError::NeedsRoot("this needs administrator rights on the server".into()));
    }
    fail(text.lines().last().filter(|l| !l.is_empty()).unwrap_or("the server did not do it"))
}

#[uniffi::export]
impl Core {
    /// Nothing is connected before something is asked for. Shares the connection of open terminals.
    pub fn inspect(self: Arc<Self>, host_id: String, prompts: Arc<dyn ConnectionPrompts>) -> Arc<Inspector> {
        Arc::new(Inspector { core: self, host: host_id, prompts, root: Mutex::default(), clock: Mutex::default() })
    }
}

/// The command for a script, and what to type into it first.
fn command(script: &str, root: Option<Root>) -> (String, Option<String>) {
    let shell = format!("/bin/sh -c {}", quote(script));
    match root {
        None | Some(Root::Already) => (shell, None),
        Some(Root::Free) => (format!("sudo -n {shell}"), None),
        Some(Root::Password(p)) => (format!("sudo -S -p '' {shell}"), Some(p)),
    }
}

/// Connects without asking for a password: whether a key alone is enough.
struct KeysOnly(Arc<dyn ConnectionPrompts>);
#[async_trait]
impl ConnectionPrompts for KeysOnly {
    async fn verify_host_key(&self, info: HostKeyInfo) -> bool {
        self.0.verify_host_key(info).await
    }
    async fn username(&self, host: String) -> Option<String> {
        self.0.username(host).await
    }
    async fn password(&self, _: String, _: String, _: bool) -> Option<Secret> {
        None
    }
    async fn key_passphrase(&self, key: String, failed: bool) -> Option<Secret> {
        self.0.key_passphrase(key, failed).await
    }
    async fn keyboard_interactive(&self, _: String, _: String, _: Vec<KeyboardPrompt>) -> Option<Vec<String>> {
        None
    }
    fn banner(&self, _: String) {}
    fn step(&self, _: StepKind, _: String) {}
}

impl Inspector {
    pub(crate) async fn begin(&self, script: &str, root: Option<Root>) -> Result<ExecStream> {
        let (command, password) = command(script, root);
        let connection = self.core.connection(&self.host, self.prompts.clone(), false).await?;
        let mut s = match connection.exec_stream(&command).await {
            Ok(s) => s,
            // Servers limit how many things run on one connection.
            Err(e) if crate::connect::channel_refused(&e) => {
                self.core.connection(&self.host, self.prompts.clone(), true).await?.exec_stream(&command).await?
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(p) = password {
            s.write(format!("{p}\n").as_bytes()).await?;
        }
        Ok(s)
    }
    pub(crate) fn rights(&self) -> Option<Root> {
        self.root.lock().clone()
    }
    async fn read(&self, script: &str, root: Option<Root>, mut take: impl FnMut(Vec<u8>) -> Result<()>) -> Result<Finished> {
        let mut s = self.begin(script, root).await?;
        s.finish_input().await;
        let mut f = Finished { code: None, out: vec![], err: String::new() };
        loop {
            match s.next().await {
                Ok(Some(ExecOutput::Out(d))) => {
                    if let Err(e) = take(d) {
                        s.close().await;
                        return Err(e);
                    }
                }
                Ok(Some(ExecOutput::Err(d))) if f.err.len() < 4096 => f.err += &String::from_utf8_lossy(&d),
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(e) => return Err(e.into()),
            }
        }
        f.code = s.exit_code();
        Ok(f)
    }
    pub(crate) async fn output(&self, script: &str, root: Option<Root>) -> Result<Finished> {
        const MOST: usize = 16 << 20;
        let mut out = vec![];
        let mut f = self
            .read(script, root, |d| {
                out.extend_from_slice(&d[..d.len().min(MOST - out.len())]);
                Ok(())
            })
            .await?;
        f.out = out;
        Ok(f)
    }
    /// The server's time and its distance from UTC.
    async fn clock(&self) -> Result<(f64, i32)> {
        let known = *self.clock.lock();
        if let Some((ahead, zone)) = known {
            return Ok((now() + ahead, zone));
        }
        let text = self.output("date '+%s %z'", None).await?.text();
        let (at, zone) = text.trim().split_once(' ').unwrap_or_default();
        let ahead = at.parse::<f64>().map_or(0.0, |t| t - now());
        let zone = zone_seconds(zone);
        *self.clock.lock() = Some((ahead, zone));
        Ok((now() + ahead, zone))
    }

    async fn sample(&self, events: &dyn SampleEvents, mut speed: watch::Receiver<Speed>) -> Result<()> {
        let mut early = speed.clone();
        let mut s = tokio::select! {
            s = self.begin(SAMPLER, None) => s?,
            () = stopped(&mut early) => return Ok(()),
        };
        let mut sampler = Sampler::new();
        // When to ask next; nothing while an answer is on its way.
        let mut next: Option<Duration> = None;
        let mut samples = 0;
        let mut err = String::new();
        loop {
            let now = *speed.borrow_and_update();
            let wait = match (now, next) {
                (Speed::Stopped, _) => break,
                (Speed::Every(d), Some(least)) => Some(least.min(d)),
                _ => None,
            };
            let output = tokio::select! {
                o = s.next() => o,
                () = net_ssh::rt::sleep(wait.unwrap_or(Duration::MAX)), if wait.is_some() => {
                    next = None;
                    let line = sampler.request();
                    // It answers nothing the first time, because rates need two.
                    if samples == 0 {
                        samples = 1;
                        next = Some(Duration::from_secs(1));
                    }
                    s.write(line.as_bytes()).await?;
                    continue;
                }
                r = speed.changed() => {
                    if r.is_err() {
                        break;
                    }
                    // Back after a pause: the newest numbers at once.
                    next = next.map(|_| Duration::ZERO);
                    continue;
                }
            };
            let data = match output? {
                Some(ExecOutput::Out(d)) => d,
                Some(ExecOutput::Err(d)) => {
                    err += &String::from_utf8_lossy(&d[..d.len().min(1000)]);
                    continue;
                }
                None => return fail(err.lines().last().unwrap_or("the server ended the measuring")),
            };
            for r in sampler.feed(&data) {
                match r {
                    Reading::Facts(f) => {
                        events.facts(f);
                        next = Some(Duration::ZERO);
                    }
                    Reading::Ask(line) => s.write(line.as_bytes()).await?,
                    Reading::Sample(x) => {
                        events.sample(*x);
                        next = Some(Duration::MAX);
                    }
                    Reading::Unsupported(system) => return fail(format!("live numbers need Linux; this server runs {system}")),
                }
            }
        }
        s.close().await;
        Ok(())
    }

    async fn follow(&self, source: &LogSource, lines: u32, events: &dyn LogEvents, mut speed: watch::Receiver<Speed>) -> Result<()> {
        let (at, zone) = self.clock().await?;
        let reader = LineReader::new(at, zone);
        let tagged = source.is_tagged();
        let mut s = self.begin(&follow_log(source, lines), self.rights()).await?;
        let (mut cut, mut err) = (Lines::default(), Lines::default());
        let mut last = String::new();
        loop {
            let output = tokio::select! {
                o = s.next() => o?,
                () = stopped(&mut speed) => {
                    s.close().await;
                    return Ok(());
                }
            };
            match output {
                Some(ExecOutput::Out(d)) => {
                    let mut all = vec![];
                    cut.feed(&d, |l| all.push(if tagged { reader.read_tagged(l) } else { reader.read(l) }));
                    if !all.is_empty() {
                        events.lines(all);
                    }
                }
                Some(ExecOutput::Err(d)) => err.feed(&d, |l| {
                    last = l.to_owned();
                    events.notice(last.clone());
                }),
                None => {
                    if let Some(rest) = cut.rest() {
                        events.lines(vec![if tagged { reader.read_tagged(&rest) } else { reader.read(&rest) }]);
                    }
                    return if last.is_empty() { fail("the log ended") } else { problem(&last) };
                }
            }
        }
    }
}
async fn stopped(speed: &mut watch::Receiver<Speed>) {
    // An error means that nobody can stop it any more.
    let _ = speed.wait_for(|s| *s == Speed::Stopped).await;
}
fn zone_seconds(text: &str) -> i32 {
    let digits = text.get(1..).and_then(|d| d.parse::<i32>().ok()).unwrap_or(0);
    (digits / 100 * 3600 + digits % 100 * 60) * if text.starts_with('-') { -1 } else { 1 }
}

#[uniffi::export]
impl Inspector {
    pub fn watch(self: Arc<Self>, seconds: f64, events: Arc<dyn SampleEvents>) -> Arc<Watch> {
        let w = Arc::new(Watch { stop: watch::Sender::new(Speed::Paused) });
        w.set_interval(Some(seconds));
        let speed = w.stop.subscribe();
        start(async move {
            let r = self.sample(&*events, speed).await;
            events.ended(r.err().map(|e| e.to_string()));
        });
        w
    }

    /// Reads and changes things with `sudo` from now on. Asks for a password if one is needed and
    /// the saved one is not right.
    pub async fn become_root(self: Arc<Self>) -> Result<()> {
        run(async move {
            const TEST: &str = "if [ \"$(id -u)\" = 0 ]; then echo already; elif ! command -v sudo >/dev/null; then echo none; elif sudo -n true 2>/dev/null; then echo free; else echo asks; fi";
            let how = self.output(TEST, None).await?.text();
            let found = match how.trim() {
                "already" => Root::Already,
                "free" => Root::Free,
                "none" => return fail("this server has no sudo; log in as root instead"),
                _ => self.ask_for_root().await?,
            };
            *self.root.lock() = Some(found);
            Ok(())
        })
        .await
    }
    pub fn give_up_root(&self) {
        *self.root.lock() = None;
    }
    pub fn is_root(&self) -> bool {
        self.root.lock().is_some()
    }

    pub async fn logs(self: Arc<Self>) -> Result<LogPlaces> {
        run(async move { Ok(log_places(&self.output(FIND_LOGS, self.rights()).await?.text())) }).await
    }
    pub fn follow_log(self: Arc<Self>, source: LogSource, lines: u32, events: Arc<dyn LogEvents>) -> Arc<Watch> {
        let w = Arc::new(Watch { stop: watch::Sender::new(Speed::Paused) });
        let speed = w.stop.subscribe();
        start(async move {
            let r = self.follow(&source, lines, &*events, speed).await;
            events.ended(r.err().map(|e| e.to_string()));
        });
        w
    }
    /// The last lines with this text, in the whole log.
    pub async fn search_log(self: Arc<Self>, source: LogSource, text: String, lines: u32) -> Result<Vec<LogLine>> {
        run(async move {
            let (at, zone) = self.clock().await?;
            let f = self.output(&search_log(&source, &text, lines), self.rights()).await?;
            if f.out.is_empty() && !f.err.trim().is_empty() {
                return problem(&f.err);
            }
            let reader = LineReader::new(at, zone);
            let mut found: Vec<LogLine> = f.text().lines().map(|l| if source.is_tagged() { reader.read_tagged(l) } else { reader.read(l) }).collect();
            if source.is_tagged() {
                // Each container was searched on its own.
                found.sort_by(|a, b| a.at.unwrap_or(0.0).total_cmp(&b.at.unwrap_or(0.0)));
            }
            Ok(found)
        })
        .await
    }
    /// Reads the log of a web server. `minutes` back from now, or all of it.
    pub async fn web_report(self: Arc<Self>, source: LogSource, minutes: Option<u32>) -> Result<WebReport> {
        run(async move {
            let (at, zone) = self.clock().await?;
            let mut reader = WebReader::new(at, zone, minutes);
            let mut unpack = Unpacked::new(|l: &str| reader.line(l));
            let f = self.read(&read_log(&source, minutes), self.rights(), |d| Ok(unpack.feed(&d)?)).await?;
            let size = unpack.size;
            unpack.finish();
            if size == 0 && !f.err.trim().is_empty() {
                return problem(&f.err);
            }
            Ok(reader.finish(size))
        })
        .await
    }
    pub async fn login_report(self: Arc<Self>, minutes: u32) -> Result<LoginReport> {
        run(async move {
            let (at, zone) = self.clock().await?;
            let mut reader = LoginReader::new(at, zone, minutes);
            let mut unpack = Unpacked::new(|l: &str| reader.line(l));
            let f = self.read(&read_logins(minutes), self.rights(), |d| Ok(unpack.feed(&d)?)).await?;
            let size = unpack.size;
            unpack.finish();
            if size == 0 && !f.err.trim().is_empty() {
                return problem(&f.err);
            }
            Ok(reader.finish())
        })
        .await
    }

    pub async fn inventory(self: Arc<Self>) -> Result<Inventory> {
        run(async move { Ok(inventory(&self.output(TAKE_INVENTORY, self.rights()).await?.text())) }).await
    }
    /// The containers with what each uses now. Takes a second or two: the engine measures first.
    pub async fn containers(self: Arc<Self>) -> Result<ContainerHost> {
        run(async move { Ok(container_host(&self.output(TAKE_CONTAINERS, self.rights()).await?.text())) }).await
    }
    pub async fn change_service(self: Arc<Self>, name: String, action: PowerAction) -> Result<()> {
        run(async move { self.output(&change_service(&name, action), self.rights()).await?.check().map(drop) }).await
    }
    pub async fn change_container(self: Arc<Self>, id: String, action: PowerAction) -> Result<()> {
        run(async move { self.output(&change_container(&id, action), self.rights()).await?.check().map(drop) }).await
    }
    /// Asks a process to end, or ends it with `force`.
    pub async fn end_process(self: Arc<Self>, pid: u32, force: bool) -> Result<()> {
        run(async move { self.output(&end_process(pid, force), self.rights()).await?.check().map(drop) }).await
    }
    /// Reports load to a hub every minute at the secret `url`; none stops it. `security` adds logins
    /// and lock state, mostly visible only to the administrator. Runs as whoever was chosen here.
    pub async fn report_to(self: Arc<Self>, url: Option<String>, security: bool) -> Result<()> {
        run(async move {
            let root = self.rights();
            let Some(url) = url else {
                // It may be there for both, set up at different times.
                if root.is_some() {
                    self.output(&insight::remove_agent(), root).await?.check()?;
                }
                return self.output(&insight::remove_agent(), None).await?.check().map(drop);
            };
            self.output(&insight::install_agent(&url, security), root.filter(|_| security)).await?.check().map(drop)
        })
        .await
    }

    /// Who can get in and how, what is open, and what should change. An ordinary user sees less.
    pub async fn security(self: Arc<Self>) -> Result<SecurityLook> {
        run(async move { self.look(take_security()).await }).await
    }
    /// The same at once, to show something while [`Self::security`] still counts the updates that
    /// wait. Where that count is not at hand, nothing is said about updates.
    pub async fn security_quick(self: Arc<Self>) -> Result<SecurityLook> {
        run(async move { self.look(take_security_quick()).await }).await
    }
    /// Changes the server so that one finding goes away. Needs the administrator.
    pub async fn fix_security(self: Arc<Self>, fix: Fix) -> Result<()> {
        run(async move {
            let root = self.rights();
            // Kept open, to take it back if nobody gets in any more.
            let held = self.core.connection(&self.host, self.prompts.clone(), false).await?;
            self.output(&insight::fix(fix), root.clone()).await?.check()?;
            if fix != Fix::KeysOnly {
                return Ok(());
            }
            let Err(e) = self.core.connection(&self.host, Arc::new(KeysOnly(self.prompts.clone())), true).await else { return Ok(()) };
            let (undo, password) = command(&undo_keys_only(), root);
            let typed = password.map(|p| format!("{p}\n")).unwrap_or_default();
            match held.exec(&undo, typed.as_bytes(), 4096).await {
                Ok((Some(0), _)) => fail(format!("this app could not log in with a key alone, so passwords are accepted as before. Give this host a key first. ({e})")),
                _ => fail(format!("this app could not log in with a key alone, and taking the change back failed. Do not close your terminals on this server: delete /etc/ssh/sshd_config.d/00-keys-only.conf there. ({e})")),
            }
        })
        .await
    }
    /// Nothing from this address reaches the server any more. Never the address we come from.
    pub async fn block_address(self: Arc<Self>, address: String) -> Result<()> {
        run(async move {
            let Some(script) = block(&address, &self.own_address().await?) else { return fail("that is not an address") };
            self.output(&script, self.rights()).await?.check().map(drop)
        })
        .await
    }
    /// Puts the Wazuh agent on the server and points it at the user's Wazuh server, or points
    /// the one that is there anew. Needs the administrator.
    pub async fn wazuh_install(self: Arc<Self>, manager: String, name: String, password: String, version: String) -> Result<()> {
        run(async move {
            let Some(script) = insight::wazuh_install(&manager, &name, &password, &version) else { return fail("that is not an address of a Wazuh server") };
            self.output(&script, self.rights()).await?.check().map(drop)
        })
        .await
    }
    pub async fn wazuh_remove(self: Arc<Self>) -> Result<()> {
        run(async move { self.output(&insight::wazuh_remove(), self.rights()).await?.check().map(drop) }).await
    }
    pub async fn unblock_address(self: Arc<Self>, address: String) -> Result<()> {
        run(async move {
            let Some(script) = unblock(&address) else { return fail("that is not an address") };
            self.output(&script, self.rights()).await?.check().map(drop)
        })
        .await
    }
}
impl Inspector {
    async fn look(&self, script: String) -> Result<SecurityLook> {
        let text = self.output(&script, self.rights()).await?.text();
        let mut facts = security_facts(&text);
        // Under `sudo` the server forgets where we come from.
        if facts.from.is_empty() {
            facts.from = self.own_address().await?;
        }
        Ok(SecurityLook { findings: audit(&facts), facts, wazuh: wazuh_agent(&text) })
    }
    async fn own_address(&self) -> Result<String> {
        Ok(self.output("echo \"${SSH_CLIENT%% *}\"", None).await?.text().trim().to_owned())
    }
}
impl Inspector {
    async fn ask_for_root(&self) -> Result<Root> {
        let t = self.core.target(&self.host)?;
        let user = self.core.connection(&self.host, self.prompts.clone(), false).await?.username().to_owned();
        let mut candidate = t.settings.password.clone().filter(|p| !p.is_empty());
        let mut failed = false;
        for _ in 0..4 {
            let p = match candidate.take() {
                Some(p) => p,
                None => {
                    let name = if t.host.label.is_empty() { &t.host.address } else { &t.host.label };
                    self.prompts.password(user.clone(), name.clone(), failed).await.ok_or(CoreError::Cancelled)?.text
                }
            };
            let root = Root::Password(p);
            let f = self.output("true", Some(root.clone())).await?;
            if f.code == Some(0) {
                return Ok(root);
            }
            if f.err.contains("not in the sudoers") || f.err.contains("not allowed") || f.err.contains("must have a tty") {
                return fail(f.err.lines().last().unwrap_or("this user may not use sudo").to_owned());
            }
            failed = true;
        }
        Err(CoreError::Login("the password was not right".into()))
    }
}
