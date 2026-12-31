//! What an app does on this device for the page it brings. Never in a hub of its own: whoever signs
//! in there would get a shell.

#[cfg(target_os = "linux")]
mod keyring;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod termius;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod usb;
pub mod update;

use crate::access::{random, User};
use crate::{relay, watch, Error, Hub, Result};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{OriginalUri, Path, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use net_ssh::here::{carry, link, Incoming, Msg, Outgoing, Wire};
use net_ssh::{PtyEvent, PtyInput, PtySize, PtyStream};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream, UdpSocket};

/// Connections that were accepted and that the page has not asked for yet.
#[derive(Default)]
pub struct Here(Mutex<HashMap<String, TcpStream>>);

pub fn routes() -> Router<Arc<Hub>> {
    let r = Router::new()
        .route("/here", get(info))
        .route("/here/cloud/{*to}", any(cloud))
        .route("/here/update", get(update::check).post(update::install))
        .route("/here/{what}", get(socket));
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let r = {
        use axum::routing::post;
        r.route("/here/termius", post(termius::fetch)).route("/here/usb/sign", post(usb::sign)).route("/here/usb/make", post(usb::make))
    };
    #[cfg(target_os = "linux")]
    let r = r.route("/here/keyring", get(keyring::read).put(keyring::write));
    r
}

const DESKTOP: bool = cfg!(any(windows, target_os = "linux", target_os = "macos"));

async fn info(_: User) -> Json<Value> {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let (serial, termius, usb) = (net_ssh::serial_ports(), termius::folder().is_some(), if usb_keys::ASKS { "asks" } else { "system" });
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let (serial, termius, usb) = (Vec::<String>::new(), false, ());
    Json(json!({ "system": std::env::consts::OS, "shell": DESKTOP, "serial": serial, "termius": termius, "usb": usb }))
}

fn is_cloud(host: &str) -> bool {
    let region = host.strip_prefix("ec2.").and_then(|h| h.strip_suffix(".amazonaws.com").or_else(|| h.strip_suffix(".amazonaws.com.cn")));
    matches!(host, "api.digitalocean.com" | "login.microsoftonline.com" | "management.azure.com")
        || region.is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}
/// Cloud providers do not answer web pages, so their requests go out from here.
async fn cloud(_: User, OriginalUri(uri): OriginalUri, method: Method, headers: HeaderMap, body: Bytes) -> Result<Response> {
    let to = uri.path_and_query().and_then(|p| p.as_str().split_once("/here/cloud/")).map_or("", |(_, to)| to);
    if !to.split_once('/').is_some_and(|(host, _)| is_cloud(host)) {
        return Err(Error::Forbidden);
    }
    let gone = |e: reqwest::Error| Error::Invalid(e.without_url().to_string());
    let http = watch::client().timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none()).build().map_err(gone)?;
    let mut q = http.request(method, format!("https://{to}")).body(body);
    for (k, v) in &headers {
        if *k == header::AUTHORIZATION || *k == header::CONTENT_TYPE || k.as_str().starts_with("x-amz-") {
            q = q.header(k, v);
        }
    }
    let r = q.send().await.map_err(gone)?;
    let (status, kind) = (r.status(), r.headers().get(header::CONTENT_TYPE).cloned());
    let mut answer = (status, r.bytes().await.map_err(gone)?).into_response();
    if let Some(k) = kind {
        answer.headers_mut().insert(header::CONTENT_TYPE, k);
    }
    Ok(answer)
}

async fn socket(user: Result<User>, State(hub): State<Arc<Hub>>, Path(what): Path<String>, ws: WebSocketUpgrade) -> Response {
    if !["listen", "accepted", "udp", "shell", "serial"].contains(&&*what) || (!DESKTOP && ["shell", "serial"].contains(&&*what)) {
        return StatusCode::NOT_FOUND.into_response();
    }
    relay::open(user, hub, ws, |hub, ws| serve(hub, what, ws))
}

enum Work {
    Listen(Vec<TcpListener>),
    Accepted(TcpStream),
    Udp(UdpSocket),
    Pty(PtyStream),
}

async fn serve(hub: Arc<Hub>, what: String, mut ws: WebSocket) {
    let first = tokio::time::timeout(Duration::from_secs(10), ws.recv()).await;
    let Ok(Some(Ok(Message::Text(t)))) = first else { return };
    let (answer, work) = match start(&hub, &what, &t).await {
        Ok((a, w)) => (a, Some(w)),
        Err(why) => (json!({ "error": why }), None),
    };
    if ws.send(Message::Text(answer.to_string().into())).await.is_err() {
        return;
    }
    let Some(work) = work else {
        let _ = ws.send(Message::Close(None)).await;
        return;
    };
    let (wire, out, input) = link();
    tokio::join!(pump(ws, wire), run(hub, work, out, input));
}

async fn start(hub: &Hub, what: &str, question: &str) -> Result<(Value, Work), String> {
    let q: Value = serde_json::from_str(question).map_err(|e| e.to_string())?;
    let port = q["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or_default();
    Ok(match what {
        "listen" => {
            let address = q["address"].as_str().unwrap_or_default();
            // The page may have let go of the same port only a moment ago.
            let mut tries = 0;
            let all = loop {
                match net_ssh::listen(address, port).await {
                    Err(e) if tries < 5 && e.to_string().contains("already in use") => tries += 1,
                    r => break r.map_err(|e| e.to_string())?,
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            };
            let port = all[0].local_addr().map_err(|e| e.to_string())?.port();
            (json!({ "port": port }), Work::Listen(all))
        }
        "accepted" => {
            let s = q["id"].as_str().and_then(|id| hub.here.0.lock().remove(id));
            (json!({}), Work::Accepted(s.ok_or("this connection is gone")?))
        }
        "udp" => {
            let host = q["host"].as_str().unwrap_or_default();
            let to = tokio::net::lookup_host((host, port)).await.ok().and_then(|mut a| a.next()).ok_or(format!("{host} was not found"))?;
            let any = if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
            let s = UdpSocket::bind(any).await.map_err(|e| e.to_string())?;
            s.connect(to).await.map_err(|e| e.to_string())?;
            (json!({}), Work::Udp(s))
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        "shell" => (json!({}), Work::Pty(net_ssh::open_local(&serde_json::from_value(q).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?)),
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        "serial" => {
            let o = serde_json::from_value(q).map_err(|e| e.to_string())?;
            // Opening a port can block, for example one of a phone that is out of reach.
            let opened = tokio::task::spawn_blocking(move || net_ssh::open_serial(&o)).await;
            (json!({}), Work::Pty(opened.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?))
        }
        _ => return Err("this device has none".into()),
    })
}

async fn pump(mut ws: WebSocket, mut wire: Wire) {
    loop {
        tokio::select! {
            m = ws.recv() => match m {
                Some(Ok(Message::Binary(d))) => wire.arrived(Msg::Data(d.into())),
                Some(Ok(Message::Text(t))) => wire.arrived(Msg::Text(t.to_string())),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return,
            },
            m = wire.outgoing.recv() => {
                let sent = match m {
                    Some(Msg::Data(d)) => ws.send(Message::Binary(d.into())).await,
                    Some(Msg::Text(t)) => ws.send(Message::Text(t.into())).await,
                    None => {
                        let _ = ws.send(Message::Close(None)).await;
                        return;
                    }
                };
                if sent.is_err() {
                    return;
                }
            }
        }
    }
}

async fn run(hub: Arc<Hub>, work: Work, out: Outgoing, mut input: Incoming) {
    match work {
        Work::Accepted(s) => carry(s, out, input).await,
        Work::Listen(all) => loop {
            let accept = futures::future::select_all(all.iter().map(|l| Box::pin(l.accept())));
            tokio::select! {
                (r, ..) = accept => match r {
                    Ok((s, peer)) => {
                        let _ = s.set_nodelay(true);
                        let id = hex::encode(random::<16>());
                        hub.here.0.lock().insert(id.clone(), s);
                        out.text(json!({ "id": id, "address": peer.ip().to_string(), "port": peer.port() }));
                        let hub = hub.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(15)).await;
                            hub.here.0.lock().remove(&id);
                        });
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                },
                m = input.recv() => if m.is_none() { return },
            }
        },
        Work::Udp(s) => {
            let mut buf = vec![0; 64 * 1024];
            loop {
                tokio::select! {
                    r = s.recv(&mut buf) => match r {
                        Ok(n) => { out.datagram(&buf[..n]); }
                        // "Port unreachable" and the like. Do not spin on it.
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    },
                    m = input.recv() => match m {
                        Some(Msg::Data(d)) => { let _ = s.send(&d).await; }
                        Some(_) => {}
                        None => return,
                    },
                }
            }
        }
        Work::Pty(PtyStream { input: keys, mut output }) => {
            let down = async {
                while let Some(e) = output.recv().await {
                    match e {
                        PtyEvent::Data(d) => {
                            if !out.data(d).await {
                                return;
                            }
                        }
                        PtyEvent::Exit { code, .. } => {
                            out.text(json!({ "code": code }));
                            return;
                        }
                        PtyEvent::Lost(why) => {
                            out.text(json!({ "lost": why }));
                            return;
                        }
                        PtyEvent::Reachable(_) => {}
                    }
                }
            };
            let up = async {
                while let Some(m) = input.recv().await {
                    let m = match m {
                        Msg::Data(d) => PtyInput::Data(d),
                        Msg::Text(t) => {
                            let v: Value = serde_json::from_str(&t).unwrap_or_default();
                            match serde_json::from_value::<PtySize>(v["size"].clone()) {
                                Ok(z) => PtyInput::Resize(z),
                                Err(_) if v["break"] == true => PtyInput::Break,
                                Err(_) => continue,
                            }
                        }
                    };
                    if keys.send(m).await.is_err() {
                        // The program ended; what it said last is still on its way.
                        std::future::pending::<()>().await;
                    }
                }
            };
            tokio::select! { _ = down => {}, _ = up => {} }
            let _ = keys.try_send(PtyInput::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_cloud;

    #[test]
    fn only_cloud_providers() {
        for h in ["ec2.eu-west-1.amazonaws.com", "ec2.cn-north-1.amazonaws.com.cn", "api.digitalocean.com"] {
            assert!(is_cloud(h), "{h}");
        }
        for h in ["", "ec2..amazonaws.com", "ec2.x@evil.example#.amazonaws.com", "localhost", "s3.amazonaws.com", "api.digitalocean.com.evil.example", "u@api.digitalocean.com"] {
            assert!(!is_cloud(h), "{h}");
        }
    }
}
