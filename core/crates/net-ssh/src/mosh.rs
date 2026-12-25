//! Mosh: both sides number states and send diffs. A server diff is escape sequences for one starting
//! screen, so apply it only when it starts from the state shown; the server falls back to it itself.

use crate::pty::pty_pair;
use crate::rt::Instant;
use crate::{NetError, PtyEvent, PtyInput, PtySize, PtyStream, Result, SshConnection};
use base64::{prelude::BASE64_STANDARD_NO_PAD as B64, Engine};
use ocb3::aead::{Aead, KeyInit};
use std::collections::BTreeMap;
use std::io::{Read, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::net::SocketAddr;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use tokio::net::UdpSocket;
#[cfg(target_arch = "wasm32")]
use crate::here::Udp as UdpSocket;
use tokio::sync::mpsc;

type Cipher = ocb3::Ocb3<aes::Aes128, ocb3::consts::U12, ocb3::consts::U16>;

#[derive(Clone, Debug, Default)]
pub struct MoshOptions {
    pub size: PtySize,
    /// Path of `mosh-server` if it is not on the usual path.
    pub server: Option<String>,
    /// UDP port or range such as `60000:60010`.
    pub ports: Option<String>,
    pub command: Option<String>,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Starts `mosh-server` through an SSH connection and connects to it. `address` is the server's
/// own address: Mosh cannot run through jump hosts.
pub async fn open_mosh(conn: &SshConnection, address: &str, o: &MoshOptions) -> Result<PtyStream> {
    let mut args = String::new();
    if let Some(p) = o.ports.as_deref().filter(|p| !p.is_empty()) {
        if !p.chars().all(|c| c.is_ascii_digit() || c == ':') {
            return Err(NetError::Other("the Mosh port must be a number or a range like 60000:60010".into()));
        }
        args += &format!(" -p {p}");
    }
    let run = o.command.as_ref().map(|c| format!(" -- /bin/sh -c {}", quote(c))).unwrap_or_default();
    let server = o.server.as_deref().filter(|s| !s.is_empty()).map_or("mosh-server".into(), quote);
    let start = |locale: &str| format!("{server} new -s -c 256{args} -l LANG={locale}{run}");
    let script = format!(
        "PATH=\"$PATH:/usr/local/bin:/opt/homebrew/bin:/opt/local/bin\"; {} || {}",
        start("en_US.UTF-8"),
        start("C.UTF-8")
    );
    let (_, out) = conn.exec(&format!("/bin/sh -c {}", quote(&script)), b"", 64 * 1024).await?;
    let out = String::from_utf8_lossy(&out);
    let Some((port, key)) = parse_connect(&out) else {
        return Err(NetError::Refused(if out.contains("not found") {
            "Mosh is not installed on this server".into()
        } else {
            format!("Mosh did not start: {}", out.trim())
        }));
    };
    #[cfg(target_arch = "wasm32")]
    let addr = Some((address.to_owned(), port));
    #[cfg(not(target_arch = "wasm32"))]
    let addr = tokio::net::lookup_host((address, port)).await.ok().and_then(|mut a| a.next());
    connect(addr.ok_or_else(|| NetError::Dns(address.into()))?, key, o.size).await
}
#[cfg(not(target_arch = "wasm32"))]
type Address = SocketAddr;
#[cfg(target_arch = "wasm32")]
type Address = (String, u16);

fn parse_connect(out: &str) -> Option<(u16, [u8; 16])> {
    let mut w = out.lines().find_map(|l| l.trim().strip_prefix("MOSH CONNECT "))?.split_whitespace();
    let port = w.next()?.parse().ok()?;
    Some((port, B64.decode(w.next()?.trim_end_matches('=')).ok()?.try_into().ok()?))
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn connect_mosh(addr: SocketAddr, key: &str, size: PtySize) -> Result<PtyStream> {
    let key = B64.decode(key).ok().and_then(|k| k.try_into().ok());
    connect(addr, key.ok_or_else(|| NetError::Other("this is not a Mosh key".into()))?, size).await
}

async fn connect(addr: Address, key: [u8; 16], size: PtySize) -> Result<PtyStream> {
    let (stream, (input, output)) = pty_pair();
    let mut m = Mosh::new(addr, key, size).await?;
    // The first answer proves that UDP gets through both ways.
    let first = crate::rt::timeout(Duration::from_secs(10), async {
        loop {
            m.send(false).await;
            if let Ok(Some(e)) = crate::rt::timeout(Duration::from_millis(500), m.receive()).await {
                return e;
            }
        }
    });
    let first = first.await.map_err(|_| {
        NetError::Refused("Mosh started, but no answer arrived. A firewall probably blocks its UDP port (60000 to 61000)".into())
    })?;
    crate::rt::spawn(m.run(input, output, first));
    Ok(stream)
}

const DONE: u64 = u64::MAX;

fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}
fn put_num(out: &mut Vec<u8>, field: u64, n: u64) {
    varint(out, field << 3);
    varint(out, n);
}
fn put_bytes(out: &mut Vec<u8>, field: u64, b: &[u8]) {
    varint(out, field << 3 | 2);
    varint(out, b.len() as u64);
    out.extend(b);
}

enum Value<'a> {
    Num(u64),
    Bytes(&'a [u8]),
}
fn read_varint(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (&x, rest) = b.split_first()?;
        *b = rest;
        n |= ((x & 0x7f) as u64) << shift;
        if x < 0x80 {
            return Some(n);
        }
    }
    None
}
fn fields(mut b: &[u8]) -> Option<Vec<(u64, Value<'_>)>> {
    let mut all = vec![];
    while !b.is_empty() {
        let tag = read_varint(&mut b)?;
        let v = match tag & 7 {
            0 => Value::Num(read_varint(&mut b)?),
            2 => {
                let n = usize::try_from(read_varint(&mut b)?).ok()?;
                let (v, rest) = b.split_at_checked(n)?;
                b = rest;
                Value::Bytes(v)
            }
            1 => Value::Bytes(take(&mut b, 8)?),
            5 => Value::Bytes(take(&mut b, 4)?),
            _ => return None,
        };
        all.push((tag >> 3, v));
    }
    Some(all)
}
fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (v, rest) = b.split_at_checked(n)?;
    *b = rest;
    Some(v)
}

#[derive(Debug, Default, PartialEq)]
struct Instruction {
    old: u64,
    new: u64,
    ack: u64,
    throwaway: u64,
    diff: Vec<u8>,
}
impl Instruction {
    fn encode(&self) -> Vec<u8> {
        let mut m = vec![];
        for (f, n) in [(1, 2), (2, self.old), (3, self.new), (4, self.ack), (5, self.throwaway)] {
            put_num(&mut m, f, n);
        }
        if !self.diff.is_empty() {
            put_bytes(&mut m, 6, &self.diff);
        }
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&m).and_then(|_| z.finish()).expect("writing to memory")
    }
    fn decode(b: &[u8]) -> Option<Self> {
        let mut m = vec![];
        flate2::read::ZlibDecoder::new(b).take(16 << 20).read_to_end(&mut m).ok()?;
        let mut i = Self::default();
        let mut version = 0;
        for f in fields(&m)? {
            match f {
                (1, Value::Num(n)) => version = n,
                (2, Value::Num(n)) => i.old = n,
                (3, Value::Num(n)) => i.new = n,
                (4, Value::Num(n)) => i.ack = n,
                (5, Value::Num(n)) => i.throwaway = n,
                (6, Value::Bytes(b)) => i.diff = b.to_vec(),
                _ => {}
            }
        }
        (version == 2).then_some(i)
    }
}

fn keys(data: &[u8]) -> Vec<u8> {
    let (mut k, mut i, mut m) = (vec![], vec![], vec![]);
    put_bytes(&mut k, 4, data);
    put_bytes(&mut i, 2, &k);
    put_bytes(&mut m, 1, &i);
    m
}
fn resize(z: PtySize) -> Vec<u8> {
    let (mut k, mut i, mut m) = (vec![], vec![], vec![]);
    put_num(&mut k, 5, z.cols as u64);
    put_num(&mut k, 6, z.rows as u64);
    put_bytes(&mut i, 3, &k);
    put_bytes(&mut m, 1, &i);
    m
}
fn screen_bytes(diff: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![];
    for f in fields(diff)? {
        let (1, Value::Bytes(i)) = f else { continue };
        for f in fields(i)? {
            let (2, Value::Bytes(h)) = f else { continue };
            for f in fields(h)? {
                if let (4, Value::Bytes(b)) = f {
                    out.extend(b);
                }
            }
        }
    }
    Some(out)
}

#[derive(Default)]
struct Fragments {
    id: u64,
    parts: BTreeMap<u16, Vec<u8>>,
    last: Option<u16>,
}
impl Fragments {
    fn add(&mut self, b: &[u8]) -> Option<Instruction> {
        let (head, body) = b.split_at_checked(10)?;
        let id = u64::from_be_bytes(head[..8].try_into().unwrap());
        let n = u16::from_be_bytes(head[8..].try_into().unwrap());
        if id != self.id {
            // An older message still arriving late must not push out a newer one.
            if id < self.id {
                return None;
            }
            *self = Self { id, ..Default::default() };
        }
        let index = n & 0x7fff;
        if n & 0x8000 != 0 {
            self.last = Some(index);
        }
        self.parts.insert(index, body.to_vec());
        if self.parts.len() != self.last? as usize + 1 {
            return None;
        }
        Instruction::decode(&self.parts.values().flatten().copied().collect::<Vec<_>>())
    }
}

struct Mosh {
    cipher: Cipher,
    addr: Address,
    socket: UdpSocket,
    start: Instant,
    packet: u64,
    fragment: u64,
    fragments: Fragments,
    seen: u64,
    /// Everything the server has not confirmed, with the number of the state that contains it.
    actions: Vec<(u64, Vec<u8>)>,
    unsent: Vec<u8>,
    sent: u64,
    acked: u64,
    shown: u64,
    peer_time: Option<(u16, Instant)>,
    rtt: Duration,
    last_sent: Instant,
    last_heard: Instant,
    last_rebind: Instant,
    due: Option<Instant>,
}

enum Event {
    Screen(Vec<u8>),
    Nothing,
    Finished(Vec<u8>),
}

#[cfg(target_arch = "wasm32")]
async fn bind(to: &Address) -> Result<UdpSocket> {
    UdpSocket::connect(&to.0, to.1).await
}
#[cfg(not(target_arch = "wasm32"))]
async fn bind(to: &Address) -> std::io::Result<UdpSocket> {
    let any: SocketAddr = if to.is_ipv4() { ([0; 4], 0).into() } else { ([0u16; 8], 0).into() };
    let s = UdpSocket::bind(any).await?;
    s.connect(to).await?;
    Ok(s)
}

impl Mosh {
    async fn new(addr: Address, key: [u8; 16], size: PtySize) -> Result<Self> {
        let now = Instant::now();
        Ok(Self {
            cipher: Cipher::new(&key.into()),
            socket: bind(&addr).await?,
            addr,
            start: now,
            packet: 0,
            fragment: 0,
            fragments: Fragments::default(),
            seen: 0,
            actions: vec![],
            unsent: resize(size),
            sent: 0,
            acked: 0,
            shown: 0,
            peer_time: None,
            rtt: Duration::from_millis(250),
            last_sent: now,
            last_heard: now,
            last_rebind: now,
            due: None,
        })
    }

    fn clock(&self) -> u16 {
        // 0xffff means "no time".
        (self.start.elapsed().as_millis() % 0xffff) as u16
    }
    fn nonce(n: u64) -> [u8; 12] {
        let mut b = [0; 12];
        b[4..].copy_from_slice(&n.to_be_bytes());
        b
    }

    async fn send(&mut self, closing: bool) {
        if !self.unsent.is_empty() {
            self.sent += 1;
            self.actions.push((self.sent, std::mem::take(&mut self.unsent)));
        }
        let m = Instruction {
            old: self.acked,
            new: if closing { DONE } else { self.sent },
            ack: self.shown,
            throwaway: self.acked,
            diff: self.actions.iter().flat_map(|(_, a)| a).copied().collect(),
        }
        .encode();
        self.fragment += 1;
        let count = m.chunks(1150).count();
        let mut failed = false;
        for (i, part) in m.chunks(1150).enumerate() {
            let reply = self.peer_time.map_or(0xffff, |(t, at)| t.wrapping_add(at.elapsed().as_millis() as u16));
            let mut p = Vec::with_capacity(part.len() + 14);
            p.extend(self.clock().to_be_bytes());
            p.extend(reply.to_be_bytes());
            p.extend(self.fragment.to_be_bytes());
            p.extend((i as u16 | if i + 1 == count { 0x8000 } else { 0 }).to_be_bytes());
            p.extend(part);
            let n = Self::nonce(self.packet);
            self.packet += 1;
            let sealed = self.cipher.encrypt(&n.into(), &p[..]).expect("short message");
            failed |= self.socket.send(&[&n[4..], &sealed].concat()).await.is_err();
        }
        self.last_sent = Instant::now();
        self.due = None;
        // The socket dies when the device changes network or the app was suspended. The server
        // follows us to a new one.
        let silent = self.last_heard.elapsed() > Duration::from_secs(5);
        if (failed || silent) && self.last_rebind.elapsed() > Duration::from_secs(3) {
            self.last_rebind = Instant::now();
            if let Ok(s) = bind(&self.addr).await {
                self.socket = s;
            }
        }
    }

    async fn receive(&mut self) -> Option<Event> {
        let mut b = [0; 2048];
        let n = match self.socket.recv(&mut b).await {
            Ok(n) => n,
            Err(_) => {
                // "Port unreachable" and the like. Do not spin on it.
                crate::rt::sleep(Duration::from_millis(100)).await;
                return None;
            }
        };
        let (head, body) = b[..n].split_at_checked(8)?;
        let number = u64::from_be_bytes(head.try_into().unwrap());
        // The top bit is the direction; without it this would be our own packet sent back.
        if number >> 63 != 1 {
            return None;
        }
        let p = self.cipher.decrypt(&Self::nonce(number).into(), body).ok()?;
        let (times, fragment) = p.split_at_checked(4)?;
        self.last_heard = Instant::now();
        if number > self.seen {
            self.seen = number;
            let theirs = u16::from_be_bytes([times[0], times[1]]);
            if theirs != 0xffff {
                self.peer_time = Some((theirs, Instant::now()));
            }
            let echoed = u16::from_be_bytes([times[2], times[3]]);
            if echoed != 0xffff {
                let ms = (self.clock() as i32 - echoed as i32).rem_euclid(0xffff) as u64;
                if ms < 5000 {
                    self.rtt = (self.rtt * 7 + Duration::from_millis(ms)) / 8;
                }
            }
        }
        let Some(i) = self.fragments.add(fragment) else { return Some(Event::Nothing) };
        if i.ack > self.acked && (i.ack <= self.sent || i.ack == DONE) {
            self.acked = i.ack;
            self.actions.retain(|(n, _)| *n > i.ack);
        }
        if i.new == self.shown {
            return Some(Event::Nothing);
        }
        if i.old != self.shown || i.new < self.shown {
            // Tell the server where we really are.
            self.schedule(Duration::from_millis(20));
            return Some(Event::Nothing);
        }
        let bytes = screen_bytes(&i.diff)?;
        self.shown = i.new;
        self.schedule(Duration::from_millis(20));
        Some(if i.new == DONE { Event::Finished(bytes) } else { Event::Screen(bytes) })
    }

    fn schedule(&mut self, delay: Duration) {
        let at = Instant::now() + delay;
        self.due = Some(self.due.map_or(at, |d| d.min(at)));
    }

    async fn run(mut self, mut input: mpsc::Receiver<PtyInput>, output: mpsc::Sender<PtyEvent>, first: Event) {
        // The server describes changes to an empty screen, so start with one.
        if output.send(PtyEvent::Data(b"\x1b[0m\x1b[H\x1b[2J".to_vec())).await.is_err() {
            return self.close().await;
        }
        let mut event = first;
        let mut reachable = true;
        loop {
            match event {
                Event::Nothing => {}
                Event::Screen(b) if b.is_empty() => {}
                Event::Screen(b) => {
                    if output.send(PtyEvent::Data(b)).await.is_err() {
                        return self.close().await;
                    }
                }
                Event::Finished(b) => {
                    let _ = output.send(PtyEvent::Data(b)).await;
                    let _ = output.send(PtyEvent::Exit { code: None, signal: None }).await;
                    // Confirm a few times, as any one of these can get lost.
                    for _ in 0..3 {
                        self.send(false).await;
                        crate::rt::sleep(Duration::from_millis(50)).await;
                    }
                    return;
                }
            }
            event = Event::Nothing;
            let unconfirmed = !self.actions.is_empty() || !self.unsent.is_empty();
            let wait = if unconfirmed { (self.rtt * 2).clamp(Duration::from_millis(60), Duration::from_secs(1)) } else { Duration::from_secs(3) };
            let mut at = self.last_sent + wait;
            if let Some(d) = self.due {
                at = at.min(d);
            }
            let quiet = self.last_heard.elapsed() > Duration::from_secs(8);
            if quiet == reachable {
                reachable = !quiet;
                if output.send(PtyEvent::Reachable(reachable)).await.is_err() {
                    return self.close().await;
                }
            }
            tokio::select! {
                e = self.receive() => event = e.unwrap_or(Event::Nothing),
                _ = crate::rt::sleep(at.saturating_duration_since(Instant::now())) => self.send(false).await,
                m = input.recv() => match m {
                    Some(PtyInput::Data(d)) => {
                        self.unsent.extend(keys(&d));
                        self.schedule(Duration::from_millis(4));
                    }
                    Some(PtyInput::Resize(z)) => {
                        self.unsent.extend(resize(z));
                        self.schedule(Duration::from_millis(50));
                    }
                    Some(PtyInput::Break) => {}
                    Some(PtyInput::Close) | None => return self.close().await,
                },
            }
        }
    }

    /// Asks the server to end, so it does not keep running for nobody.
    async fn close(mut self) {
        for _ in 0..12 {
            self.send(true).await;
            let _ = crate::rt::timeout(Duration::from_millis(250), async {
                while self.acked != DONE {
                    self.receive().await;
                }
            })
            .await;
            if self.acked == DONE {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_and_garbage_does_not_crash() {
        let i = Instruction { old: 3, new: DONE, ack: 300, throwaway: 1, diff: keys(b"ls\r") };
        let e = i.encode();
        assert_eq!(Instruction::decode(&e).unwrap(), i);
        for cut in 0..e.len() {
            assert!(Instruction::decode(&e[..cut]).is_none());
        }
        assert_eq!(keys(b"a"), [0x0a, 5, 0x12, 3, 0x22, 1, b'a']);
        assert!(fields(&[0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f, 1]).is_none());
        let line = "\r\nMOSH CONNECT 60001 4NeCCgvZFe2RnPgrcU1PQw\r\n";
        assert_eq!(parse_connect(line).unwrap().0, 60001);
        assert!(parse_connect("MOSH CONNECT x y").is_none());
    }

    #[test]
    fn fragments_in_any_order() {
        let i = Instruction { new: 9, diff: (0..5000u32).map(|n| ((n * n) >> 3) as u8).collect(), ..Default::default() };
        let e = i.encode();
        let n = e.chunks(1000).count();
        let part = |id: u64, k: usize, c: &[u8]| {
            let mut v = id.to_be_bytes().to_vec();
            v.extend((k as u16 | if k + 1 == n { 0x8000 } else { 0 }).to_be_bytes());
            v.extend(c);
            v
        };
        let mut f = Fragments::default();
        let mut got = None;
        for (k, c) in e.chunks(1000).enumerate().rev() {
            got = f.add(&part(5, k, c));
            assert!(f.add(&part(4, 0, b"late")).is_none());
        }
        assert_eq!(got.unwrap(), i);
    }
}
