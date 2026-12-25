//! What a page cannot do itself, and the app around it does for it: listening, datagrams, a local
//! shell, a serial port. Each is one WebSocket; this is what both of its ends share.

use crate::Stream;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, Semaphore};

/// How many bytes one side sends before the other must have used some.
const AHEAD: usize = 1 << 20;
const PIECE: usize = 64 * 1024;
const END: &str = "end";

#[derive(Debug, PartialEq, Eq)]
pub enum Msg {
    Text(String),
    Data(Vec<u8>),
}

/// The end that belongs to the WebSocket. Nothing is left to send when `outgoing` ends.
pub struct Wire {
    pub outgoing: mpsc::UnboundedReceiver<Msg>,
    incoming: mpsc::UnboundedSender<Msg>,
    credit: Arc<Semaphore>,
}
impl Wire {
    pub fn arrived(&self, m: Msg) {
        if let Msg::Text(t) = &m {
            if let Some(n) = t.strip_prefix("read ") {
                self.credit.add_permits(n.parse().unwrap_or(0).min(AHEAD));
                return;
            }
        }
        let _ = self.incoming.send(m);
    }
}
impl Drop for Wire {
    fn drop(&mut self) {
        self.credit.close();
    }
}

#[derive(Clone)]
pub struct Outgoing {
    wire: mpsc::UnboundedSender<Msg>,
    credit: Arc<Semaphore>,
}
impl Outgoing {
    /// Waits while the other side is behind. False once the connection is gone.
    pub async fn data(&self, all: Vec<u8>) -> bool {
        for piece in all.chunks(PIECE) {
            match self.credit.acquire_many(piece.len() as u32).await {
                Ok(p) => p.forget(),
                Err(_) => return false,
            }
            if self.wire.send(Msg::Data(piece.to_vec())).is_err() {
                return false;
            }
        }
        true
    }
    /// Sends it as one message, or not at all when the other side is behind.
    pub fn datagram(&self, d: &[u8]) -> bool {
        if let Ok(p) = self.credit.try_acquire_many(d.len() as u32) {
            p.forget();
            return self.wire.send(Msg::Data(d.to_vec())).is_ok();
        }
        !self.credit.is_closed()
    }
    pub fn text(&self, t: impl ToString) -> bool {
        self.wire.send(Msg::Text(t.to_string())).is_ok()
    }
}

pub struct Incoming {
    from: mpsc::UnboundedReceiver<Msg>,
    wire: mpsc::UnboundedSender<Msg>,
    used: usize,
}
impl Incoming {
    /// Asking for the next one says that the last one was used.
    pub async fn recv(&mut self) -> Option<Msg> {
        if self.used > 0 {
            let _ = self.wire.send(Msg::Text(format!("read {}", std::mem::take(&mut self.used))));
        }
        let m = self.from.recv().await;
        if let Some(Msg::Data(d)) = &m {
            self.used = d.len();
        }
        m
    }
}

pub fn link() -> (Wire, Outgoing, Incoming) {
    let (wire, outgoing) = mpsc::unbounded_channel();
    let (incoming, from) = mpsc::unbounded_channel();
    let credit = Arc::new(Semaphore::new(AHEAD));
    (Wire { outgoing, incoming, credit: credit.clone() }, Outgoing { wire: wire.clone(), credit }, Incoming { from, wire, used: 0 })
}

/// Carries a stream of bytes both ways, each until it ends.
pub async fn carry(s: impl Stream, out: Outgoing, mut input: Incoming) {
    let (mut from, mut to) = tokio::io::split(s);
    let there = async {
        let mut buf = vec![0; PIECE];
        loop {
            match from.read(&mut buf).await {
                Ok(0) => {
                    out.text(END);
                    return Ok(());
                }
                Ok(n) if out.data(buf[..n].to_vec()).await => {}
                _ => return Err(()),
            }
        }
    };
    let back = async {
        while let Some(m) = input.recv().await {
            let Msg::Data(d) = m else {
                let _ = to.shutdown().await;
                return Ok(());
            };
            to.write_all(&d).await.map_err(drop)?;
        }
        Err(())
    };
    let _ = tokio::try_join!(there, back);
}

#[cfg(target_arch = "wasm32")]
mod page {
    use super::*;
    use crate::pty::pty_pair;
    use crate::{LocalOptions, NetError, PtyEvent, PtyInput, PtyStream, Result, SerialOptions};
    use serde_json::{json, Value};
    use std::io::{Error, ErrorKind};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
    use tokio_util::sync::{CancellationToken, DropGuard};

    pub struct Here {
        pub answer: Value,
        pub out: Outgoing,
        pub input: Incoming,
    }
    async fn ask(what: &str, question: Value) -> Result<Here> {
        crate::transport::dialer()?.here(what, question).await
    }
    fn gone() -> Error {
        Error::new(ErrorKind::ConnectionReset, "the app's own part is gone")
    }

    pub struct Listener {
        port: u16,
        _out: Outgoing,
        input: tokio::sync::Mutex<Incoming>,
    }
    impl Listener {
        pub async fn bind(address: &str, port: u16) -> Result<Self> {
            let h = ask("listen", json!({ "address": address, "port": port })).await?;
            Ok(Self { port: h.answer["port"].as_u64().unwrap_or_default() as u16, _out: h.out, input: tokio::sync::Mutex::new(h.input) })
        }
        pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
            Ok((Ipv4Addr::LOCALHOST, self.port).into())
        }
        pub async fn accept(&self) -> std::io::Result<(Socket, SocketAddr)> {
            let Some(Msg::Text(t)) = self.input.lock().await.recv().await else { return Err(gone()) };
            let v: Value = serde_json::from_str(&t).unwrap_or_default();
            let ip = v["address"].as_str().and_then(|a| a.parse().ok()).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
            Ok((Socket::accepted(v["id"].clone()), (ip, v["port"].as_u64().unwrap_or_default() as u16).into()))
        }
    }

    /// A connection that the app accepted.
    pub struct Socket(DuplexStream, #[allow(dead_code)] DropGuard);
    impl Socket {
        fn accepted(id: Value) -> Self {
            let (ours, theirs) = tokio::io::duplex(256 * 1024);
            let open = CancellationToken::new();
            let dropped = open.clone();
            crate::rt::spawn(async move {
                let work = async {
                    if let Ok(h) = ask("accepted", json!({ "id": id })).await {
                        carry(theirs, h.out, h.input).await;
                    }
                };
                tokio::select! { _ = dropped.cancelled() => {}, _ = work => {} }
            });
            Self(ours, open.drop_guard())
        }
    }
    impl AsyncRead for Socket {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }
    impl AsyncWrite for Socket {
        fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<std::io::Result<usize>> {
            Pin::new(&mut self.0).poll_write(cx, b)
        }
        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.0).poll_flush(cx)
        }
        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }

    pub struct Udp(Outgoing, Incoming);
    impl Udp {
        pub async fn connect(host: &str, port: u16) -> Result<Self> {
            let h = ask("udp", json!({ "host": host, "port": port })).await?;
            Ok(Self(h.out, h.input))
        }
        pub async fn send(&self, d: &[u8]) -> std::io::Result<()> {
            if self.0.datagram(d) { Ok(()) } else { Err(gone()) }
        }
        pub async fn recv(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.1.recv().await {
                Some(Msg::Data(d)) => {
                    let n = d.len().min(buf.len());
                    buf[..n].copy_from_slice(&d[..n]);
                    Ok(n)
                }
                _ => Err(gone()),
            }
        }
    }

    async fn pty(what: &str, options: Value) -> Result<PtyStream> {
        let mut h = ask(what, options).await?;
        let (stream, (mut input, output)) = pty_pair();
        let writer = crate::rt::spawn(async move {
            while let Some(m) = input.recv().await {
                let alive = match m {
                    PtyInput::Data(d) => h.out.data(d).await,
                    PtyInput::Resize(z) => h.out.text(json!({ "size": z })),
                    PtyInput::Break => h.out.text(json!({ "break": true })),
                    PtyInput::Close => false,
                };
                if !alive {
                    return;
                }
            }
        });
        crate::rt::spawn(async move {
            let mut end = PtyEvent::Lost("the app's own part is gone".into());
            while let Some(m) = h.input.recv().await {
                match m {
                    Msg::Data(d) => {
                        if output.send(PtyEvent::Data(d)).await.is_err() {
                            break;
                        }
                    }
                    Msg::Text(t) => {
                        let v: Value = serde_json::from_str(&t).unwrap_or_default();
                        end = match v["lost"].as_str() {
                            Some(why) => PtyEvent::Lost(why.into()),
                            None => PtyEvent::Exit { code: v["code"].as_u64().map(|c| c as u32), signal: None },
                        };
                        break;
                    }
                }
            }
            let _ = output.send(end).await;
            writer.abort();
        });
        Ok(stream)
    }
    pub async fn open_local(o: &LocalOptions) -> Result<PtyStream> {
        pty("shell", serde_json::to_value(o).map_err(|e| NetError::Other(e.to_string()))?).await
    }
    pub async fn open_serial(o: &SerialOptions) -> Result<PtyStream> {
        pty("serial", serde_json::to_value(o).map_err(|e| NetError::Other(e.to_string()))?).await
    }
}
#[cfg(target_arch = "wasm32")]
pub use page::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn join(mut a: Wire, mut b: Wire) {
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    m = a.outgoing.recv() => match m { Some(m) => b.arrived(m), None => return },
                    m = b.outgoing.recv() => match m { Some(m) => a.arrived(m), None => return },
                }
            }
        });
    }

    #[tokio::test]
    async fn carries_more_than_fits_and_both_ends() {
        let ((wa, oa, ia), (wb, ob, ib)) = (link(), link());
        join(wa, wb);
        let (mut left, a) = tokio::io::duplex(1000);
        let (right, b) = tokio::io::duplex(1000);
        tokio::spawn(carry(a, oa, ia));
        tokio::spawn(carry(b, ob, ib));
        let sent: Vec<u8> = (0..3 * AHEAD).map(|n| ((n * 7) >> 3) as u8).collect();
        let back = tokio::spawn(async move {
            let (mut r, mut w) = tokio::io::split(right);
            let mut got = vec![];
            r.read_to_end(&mut got).await.unwrap();
            // Its own direction is still open after the other one ended.
            w.write_all(b"thanks").await.unwrap();
            w.shutdown().await.unwrap();
            got
        });
        left.write_all(&sent).await.unwrap();
        left.shutdown().await.unwrap();
        let mut answer = vec![];
        left.read_to_end(&mut answer).await.unwrap();
        assert_eq!(answer, b"thanks");
        assert!(back.await.unwrap() == sent);
    }

    #[tokio::test]
    async fn a_slow_reader_holds_the_sender_back() {
        let ((wa, out, _ia), (wb, _ob, mut input)) = (link(), link());
        join(wa, wb);
        let flood = tokio::time::timeout(Duration::from_millis(200), out.data(vec![0; AHEAD + PIECE])).await;
        assert!(flood.is_err());
        assert!(out.datagram(&[1; 100]));
        let mut n = 0;
        while let Ok(Some(Msg::Data(d))) = tokio::time::timeout(Duration::from_millis(100), input.recv()).await {
            n += d.len();
        }
        assert_eq!(n, AHEAD);
        assert!(out.data(vec![0; PIECE]).await);
    }

    #[tokio::test]
    async fn a_dead_socket_lets_go() {
        let (wire, out, mut input) = link();
        drop(wire);
        assert!(!out.data(vec![1]).await);
        assert!(!out.datagram(&[1]));
        assert_eq!(input.recv().await, None);
    }
}
