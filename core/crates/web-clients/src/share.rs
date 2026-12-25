//! The key is only after the `#` of the invitation link, which programs never send to a server.
//! Each message is sealed with its direction, visit and position: the relay cannot alter or replay it unnoticed.

use crate::{is_terminal_answer, Server, ServerError};
use base64::{prelude::BASE64_URL_SAFE_NO_PAD as B64, Engine};
use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Notify};
use tokio_tungstenite::tungstenite::{protocol::Role, Message};
use tokio_tungstenite::WebSocketStream;
use vault_crypto::{open_record, seal_record, RecordContext, SymmetricKey};

type Result<T> = std::result::Result<T, ServerError>;
type Socket = WebSocketStream<reqwest::Upgraded>;

/// More than this waiting for the network, and guests jump ahead to the latest part.
const BEHIND: usize = 512 * 1024;
const LATEST: usize = 40 * 1024;
const CHUNK: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Participant {
    pub id: u32,
    pub name: String,
}

pub trait HostEvents: Send + Sync {
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>);
    fn control_requested(&self, guest: Participant);
    fn input(&self, data: Vec<u8>);
    fn ended(&self, reason: Option<String>);
}
pub trait GuestEvents: Send + Sync {
    fn welcome(&self, title: String);
    fn output(&self, data: Vec<u8>);
    fn size(&self, columns: u16, rows: u16);
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>, me: u32);
    fn ended(&self, reason: Option<String>);
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FromHost {
    /// `visit` goes into everything the guest seals and `host` into what follows, numbered from
    /// `next`.
    Welcome { you: u32, visit: String, host: String, next: u64, title: String },
    Output(#[serde(with = "text")] Vec<u8>),
    Size(u16, u16),
    People { list: Vec<Participant>, controller: Option<u32> },
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FromGuest {
    Hello { name: String },
    Input(#[serde(with = "text")] Vec<u8>),
    AskControl,
    GiveBack,
}
mod text {
    use base64::{prelude::BASE64_STANDARD as B64, Engine};
    pub fn serialize<S: serde::Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&B64.encode(b))
    }
    pub fn deserialize<'d, D: serde::Deserializer<'d>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = <std::borrow::Cow<'d, str> as serde::Deserialize>::deserialize(d)?;
        B64.decode(&*s).map_err(serde::de::Error::custom)
    }
}

fn rand16() -> [u8; 16] {
    let mut b = [0; 16];
    getrandom::fill(&mut b).expect("the operating system provides randomness");
    b
}
fn random_name() -> String {
    B64.encode(rand16())
}

#[derive(Clone)]
struct Seal {
    key: SymmetricKey,
    share: String,
}
impl Seal {
    fn seal<T: Serialize>(&self, place: &str, m: &T) -> Vec<u8> {
        let data = serde_json::to_vec(m).expect("messages are plain data");
        seal_record(&self.key, 0, RecordContext { vault_id: &self.share, record_id: place }, &data)
    }
    fn open<T: for<'a> Deserialize<'a>>(&self, place: &str, data: &[u8]) -> Option<T> {
        let key = |_| Some(&self.key);
        let clear = open_record(key, RecordContext { vault_id: &self.share, record_id: place }, data).ok()?;
        serde_json::from_slice(&clear).ok()
    }
}

async fn open_socket(server: &Server, path: &str) -> Result<Socket> {
    let r = server.request(Method::GET, path).header("connection", "upgrade").header("upgrade", "websocket");
    let r = r.header("sec-websocket-version", "13").header("sec-websocket-key", base64::prelude::BASE64_STANDARD.encode(rand16())).send();
    let r = tokio::time::timeout(Duration::from_secs(15), r).await.map_err(|_| ServerError::Offline)??;
    let r = Server::check(r).await?;
    if r.status() != reqwest::StatusCode::SWITCHING_PROTOCOLS {
        return Err(ServerError::Refused("the server does not share terminals".into()));
    }
    Ok(WebSocketStream::from_raw_socket(r.upgrade().await?, Role::Client, None).await)
}

/// Sends what comes from `out`, passes what arrives to `got`, keeps the line open and notices when
/// it is dead. Returns the reason if it did not end normally.
async fn pump(mut ws: Socket, mut out: mpsc::Receiver<Vec<u8>>, mut got: impl FnMut(Vec<u8>) -> bool) -> Option<String> {
    let mut ping = tokio::time::interval(Duration::from_secs(20));
    let mut silent = 0;
    loop {
        tokio::select! {
            m = ws.next() => {
                silent = 0;
                match m {
                    Some(Ok(Message::Binary(b))) => if !got(b.into()) {
                        return Some("the other side sent something that cannot be trusted".into());
                    },
                    Some(Ok(Message::Close(f))) => {
                        let _ = ws.close(None).await;
                        return f.filter(|f| f.reason != "ended").map(|_| "the connection to the sharing server was lost".into());
                    }
                    Some(Ok(_)) => {}
                    _ => return Some("the connection to the sharing server was lost".into()),
                }
            }
            m = out.recv() => match m {
                Some(m) => if tokio::time::timeout(Duration::from_secs(30), ws.send(Message::Binary(m.into()))).await.map_or(true, |r| r.is_err()) {
                    return Some("the connection to the sharing server was lost".into());
                },
                None => {
                    let _ = tokio::time::timeout(Duration::from_secs(2), ws.close(None)).await;
                    return None;
                }
            },
            _ = ping.tick() => {
                silent += 1;
                if silent > 3 || ws.send(Message::Ping(Vec::new().into())).await.is_err() {
                    return Some("the connection to the sharing server was lost".into());
                }
            }
        }
    }
}

struct Guest {
    name: Option<String>,
    visit: String,
    received: u64,
}
struct Host {
    guests: BTreeMap<u32, Guest>,
    controller: Option<u32>,
    open_control: bool,
    waiting: Vec<u8>,
    fell_behind: bool,
    latest: Vec<u8>,
    size: (u16, u16),
    size_changed: bool,
    people_changed: bool,
    welcome: Vec<u32>,
    dismiss: Vec<u32>,
    sent: u64,
    closed: bool,
}

pub struct SharedTerminal {
    state: Mutex<Host>,
    wake: Notify,
    seal: Seal,
    visit: String,
    title: String,
    link: String,
    events: Arc<dyn HostEvents>,
}

impl SharedTerminal {
    /// Must be called on a Tokio runtime, where the share then runs until `stop`.
    pub async fn start(server: &Server, title: String, open_control: bool, events: Arc<dyn HostEvents>) -> Result<Arc<Self>> {
        let mut ws = open_socket(server, "/v1/shares").await?;
        let first = tokio::time::timeout(Duration::from_secs(15), ws.next()).await.ok().flatten();
        let Some(Ok(Message::Text(id))) = first else { return Err(ServerError::Offline) };
        let key = SymmetricKey::generate();
        let link = format!("{}/s/{id}#{}", server.url, B64.encode(key.as_bytes()));
        let state = Host {
            guests: Default::default(),
            controller: None,
            open_control,
            waiting: vec![],
            fell_behind: false,
            latest: vec![],
            size: (80, 24),
            size_changed: false,
            people_changed: false,
            welcome: vec![],
            dismiss: vec![],
            sent: 0,
            closed: false,
        };
        let me = Arc::new(Self { state: Mutex::new(state), wake: Notify::new(), seal: Seal { key, share: id.to_string() }, visit: random_name(), title, link, events });
        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(me.clone().send_loop(tx));
        let this = me.clone();
        tokio::spawn(async move {
            let m = this.clone();
            let reason = pump(ws, rx, move |b| m.receive(&b)).await;
            this.stop();
            this.events.ended(reason);
        });
        Ok(me)
    }

    pub fn link(&self) -> &str {
        &self.link
    }
    pub fn stop(&self) {
        self.state.lock().closed = true;
        self.wake.notify_one();
    }
    pub fn output(&self, data: &[u8]) {
        let mut s = self.state.lock();
        let keep = data.len().min(LATEST);
        let extra = (s.latest.len() + keep).saturating_sub(LATEST);
        s.latest.drain(..extra);
        s.latest.extend_from_slice(&data[data.len() - keep..]);
        if s.guests.values().all(|g| g.name.is_none()) {
            return;
        }
        if s.waiting.len() + data.len() > BEHIND {
            s.waiting.clear();
            s.fell_behind = true;
        }
        if !s.fell_behind {
            s.waiting.extend_from_slice(data);
        }
        drop(s);
        self.wake.notify_one();
    }
    pub fn resize(&self, columns: u16, rows: u16) {
        let mut s = self.state.lock();
        s.size_changed |= s.size != (columns, rows);
        s.size = (columns, rows);
        drop(s);
        self.wake.notify_one();
    }

    pub fn participants(&self) -> Vec<Participant> {
        self.state.lock().people()
    }
    pub fn controller(&self) -> Option<u32> {
        self.state.lock().controller
    }
    /// Hands the keyboard to a guest, or back to the host.
    pub fn give_control(&self, guest: Option<u32>) {
        let mut s = self.state.lock();
        let guest = guest.filter(|g| s.guests.get(g).is_some_and(|g| g.name.is_some()));
        if s.controller != guest {
            s.controller = guest;
            self.people_changed(s);
        }
    }
    pub fn take_control(&self) {
        self.give_control(None);
    }
    pub fn send_away(&self, guest: u32) {
        let mut s = self.state.lock();
        s.dismiss.push(guest);
        self.remove(s, guest);
    }

    fn people_changed(&self, mut s: parking_lot::MutexGuard<'_, Host>) {
        s.people_changed = true;
        let (list, controller) = (s.people(), s.controller);
        drop(s);
        self.wake.notify_one();
        self.events.participants(list, controller);
    }
    fn remove(&self, mut s: parking_lot::MutexGuard<'_, Host>, id: u32) {
        if s.controller == Some(id) {
            s.controller = None;
        }
        if s.guests.remove(&id).is_some_and(|g| g.name.is_some()) {
            self.people_changed(s);
        } else {
            drop(s);
            self.wake.notify_one();
        }
    }

    /// Something from the relay. Mistakes of one guest only end that guest's visit.
    fn receive(&self, m: &[u8]) -> bool {
        if m.len() < 5 {
            return false;
        }
        let id = u32::from_be_bytes(m[1..5].try_into().expect("four bytes"));
        match m[0] {
            1 => {
                self.state.lock().guests.insert(id, Guest { name: None, visit: random_name(), received: 0 });
            }
            2 => self.remove(self.state.lock(), id),
            3 => self.guest_message(id, &m[5..]),
            _ => return false,
        }
        true
    }
    fn guest_message(&self, id: u32, data: &[u8]) {
        let mut s = self.state.lock();
        let Some(g) = s.guests.get_mut(&id) else { return };
        let place = if g.name.is_none() { "hello".into() } else { format!("guest/{}/{}", g.visit, g.received) };
        let Some(m) = self.seal.open::<FromGuest>(&place, data) else {
            drop(s);
            return self.send_away(id);
        };
        if let FromGuest::Hello { name } = m {
            if g.name.is_none() {
                let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
                g.name = Some(if name.trim().is_empty() { "Guest".into() } else { name });
                s.welcome.push(id);
                self.people_changed(s);
            }
            return;
        }
        if g.name.is_none() {
            return;
        }
        g.received += 1;
        let who = Participant { id, name: g.name.clone().unwrap_or_default() };
        match m {
            FromGuest::Input(data) if s.controller == Some(id) => {
                drop(s);
                self.events.input(data);
            }
            FromGuest::AskControl if s.open_control => {
                drop(s);
                self.give_control(Some(id));
            }
            FromGuest::AskControl => {
                drop(s);
                self.events.control_requested(who);
            }
            FromGuest::GiveBack if s.controller == Some(id) => {
                drop(s);
                self.give_control(None);
            }
            _ => {}
        }
    }

    async fn send_loop(self: Arc<Self>, tx: mpsc::Sender<Vec<u8>>) {
        loop {
            self.wake.notified().await;
            // Collects small pieces; too short to be noticed.
            tokio::time::sleep(Duration::from_millis(8)).await;
            let Some(messages) = self.outgoing() else { return };
            for m in messages {
                if tx.send(m).await.is_err() {
                    return;
                }
            }
        }
    }

    fn outgoing(&self) -> Option<Vec<Vec<u8>>> {
        let to = |kind: u8, id: u32, data: Vec<u8>| [&[kind][..], &id.to_be_bytes(), &data].concat();
        let mut s = self.state.lock();
        let s = &mut *s;
        if s.closed {
            return None;
        }
        let mut out: Vec<_> = s.dismiss.drain(..).map(|id| to(4, id, vec![])).collect();
        let newcomers = std::mem::take(&mut s.welcome);
        if std::mem::take(&mut s.fell_behind) || !newcomers.is_empty() {
            // Everyone starts over from the latest output, beginning at a line if it was cut.
            let cut = if s.latest.len() < LATEST { 0 } else { s.latest.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1) };
            s.waiting = [b"\x1bc".as_slice(), &s.latest[cut..]].concat();
        }
        for id in newcomers {
            let Some(g) = s.guests.get(&id) else { continue };
            let m = FromHost::Welcome { you: id, visit: g.visit.clone(), host: self.visit.clone(), next: s.sent, title: self.title.clone() };
            // Bound to nothing but the key: the guest checks that the numbers after it fit.
            out.push(to(3, id, self.seal.seal("welcome", &m)));
            (s.size_changed, s.people_changed) = (true, true);
        }
        let mut news = vec![];
        if std::mem::take(&mut s.size_changed) {
            news.push(FromHost::Size(s.size.0, s.size.1));
        }
        news.extend(std::mem::take(&mut s.waiting).chunks(CHUNK).map(|c| FromHost::Output(c.to_vec())));
        if std::mem::take(&mut s.people_changed) {
            news.push(FromHost::People { list: s.people(), controller: s.controller });
        }
        for m in news {
            out.push(to(3, 0, self.seal.seal(&format!("host/{}/{}", self.visit, s.sent), &m)));
            s.sent += 1;
        }
        Some(out)
    }
}
impl Host {
    fn people(&self) -> Vec<Participant> {
        self.guests.iter().filter_map(|(id, g)| Some(Participant { id: *id, name: g.name.clone()? })).collect()
    }
}

struct Visit {
    me: u32,
    visit: String,
    host: String,
    sent: u64,
    next: u64,
}
pub struct JoinedTerminal {
    seal: Seal,
    out: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    visit: Mutex<Option<Visit>>,
    events: Arc<dyn GuestEvents>,
}

impl JoinedTerminal {
    pub async fn join(link: &str, name: &str, events: Arc<dyn GuestEvents>) -> Result<Arc<Self>> {
        let bad = || ServerError::Refused("this is not an invitation to a shared terminal".into());
        let (address, key) = link.trim().split_once('#').ok_or_else(bad)?;
        let (server, share) = address.rsplit_once("/s/").ok_or_else(bad)?;
        let key = B64.decode(key).ok().and_then(|k| SymmetricKey::from_slice(&k).ok()).ok_or_else(bad)?;
        if share.is_empty() || !share.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) {
            return Err(bad());
        }
        let ws = match open_socket(&Server::new(server, None)?, &format!("/v1/shares/{share}")).await {
            Err(ServerError::NotFound) => return Err(ServerError::Refused("this terminal is no longer shared".into())),
            r => r?,
        };
        let seal = Seal { key, share: share.into() };
        let (tx, rx) = mpsc::channel(256);
        let _ = tx.send(seal.seal("hello", &FromGuest::Hello { name: name.into() })).await;
        let me = Arc::new(Self { seal, out: Mutex::new(Some(tx)), visit: Mutex::new(None), events });
        let this = me.clone();
        tokio::spawn(async move {
            let m = this.clone();
            let reason = pump(ws, rx, move |b| m.receive(&b)).await;
            this.leave();
            this.events.ended(reason);
        });
        Ok(me)
    }

    fn receive(&self, data: &[u8]) -> bool {
        let mut v = self.visit.lock();
        let Some(visit) = &mut *v else {
            // Messages to the others may arrive before the welcome.
            if let Some(FromHost::Welcome { you, visit, host, next, title }) = self.seal.open("welcome", data) {
                *v = Some(Visit { me: you, visit, host, sent: 0, next });
                drop(v);
                self.events.welcome(title);
            }
            return true;
        };
        let Some(m) = self.seal.open::<FromHost>(&format!("host/{}/{}", visit.host, visit.next), data) else { return false };
        visit.next += 1;
        let me = visit.me;
        drop(v);
        match m {
            FromHost::Output(data) => self.events.output(data),
            FromHost::Size(columns, rows) => self.events.size(columns, rows),
            FromHost::People { list, controller } => self.events.participants(list, controller, me),
            FromHost::Welcome { .. } => {}
        }
        true
    }

    fn send(&self, m: &FromGuest) {
        let mut v = self.visit.lock();
        let (Some(visit), Some(out)) = (&mut *v, &*self.out.lock()) else { return };
        if out.try_send(self.seal.seal(&format!("guest/{}/{}", visit.visit, visit.sent), m)).is_ok() {
            visit.sent += 1;
        }
    }
    pub fn input(&self, data: Vec<u8>) {
        if !is_terminal_answer(&data) {
            data.chunks(CHUNK).for_each(|c| self.send(&FromGuest::Input(c.to_vec())));
        }
    }
    pub fn ask_control(&self) {
        self.send(&FromGuest::AskControl);
    }
    pub fn give_back(&self) {
        self.send(&FromGuest::GiveBack);
    }
    pub fn leave(&self) {
        self.out.lock().take();
    }
}
