//! The app reads and writes only this database, so it works offline. Sync transports are dumb: they move
//! opaque records from [`Store::pending`] and hand what they receive to [`Store::apply_remote`].

mod copy;
mod logs;
mod schema;
mod sync;
mod vaults;

pub use logs::{strip_escapes, LogWriter};
pub use sync::{Applied, OutRecord, RecordKind, SyncState, KEYRING_RECORD};
pub use vaults::{AccessRequest, EnableSync, RingEntry, Role, Vault, VaultKind};

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();

use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};
use std::path::Path;
use vault_model::{Clock, Item, Kind, Stamp};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("the database key is wrong or the file is damaged")]
    WrongKey,
    #[error("{0}")]
    Crypto(#[from] vault_crypto::CryptoError),
    #[error("stored data could not be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not found")]
    NotFound,
    #[error("you can view this vault but not change it")]
    ReadOnly,
    #[error("the vault is locked: unlock it with another device, the recovery key or the passphrase")]
    Locked,
    #[error("{0}")]
    Invalid(&'static str),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry<T> {
    pub vault_id: String,
    pub id: String,
    pub value: T,
}

pub struct Store {
    db: Mutex<Db>,
}

pub(crate) struct Db {
    conn: Connection,
    clock: Clock,
    device_id: String,
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Store {
    /// Opens (or creates) the database. `key` is 32 random bytes kept in the device Keychain.
    pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self> {
        Self::init(Connection::open(path)?, key)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, &[7; 32])
    }

    /// The whole database in one piece, not encrypted: for a browser, where there are no files. The
    /// caller encrypts it before storing it.
    pub fn snapshot(&self) -> Result<zeroize::Zeroizing<Vec<u8>>> {
        let mut db = self.db.lock();
        let data = db.conn.serialize(rusqlite::MAIN_DB)?;
        Ok(zeroize::Zeroizing::new(data.to_vec()))
    }
    pub fn revision(&self) -> u64 {
        self.db.lock().conn.total_changes()
    }
    pub fn from_snapshot(data: &[u8]) -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        conn.deserialize_read_exact(rusqlite::MAIN_DB, data, data.len(), false)?;
        Self::init(conn, &[7; 32])
    }

    fn init(conn: Connection, key: &[u8; 32]) -> Result<Self> {
        let pragma = zeroize::Zeroizing::new(format!("PRAGMA key = \"x'{}'\";", hex::encode(key)));
        conn.execute_batch(&pragma)?;
        // The key is only checked when the first page is read.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
            .map_err(|_| StoreError::WrongKey)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;",
        )?;
        schema::migrate(&conn)?;
        // Logs that are being written by this process.
        conn.execute_batch("PRAGMA temp_store=MEMORY; CREATE TEMP TABLE running(id TEXT PRIMARY KEY) WITHOUT ROWID;")?;
        let mut db = Db { conn, clock: Clock::new(0, Stamp::default()), device_id: String::new() };
        db.device_id = match db.kv("device_id")? {
            Some(id) => id,
            None => {
                let id = new_id();
                db.set_kv("device_id", &id)?;
                id
            }
        };
        let last = db.kv("clock")?.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default();
        let node = db.device_id.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        db.clock = Clock::new(node, last);
        Ok(Self { db: Mutex::new(db) })
    }

    pub fn device_id(&self) -> String {
        self.db.lock().device_id.clone()
    }

    /// Creates or updates an item. Only changed fields are recorded as changed.
    pub fn put<T: Serialize>(&self, vault: &str, kind: Kind, id: &str, value: &T) -> Result<()> {
        let Value::Object(map) = serde_json::to_value(value)? else {
            return Err(StoreError::Invalid("items are objects"));
        };
        self.put_values(vault, kind, id, map)
    }

    pub fn put_values(&self, vault: &str, kind: Kind, id: &str, values: Map<String, Value>) -> Result<()> {
        self.write(|db| db.put(vault, kind, id, values))
    }

    pub fn put_many(&self, vault: &str, items: Vec<(Kind, String, Map<String, Value>)>) -> Result<()> {
        self.write(|db| items.into_iter().try_for_each(|(k, id, v)| db.put(vault, k, &id, v)))
    }

    pub fn get<T: DeserializeOwned>(&self, vault: &str, id: &str) -> Result<Option<T>> {
        let item = self.db.lock().item(vault, id)?;
        item.filter(|i| !i.is_deleted()).map(|i| from_values(i.values())).transpose()
    }

    pub fn kind_of(&self, vault: &str, id: &str) -> Result<Option<Kind>> {
        Ok(self.db.lock().item(vault, id)?.map(|i| i.kind))
    }

    pub fn find<T: DeserializeOwned>(&self, kind: Kind, id: &str) -> Result<Option<Entry<T>>> {
        let db = self.db.lock();
        let mut q = db.conn.prepare_cached(
            "SELECT vault_id, body FROM items WHERE id=?1 AND kind=?2 AND deleted=0 ORDER BY vault_id LIMIT 1",
        )?;
        let row = q
            .query_row(params![id, kind_name(kind)], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))
            .optional()?;
        row.map(|(vault_id, body)| {
            let item: Item = serde_json::from_slice(&body)?;
            Ok(Entry { vault_id, id: id.into(), value: from_values(item.values())? })
        })
        .transpose()
    }

    /// All items of a kind, in one vault or (`None`) in every vault.
    pub fn list<T: DeserializeOwned>(&self, vault: Option<&str>, kind: Kind) -> Result<Vec<Entry<T>>> {
        let db = self.db.lock();
        let mut q = db.conn.prepare_cached(
            "SELECT vault_id, id, body FROM items WHERE kind=?1 AND deleted=0 AND (?2 IS NULL OR vault_id=?2) ORDER BY id",
        )?;
        let rows = q.query_map(params![kind_name(kind), vault], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?))
        })?;
        rows.map(|r| {
            let (vault_id, id, body) = r?;
            let item: Item = serde_json::from_slice(&body)?;
            Ok(Entry { vault_id, id, value: from_values(item.values())? })
        })
        .collect()
    }

    pub fn delete(&self, vault: &str, id: &str) -> Result<()> {
        self.write(|db| db.delete(vault, id))
    }

    pub fn local_setting(&self, key: &str) -> Result<Option<String>> {
        self.db.lock().kv(&format!("app:{key}"))
    }
    pub fn set_local_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.lock().set_kv(&format!("app:{key}"), value)
    }

    pub fn note_connection(&self, vault: &str, host_id: &str, at: i64) -> Result<()> {
        self.db.lock().conn.execute(
            "INSERT INTO recents VALUES (?1,?2,?3) ON CONFLICT(vault_id,host_id) DO UPDATE SET at=?3",
            params![vault, host_id, at],
        )?;
        Ok(())
    }
    /// `(vault, host, unix seconds)`, most recent first.
    pub fn recent_connections(&self, limit: u32) -> Result<Vec<(String, String, i64)>> {
        let db = self.db.lock();
        let mut q = db.conn.prepare_cached(
            "SELECT r.vault_id, r.host_id, r.at FROM recents r JOIN items i ON i.vault_id=r.vault_id AND i.id=r.host_id
             WHERE i.deleted=0 ORDER BY r.at DESC LIMIT ?1",
        )?;
        let rows = q.query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn add_command(&self, host_id: &str, command: &str, at: i64) -> Result<()> {
        let command = command.trim();
        // A leading space is the shell convention for "keep this out of history".
        if command.is_empty() || command.len() > 4096 {
            return Ok(());
        }
        let db = self.db.lock();
        db.conn.execute(
            "INSERT INTO history(host_id, command, at, uses) VALUES (?1,?2,?3,1)
             ON CONFLICT(host_id, command) DO UPDATE SET at=max(at,?3), uses=uses+1",
            params![host_id, command, at],
        )?;
        db.conn.execute(
            "DELETE FROM history WHERE host_id=?1 AND rowid NOT IN
             (SELECT rowid FROM history WHERE host_id=?1 ORDER BY at DESC LIMIT 5000)",
            [host_id],
        )?;
        Ok(())
    }
    /// Adds what a shell remembered, with times. Returns how many were not known.
    pub fn import_commands(&self, host_id: &str, commands: &[(String, i64)]) -> Result<u32> {
        let mut new = 0;
        self.write(|db| {
            let mut q = db.conn.prepare_cached("INSERT OR IGNORE INTO history(host_id, command, at, uses) VALUES (?1,?2,?3,1)")?;
            for (command, at) in commands {
                let command = command.trim();
                if !command.is_empty() && command.len() <= 4096 {
                    new += q.execute(params![host_id, command, at])? as u32;
                }
            }
            Ok(())
        })?;
        Ok(new)
    }
    /// Commands run on a host, best match first. An empty query returns the latest.
    pub fn search_commands(&self, host_id: Option<&str>, query: &str, limit: u32) -> Result<Vec<String>> {
        let db = self.db.lock();
        let mut q = db.conn.prepare_cached(
            "SELECT command, instr(lower(command), lower(?2)) AS pos, max(at) AS last FROM history
             WHERE (?1 IS NULL OR host_id=?1) AND (?2='' OR instr(lower(command), lower(?2))>0)
             GROUP BY command ORDER BY pos<>1 AND ?2<>'', last DESC LIMIT ?3",
        )?;
        let rows = q.query_map(params![host_id, query, limit], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    /// `(command, uses, last used)` for a host, latest first.
    pub fn command_history(&self, host_id: &str, limit: u32) -> Result<Vec<(String, u32, i64)>> {
        let db = self.db.lock();
        let mut q = db.conn.prepare_cached("SELECT command, uses, at FROM history WHERE host_id=?1 ORDER BY at DESC LIMIT ?2")?;
        let rows = q.query_map(params![host_id, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn clear_commands(&self, host_id: Option<&str>) -> Result<()> {
        self.db.lock().conn.execute("DELETE FROM history WHERE ?1 IS NULL OR host_id=?1", [host_id])?;
        Ok(())
    }

    /// Runs `f` in a transaction and persists the clock, so stamps stay unique across restarts.
    fn write<R>(&self, f: impl FnOnce(&mut Db) -> Result<R>) -> Result<R> {
        let mut db = self.db.lock();
        db.conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = f(&mut db).and_then(|r| {
            let clock = serde_json::to_string(&db.clock.last())?;
            db.set_kv("clock", &clock)?;
            Ok(r)
        });
        db.conn.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        result
    }
}

pub(crate) fn from_values<T: DeserializeOwned>(m: Map<String, Value>) -> Result<T> {
    Ok(serde_json::from_value(Value::Object(m))?)
}

pub(crate) fn kind_name(k: Kind) -> String {
    match serde_json::to_value(k) {
        Ok(Value::String(s)) => s,
        _ => unreachable!("kinds serialize as strings"),
    }
}

impl Db {
    fn kv(&self, k: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT v FROM kv WHERE k=?1", [k], |r| r.get(0)).optional()?)
    }
    fn set_kv(&self, k: &str, v: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO kv VALUES (?1,?2)", [k, v])?;
        Ok(())
    }

    fn item(&self, vault: &str, id: &str) -> Result<Option<Item>> {
        let body: Option<Vec<u8>> = self
            .conn
            .prepare_cached("SELECT body FROM items WHERE vault_id=?1 AND id=?2")?
            .query_row([vault, id], |r| r.get(0))
            .optional()?;
        Ok(body.map(|b| serde_json::from_slice(&b)).transpose()?)
    }

    /// Writes an item; `dirty` marks it for upload.
    fn save(&self, vault: &str, id: &str, item: &Item, dirty: bool) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO items(vault_id,id,kind,body,deleted,rev,synced_rev) VALUES (?1,?2,?3,?4,?5,1,?6)
                 ON CONFLICT(vault_id,id) DO UPDATE SET kind=?3, body=?4, deleted=?5, rev=rev+1,
                 synced_rev=CASE WHEN ?6=1 AND synced_rev=rev THEN rev+1 ELSE synced_rev END",
            )?
            .execute(params![
                vault,
                id,
                kind_name(item.kind),
                serde_json::to_vec(item)?,
                item.is_deleted(),
                !dirty as i64
            ])?;
        Ok(())
    }

    fn put(&mut self, vault: &str, kind: Kind, id: &str, values: Map<String, Value>) -> Result<()> {
        self.require_writable(vault)?;
        let mut item = self.item(vault, id)?.unwrap_or_else(|| Item::new(kind));
        if item.kind != kind {
            return Err(StoreError::Invalid("an item cannot change its kind"));
        }
        if item.edit(values, &mut self.clock) {
            self.save(vault, id, &item, true)?;
        }
        Ok(())
    }

    fn delete(&mut self, vault: &str, id: &str) -> Result<()> {
        self.require_writable(vault)?;
        let Some(mut item) = self.item(vault, id)? else { return Ok(()) };
        if item.kind == Kind::SessionLog {
            self.purge_log_chunks(vault, id)?;
        }
        item.delete(&mut self.clock);
        self.save(vault, id, &item, true)
    }

    fn require_writable(&self, vault: &str) -> Result<()> {
        match self.vault(vault)? {
            Some(v) if v.role == Role::Viewer => Err(StoreError::ReadOnly),
            Some(_) => Ok(()),
            None => Err(StoreError::NotFound),
        }
    }
}
