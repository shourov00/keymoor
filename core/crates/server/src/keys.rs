use crate::{now, Caller, Error, Result, Shared, User};
use axum::extract::{Path, State};
use axum::http::{header, HeaderName, StatusCode};
use axum::Json;
use rusqlite::{params, OptionalExtension};
use russh::keys::{Certificate, PublicKey};
use serde::Deserialize;
use serde_json::{json, Value};

/// Exactly one key and nothing else: this text ends up in `authorized_keys`, where options such as
/// `command=` or a second line would be instructions.
fn clean_key(line: &str) -> Result<String> {
    const BAD: Error = Error::Bad("this is not an OpenSSH public key");
    if line.trim().contains(['\n', '\r']) {
        return Err(BAD);
    }
    let mut key = PublicKey::from_openssh(line.trim()).map_err(|_| BAD)?;
    key.set_comment("");
    key.to_openssh().map(|k| k.trim().to_owned()).map_err(|_| BAD)
}
fn valid_handle(h: &str) -> bool {
    (3..=32).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !h.starts_with('-') && !h.ends_with('-')
}

pub async fn mine(State(app): Shared, user: User) -> Result<Json<Value>> {
    let db = app.db.lock();
    let handle: Option<(String, Option<String>)> =
        db.query_row("SELECT handle, ca FROM handles WHERE account=?1", [user.account], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let mut q = db.prepare("SELECT id, line, label, certificate, created FROM public_keys WHERE account=?1 ORDER BY id")?;
    let keys = q.query_map([user.account], |r| {
        Ok(json!({ "id": r.get::<_, i64>(0)?, "key": r.get::<_, String>(1)?, "label": r.get::<_, String>(2)?, "certificate": r.get::<_, Option<String>>(3)?, "created": r.get::<_, i64>(4)? }))
    })?;
    let (handle, ca) = handle.map_or((None, None), |(h, c)| (Some(h), c));
    Ok(Json(json!({ "handle": handle, "ca": ca, "keys": keys.collect::<Result<Vec<_>, _>>()? })))
}

#[derive(Deserialize)]
pub struct Claim {
    handle: String,
    /// Public half of the person's own certificate authority, made on their device.
    ca: Option<String>,
}
pub async fn claim(State(app): Shared, caller: Caller, user: User, Json(c): Json<Claim>) -> Result<StatusCode> {
    app.limit(&caller, "claim", 10.0)?;
    if !valid_handle(&c.handle) {
        return Err(Error::Bad("use 3 to 32 small letters, digits and hyphens"));
    }
    let ca = c.ca.as_deref().map(clean_key).transpose()?;
    let mut db = app.db.lock();
    let tx = db.transaction()?;
    let owner: Option<i64> = tx.query_row("SELECT account FROM handles WHERE handle=?1", [&c.handle], |r| r.get(0)).optional()?;
    if owner.is_some_and(|o| o != user.account) {
        return Err(Error::Conflict("this name is taken"));
    }
    tx.execute("DELETE FROM handles WHERE account=?1", [user.account])?;
    tx.execute("INSERT INTO handles VALUES (?1,?2,?3)", params![c.handle, user.account, ca])?;
    tx.commit()?;
    Ok(StatusCode::NO_CONTENT)
}
/// Gives up the name. The keys stop being published.
pub async fn release(State(app): Shared, user: User) -> Result<StatusCode> {
    app.db.lock().execute("DELETE FROM handles WHERE account=?1", [user.account])?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct NewKey {
    key: String,
    label: String,
    certificate: Option<String>,
}
pub async fn add(State(app): Shared, user: User, Json(k): Json<NewKey>) -> Result<Json<Value>> {
    let line = clean_key(&k.key)?;
    let certificate = match &k.certificate {
        Some(c) => {
            let c = Certificate::from_openssh(c.trim()).map_err(|_| Error::Bad("this is not a certificate"))?;
            let key = PublicKey::from_openssh(&line).map_err(|_| Error::Bad("this is not an OpenSSH public key"))?;
            if c.public_key() != key.key_data() {
                return Err(Error::Bad("the certificate belongs to another key"));
            }
            Some(format!("{} {}", c.algorithm().to_certificate_type(), base64_of(&c)?))
        }
        None => None,
    };
    let label: String = k.label.chars().filter(|c| !c.is_control()).take(80).collect();
    let db = app.db.lock();
    let n: i64 = db.query_row("SELECT count(*) FROM public_keys WHERE account=?1", [user.account], |r| r.get(0))?;
    if n >= 50 {
        return Err(Error::Full);
    }
    let id: i64 = db.query_row(
        "INSERT INTO public_keys(account,line,label,certificate,created) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(account,line) DO UPDATE SET label=?3, certificate=?4 RETURNING id",
        params![user.account, line, label, certificate, now()],
        |r| r.get(0),
    )?;
    Ok(Json(json!({ "id": id })))
}
fn base64_of(c: &Certificate) -> Result<String> {
    use base64::{prelude::BASE64_STANDARD, Engine};
    Ok(BASE64_STANDARD.encode(c.to_bytes().map_err(|_| Error::Bad("this is not a certificate"))?))
}
pub async fn remove(State(app): Shared, user: User, Path(id): Path<i64>) -> Result<StatusCode> {
    let n = app.db.lock().execute("DELETE FROM public_keys WHERE id=?1 AND account=?2", [id, user.account])?;
    if n == 0 { Err(Error::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}

type Text = ([(HeaderName, &'static str); 3], String);
fn plain(text: String) -> Text {
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff"), (header::CACHE_CONTROL, "no-cache")], text)
}
fn lines(app: &crate::App, handle: &str, column: &str) -> Result<Vec<String>> {
    let db = app.db.lock();
    let account: Option<i64> = db.query_row("SELECT account FROM handles WHERE handle=?1", [handle.to_lowercase()], |r| r.get(0)).optional()?;
    let account = account.ok_or(Error::NotFound)?;
    // Labels name the person's devices and are not published.
    let mut q = db.prepare(&format!("SELECT {column} FROM public_keys WHERE account=?1 AND {column} IS NOT NULL ORDER BY id"))?;
    let rows = q.query_map([account], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub async fn public(State(app): Shared, caller: Caller, Path(handle): Path<String>) -> Result<Text> {
    app.limit(&caller, "directory", 60.0)?;
    let keys = lines(&app, &handle, "line")?;
    let handle = handle.to_lowercase();
    Ok(plain(keys.iter().map(|k| format!("{k} {handle}\n")).collect()))
}
pub async fn public_certificates(State(app): Shared, caller: Caller, Path(handle): Path<String>) -> Result<Text> {
    app.limit(&caller, "directory", 60.0)?;
    Ok(plain(lines(&app, &handle, "certificate")?.iter().map(|k| format!("{k}\n")).collect()))
}
pub async fn public_ca(State(app): Shared, caller: Caller, Path(handle): Path<String>) -> Result<Text> {
    app.limit(&caller, "directory", 60.0)?;
    let ca: Option<Option<String>> = app.db.lock().query_row("SELECT ca FROM handles WHERE handle=?1", [handle.to_lowercase()], |r| r.get(0)).optional()?;
    Ok(plain(format!("{}\n", ca.flatten().ok_or(Error::NotFound)?)))
}
