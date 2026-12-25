//! Who may use the hub: whoever has its key. A browser trades the key for a cookie once.

use crate::store::now;
use crate::{Error, Hub, Result};
use axum::extract::{ConnectInfo, FromRequestParts, Path, State};
use axum::http::{header, request::Parts, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use base64::{prelude::BASE64_URL_SAFE_NO_PAD as B64, Engine};
use parking_lot::Mutex;
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;
use subtle::ConstantTimeEq;

const COOKIE: &str = "hub";
const FORGOTTEN: i64 = 90 * 86400;

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("random numbers are available");
    b
}
fn hash(text: &str) -> [u8; 32] {
    Sha256::digest(text).into()
}

pub struct Key(String);
impl Key {
    /// Reads the key, or makes one that only this user account can read.
    pub fn load(folder: &std::path::Path) -> Result<Self> {
        use std::io::Write;
        let path = folder.join("access-key");
        let bad = |e: std::io::Error| Error::Internal(format!("{}: {e}", path.display()));
        match std::fs::read_to_string(&path) {
            Ok(t) if t.trim().len() >= 32 => return Ok(Self(t.trim().to_owned())),
            Ok(_) => return Err(Error::Internal(format!("{} is not a valid key; delete it to get a new one", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(bad(e)),
        }
        let key = B64.encode(random::<32>());
        let mut options = std::fs::File::options();
        options.write(true).create_new(true);
        // On Windows the user's own folder is closed to other users already.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut f = options.open(&path).map_err(bad)?;
        f.write_all(key.as_bytes()).map_err(bad)?;
        Ok(Self(key))
    }
    pub fn text(&self) -> &str {
        &self.0
    }
    fn is(&self, given: &str) -> bool {
        hash(&self.0).ct_eq(&hash(given)).into()
    }
}

/// Wrong keys are counted for everybody together: there is one user.
#[derive(Default)]
pub struct Attempts(Mutex<Option<(u32, Instant)>>);
impl Attempts {
    fn allowed(&self) -> bool {
        let mut a = self.0.lock();
        match &*a {
            Some((n, since)) if since.elapsed().as_secs() < 60 => *n < 10,
            _ => {
                *a = None;
                true
            }
        }
    }
    fn wrong(&self) {
        let mut a = self.0.lock();
        let (n, since) = a.unwrap_or((0, Instant::now()));
        *a = Some((n + 1, since));
    }
}

/// Requests that change something, and WebSockets, must come from the hub's own page: browsers send
/// the cookie with those of other sites too.
pub fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return false };
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    origin.split_once("://").is_some_and(|(_, h)| !host.is_empty() && h.eq_ignore_ascii_case(host))
}

fn cookie(headers: &HeaderMap) -> Option<String> {
    let all = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok());
    all.flat_map(|v| v.split(';')).find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=').map(Into::into))
}

pub struct User {
    pub session: String,
}
impl FromRequestParts<Arc<Hub>> for User {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, hub: &Arc<Hub>) -> Result<Self> {
        let is_socket = parts.headers.get(header::UPGRADE).is_some();
        if (parts.method != axum::http::Method::GET || is_socket) && !same_origin(&parts.headers) {
            return Err(Error::Forbidden);
        }
        let token = cookie(&parts.headers).ok_or(Error::SignedOut)?;
        let db = hub.db.lock();
        let found: Option<(String, i64)> =
            db.query_row("SELECT id, seen FROM sessions WHERE token = ?", [&hash(&token)[..]], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (session, seen) = found.filter(|(_, seen)| now() - seen < FORGOTTEN).ok_or(Error::SignedOut)?;
        if now() - seen > 600 {
            db.execute("UPDATE sessions SET seen = ? WHERE id = ?", params![now(), session])?;
        }
        Ok(Self { session })
    }
}

pub async fn session(user: User, State(hub): State<Arc<Hub>>) -> Json<Value> {
    Json(json!({ "session": user.session, "address": hub.address() }))
}

impl Hub {
    /// Signs a browser out and closes what it has open.
    fn end_session(&self, id: &str) -> Result<()> {
        self.db.lock().execute("DELETE FROM sessions WHERE id = ?", [id])?;
        let _ = self.ended.send(id.to_owned());
        Ok(())
    }
}

#[derive(Deserialize)]
pub struct SignIn {
    key: String,
    #[serde(default)]
    label: String,
}

pub async fn sign_in(State(hub): State<Arc<Hub>>, headers: HeaderMap, ConnectInfo(from): ConnectInfo<SocketAddr>, Json(s): Json<SignIn>) -> Result<impl IntoResponse> {
    if !same_origin(&headers) {
        return Err(Error::Forbidden);
    }
    // The right key always works, or strangers could lock the owner out by guessing.
    if !hub.key.is(s.key.trim()) {
        if !hub.attempts.allowed() {
            return Err(Error::Slow);
        }
        hub.attempts.wrong();
        tracing::warn!("a wrong key was tried from {}", from.ip());
        return Err(Error::Forbidden);
    }
    let token = B64.encode(random::<32>());
    let id = hex::encode(random::<8>());
    let label: String = s.label.chars().filter(|c| !c.is_control()).take(80).collect();
    {
        let db = hub.db.lock();
        db.execute("DELETE FROM sessions WHERE seen < ?", [now() - FORGOTTEN])?;
        db.execute("INSERT INTO sessions VALUES (?, ?, ?, ?, ?)", params![id, &hash(&token)[..], label, now(), now()])?;
    }
    let secure = if hub.address().starts_with("https://") { "; Secure" } else { "" };
    let c = format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={FORGOTTEN}{secure}");
    Ok(([(header::SET_COOKIE, c)], Json(json!({ "session": id }))))
}

pub async fn sign_out(user: User, State(hub): State<Arc<Hub>>) -> Result<impl IntoResponse> {
    hub.end_session(&user.session)?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, format!("{COOKIE}=; Path=/; Max-Age=0"))]))
}

pub async fn sessions(user: User, State(hub): State<Arc<Hub>>) -> Result<Json<Value>> {
    let db = hub.db.lock();
    let mut q = db.prepare("SELECT id, label, created, seen FROM sessions ORDER BY seen DESC")?;
    let list = q.query_map([], |r| {
        let id: String = r.get(0)?;
        let this = id == user.session;
        Ok(json!({ "id": id, "label": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?, "seen": r.get::<_, i64>(3)?, "this": this }))
    })?;
    Ok(Json(list.collect::<rusqlite::Result<Vec<_>>>()?.into()))
}
pub async fn end_session(_: User, State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> Result<StatusCode> {
    hub.end_session(&id)?;
    Ok(StatusCode::NO_CONTENT)
}
