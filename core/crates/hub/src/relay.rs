//! Carries bytes between a browser and a server, unread. The browser names the place in its first
//! message; the answer is `{}` or `{"error": …, "text": …}`, and from then on everything is data.

use crate::{access::User, Hub};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;

#[derive(Deserialize)]
struct To {
    host: String,
    port: u16,
}

pub async fn connect(user: Result<User, crate::Error>, State(hub): State<Arc<Hub>>, ws: WebSocketUpgrade) -> Response {
    open(user, hub, ws, serve)
}
/// Runs `work` until the browser that asked is signed out.
pub fn open<F>(user: Result<User, crate::Error>, hub: Arc<Hub>, ws: WebSocketUpgrade, work: impl FnOnce(Arc<Hub>, WebSocket) -> F + Send + 'static) -> Response
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    match user {
        Ok(user) => {
            let ended = hub.ended.subscribe();
            ws.max_message_size(1 << 20).on_upgrade(move |s| async move {
                tokio::select! { _ = work(hub, s) => {}, _ = signed_out(ended, user.session) => {} }
            })
        }
        // Pages cannot see why a WebSocket was refused, only how it was closed.
        Err(crate::Error::SignedOut) => ws.on_upgrade(|mut s| async move {
            let _ = s.send(Message::Close(Some(CloseFrame { code: 4401, reason: "signed out".into() }))).await;
        }),
        Err(e) => e.into_response(),
    }
}

async fn signed_out(mut ended: broadcast::Receiver<String>, session: String) {
    loop {
        match ended.recv().await {
            Ok(id) if id != session => {}
            // Missing some of the news counts as bad news.
            _ => return,
        }
    }
}

fn refuse(kind: &str, text: impl ToString) -> Message {
    Message::Text(serde_json::json!({ "error": kind, "text": text.to_string() }).to_string().into())
}

/// Addresses a relay must never reach: a cloud machine hands out its credentials on some of them.
fn never(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => a.is_link_local() || a.is_multicast() || a.is_broadcast() || a.is_unspecified(),
        IpAddr::V6(a) => a.is_unicast_link_local() || a.is_multicast() || a.is_unspecified() || a.segments()[..2] == [0xfd00, 0xec2],
    }
}

async fn dial(hub: &Hub, to: &To) -> Result<TcpStream, Message> {
    let found = tokio::net::lookup_host((to.host.trim_matches(['[', ']']), to.port)).await;
    let all: Vec<SocketAddr> = found.map_err(|_| refuse("dns", ""))?.collect();
    // Checked after the lookup, and connected to exactly these: a name may resolve to anything.
    let itself = hub.relay_to_itself();
    let good: Vec<_> = all.iter().copied().filter(|a| !never(a.ip()) && (itself || !a.ip().to_canonical().is_loopback())).collect();
    if good.is_empty() {
        return Err(if all.is_empty() { refuse("dns", "") } else { refuse("blocked", "the relay does not connect to this address") });
    }
    let mut tries = tokio::task::JoinSet::new();
    for (i, addr) in good.into_iter().enumerate() {
        tries.spawn(async move {
            tokio::time::sleep(Duration::from_millis(250 * i as u64)).await;
            TcpStream::connect(addr).await
        });
    }
    let first = async {
        let mut why = String::new();
        while let Some(r) = tries.join_next().await {
            match r {
                Ok(Ok(s)) => return Ok(s),
                Ok(Err(e)) => why = e.to_string(),
                Err(_) => {}
            }
        }
        Err(refuse("connect", why))
    };
    tokio::time::timeout(Duration::from_secs(20), first).await.unwrap_or_else(|_| Err(refuse("timeout", "")))
}

async fn serve(hub: Arc<Hub>, mut ws: WebSocket) {
    let first = tokio::time::timeout(Duration::from_secs(10), ws.recv()).await;
    let Ok(Some(Ok(Message::Text(t)))) = first else { return };
    let Ok(to) = serde_json::from_str::<To>(&t) else { return };
    let tcp = match dial(&hub, &to).await {
        Ok(s) => s,
        Err(m) => {
            let _ = ws.send(m).await;
            let _ = ws.send(Message::Close(None)).await;
            return;
        }
    };
    let _ = tcp.set_nodelay(true);
    if ws.send(Message::Text("{}".into())).await.is_err() {
        return;
    }
    let (mut from, mut to) = tcp.into_split();
    let (mut send, mut recv) = ws.split();
    let down = async {
        let mut buf = vec![0; 64 * 1024];
        loop {
            // A sign of life keeps proxies and home routers from dropping quiet connections.
            let r = tokio::time::timeout(Duration::from_secs(25), from.read(&mut buf)).await;
            let sent = match r {
                Err(_) => send.send(Message::Ping(Default::default())).await,
                Ok(Ok(n)) if n > 0 => send.send(Message::Binary(buf[..n].to_vec().into())).await,
                Ok(_) => {
                    let _ = send.send(Message::Close(None)).await;
                    return;
                }
            };
            if sent.is_err() {
                return;
            }
        }
    };
    let up = async {
        while let Some(Ok(m)) = recv.next().await {
            match m {
                Message::Binary(b) => {
                    if to.write_all(&b).await.is_err() {
                        return;
                    }
                }
                Message::Close(_) => return,
                _ => {}
            }
        }
    };
    tokio::select! { _ = down => {}, _ = up => {} }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_addresses() {
        for a in ["169.254.169.254", "fe80::1", "::ffff:169.254.169.254", "0.0.0.0", "::", "224.0.0.1", "fd00:ec2::254"] {
            assert!(never(a.parse().unwrap()), "{a}");
        }
        for a in ["192.168.1.5", "10.0.0.1", "8.8.8.8", "fd12::1", "127.0.0.1"] {
            assert!(!never(a.parse().unwrap()), "{a}");
        }
    }
}
