use crate::{NetError, Result};
use base64::{prelude::BASE64_STANDARD as B64, Engine};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
#[cfg(not(target_arch = "wasm32"))]
use tokio::{net::TcpStream, task::JoinSet};

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Stream for T {}
pub type BoxStream = Box<dyn Stream>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyKind {
    Socks5,
    Http,
}

#[derive(Clone, Debug)]
pub struct ProxySpec {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

/// Opens connections for a page, which cannot do so itself.
#[cfg(target_arch = "wasm32")]
#[async_trait::async_trait]
pub trait Dialer: Send + Sync {
    async fn dial(&self, host: &str, port: u16) -> Result<BoxStream>;
    /// Only inside an app that brings the page.
    async fn here(&self, what: &str, question: serde_json::Value) -> Result<crate::here::Here>;
}
#[cfg(target_arch = "wasm32")]
static DIALER: parking_lot::RwLock<Option<std::sync::Arc<dyn Dialer>>> = parking_lot::RwLock::new(None);
#[cfg(target_arch = "wasm32")]
pub fn set_dialer(d: std::sync::Arc<dyn Dialer>) {
    *DIALER.write() = Some(d);
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn dialer() -> Result<std::sync::Arc<dyn Dialer>> {
    DIALER.read().clone().ok_or_else(|| NetError::Offline("the relay is not set up".into()))
}
#[cfg(target_arch = "wasm32")]
pub(crate) async fn dial_tcp(host: &str, port: u16, timeout: Duration) -> Result<BoxStream> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    crate::rt::timeout(timeout, dialer()?.dial(host, port)).await.map_err(|_| NetError::Timeout(format!("{host}:{port}")))?
}

/// Connects to the first address that answers, giving each a short head start over the next so a
/// broken IPv6 route does not cost a full timeout.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn dial_tcp(host: &str, port: u16, timeout: Duration) -> Result<TcpStream> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let name = format!("{host}:{port}");
    let work = async {
        let addrs: Vec<_> = tokio::net::lookup_host((host, port)).await.map_err(|_| NetError::Dns(host.into()))?.collect();
        let (v6, v4): (Vec<_>, Vec<_>) = addrs.iter().copied().partition(|a| a.is_ipv6());
        let first_v6 = addrs.first().is_some_and(|a| a.is_ipv6());
        let (mut a, mut b) = if first_v6 { (v6.into_iter(), v4.into_iter()) } else { (v4.into_iter(), v6.into_iter()) };
        let mut order = vec![];
        loop {
            match (a.next(), b.next()) {
                (None, None) => break,
                (x, y) => order.extend(x.into_iter().chain(y)),
            }
        }
        if order.is_empty() {
            return Err(NetError::Dns(host.into()));
        }
        let mut tries = JoinSet::new();
        for (i, addr) in order.into_iter().enumerate() {
            tries.spawn(async move {
                tokio::time::sleep(Duration::from_millis(250 * i as u64)).await;
                TcpStream::connect(addr).await
            });
        }
        let mut last = None;
        while let Some(r) = tries.join_next().await {
            match r {
                Ok(Ok(s)) => return Ok(s),
                Ok(Err(e)) => last = Some(e.to_string()),
                Err(_) => {}
            }
        }
        Err(NetError::Connect(name.clone(), last.unwrap_or_default()))
    };
    let s = tokio::time::timeout(timeout, work).await.map_err(|_| NetError::Timeout(name.clone()))??;
    let _ = s.set_nodelay(true);
    Ok(s)
}

pub(crate) async fn dial(host: &str, port: u16, proxy: Option<&ProxySpec>, timeout: Duration) -> Result<BoxStream> {
    let Some(p) = proxy else { return Ok(Box::new(dial_tcp(host, port, timeout).await?)) };
    let mut s = dial_tcp(&p.host, p.port, timeout).await?;
    crate::rt::timeout(timeout, async {
        match p.kind {
            ProxyKind::Socks5 => socks5_connect(&mut s, host, port, p).await,
            ProxyKind::Http => http_connect(&mut s, host, port, p).await,
        }
    })
    .await
    .map_err(|_| NetError::Timeout(format!("proxy {}", p.host)))??;
    Ok(Box::new(s))
}

async fn socks5_connect(s: &mut impl Stream, host: &str, port: u16, p: &ProxySpec) -> Result<()> {
    let bad = |m: &str| NetError::Proxy(m.into());
    let login = p.username.as_deref().filter(|u| !u.is_empty());
    s.write_all(if login.is_some() { &[5, 2, 0, 2] } else { &[5, 1, 0] }).await?;
    let mut r = [0u8; 2];
    s.read_exact(&mut r).await?;
    match (r, login) {
        ([5, 0], _) => {}
        ([5, 2], Some(user)) => {
            let pass = p.password.as_deref().unwrap_or("");
            if user.len() > 255 || pass.len() > 255 {
                return Err(bad("the user name or password is too long"));
            }
            let mut m = vec![1, user.len() as u8];
            m.extend(user.bytes());
            m.push(pass.len() as u8);
            m.extend(pass.bytes());
            s.write_all(&m).await?;
            s.read_exact(&mut r).await?;
            if r[1] != 0 {
                return Err(bad("wrong user name or password"));
            }
        }
        ([5, _], _) => return Err(bad("it requires a user name and password")),
        _ => return Err(bad("it is not a SOCKS5 proxy")),
    }
    let mut m = vec![5, 1, 0];
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            m.push(1);
            m.extend(ip.octets());
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            m.push(4);
            m.extend(ip.octets());
        }
        // Let the proxy resolve names: it may see hosts this device cannot.
        Err(_) => {
            m.extend([3, u8::try_from(host.len()).map_err(|_| bad("the host name is too long"))?]);
            m.extend(host.bytes());
        }
    }
    m.extend(port.to_be_bytes());
    s.write_all(&m).await?;
    let mut h = [0u8; 4];
    s.read_exact(&mut h).await?;
    if h[1] != 0 {
        return Err(bad(match h[1] {
            2 => "not allowed by its rules",
            3 | 4 => "it cannot reach the server",
            5 => "the server refused the connection",
            _ => "general failure",
        }));
    }
    let n = match h[3] {
        1 => 4,
        4 => 16,
        3 => s.read_u8().await? as usize,
        _ => return Err(bad("unexpected reply")),
    };
    s.read_exact(&mut vec![0; n + 2]).await?;
    Ok(())
}

async fn http_connect(s: &mut impl Stream, host: &str, port: u16, p: &ProxySpec) -> Result<()> {
    if host.contains(|c: char| c.is_control() || c.is_whitespace()) {
        return Err(NetError::Dns(host.into()));
    }
    let target = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(u) = p.username.as_deref().filter(|u| !u.is_empty()) {
        let token = B64.encode(format!("{u}:{}", p.password.as_deref().unwrap_or("")));
        req += &format!("Proxy-Authorization: Basic {token}\r\n");
    }
    req += "\r\n";
    s.write_all(req.as_bytes()).await?;
    // One byte at a time: anything after the blank line already belongs to the server.
    let mut head = vec![];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 * 1024 {
            return Err(NetError::Proxy("it is not an HTTP proxy".into()));
        }
        head.push(s.read_u8().await.map_err(|_| NetError::Proxy("it closed the connection".into()))?);
    }
    let head = String::from_utf8_lossy(&head);
    let status = head.lines().next().unwrap_or("");
    match status.split(' ').nth(1) {
        Some(c) if c.starts_with('2') => Ok(()),
        Some("407") => Err(NetError::Proxy("wrong user name or password".into())),
        _ => Err(NetError::Proxy(status.into())),
    }
}
