use crate::{hash, now, random_token, App, Caller, Error, Result, Shared, User};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use base64::{prelude::BASE64_STANDARD as B64, Engine};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Viewer,
    Editor,
    Owner,
}
impl Role {
    fn parse(s: &str) -> Result<Self> {
        match s {
            "viewer" => Ok(Self::Viewer),
            "editor" => Ok(Self::Editor),
            "owner" => Ok(Self::Owner),
            _ => Err(Error::Bad("unknown role")),
        }
    }
}

struct Access {
    vault: i64,
    role: Role,
    owner: i64,
}
/// Finds a vault the user belongs to. To everyone else it does not exist.
fn access(db: &Connection, user: &User, name: &str, least: Role) -> Result<Access> {
    let found = db
        .prepare_cached("SELECT v.id, m.role, v.owner FROM vaults v JOIN members m ON m.vault=v.id WHERE m.account=?1 AND v.name=?2")?
        .query_row(params![user.account, name], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?)))
        .optional()?;
    let (vault, role, owner) = found.ok_or(Error::NotFound)?;
    let role = Role::parse(&role)?;
    if role < least { Err(Error::Forbidden) } else { Ok(Access { vault, role, owner }) }
}

fn valid_name(s: &str) -> bool {
    (1..=80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b))
}

pub async fn list(State(app): Shared, user: User) -> Result<Json<Value>> {
    let db = app.db.lock();
    let mut q = db.prepare("SELECT v.name, v.shared, m.role, v.seq, m.member FROM vaults v JOIN members m ON m.vault=v.id WHERE m.account=?1 ORDER BY v.id")?;
    let rows = q.query_map([user.account], |r| {
        Ok(json!({ "id": r.get::<_, String>(0)?, "shared": r.get::<_, bool>(1)?, "role": r.get::<_, String>(2)?, "seq": r.get::<_, i64>(3)?, "member": r.get::<_, String>(4)? }))
    })?;
    Ok(Json(json!({ "vaults": rows.collect::<Result<Vec<_>, _>>()? })))
}

#[derive(Deserialize)]
pub struct NewVault {
    id: String,
    shared: bool,
    /// How the owner appears to other members; sealed or plain is up to the app.
    #[serde(default)]
    label: String,
}
/// Creating a vault that is already there is fine: two devices may try at the same time.
pub async fn create(State(app): Shared, user: User, Json(v): Json<NewVault>) -> Result<Json<Value>> {
    if !valid_name(&v.id) {
        return Err(Error::Bad("this vault id is not valid"));
    }
    let mut db = app.db.lock();
    let tx = db.transaction()?;
    match access(&tx, &user, &v.id, Role::Owner) {
        Ok(_) => return Ok(Json(json!({ "created": false }))),
        Err(Error::NotFound) => {}
        Err(e) => return Err(e),
    }
    let n: i64 = tx.query_row("SELECT count(*) FROM vaults WHERE owner=?1", [user.account], |r| r.get(0))?;
    if n >= 100 {
        return Err(Error::Full);
    }
    match tx.execute("INSERT INTO vaults(name, owner, shared) VALUES (?1,?2,?3)", params![v.id, user.account, v.shared]) {
        Ok(_) => {}
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation => {
            return Err(Error::Conflict("this vault id is taken"));
        }
        Err(e) => return Err(e.into()),
    }
    let vault = tx.last_insert_rowid();
    tx.execute("INSERT INTO members VALUES (?1,?2,?3,?4,'owner')", params![vault, user.account, &random_token()[..12], short(&v.label)])?;
    tx.commit()?;
    Ok(Json(json!({ "created": true })))
}
fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(80).collect()
}

/// The owner deletes the vault for everyone; others leave it.
pub async fn remove(State(app): Shared, user: User, Path(name): Path<String>) -> Result<StatusCode> {
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Viewer)?;
    if a.role == Role::Owner {
        db.execute("DELETE FROM vaults WHERE id=?1", [a.vault])?;
    } else {
        db.execute("DELETE FROM members WHERE vault=?1 AND account=?2", [a.vault, user.account])?;
    }
    drop(db);
    let _ = app.changed.send(name);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Since {
    #[serde(default)]
    since: i64,
    /// Seconds to wait for something new.
    #[serde(default)]
    wait: u64,
}
pub async fn changes(State(app): Shared, user: User, Path(name): Path<String>, Query(q): Query<Since>) -> Result<Json<Value>> {
    let mut news = app.changed.subscribe();
    let end = tokio::time::Instant::now() + Duration::from_secs(q.wait.min(50));
    loop {
        let v = read_changes(&app, &user, &name, q.since)?;
        if !v["records"].as_array().is_some_and(Vec::is_empty) || tokio::time::Instant::now() >= end {
            return Ok(Json(v));
        }
        loop {
            match tokio::time::timeout_at(end, news.recv()).await {
                Ok(Ok(n)) if n != name => continue,
                _ => break,
            }
        }
    }
}
fn read_changes(app: &App, user: &User, name: &str, since: i64) -> Result<Value> {
    // Kept below what fits comfortably in one answer.
    const BYTES: usize = 4 << 20;
    let db = app.db.lock();
    let a = access(&db, user, name, Role::Viewer)?;
    let mut q = db.prepare_cached("SELECT id, version, blob FROM records WHERE vault=?1 AND version>?2 ORDER BY version LIMIT 501")?;
    let mut rows = q.query([a.vault, since])?;
    let (mut out, mut size, mut cursor, mut more) = (vec![], 0, since, false);
    while let Some(r) = rows.next()? {
        let (id, version, blob): (String, i64, Option<Vec<u8>>) = (r.get(0)?, r.get(1)?, r.get(2)?);
        size += blob.as_ref().map_or(0, Vec::len);
        if out.len() == 500 || (size > BYTES && !out.is_empty()) {
            more = true;
            break;
        }
        cursor = version;
        out.push(json!({ "id": id, "version": version, "blob": blob.map(|b| B64.encode(b)) }));
    }
    Ok(json!({ "records": out, "cursor": cursor, "more": more }))
}

#[derive(Deserialize)]
pub struct Write {
    records: Vec<Record>,
}
#[derive(Deserialize)]
struct Record {
    id: String,
    /// `None` deletes.
    blob: Option<String>,
    /// The version this replaces; zero for a new record. If the server has another one, nothing is
    /// written and the caller gets it to merge with.
    base: i64,
}
pub async fn write(State(app): Shared, user: User, Path(name): Path<String>, Json(w): Json<Write>) -> Result<Json<Value>> {
    if w.records.len() > 500 {
        return Err(Error::Bad("too many records at once"));
    }
    let mut results = vec![];
    {
        let mut db = app.db.lock();
        let tx = db.transaction()?;
        let a = access(&tx, &user, &name, Role::Editor)?;
        let used: i64 = tx.query_row("SELECT coalesce(sum(bytes),0) FROM vaults WHERE owner=?1", [a.owner], |r| r.get(0))?;
        let (mut seq, mut grown): (i64, i64) = (tx.query_row("SELECT seq FROM vaults WHERE id=?1", [a.vault], |r| r.get(0))?, 0);
        for r in w.records {
            if !valid_name(&r.id) {
                return Err(Error::Bad("a record id is not valid"));
            }
            let blob = r.blob.map(|b| B64.decode(b)).transpose().map_err(|_| Error::Bad("a record is not valid"))?;
            if blob.as_ref().is_some_and(|b| b.len() > 1 << 20) {
                return Err(Error::Bad("a record is too large"));
            }
            let old: Option<(i64, Option<Vec<u8>>)> =
                tx.prepare_cached("SELECT version, blob FROM records WHERE vault=?1 AND id=?2")?.query_row(params![a.vault, r.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let version = old.as_ref().map_or(0, |o| o.0);
            if version != r.base {
                let blob = old.and_then(|o| o.1).map(|b| B64.encode(b));
                results.push(json!({ "id": r.id, "ok": false, "version": version, "blob": blob }));
                continue;
            }
            seq += 1;
            grown += blob.as_ref().map_or(0, |b| b.len() as i64) - old.and_then(|o| o.1).map_or(0, |b| b.len() as i64);
            tx.prepare_cached("INSERT INTO records VALUES (?1,?2,?3,?4) ON CONFLICT DO UPDATE SET version=?3, blob=?4")?.execute(params![a.vault, r.id, seq, blob])?;
            results.push(json!({ "id": r.id, "ok": true, "version": seq }));
        }
        if grown > 0 && (used + grown) as u64 > app.config.quota {
            return Err(Error::Full);
        }
        tx.execute("UPDATE vaults SET seq=?2, bytes=bytes+?3 WHERE id=?1", [a.vault, seq, grown])?;
        tx.commit()?;
    }
    if results.iter().any(|r| r["ok"] == true) {
        let _ = app.changed.send(name);
    }
    Ok(Json(json!({ "results": results })))
}

pub async fn members(State(app): Shared, user: User, Path(name): Path<String>) -> Result<Json<Value>> {
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Viewer)?;
    let mut q = db.prepare("SELECT member, label, role, account FROM members WHERE vault=?1 ORDER BY role='owner' DESC, label")?;
    let rows = q.query_map([a.vault], |r| {
        Ok(json!({ "id": r.get::<_, String>(0)?, "label": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?, "me": r.get::<_, i64>(3)? == user.account }))
    })?;
    Ok(Json(json!({ "members": rows.collect::<Result<Vec<_>, _>>()? })))
}

#[derive(Deserialize)]
pub struct NewRole {
    role: String,
}
pub async fn set_role(State(app): Shared, user: User, Path((name, member)): Path<(String, String)>, Json(r): Json<NewRole>) -> Result<StatusCode> {
    if Role::parse(&r.role)? == Role::Owner {
        return Err(Error::Bad("a vault has one owner"));
    }
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Owner)?;
    let n = db.execute("UPDATE members SET role=?3 WHERE vault=?1 AND member=?2 AND role<>'owner'", params![a.vault, member, r.role])?;
    if n == 0 { Err(Error::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}

/// The app also changes the vault's key, so the person cannot read anything written from now on.
pub async fn remove_member(State(app): Shared, user: User, Path((name, member)): Path<(String, String)>) -> Result<StatusCode> {
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Owner)?;
    let n = db.execute("DELETE FROM members WHERE vault=?1 AND member=?2 AND role<>'owner'", params![a.vault, member])?;
    if n == 0 { Err(Error::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}

pub async fn invite(State(app): Shared, user: User, Path(name): Path<String>, Json(r): Json<NewRole>) -> Result<Json<Value>> {
    if Role::parse(&r.role)? == Role::Owner {
        return Err(Error::Bad("a vault has one owner"));
    }
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Owner)?;
    let shared: bool = db.query_row("SELECT shared FROM vaults WHERE id=?1", [a.vault], |r| r.get(0))?;
    if !shared {
        return Err(Error::Bad("a personal vault cannot be shared"));
    }
    let code = random_token();
    db.execute("DELETE FROM invites WHERE expires<?1", [now()])?;
    db.execute("INSERT INTO invites VALUES (?1,?2,?3,?4)", params![hash(&code), a.vault, r.role, now() + 7 * 86400])?;
    Ok(Json(json!({ "code": code })))
}

#[derive(Deserialize)]
pub struct Accept {
    #[serde(default)]
    label: String,
}
/// An invitation works once. Membership lets a person fetch the sealed vault; to read it, a member
/// still has to approve them (see `ask`).
pub async fn accept(State(app): Shared, caller: Caller, user: User, Path(code): Path<String>, Json(b): Json<Accept>) -> Result<Json<Value>> {
    app.limit(&caller, "invite", 20.0)?;
    let mut db = app.db.lock();
    let tx = db.transaction()?;
    let found: Option<(i64, String, String)> = tx
        .query_row("SELECT i.vault, i.role, v.name FROM invites i JOIN vaults v ON v.id=i.vault WHERE i.code=?1 AND i.expires>?2", params![hash(&code), now()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let (vault, role, name) = found.ok_or(Error::NotFound)?;
    let count: i64 = tx.query_row("SELECT count(*) FROM members WHERE vault=?1", [vault], |r| r.get(0))?;
    if count >= 200 {
        return Err(Error::Full);
    }
    let n = tx.execute("INSERT OR IGNORE INTO members VALUES (?1,?2,?3,?4,?5)", params![vault, user.account, &random_token()[..12], short(&b.label), role])?;
    if n > 0 {
        tx.execute("DELETE FROM invites WHERE code=?1", [hash(&code)])?;
    }
    let (role, member): (String, String) =
        tx.query_row("SELECT role, member FROM members WHERE vault=?1 AND account=?2", [vault, user.account], |r| Ok((r.get(0)?, r.get(1)?)))?;
    tx.commit()?;
    Ok(Json(json!({ "id": name, "role": role, "member": member })))
}

#[derive(Deserialize)]
pub struct Ask {
    body: String,
}
pub async fn ask(State(app): Shared, user: User, Path(name): Path<String>, Json(b): Json<Ask>) -> Result<Json<Value>> {
    let body = B64.decode(b.body).map_err(|_| Error::Bad("this request is not valid"))?;
    if body.len() > 4096 {
        return Err(Error::Bad("this request is too large"));
    }
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Viewer)?;
    let open: i64 = db.query_row("SELECT count(*) FROM requests WHERE vault=?1 AND account=?2", [a.vault, user.account], |r| r.get(0))?;
    if open >= 10 {
        db.execute("DELETE FROM requests WHERE id=(SELECT min(id) FROM requests WHERE vault=?1 AND account=?2)", [a.vault, user.account])?;
    }
    db.execute("INSERT INTO requests(vault,account,body,created) VALUES (?1,?2,?3,?4)", params![a.vault, user.account, body, now()])?;
    Ok(Json(json!({ "id": db.last_insert_rowid() })))
}
pub async fn requests(State(app): Shared, user: User, Path(name): Path<String>) -> Result<Json<Value>> {
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Editor)?;
    let mut q = db.prepare("SELECT r.id, m.label, r.body, r.created FROM requests r JOIN members m ON m.vault=r.vault AND m.account=r.account WHERE r.vault=?1 ORDER BY r.id")?;
    let rows = q.query_map([a.vault], |r| {
        Ok(json!({ "id": r.get::<_, i64>(0)?, "member": r.get::<_, String>(1)?, "body": B64.encode(r.get::<_, Vec<u8>>(2)?), "created": r.get::<_, i64>(3)? }))
    })?;
    Ok(Json(json!({ "requests": rows.collect::<Result<Vec<_>, _>>()? })))
}
pub async fn close_request(State(app): Shared, user: User, Path((name, id)): Path<(String, i64)>) -> Result<StatusCode> {
    let db = app.db.lock();
    let a = access(&db, &user, &name, Role::Viewer)?;
    let n = db.execute("DELETE FROM requests WHERE id=?1 AND vault=?2 AND (account=?3 OR ?4)", params![id, a.vault, user.account, a.role >= Role::Editor])?;
    if n == 0 { Err(Error::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}
