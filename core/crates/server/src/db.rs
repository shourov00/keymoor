use rusqlite::Connection;

const SCHEMA: &str = "
CREATE TABLE accounts(id INTEGER PRIMARY KEY, created INTEGER NOT NULL);
CREATE TABLE logins(provider TEXT NOT NULL, subject TEXT NOT NULL,
  account INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE, refresh TEXT, client TEXT, PRIMARY KEY(provider, subject));
CREATE INDEX logins_account ON logins(account);
CREATE TABLE sessions(id INTEGER PRIMARY KEY, token TEXT NOT NULL UNIQUE,
  account INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE, device TEXT NOT NULL, created INTEGER NOT NULL, used INTEGER NOT NULL);
CREATE INDEX sessions_account ON sessions(account);

-- `name` is what the devices call it: every account may have its own 'personal'.
CREATE TABLE vaults(id INTEGER PRIMARY KEY, name TEXT NOT NULL, owner INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  shared INTEGER NOT NULL, seq INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX vaults_own ON vaults(owner, name) WHERE shared=0;
CREATE UNIQUE INDEX vaults_shared ON vaults(name) WHERE shared=1;
CREATE TABLE members(vault INTEGER NOT NULL REFERENCES vaults ON DELETE CASCADE,
  account INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE, member TEXT NOT NULL, label TEXT NOT NULL, role TEXT NOT NULL,
  PRIMARY KEY(vault, account));
CREATE INDEX members_account ON members(account);
CREATE TABLE records(vault INTEGER NOT NULL REFERENCES vaults ON DELETE CASCADE, id TEXT NOT NULL, version INTEGER NOT NULL, blob BLOB,
  PRIMARY KEY(vault, id)) WITHOUT ROWID;
CREATE INDEX records_version ON records(vault, version);
CREATE TABLE invites(code TEXT PRIMARY KEY, vault INTEGER NOT NULL REFERENCES vaults ON DELETE CASCADE, role TEXT NOT NULL, expires INTEGER NOT NULL);
CREATE TABLE requests(id INTEGER PRIMARY KEY, vault INTEGER NOT NULL REFERENCES vaults ON DELETE CASCADE,
  account INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE, body BLOB NOT NULL, created INTEGER NOT NULL);
CREATE INDEX requests_vault ON requests(vault);

CREATE TABLE handles(handle TEXT PRIMARY KEY, account INTEGER NOT NULL UNIQUE REFERENCES accounts ON DELETE CASCADE, ca TEXT);
CREATE TABLE public_keys(id INTEGER PRIMARY KEY, account INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  line TEXT NOT NULL, label TEXT NOT NULL, certificate TEXT, created INTEGER NOT NULL, UNIQUE(account, line));
";

pub fn open(path: &str) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000; PRAGMA secure_delete=ON;")?;
    if db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 0 {
        db.execute_batch(&format!("BEGIN; {SCHEMA} PRAGMA user_version=1; COMMIT;"))?;
    }
    Ok(db)
}
