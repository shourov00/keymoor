use crate::Result;
use rusqlite::Connection;

/// Each entry runs once, in order. Never edit one that has shipped; append.
const MIGRATIONS: &[&str] = &["
CREATE TABLE kv(k TEXT PRIMARY KEY, v TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE vaults(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, role TEXT NOT NULL,
  sync_credentials INTEGER NOT NULL DEFAULT 1,
  sync_logs INTEGER NOT NULL DEFAULT 1,
  -- Keyring as last accepted by the server, with its unlocked keys.
  ring BLOB,
  -- Keyring seen on the server that this device cannot open yet.
  locked_ring BLOB,
  ring_tag BLOB,
  -- Changes to the keyring that the server has not accepted yet.
  ring_ops TEXT NOT NULL DEFAULT '[]',
  pending_ring BLOB,
  -- This device's own X25519 secret for the vault.
  device_secret BLOB,
  cursor BLOB
) WITHOUT ROWID;
CREATE TABLE items(
  vault_id TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE, id TEXT NOT NULL,
  kind TEXT NOT NULL, body BLOB NOT NULL, deleted INTEGER NOT NULL,
  -- Needs upload while synced_rev < rev.
  rev INTEGER NOT NULL, synced_rev INTEGER NOT NULL,
  tag BLOB,
  PRIMARY KEY(vault_id, id)
) WITHOUT ROWID;
CREATE INDEX items_kind ON items(kind, deleted);
CREATE INDEX items_dirty ON items(vault_id) WHERE synced_rev < rev;
-- Records to delete outright on the server (log chunks, old tombstones).
CREATE TABLE purges(vault_id TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE, id TEXT NOT NULL,
  PRIMARY KEY(vault_id, id)) WITHOUT ROWID;
-- Records sealed with a key this device has not received yet.
CREATE TABLE stash(vault_id TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE, id TEXT NOT NULL,
  blob BLOB NOT NULL, tag BLOB, PRIMARY KEY(vault_id, id)) WITHOUT ROWID;
CREATE TABLE recents(vault_id TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE, host_id TEXT NOT NULL,
  at INTEGER NOT NULL, PRIMARY KEY(vault_id, host_id)) WITHOUT ROWID;
CREATE TABLE history(host_id TEXT NOT NULL, command TEXT NOT NULL, at INTEGER NOT NULL, uses INTEGER NOT NULL,
  UNIQUE(host_id, command));
", "
-- What the server calls the item. Ids can be guessable, so it never sees them.
ALTER TABLE items ADD COLUMN remote TEXT;
CREATE INDEX items_remote ON items(vault_id, remote) WHERE remote IS NOT NULL;
-- From here on these hold the server's names.
DELETE FROM purges;
"];

pub fn migrate(conn: &Connection) -> Result<()> {
    let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
    if version > MIGRATIONS.len() {
        return Err(crate::StoreError::Invalid("the database was written by a newer version of the app"));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version={}; COMMIT;", i + 1))?;
    }
    Ok(())
}
