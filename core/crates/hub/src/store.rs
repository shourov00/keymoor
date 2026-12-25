use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

/// Each step runs once, in order. Never change one that was released; add another.
const STEPS: &[&str] = &["
    CREATE TABLE sessions (
        id TEXT PRIMARY KEY,
        token BLOB NOT NULL UNIQUE,
        label TEXT NOT NULL,
        created INTEGER NOT NULL,
        seen INTEGER NOT NULL
    ) STRICT;
", "
    CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
", "
    CREATE TABLE monitors (id INTEGER PRIMARY KEY AUTOINCREMENT, config TEXT NOT NULL, token TEXT UNIQUE) STRICT;
    -- state: 0 down, 1 up, 2 not sure yet
    CREATE TABLE checks (
        monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        at INTEGER NOT NULL, state INTEGER NOT NULL, ms REAL,
        PRIMARY KEY (monitor, at)
    ) STRICT, WITHOUT ROWID;
    -- ms: the sum of those that were timed
    CREATE TABLE hours (
        monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        at INTEGER NOT NULL, up INTEGER NOT NULL, down INTEGER NOT NULL, ms REAL NOT NULL, timed INTEGER NOT NULL, slowest REAL NOT NULL,
        PRIMARY KEY (monitor, at)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE numbers (
        monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        at INTEGER NOT NULL, cpu REAL NOT NULL, memory REAL NOT NULL, disk REAL NOT NULL, load REAL NOT NULL, received REAL NOT NULL, sent REAL NOT NULL,
        PRIMARY KEY (monitor, at)
    ) STRICT, WITHOUT ROWID;
    -- Sums of n numbers, except for the tops and the disk
    CREATE TABLE number_hours (
        monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        at INTEGER NOT NULL, n INTEGER NOT NULL, cpu REAL NOT NULL, cpu_top REAL NOT NULL, memory REAL NOT NULL, memory_top REAL NOT NULL,
        disk REAL NOT NULL, load REAL NOT NULL, received REAL NOT NULL, sent REAL NOT NULL,
        PRIMARY KEY (monitor, at)
    ) STRICT, WITHOUT ROWID;
    -- told: when people last heard about it
    CREATE TABLE incidents (
        id INTEGER PRIMARY KEY, monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        kind TEXT NOT NULL, reason TEXT NOT NULL, began INTEGER NOT NULL, ended INTEGER, told INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX incidents_of ON incidents (monitor, began);
    CREATE TABLE channels (id INTEGER PRIMARY KEY AUTOINCREMENT, config TEXT NOT NULL, problem TEXT) STRICT;
", "
    -- facts: what a server last said about how it is locked
    CREATE TABLE security (monitor INTEGER PRIMARY KEY REFERENCES monitors ON DELETE CASCADE, at INTEGER NOT NULL, facts TEXT NOT NULL) STRICT;
    CREATE TABLE events (
        id INTEGER PRIMARY KEY, monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        at INTEGER NOT NULL, level TEXT NOT NULL, title TEXT NOT NULL, text TEXT NOT NULL
    ) STRICT;
    CREATE INDEX events_of ON events (monitor, at);
    -- who: name and address of somebody who logged in
    CREATE TABLE logins (
        monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        who TEXT NOT NULL, first INTEGER NOT NULL, last INTEGER NOT NULL, times INTEGER NOT NULL,
        PRIMARY KEY (monitor, who)
    ) STRICT, WITHOUT ROWID;
    -- Wrong tries to log in, by the hour
    CREATE TABLE failed_logins (
        monitor INTEGER NOT NULL REFERENCES monitors ON DELETE CASCADE,
        at INTEGER NOT NULL, n INTEGER NOT NULL,
        PRIMARY KEY (monitor, at)
    ) STRICT, WITHOUT ROWID;
"];

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let mut c = Connection::open(path)?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
    let done: usize = c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
    for (i, step) in STEPS.iter().enumerate().skip(done) {
        let t = c.transaction()?;
        t.execute_batch(step)?;
        t.pragma_update(None, "user_version", i as i64 + 1)?;
        t.commit()?;
    }
    Ok(c)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub fn setting(db: &Connection, name: &str) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT value FROM settings WHERE name = ?", [name], |r| r.get(0)).optional()
}
pub fn set_setting(db: &Connection, name: &str, value: &str) -> rusqlite::Result<()> {
    db.execute("INSERT INTO settings VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = ?2", [name, value]).map(|_| ())
}
