use crate::transport::dial_tcp;
use crate::{NetError, Result, SshConnection};
use async_trait::async_trait;
use parking_lot::Mutex;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
#[cfg(target_arch = "wasm32")]
use crate::here::{Listener as TcpListener, Socket as TcpStream};
#[cfg(not(target_arch = "wasm32"))]
use tokio::net::{TcpListener, TcpStream};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::task::{ready, Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::{watch, Notify};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForwardKind {
    /// A port here leads to a destination the server can reach.
    Local { host: String, port: u16 },
    /// A port on the server leads to a destination this device can reach.
    Remote { host: String, port: u16 },
    Dynamic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardRule {
    pub kind: ForwardKind,
    /// Where to listen. Empty means this device (or server) only.
    pub bind_address: String,
    /// Zero picks a free port.
    pub bind_port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum ForwardState {
    Connecting,
    Active { port: u16 },
    Waiting { reason: String, seconds: u32 },
    Stopped { reason: Option<String> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct ForwardStats {
    pub open: u64,
    pub total: u64,
    /// From this device to the server.
    pub sent: u64,
    pub received: u64,
}

#[derive(Default)]
struct Counters {
    open: AtomicU64,
    total: AtomicU64,
    sent: AtomicU64,
    received: AtomicU64,
    last_error: Mutex<Option<String>>,
}

#[async_trait]
pub trait Connector: Send + Sync {
    async fn connect(&self) -> Result<SshConnection>;
}

pub struct Tunnel {
    state: watch::Receiver<ForwardState>,
    counters: Arc<Counters>,
    stop: CancellationToken,
    check: Arc<Notify>,
}

impl Tunnel {
    pub fn start(rule: ForwardRule, connector: Arc<dyn Connector>) -> Self {
        let (tx, state) = watch::channel(ForwardState::Connecting);
        let counters = Arc::new(Counters::default());
        let (stop, check) = (CancellationToken::new(), Arc::new(Notify::new()));
        let run = Run {
            port: rule.bind_port,
            rule,
            connector,
            state: tx,
            counters: counters.clone(),
            stop: stop.clone(),
            check: check.clone(),
        };
        crate::rt::spawn(run.run());
        Self { state, counters, stop, check }
    }
    pub fn state(&self) -> ForwardState {
        self.state.borrow().clone()
    }
    pub fn watch(&self) -> watch::Receiver<ForwardState> {
        self.state.clone()
    }
    pub fn stats(&self) -> ForwardStats {
        let c = &self.counters;
        ForwardStats { open: c.open.load(Relaxed), total: c.total.load(Relaxed), sent: c.sent.load(Relaxed), received: c.received.load(Relaxed) }
    }
    pub fn last_error(&self) -> Option<String> {
        self.counters.last_error.lock().clone()
    }
    /// Call when the app returns to the foreground: iPadOS takes listening ports away from a
    /// suspended app without telling it. Tests the connection and opens the port again.
    pub fn check(&self) {
        self.check.notify_one();
    }
    pub fn stop(&self) {
        self.stop.cancel();
    }
}
impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct Run {
    rule: ForwardRule,
    /// The port in use, kept when it was chosen automatically.
    port: u16,
    connector: Arc<dyn Connector>,
    state: watch::Sender<ForwardState>,
    counters: Arc<Counters>,
    stop: CancellationToken,
    check: Arc<Notify>,
}

impl Run {
    async fn run(mut self) {
        let stop = self.stop.clone();
        let reason = tokio::select! {
            _ = stop.cancelled() => None,
            e = self.keep_running() => Some(e.to_string()),
        };
        self.state.send_replace(ForwardState::Stopped { reason });
    }

    async fn keep_running(&mut self) -> NetError {
        let mut attempt = 0usize;
        loop {
            self.state.send_replace(ForwardState::Connecting);
            let e = match self.connector.connect().await {
                Ok(c) => {
                    let since = crate::rt::Instant::now();
                    let e = self.serve(&c).await;
                    if since.elapsed() > Duration::from_secs(10) {
                        attempt = 0;
                    }
                    e
                }
                Err(e) => e,
            };
            if !e.is_transient() {
                return e;
            }
            let seconds = [1, 2, 5, 10, 30][attempt.min(4)];
            attempt += 1;
            self.state.send_replace(ForwardState::Waiting { reason: e.to_string(), seconds });
            tokio::select! {
                _ = crate::rt::sleep(Duration::from_secs(seconds as u64)) => {}
                _ = self.check.notified() => {}
            }
        }
    }

    async fn serve(&mut self, conn: &SshConnection) -> NetError {
        match self.rule.kind.clone() {
            ForwardKind::Remote { host, port } => self.serve_remote(conn, host, port).await,
            _ => self.serve_local(conn).await,
        }
    }

    async fn serve_local(&mut self, conn: &SshConnection) -> NetError {
        loop {
            let listeners = match listen(&self.rule.bind_address, self.port).await {
                Ok(l) => l,
                Err(e) => return e,
            };
            self.port = listeners[0].local_addr().map(|a| a.port()).unwrap_or(self.port);
            self.state.send_replace(ForwardState::Active { port: self.port });
            loop {
                let accept = futures::future::select_all(listeners.iter().map(|l| Box::pin(l.accept())));
                tokio::select! {
                    (r, ..) = accept => match r {
                        Ok((s, peer)) => self.accept(conn.clone(), s, peer),
                        Err(_) => {
                            crate::rt::sleep(Duration::from_millis(200)).await;
                            break;
                        }
                    },
                    why = conn.closed() => return NetError::Lost(why),
                    _ = self.check.notified() => {
                        if !conn.is_alive(Duration::from_secs(5)).await {
                            return NetError::Lost("the server stopped responding".into());
                        }
                        break;
                    }
                }
            }
        }
    }

    fn accept(&self, conn: SshConnection, mut s: TcpStream, peer: SocketAddr) {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = s.set_nodelay(true);
        let (counters, stop) = (self.counters.clone(), self.stop.clone());
        let kind = self.rule.kind.clone();
        crate::rt::spawn(async move {
            let work = async {
                let (host, port, socks) = match kind {
                    ForwardKind::Local { host, port } => (host, port, None),
                    _ => {
                        let r = crate::rt::timeout(Duration::from_secs(10), socks_request(&mut s)).await;
                        let (h, p, v) = r.map_err(|_| NetError::Timeout("the program using the proxy".into()))??;
                        (h, p, Some(v))
                    }
                };
                let ch = conn.handle().channel_open_direct_tcpip(&*host, port as u32, peer.ip().to_string(), peer.port() as u32).await;
                if let Some(v) = socks {
                    socks_reply(&mut s, v, ch.is_ok()).await?;
                }
                let ch = ch.map_err(|e| NetError::Connect(format!("{host}:{port}"), NetError::from(e).to_string()))?;
                pipe(s, ch.into_stream(), &counters).await;
                Ok::<_, NetError>(())
            };
            tokio::select! {
                _ = stop.cancelled() => {}
                r = work => if let Err(e) = r { *counters.last_error.lock() = Some(e.to_string()) }
            }
        });
    }

    async fn serve_remote(&mut self, conn: &SshConnection, host: String, port: u16) -> NetError {
        // The names sshd understands: "localhost" for itself only, "" for every address.
        let bind = match self.rule.bind_address.as_str() {
            "" => "localhost",
            "*" => "",
            a => a,
        }
        .to_owned();
        let target = Arc::new(RemoteTarget { host, port, counters: self.counters.clone(), stop: self.stop.clone() });
        if self.port != 0 {
            conn.remote_forwards().add(&bind, self.port as u32, target.clone());
        }
        let chosen = match conn.handle().tcpip_forward(bind.clone(), self.port as u32).await {
            Ok(p) => p,
            Err(russh::Error::RequestDenied) => {
                conn.remote_forwards().remove(&bind, self.port as u32);
                return NetError::Refused(format!(
                    "the server does not allow listening on port {}, or the port is taken",
                    self.port
                ));
            }
            Err(e) => return e.into(),
        };
        if self.port == 0 {
            self.port = chosen as u16;
            conn.remote_forwards().add(&bind, chosen, target);
        }
        let _guard = CancelRemote { conn: conn.clone(), bind, port: self.port as u32 };
        self.state.send_replace(ForwardState::Active { port: self.port });
        loop {
            tokio::select! {
                why = conn.closed() => return NetError::Lost(why),
                _ = self.check.notified() => if !conn.is_alive(Duration::from_secs(5)).await {
                    return NetError::Lost("the server stopped responding".into());
                }
            }
        }
    }
}

struct CancelRemote {
    conn: SshConnection,
    bind: String,
    port: u32,
}
impl Drop for CancelRemote {
    fn drop(&mut self) {
        let (conn, bind, port) = (self.conn.clone(), std::mem::take(&mut self.bind), self.port);
        conn.remote_forwards().remove(&bind, port);
        #[cfg(not(target_arch = "wasm32"))]
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        crate::rt::spawn(async move {
            let cancel = conn.handle().cancel_tcpip_forward(bind, port);
            let _ = crate::rt::timeout(Duration::from_secs(5), cancel).await;
        });
    }
}

#[cfg(target_arch = "wasm32")]
async fn listen(address: &str, port: u16) -> Result<Vec<TcpListener>> {
    Ok(vec![TcpListener::bind(address, port).await?])
}
/// Not empty, and all with the same port.
#[cfg(not(target_arch = "wasm32"))]
pub async fn listen(address: &str, port: u16) -> Result<Vec<TcpListener>> {
    let explain = |e: std::io::Error| {
        NetError::Refused(match e.kind() {
            std::io::ErrorKind::AddrInUse => format!("port {port} on this device is already in use"),
            std::io::ErrorKind::PermissionDenied => format!("port {port} needs administrator rights; use one above 1023"),
            _ => format!("cannot listen on {address}:{port}: {e}"),
        })
    };
    let address = address.trim_start_matches('[').trim_end_matches(']');
    if !matches!(address, "" | "localhost" | "*") {
        return Ok(vec![TcpListener::bind((address, port)).await.map_err(explain)?]);
    }
    let any = address == "*";
    let v4 = if any { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST };
    let v6 = if any { Ipv6Addr::UNSPECIFIED } else { Ipv6Addr::LOCALHOST };
    let first = TcpListener::bind((v4, port)).await.map_err(explain)?;
    let port = first.local_addr()?.port();
    let mut all = vec![first];
    // "localhost" may mean IPv6 first; not having it is fine.
    all.extend(TcpListener::bind((v6, port)).await.ok());
    Ok(all)
}

async fn socks_request(s: &mut TcpStream) -> Result<(String, u16, u8)> {
    let bad = |m: &str| NetError::Proxy(m.into());
    match s.read_u8().await? {
        5 => {
            let n = s.read_u8().await? as usize;
            let mut methods = vec![0; n];
            s.read_exact(&mut methods).await?;
            if !methods.contains(&0) {
                s.write_all(&[5, 0xff]).await?;
                return Err(bad("the program insists on a password, which this proxy does not use"));
            }
            s.write_all(&[5, 0]).await?;
            let mut h = [0; 4];
            s.read_exact(&mut h).await?;
            let host = match h[3] {
                1 => Ipv4Addr::from(s.read_u32().await?).to_string(),
                4 => Ipv6Addr::from(s.read_u128().await?).to_string(),
                3 => {
                    let mut name = vec![0; s.read_u8().await? as usize];
                    s.read_exact(&mut name).await?;
                    String::from_utf8(name).map_err(|_| bad("invalid host name"))?
                }
                _ => return Err(bad("invalid request")),
            };
            let port = s.read_u16().await?;
            if h[1] != 1 {
                s.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                return Err(bad("only TCP connections are supported"));
            }
            Ok((host, port, 5))
        }
        4 => {
            let command = s.read_u8().await?;
            let port = s.read_u16().await?;
            let ip = s.read_u32().await?;
            read_name(s).await?;
            let host = if ip != 0 && ip < 256 { read_name(s).await? } else { Ipv4Addr::from(ip).to_string() };
            if command != 1 {
                return Err(bad("only TCP connections are supported"));
            }
            Ok((host, port, 4))
        }
        _ => Err(bad("the program does not speak SOCKS")),
    }
}
async fn read_name(s: &mut TcpStream) -> Result<String> {
    let mut v = vec![];
    loop {
        match s.read_u8().await? {
            0 => return String::from_utf8(v).map_err(|_| NetError::Proxy("invalid host name".into())),
            _ if v.len() > 255 => return Err(NetError::Proxy("invalid request".into())),
            b => v.push(b),
        }
    }
}
async fn socks_reply(s: &mut TcpStream, version: u8, ok: bool) -> std::io::Result<()> {
    match (version, ok) {
        (5, _) => s.write_all(&[5, if ok { 0 } else { 5 }, 0, 1, 0, 0, 0, 0, 0, 0]).await,
        _ => s.write_all(&[0, if ok { 90 } else { 91 }, 0, 0, 0, 0, 0, 0]).await,
    }
}

pub(crate) struct RemoteTarget {
    host: String,
    port: u16,
    counters: Arc<Counters>,
    stop: CancellationToken,
}
impl RemoteTarget {
    pub fn serve(self: Arc<Self>, ch: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
        crate::rt::spawn(async move {
            let work = async {
                match dial_tcp(&self.host, self.port, Duration::from_secs(15)).await {
                    Ok(s) => pipe(s, ch, &self.counters).await,
                    Err(e) => *self.counters.last_error.lock() = Some(e.to_string()),
                }
            };
            tokio::select! { _ = self.stop.cancelled() => {}, _ = work => {} }
        });
    }
}

type Entry = (String, u32, Arc<RemoteTarget>);
#[derive(Default)]
pub(crate) struct RemoteForwards(Mutex<Vec<Entry>>);
impl RemoteForwards {
    fn add(&self, bind: &str, port: u32, t: Arc<RemoteTarget>) {
        self.0.lock().push((bind.into(), port, t));
    }
    fn remove(&self, bind: &str, port: u32) {
        self.0.lock().retain(|(b, p, _)| (b.as_str(), *p) != (bind, port));
    }
    pub fn find(&self, address: &str, port: u32) -> Option<Arc<RemoteTarget>> {
        let all = self.0.lock();
        let exact = all.iter().find(|(b, p, _)| b == address && *p == port);
        // Some servers report the resolved address instead of the one asked for.
        exact.or_else(|| all.iter().find(|(_, p, _)| *p == port)).map(|e| e.2.clone())
    }
}

struct Counted<'a, S> {
    inner: S,
    read: &'a AtomicU64,
    written: &'a AtomicU64,
}
impl<S: AsyncRead + Unpin> AsyncRead for Counted<'_, S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.inner).poll_read(cx, buf))?;
        self.read.fetch_add((buf.filled().len() - before) as u64, Relaxed);
        Poll::Ready(Ok(()))
    }
}
impl<S: AsyncWrite + Unpin> AsyncWrite for Counted<'_, S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<std::io::Result<usize>> {
        let n = ready!(Pin::new(&mut self.inner).poll_write(cx, b))?;
        self.written.fetch_add(n as u64, Relaxed);
        Poll::Ready(Ok(n))
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Copies both ways until both sides are done. Reading from `tcp` counts as sent.
async fn pipe(tcp: impl AsyncRead + AsyncWrite + Unpin, mut ch: impl AsyncRead + AsyncWrite + Unpin, c: &Counters) {
    struct Open<'a>(&'a Counters);
    impl Drop for Open<'_> {
        fn drop(&mut self) {
            self.0.open.fetch_sub(1, Relaxed);
        }
    }
    c.open.fetch_add(1, Relaxed);
    c.total.fetch_add(1, Relaxed);
    let _open = Open(c);
    let mut tcp = Counted { inner: tcp, read: &c.sent, written: &c.received };
    let _ = tokio::io::copy_bidirectional_with_sizes(&mut tcp, &mut ch, 64 * 1024, 64 * 1024).await;
}
