//! To the host: `1 id` joined, `2 id` left, `3 id data` said. From it: `3 id data` (id 0: all), `4 id` kicks.
//! Guests exchange bare data, sealed with a key that is only in the invitation link.

use crate::{random_token, Caller, Error, Result, Shared, User};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::response::Response;
use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

const MAX_GUESTS: usize = 16;
const MAX_MESSAGE: usize = 64 * 1024;
const SILENCE: Duration = Duration::from_secs(70);

#[derive(Default)]
pub struct Relay(Mutex<HashMap<String, Share>>);
struct Share {
    account: i64,
    host: mpsc::Sender<Vec<u8>>,
    guests: HashMap<u32, mpsc::Sender<Vec<u8>>>,
    next: u32,
}

fn message(kind: u8, id: u32, data: &[u8]) -> Vec<u8> {
    [&[kind][..], &id.to_be_bytes(), data].concat()
}

pub async fn host(State(app): Shared, user: User, ws: WebSocketUpgrade) -> Result<Response> {
    let running = app.relay.0.lock().values().filter(|s| s.account == user.account).count();
    if running >= 20 {
        return Err(Error::Conflict("too many shared terminals"));
    }
    Ok(ws.max_message_size(MAX_MESSAGE).on_upgrade(move |ws| async move {
        let id = random_token();
        let (tx, rx) = mpsc::channel(256);
        app.relay.0.lock().insert(id.clone(), Share { account: user.account, host: tx, guests: HashMap::new(), next: 1 });
        let (app2, id2) = (app.clone(), id.clone());
        run(ws, rx, Some(id.clone()), move |data| {
            let mut shares = app2.relay.0.lock();
            let Some(share) = shares.get_mut(&id2) else { return false };
            if data.len() < 5 {
                return false;
            }
            let to = u32::from_be_bytes(data[1..5].try_into().expect("four bytes"));
            match data[0] {
                // A guest that cannot keep up is let go, rather than holding everyone back.
                3 => share.guests.retain(|g, tx| (to != 0 && *g != to) || tx.try_send(data[5..].to_vec()).is_ok()),
                4 => drop(share.guests.remove(&to)),
                _ => return false,
            }
            true
        })
        .await;
        // Dropping the guests' senders ends their connections.
        app.relay.0.lock().remove(&id);
    }))
}

pub async fn guest(State(app): Shared, caller: Caller, Path(id): Path<String>, ws: WebSocketUpgrade) -> Result<Response> {
    app.limit(&caller, "join", 30.0)?;
    let (tx, rx) = mpsc::channel(256);
    let (guest, host) = {
        let mut shares = app.relay.0.lock();
        let share = shares.get_mut(&id).ok_or(Error::NotFound)?;
        if share.guests.len() >= MAX_GUESTS {
            return Err(Error::Conflict("this terminal has too many guests"));
        }
        let guest = share.next;
        share.next += 1;
        share.guests.insert(guest, tx);
        (guest, share.host.clone())
    };
    let leave = Leave { app: app.clone(), id, guest, host: host.clone() };
    Ok(ws.max_message_size(MAX_MESSAGE).on_upgrade(move |ws| async move {
        let _leave = leave;
        if host.send(message(1, guest, &[])).await.is_ok() {
            run(ws, rx, None, move |data| host.try_send(message(3, guest, &data)).is_ok()).await;
        }
    }))
}
/// Also covers a caller that never finishes opening the connection.
struct Leave {
    app: Arc<crate::App>,
    id: String,
    guest: u32,
    host: mpsc::Sender<Vec<u8>>,
}
impl Drop for Leave {
    fn drop(&mut self) {
        if let Some(s) = self.app.relay.0.lock().get_mut(&self.id) {
            s.guests.remove(&self.guest);
        }
        let _ = self.host.try_send(message(2, self.guest, &[]));
    }
}

/// Moves messages both ways until either side ends. `got` returns false to end it.
async fn run(ws: WebSocket, mut out: mpsc::Receiver<Vec<u8>>, first: Option<String>, mut got: impl FnMut(Vec<u8>) -> bool) {
    let (mut tx, mut rx) = ws.split();
    if let Some(id) = first {
        if tx.send(Message::Text(id.into())).await.is_err() {
            return;
        }
    }
    let send = async {
        while let Some(m) = out.recv().await {
            if tx.send(Message::Binary(m.into())).await.is_err() {
                return;
            }
        }
        let _ = tx.send(Message::Close(Some(CloseFrame { code: 1000, reason: "ended".into() }))).await;
    };
    let receive = async {
        while let Ok(Some(Ok(m))) = tokio::time::timeout(SILENCE, rx.next()).await {
            match m {
                Message::Binary(b) if !got(b.to_vec()) => return,
                Message::Close(_) => return,
                _ => {}
            }
        }
    };
    tokio::select! {
        _ = send => {}
        _ = receive => {}
    }
}
