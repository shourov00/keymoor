use crate::{Db, Result, Store, StoreError};
use rusqlite::{params, OptionalExtension};
use vault_crypto::{open_record, seal_record, CryptoError, Keyring, PairingCode, RecordContext};
use vault_model::{Item, Kind, SECRET_FIELDS, SECRET_KINDS};

pub const KEYRING_RECORD: &str = "keyring";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    Off,
    /// Keys made here, waiting for the server to accept them.
    Creating,
    Active,
    /// Another device set the vault up; this one still needs the key.
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum RecordKind {
    Keyring,
    Item,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct OutRecord {
    /// The name for the server. It tells nothing about the content.
    pub id: String,
    pub kind: RecordKind,
    /// `None` deletes the record.
    pub blob: Option<Vec<u8>>,
    /// Transport bookkeeping saved by an earlier [`Store::mark_sent`] or [`Store::apply_remote`].
    pub tag: Option<Vec<u8>>,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum Applied {
    Merged(Option<Kind>),
    Unchanged,
    Locked,
    /// Kept aside until the matching key arrives.
    Waiting,
    /// Could not be authenticated and was ignored.
    Rejected,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Sealed<T> {
    id: String,
    item: T,
}

fn context<'a>(vault_id: &'a str, record_id: &'a str) -> RecordContext<'a> {
    RecordContext { vault_id, record_id }
}

impl Store {
    /// Records waiting to be sent, keyring first: records sealed with a new key are only produced
    /// once the server has the keyring that explains it.
    pub fn pending(&self, vault: &str, limit: usize) -> Result<Vec<OutRecord>> {
        let db = self.db.lock();
        let v = db.vault(vault)?.ok_or(StoreError::NotFound)?;
        let mut out = vec![];
        if let Some(ring) = db.pending_ring(vault)?.filter(|_| v.state != SyncState::Locked) {
            let tag = db.conn.query_row("SELECT ring_tag FROM vaults WHERE id=?1", [vault], |r| r.get(0))?;
            let k = ring.keyring();
            out.push(OutRecord {
                id: KEYRING_RECORD.into(),
                kind: RecordKind::Keyring,
                blob: Some(k.to_bytes()),
                tag,
                revision: k.revision as i64,
            });
        }
        let (Some(ring), SyncState::Active) = (db.ring(vault)?, v.state) else { return Ok(out) };
        // Items that must not leave the device are not waiting for anything. Changing that setting
        // marks them for upload again.
        if !v.sync_credentials || !v.sync_logs {
            for (id, item) in db.items_where(vault, "synced_rev<rev")? {
                if shareable(&v, item).is_none() {
                    db.conn.execute("UPDATE items SET synced_rev=rev WHERE vault_id=?1 AND id=?2", [vault, &id])?;
                }
            }
        }
        // A log that is still being written waits until it is complete.
        let mut q = db.conn.prepare_cached(
            "SELECT id, body, tag, rev FROM items WHERE vault_id=?1 AND synced_rev<rev
             AND substr(id,1,36) NOT IN (SELECT id FROM temp.running) ORDER BY kind='log_chunk', id LIMIT ?2",
        )?;
        let rows = q.query_map(params![vault, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?, r.get(2)?, r.get(3)?))
        })?;
        for row in rows {
            let (id, body, tag, revision) = row?;
            let item: Item = serde_json::from_slice(&body)?;
            let Some(item) = shareable(&v, item) else { continue };
            let name = ring.outside_name(&id).ok_or(StoreError::Locked)?;
            db.conn.execute("UPDATE items SET remote=?3 WHERE vault_id=?1 AND id=?2 AND remote IS NOT ?3", [vault, &id, &name])?;
            let sealed = serde_json::to_vec(&Sealed { id, item })?;
            let blob = seal_record(ring.current_key(), ring.epoch(), context(vault, &name), &sealed);
            out.push(OutRecord { id: name, kind: RecordKind::Item, blob: Some(blob), tag, revision });
        }
        let mut q = db.conn.prepare_cached("SELECT id FROM purges WHERE vault_id=?1 LIMIT ?2")?;
        for id in q.query_map(params![vault, limit as i64], |r| r.get::<_, String>(0))? {
            out.push(OutRecord { id: id?, kind: RecordKind::Item, blob: None, tag: None, revision: 0 });
        }
        Ok(out)
    }

    pub fn has_pending(&self, vault: &str) -> Result<bool> {
        Ok(!self.pending(vault, 1)?.is_empty())
    }

    pub fn mark_sent(&self, vault: &str, id: &str, revision: i64, tag: Option<&[u8]>) -> Result<()> {
        self.write(|db| {
            if id == KEYRING_RECORD {
                let ring = db.pending_ring(vault)?;
                db.conn.execute("UPDATE vaults SET ring_tag=?2 WHERE id=?1", params![vault, tag])?;
                if let Some(ring) = ring.filter(|r| r.keyring().revision as i64 == revision) {
                    db.accept_ring(vault, &ring)?;
                    db.set_pending_ring(vault, None, &[])?;
                }
                return Ok(());
            }
            // If it was edited again meanwhile, rev has moved on and it stays pending.
            db.conn.execute(
                "UPDATE items SET synced_rev=max(synced_rev,?3), tag=?4 WHERE vault_id=?1 AND remote=?2",
                params![vault, id, revision, tag],
            )?;
            db.conn.execute("DELETE FROM purges WHERE vault_id=?1 AND id=?2", [vault, id])?;
            Ok(())
        })
    }

    /// Takes in a record from the server: a normal change, or the server's copy after a conflict.
    /// Either way the result is merged and, if this device knew more, queued for upload.
    pub fn apply_remote(&self, vault: &str, id: &str, blob: &[u8], tag: Option<&[u8]>) -> Result<Applied> {
        self.write(|db| if id == KEYRING_RECORD { db.apply_keyring(vault, blob, tag) } else { db.apply_item(vault, id, blob, tag) })
    }

    pub fn has_seen(&self, vault: &str, id: &str, tag: &[u8]) -> Result<bool> {
        let sql = if id == KEYRING_RECORD {
            "SELECT count(*) FROM vaults WHERE id=?1 AND ring_tag=?3 AND ?2=?2"
        } else {
            "SELECT (SELECT count(*) FROM items WHERE vault_id=?1 AND remote=?2 AND tag=?3)
                  + (SELECT count(*) FROM stash WHERE vault_id=?1 AND id=?2 AND tag=?3)"
        };
        Ok(self.db.lock().conn.query_row(sql, params![vault, id, tag], |r| r.get::<_, i64>(0))? > 0)
    }

    /// Only housekeeping deletes records outright (user deletions are tombstones), so unsent local edits win.
    /// Returns the kind of what is gone here too.
    pub fn apply_remote_deletion(&self, vault: &str, id: &str) -> Result<Option<Kind>> {
        let known: bool = self.db.lock().conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE vault_id=?1 AND remote=?2 AND (tag IS NOT NULL OR synced_rev>=rev))
                 OR EXISTS(SELECT 1 FROM purges WHERE vault_id=?1 AND id=?2) OR EXISTS(SELECT 1 FROM stash WHERE vault_id=?1 AND id=?2)",
            [vault, id],
            |r| r.get(0),
        )?;
        if !known {
            return Ok(None);
        }
        self.write(|db| {
            let gone: Option<Vec<u8>> = db
                .conn
                .query_row("DELETE FROM items WHERE vault_id=?1 AND remote=?2 AND synced_rev>=rev RETURNING body", [vault, id], |r| r.get(0))
                .optional()?;
            db.conn.execute("UPDATE items SET tag=NULL WHERE vault_id=?1 AND remote=?2", [vault, id])?;
            db.conn.execute("DELETE FROM stash WHERE vault_id=?1 AND id=?2", [vault, id])?;
            db.conn.execute("DELETE FROM purges WHERE vault_id=?1 AND id=?2", [vault, id])?;
            Ok(gone.map(|b| serde_json::from_slice::<Item>(&b)).transpose()?.map(|i| i.kind))
        })
    }

    pub fn ring_tag(&self, vault: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.db.lock().conn.query_row("SELECT ring_tag FROM vaults WHERE id=?1", [vault], |r| r.get(0)).optional()?.flatten())
    }
    pub fn cursor(&self, vault: &str) -> Result<Option<Vec<u8>>> {
        let db = self.db.lock();
        Ok(db.conn.query_row("SELECT cursor FROM vaults WHERE id=?1", [vault], |r| r.get(0)).optional()?.flatten())
    }
    pub fn set_cursor(&self, vault: &str, cursor: Option<&[u8]>) -> Result<()> {
        self.db.lock().conn.execute("UPDATE vaults SET cursor=?2 WHERE id=?1", params![vault, cursor])?;
        Ok(())
    }

    /// The server lost its copy (encrypted data reset, or the user switched to another sync
    /// service): forget all transport state and upload everything again.
    pub fn reset_sync(&self, vault: &str) -> Result<()> {
        self.write(|db| {
            db.conn.execute("UPDATE vaults SET ring_tag=NULL, cursor=NULL WHERE id=?1", [vault])?;
            if let Some(ring) = db.newest_ring(vault)? {
                db.set_pending_ring(vault, Some(&ring), &[])?;
            }
            db.conn.execute("UPDATE items SET tag=NULL, remote=NULL WHERE vault_id=?1", [vault])?;
            db.conn.execute("DELETE FROM purges WHERE vault_id=?1", [vault])?;
            db.mark_all_dirty(vault)
        })
    }

    pub fn disable_sync(&self, vault: &str) -> Result<()> {
        self.write(|db| {
            db.conn.execute(
                "UPDATE vaults SET ring=NULL, locked_ring=NULL, ring_tag=NULL, pending_ring=NULL, ring_ops='[]',
                 device_secret=NULL, cursor=NULL WHERE id=?1",
                [vault],
            )?;
            db.conn.execute("UPDATE items SET tag=NULL, remote=NULL WHERE vault_id=?1", [vault])?;
            db.mark_all_dirty(vault)
        })
    }

    pub fn purge_tombstones(&self, vault: &str, before_ms: u64) -> Result<u32> {
        self.write(|db| {
            let mut n = 0;
            for (id, item) in db.items_where(vault, "deleted=1 AND synced_rev>=rev")? {
                if item.latest_stamp().0 < before_ms {
                    db.purge(vault, &id)?;
                    n += 1;
                }
            }
            Ok(n)
        })
    }
}

fn shareable(v: &crate::Vault, item: Item) -> Option<Item> {
    if !v.sync_logs && matches!(item.kind, Kind::SessionLog | Kind::LogChunk) {
        return None;
    }
    if v.sync_credentials || item.is_deleted() {
        return Some(item);
    }
    (!SECRET_KINDS.contains(&item.kind)).then(|| item.without(SECRET_FIELDS))
}

impl Db {
    fn apply_item(&mut self, vault: &str, name: &str, blob: &[u8], tag: Option<&[u8]>) -> Result<Applied> {
        let stash = |db: &Db| {
            db.conn.execute(
                "INSERT OR REPLACE INTO stash VALUES (?1,?2,?3,?4)",
                params![vault, name, blob, tag],
            )
        };
        let v = self.vault(vault)?.ok_or(StoreError::NotFound)?;
        let Some(ring) = self.ring(vault)? else {
            stash(self)?;
            return Ok(Applied::Locked);
        };
        let plain = match open_record(|e| ring.key(e), context(vault, name), blob) {
            Ok(p) => p,
            Err(CryptoError::MissingEpoch(_)) => {
                stash(self)?;
                return Ok(Applied::Waiting);
            }
            Err(_) => return Ok(Applied::Rejected),
        };
        let Ok(Sealed { id, item: remote }) = serde_json::from_slice::<Sealed<Item>>(&plain) else { return Ok(Applied::Rejected) };
        if ring.outside_name(&id).as_deref() != Some(name) {
            return Ok(Applied::Rejected);
        }
        let id = id.as_str();
        self.clock.observe(remote.latest_stamp());
        let local = self.item(vault, id)?;
        if local.as_ref().is_some_and(|l| l.kind != remote.kind) {
            return Ok(Applied::Rejected);
        }
        let mut merged = local.clone().unwrap_or_else(|| Item::new(remote.kind));
        merged.merge(&remote);
        // Anything the server does not have yet?
        let ahead = shareable(&v, merged.clone()).is_some_and(|m| {
            let mut server = remote.clone();
            server.merge(&m);
            server != remote
        });
        let changed = local.as_ref() != Some(&merged);
        if changed {
            self.save(vault, id, &merged, true)?;
        }
        self.conn.execute(
            "UPDATE items SET remote=?5, tag=?3, synced_rev=CASE WHEN ?4 THEN min(synced_rev, rev-1) ELSE rev END
             WHERE vault_id=?1 AND id=?2",
            params![vault, id, tag, ahead, name],
        )?;
        Ok(if changed { Applied::Merged(Some(merged.kind)) } else { Applied::Unchanged })
    }

    fn apply_keyring(&mut self, vault: &str, blob: &[u8], tag: Option<&[u8]>) -> Result<Applied> {
        let incoming = match Keyring::from_bytes(blob) {
            Ok(k) => k,
            Err(CryptoError::UnsupportedVersion) => return Err(CryptoError::UnsupportedVersion.into()),
            Err(_) => return Ok(Applied::Rejected),
        };
        let secret = self.device_secret(vault)?;
        let set_tag = |db: &Db| db.conn.execute("UPDATE vaults SET ring_tag=?2 WHERE id=?1", params![vault, tag]);

        if let (Some(ring), Some(secret)) = (self.ring(vault)?, &secret) {
            if *ring.keyring() == incoming {
                set_tag(self)?;
                return Ok(Applied::Unchanged);
            }
            // This device's own entry may still be on its way up; until then it opens the ring
            // through the keys it already has.
            return match ring.update(&incoming, secret).or_else(|e| match e {
                CryptoError::NotARecipient if incoming.epoch == ring.epoch() => ring.adopt_same_epoch(&incoming),
                e => Err(e),
            }) {
                Ok(newer) => {
                    set_tag(self)?;
                    self.accept_ring(vault, &newer)?;
                    self.rebase_ops(vault, newer)?;
                    Ok(Applied::Merged(None))
                }
                // Removed from the vault: keep what is already here, stop syncing until unlocked.
                Err(CryptoError::NotARecipient) => {
                    set_tag(self)?;
                    self.lock_vault(vault, blob)?;
                    Ok(Applied::Locked)
                }
                Err(_) => Ok(Applied::Rejected),
            };
        }
        // Made here; only the server's answer got lost.
        if let Some(own) = self.pending_ring(vault)?.filter(|r| *r.keyring() == incoming) {
            set_tag(self)?;
            self.accept_ring(vault, &own)?;
            self.set_pending_ring(vault, None, &[])?;
            return Ok(Applied::Merged(None));
        }
        // Someone else created the vault. If this device asked to join, it may now be approved.
        set_tag(self)?;
        if let (Some(secret), Some(code)) = (&secret, self.kv(&format!("pairing:{vault}"))?) {
            if let Ok(opened) = incoming.open_paired(secret, &PairingCode::parse(&code)?) {
                self.accept_ring(vault, &opened)?;
                self.conn.execute("DELETE FROM kv WHERE k=?1", [format!("pairing:{vault}")])?;
                return Ok(Applied::Merged(None));
            }
        }
        self.lock_vault(vault, blob)?;
        Ok(Applied::Locked)
    }

    fn lock_vault(&self, vault: &str, ring: &[u8]) -> Result<()> {
        self.conn.execute(
            "UPDATE vaults SET locked_ring=?2, ring=NULL, pending_ring=NULL, ring_ops='[]' WHERE id=?1",
            params![vault, ring],
        )?;
        Ok(())
    }

    pub(crate) fn retry_stash(&mut self, vault: &str) -> Result<()> {
        let rows: Vec<(String, Vec<u8>, Option<Vec<u8>>)> = {
            let mut q = self.conn.prepare("SELECT id, blob, tag FROM stash WHERE vault_id=?1")?;
            let r = q.query_map([vault], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            r.collect::<std::result::Result<_, _>>()?
        };
        self.conn.execute("DELETE FROM stash WHERE vault_id=?1", [vault])?;
        for (id, blob, tag) in rows {
            self.apply_item(vault, &id, &blob, tag.as_deref())?;
        }
        Ok(())
    }

    pub(crate) fn mark_all_dirty(&self, vault: &str) -> Result<()> {
        self.conn.execute("UPDATE items SET synced_rev=rev-1 WHERE vault_id=?1", [vault])?;
        Ok(())
    }

    pub(crate) fn purge(&self, vault: &str, id: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO purges SELECT vault_id, remote FROM items WHERE vault_id=?1 AND id=?2 AND remote IS NOT NULL",
            [vault, id],
        )?;
        self.conn.execute("DELETE FROM items WHERE vault_id=?1 AND id=?2", [vault, id])?;
        Ok(())
    }

    pub(crate) fn items_where(&self, vault: &str, condition: &str) -> Result<Vec<(String, Item)>> {
        let mut q = self.conn.prepare(&format!("SELECT id, body FROM items WHERE vault_id=?1 AND {condition}"))?;
        let rows = q.query_map([vault], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        rows.map(|r| {
            let (id, body) = r?;
            Ok((id, serde_json::from_slice(&body)?))
        })
        .collect()
    }
}
