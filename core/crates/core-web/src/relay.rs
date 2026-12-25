use async_trait::async_trait;
use futures::{channel::mpsc, StreamExt};
use js_sys::{ArrayBuffer, Uint8Array};
use net_ssh::here::{link, Here, Msg};
use net_ssh::{set_dialer, BoxStream, Dialer, NetError};
use send_wrapper::SendWrapper;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

/// More than this not yet sent, and the sender waits.
const BEHIND: u32 = 1 << 20;

struct Relay(String);
pub fn install(address: String) {
    set_dialer(Arc::new(Relay(address)));
}
enum Event {
    Open,
    Text(String),
    Data(Vec<u8>),
    Closed(u16),
}

type Handler<E> = Closure<dyn FnMut(E)>;
/// A WebSocket with its handlers; closed and unhooked when dropped.
struct Socket {
    ws: WebSocket,
    _handlers: (Closure<dyn FnMut()>, Handler<MessageEvent>, Handler<CloseEvent>),
}
impl Drop for Socket {
    fn drop(&mut self) {
        self.ws.set_onopen(None);
        self.ws.set_onmessage(None);
        self.ws.set_onclose(None);
        let _ = self.ws.close();
    }
}

fn open(address: &str) -> Result<(Socket, mpsc::UnboundedReceiver<Event>), JsValue> {
    let ws = WebSocket::new(address)?;
    ws.set_binary_type(BinaryType::Arraybuffer);
    let (tx, rx) = mpsc::unbounded();
    let t = tx.clone();
    let opened = Closure::<dyn FnMut()>::new(move || drop(t.unbounded_send(Event::Open)));
    let t = tx.clone();
    let message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
        let _ = match e.data().dyn_into::<ArrayBuffer>() {
            Ok(b) => t.unbounded_send(Event::Data(Uint8Array::new(&b).to_vec())),
            Err(d) => t.unbounded_send(Event::Text(d.as_string().unwrap_or_default())),
        };
    });
    let closed = Closure::<dyn FnMut(CloseEvent)>::new(move |e: CloseEvent| drop(tx.unbounded_send(Event::Closed(e.code()))));
    ws.set_onopen(Some(opened.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(message.as_ref().unchecked_ref()));
    ws.set_onclose(Some(closed.as_ref().unchecked_ref()));
    Ok((Socket { ws, _handlers: (opened, message, closed) }, rx))
}

async fn dial(address: String, host: String, port: u16) -> Result<BoxStream, NetError> {
    let unreachable = || NetError::Offline("the relay cannot be reached".into());
    let (socket, mut events) = open(&address).map_err(|_| unreachable())?;
    loop {
        match events.next().await {
            Some(Event::Open) => {
                let to = serde_json::json!({ "host": host, "port": port }).to_string();
                socket.ws.send_with_str(&to).map_err(|_| unreachable())?;
            }
            Some(Event::Text(t)) => {
                #[derive(serde::Deserialize)]
                struct Answer {
                    error: Option<String>,
                    #[serde(default)]
                    text: String,
                }
                let a: Answer = serde_json::from_str(&t).map_err(|_| unreachable())?;
                let place = format!("{host}:{port}");
                match a.error.as_deref() {
                    None => break,
                    Some("dns") => return Err(NetError::Dns(host)),
                    Some("timeout") => return Err(NetError::Timeout(place)),
                    Some("blocked") => return Err(NetError::Refused(a.text)),
                    Some(_) => return Err(NetError::Connect(place, a.text)),
                }
            }
            // 4401: signed out of the relay.
            Some(Event::Closed(4401)) => return Err(NetError::Refused("this browser is not signed in to the relay any more; reload the page".into())),
            Some(Event::Closed(_)) | None => return Err(unreachable()),
            Some(Event::Data(_)) => {}
        }
    }

    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    let (mut from_ssh, mut to_ssh) = tokio::io::split(ours);
    let ws = socket.ws.clone();
    spawn_local(async move {
        let incoming = async {
            while let Some(e) = events.next().await {
                match e {
                    Event::Data(d) => {
                        if to_ssh.write_all(&d).await.is_err() {
                            return;
                        }
                    }
                    Event::Closed(_) => return,
                    _ => {}
                }
            }
        };
        let outgoing = async {
            let mut buf = vec![0; 64 * 1024];
            loop {
                match from_ssh.read(&mut buf).await {
                    Ok(n) if n > 0 => {
                        if ws.send_with_u8_array(&buf[..n]).is_err() {
                            return;
                        }
                    }
                    _ => return,
                }
                while ws.buffered_amount() > BEHIND {
                    net_ssh::rt::sleep(Duration::from_millis(5)).await;
                }
            }
        };
        tokio::select! {
            _ = incoming => {}
            _ = outgoing => {
                // Let the goodbye out before closing.
                while ws.buffered_amount() > 0 && ws.ready_state() == WebSocket::OPEN {
                    net_ssh::rt::sleep(Duration::from_millis(5)).await;
                }
            }
        }
        drop(socket);
        let _ = to_ssh.shutdown().await;
    });
    Ok(Box::new(theirs))
}

/// One WebSocket to the app around the page. `address` is that of the relay, which is next to it.
async fn here(address: String, question: serde_json::Value) -> Result<Here, NetError> {
    let missing = || NetError::Other("this works only in the installed app".into());
    let (socket, mut events) = open(&address).map_err(|_| missing())?;
    let answer = loop {
        match events.next().await {
            Some(Event::Open) => socket.ws.send_with_str(&question.to_string()).map_err(|_| missing())?,
            Some(Event::Text(t)) => break serde_json::from_str::<serde_json::Value>(&t).map_err(|_| missing())?,
            Some(Event::Closed(4401)) => return Err(NetError::Refused("this window is not signed in any more; start the app again".into())),
            Some(Event::Closed(_)) | None => return Err(missing()),
            Some(Event::Data(_)) => {}
        }
    };
    if let Some(why) = answer["error"].as_str() {
        return Err(NetError::Refused(why.into()));
    }
    let (mut wire, out, input) = link();
    spawn_local(async move {
        loop {
            tokio::select! {
                e = events.next() => match e {
                    Some(Event::Data(d)) => wire.arrived(Msg::Data(d)),
                    Some(Event::Text(t)) => wire.arrived(Msg::Text(t)),
                    Some(Event::Open) => {}
                    Some(Event::Closed(_)) | None => return,
                },
                m = wire.outgoing.recv() => {
                    let sent = match m {
                        Some(Msg::Data(d)) => socket.ws.send_with_u8_array(&d),
                        Some(Msg::Text(t)) => socket.ws.send_with_str(&t),
                        None => break,
                    };
                    if sent.is_err() {
                        return;
                    }
                }
            }
        }
        while socket.ws.buffered_amount() > 0 && socket.ws.ready_state() == WebSocket::OPEN {
            net_ssh::rt::sleep(Duration::from_millis(5)).await;
        }
    });
    Ok(Here { answer, out, input })
}

#[async_trait]
impl Dialer for Relay {
    async fn here(&self, what: &str, question: serde_json::Value) -> Result<Here, NetError> {
        let address = format!("{}/here/{what}", self.0.trim_end_matches("/relay"));
        SendWrapper::new(here(address, question)).await
    }
    async fn dial(&self, host: &str, port: u16) -> Result<BoxStream, NetError> {
        SendWrapper::new(dial(self.0.clone(), host.to_owned(), port)).await
    }
}
