use crate::sync::SyncState;
use crate::{Db, Result, Store, StoreError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use vault_crypto::{
    CryptoError, JoinRequest, Keyring, OpenedKeyring, PairingCode, PassphraseParams, RecipientKind,
    RecipientSecret, RecoveryKey,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultKind {
    /// Never leaves this device.
    Local,
    /// Syncs between the user's own devices.
    Personal,
    Shared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[cfg_attr(feature = "ffi", uniffi(name = "VaultRole"))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Editor,
    Viewer,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct Vault {
    pub id: String,
    pub name: String,
    pub kind: VaultKind,
    pub role: Role,
    /// Off: usernames, passwords, keys and identities stay on this device.
    pub sync_credentials: bool,
    pub sync_logs: bool,
    pub state: SyncState,
}

/// Secrets handed over once, when sync is switched on.
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ffi", uniffi(name = "SyncSecrets"))]
#[derive(serde::Serialize)]
pub struct EnableSync {
    /// To store in iCloud Keychain.
    pub keychain_secret: Vec<u8>,
    /// To show to the user and never store.
    pub recovery_key: String,
}

#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct AccessRequest {
    pub record: Vec<u8>,
    pub code: String,
    /// For shared vaults: to store in iCloud Keychain, so the user's other devices get in too.
    pub credential: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RingEntry {
    pub id: String,
    pub label: String,
    pub kind: RecipientKind,
    pub is_this_device: bool,
}

/// A keyring change. Kept until the server accepts it, and re-applied if someone else got there
/// first.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum RingOp {
    AddSecret { kind: RecipientKind, label: String, secret: [u8; 32] },
    Approve { request: Vec<u8>, code: String },
    Remove { id: String },
}

pub(crate) fn apply_op(ring: &mut OpenedKeyring, op: &RingOp) -> std::result::Result<(), CryptoError> {
    match op {
        RingOp::AddSecret { kind, label, secret } => {
            ring.add_with_secret(kind.clone(), label, &RecipientSecret::from_bytes(*secret))
        }
        RingOp::Approve { request, code } => ring.approve(&JoinRequest::from_bytes(request)?, &PairingCode::parse(code)?),
        RingOp::Remove { id } => ring.remove(id),
    }
}

impl Store {
    pub fn create_vault(&self, id: &str, name: &str, kind: VaultKind, role: Role) -> Result<()> {
        self.db.lock().conn.execute(
            "INSERT INTO vaults(id,name,kind,role) VALUES (?1,?2,?3,?4)",
            params![id, name, kind_str(kind), role_str(role)],
        )?;
        Ok(())
    }

    pub fn vaults(&self) -> Result<Vec<Vault>> {
        let db = self.db.lock();
        let mut q = db.conn.prepare("SELECT id FROM vaults ORDER BY kind<>'personal', kind<>'local', name")?;
        let ids = q.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        ids.iter().map(|id| db.vault(id)?.ok_or(StoreError::NotFound)).collect()
    }

    pub fn vault(&self, id: &str) -> Result<Vault> {
        self.db.lock().vault(id)?.ok_or(StoreError::NotFound)
    }

    pub fn update_vault(&self, id: &str, name: &str, sync_credentials: bool, sync_logs: bool) -> Result<()> {
        self.write(|db| {
            let before = db.vault(id)?.ok_or(StoreError::NotFound)?;
            db.conn.execute(
                "UPDATE vaults SET name=?2, sync_credentials=?3, sync_logs=?4 WHERE id=?1",
                params![id, name, sync_credentials, sync_logs],
            )?;
            if (sync_credentials, sync_logs) != (before.sync_credentials, before.sync_logs) {
                // What gets uploaded has changed, so upload again.
                db.mark_all_dirty(id)?;
            }
            Ok(())
        })
    }

    pub fn set_role(&self, id: &str, role: Role) -> Result<()> {
        self.db.lock().conn.execute("UPDATE vaults SET role=?2 WHERE id=?1", params![id, role_str(role)])?;
        Ok(())
    }

    pub fn delete_vault(&self, id: &str) -> Result<()> {
        self.db.lock().conn.execute("DELETE FROM vaults WHERE id=?1", [id])?;
        Ok(())
    }

    /// If another device already set the vault up, this one's keys are dropped and it becomes
    /// [`SyncState::Locked`] until unlocked with the other's.
    pub fn enable_sync(&self, vault: &str, device_label: &str) -> Result<EnableSync> {
        let keychain = RecipientSecret::generate();
        let recovery_key = self.enable(vault, device_label, Some(&keychain))?;
        Ok(EnableSync { keychain_secret: keychain.to_bytes().to_vec(), recovery_key })
    }
    /// The same where there is no iCloud Keychain. Returns the recovery key.
    pub fn enable_sync_without_keychain(&self, vault: &str, device_label: &str) -> Result<String> {
        self.enable(vault, device_label, None)
    }
    fn enable(&self, vault: &str, device_label: &str, keychain: Option<&RecipientSecret>) -> Result<String> {
        self.write(|db| {
            let state = db.vault(vault)?.ok_or(StoreError::NotFound)?.state;
            if state != SyncState::Off {
                return Err(StoreError::Invalid("sync is already set up"));
            }
            let recovery = RecoveryKey::generate();
            let device = RecipientSecret::generate();
            let mut ring = Keyring::create(vault, RecipientKind::Recovery, "Recovery key", &recovery.secret());
            if let Some(k) = keychain {
                ring.add_with_secret(RecipientKind::Keychain, "iCloud Keychain", k)?;
            }
            let me = RecipientKind::Device { device_id: db.device_id.clone() };
            ring.add_with_secret(me, device_label, &device)?;
            db.conn.execute(
                "UPDATE vaults SET pending_ring=?2, device_secret=?3 WHERE id=?1",
                params![vault, &*ring.to_local_bytes(), &device.to_bytes()[..]],
            )?;
            Ok(recovery.to_text())
        })
    }

    pub fn unlock_with_keychain(&self, vault: &str, secret: &[u8], device_label: &str) -> Result<()> {
        let secret = RecipientSecret::from_slice(secret)?;
        self.unlock(vault, device_label, |ring| ring.open(&secret))
    }

    pub fn unlock_with_recovery_key(&self, vault: &str, text: &str, device_label: &str) -> Result<()> {
        let key = RecoveryKey::parse(text)?;
        self.unlock(vault, device_label, |ring| ring.open(&key.secret()))
    }

    pub fn unlock_with_passphrase(&self, vault: &str, passphrase: &str, device_label: &str) -> Result<()> {
        self.unlock(vault, device_label, |ring| {
            let params = ring.passphrase_params().ok_or(CryptoError::NotARecipient)?;
            ring.open(&RecipientSecret::from_passphrase(passphrase, &params)?)
        })
    }

    fn unlock(
        &self,
        vault: &str,
        device_label: &str,
        open: impl FnOnce(&Keyring) -> vault_crypto::Result<OpenedKeyring>,
    ) -> Result<()> {
        self.write(|db| {
            let ring = db.locked_ring(vault)?.ok_or(StoreError::Invalid("the vault is not locked"))?;
            let opened = open(&ring)?;
            let device = RecipientSecret::generate();
            db.accept_ring(vault, &opened)?;
            db.conn.execute(
                "UPDATE vaults SET device_secret=?2 WHERE id=?1",
                params![vault, &device.to_bytes()[..]],
            )?;
            let kind = RecipientKind::Device { device_id: db.device_id.clone() };
            db.push_op(vault, RingOp::AddSecret { kind, label: device_label.into(), secret: *device.to_bytes() })
        })
    }

    /// Starts "approve from another device". Returns the record to publish and the code to show.
    /// `member_id` is set when asking to join somebody else's shared vault.
    pub fn request_access(&self, vault: &str, device_label: &str, member_id: Option<&str>) -> Result<AccessRequest> {
        self.write(|db| {
            let code = PairingCode::generate();
            let device = RecipientSecret::generate();
            let kind = match member_id {
                Some(m) => RecipientKind::Member { member_id: m.into() },
                None => RecipientKind::Device { device_id: db.device_id.clone() },
            };
            let request = JoinRequest::new(vault, kind, device_label, device.public(), &code);
            db.conn.execute(
                "UPDATE vaults SET device_secret=?2 WHERE id=?1",
                params![vault, &device.to_bytes()[..]],
            )?;
            db.set_kv(&format!("pairing:{vault}"), &code.to_text())?;
            let mut credential = device.to_bytes().to_vec();
            credential.extend(code.to_text().bytes());
            Ok(AccessRequest { record: request.to_bytes(), code: code.to_text(), credential })
        })
    }

    /// Lets the user's other devices open a shared vault that one of them was admitted to.
    /// Call before the vault's keyring arrives, or pass the locked vault.
    pub fn use_member_credential(&self, vault: &str, credential: &[u8]) -> Result<()> {
        let (secret, code) = credential.split_at_checked(32).ok_or(StoreError::Invalid("credential"))?;
        let code = PairingCode::parse(std::str::from_utf8(code).map_err(|_| StoreError::Invalid("credential"))?)?;
        self.write(|db| {
            db.conn.execute("UPDATE vaults SET device_secret=?2 WHERE id=?1", params![vault, secret])?;
            db.set_kv(&format!("pairing:{vault}"), &code.to_text())?;
            if let Some(ring) = db.locked_ring(vault)? {
                let opened = ring.open_paired(&RecipientSecret::from_slice(secret)?, &code)?;
                db.accept_ring(vault, &opened)?;
            }
            Ok(())
        })
    }

    pub fn describe_request(request: &[u8]) -> Result<String> {
        Ok(JoinRequest::from_bytes(request)?.label)
    }

    pub fn approve_access(&self, vault: &str, request: &[u8], code: &str) -> Result<()> {
        self.ring_op(vault, RingOp::Approve { request: request.to_vec(), code: code.into() })
    }

    pub fn set_passphrase(&self, vault: &str, passphrase: &str) -> Result<()> {
        if passphrase.chars().count() < 10 {
            return Err(StoreError::Invalid("use a passphrase of at least 10 characters"));
        }
        let p = PassphraseParams::recommended();
        let secret = *RecipientSecret::from_passphrase(passphrase, &p)?.to_bytes();
        self.ring_op(vault, RingOp::AddSecret { kind: RecipientKind::Passphrase(p), label: "Passphrase".into(), secret })
    }

    /// Replaces the recovery key; the old one stops working for data written from now on.
    pub fn new_recovery_key(&self, vault: &str) -> Result<String> {
        let key = RecoveryKey::generate();
        let secret = *key.secret().to_bytes();
        self.ring_op(vault, RingOp::AddSecret { kind: RecipientKind::Recovery, label: "Recovery key".into(), secret })?;
        Ok(key.to_text())
    }

    /// Stores a fresh iCloud Keychain secret (after the user reset iCloud Keychain, or on a device
    /// that joined another way).
    pub fn new_keychain_secret(&self, vault: &str) -> Result<Vec<u8>> {
        let s = RecipientSecret::generate();
        self.ring_op(vault, RingOp::AddSecret {
            kind: RecipientKind::Keychain,
            label: "iCloud Keychain".into(),
            secret: *s.to_bytes(),
        })?;
        Ok(s.to_bytes().to_vec())
    }

    /// Also changes the vault key. A lost device knew the Keychain secret, so for devices that is replaced
    /// too and the new one is returned for storing in iCloud Keychain.
    pub fn revoke(&self, vault: &str, entry_id: &str) -> Result<Option<Vec<u8>>> {
        let all = self.ring_entries(vault)?;
        let entry = all.iter().find(|e| e.id == entry_id).ok_or(StoreError::NotFound)?;
        if entry.is_this_device {
            return Err(StoreError::Invalid("this device cannot revoke itself"));
        }
        let keychain = match entry.kind {
            RecipientKind::Device { .. } if all.iter().any(|e| e.kind == RecipientKind::Keychain) => Some(self.new_keychain_secret(vault)?),
            _ => None,
        };
        self.ring_op(vault, RingOp::Remove { id: entry_id.into() })?;
        Ok(keychain)
    }

    pub fn ring_entries(&self, vault: &str) -> Result<Vec<RingEntry>> {
        let db = self.db.lock();
        let Some(ring) = db.newest_ring(vault)? else { return Ok(vec![]) };
        Ok(ring
            .keyring()
            .recipients()
            .iter()
            .map(|r| RingEntry {
                id: r.id.clone(),
                label: r.label.clone(),
                is_this_device: r.kind == RecipientKind::Device { device_id: db.device_id.clone() },
                kind: r.kind.clone(),
            })
            .collect())
    }

    fn ring_op(&self, vault: &str, op: RingOp) -> Result<()> {
        self.write(|db| {
            db.require_writable(vault)?;
            db.push_op(vault, op)
        })
    }
}

impl Db {
    pub(crate) fn vault(&self, id: &str) -> Result<Option<Vault>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT name, kind, role, sync_credentials, sync_logs, ring IS NOT NULL, locked_ring IS NOT NULL,
                 pending_ring IS NOT NULL FROM vaults WHERE id=?1",
            )?
            .query_row([id], |r| {
                let (kind, role): (String, String) = (r.get(1)?, r.get(2)?);
                Ok(Vault {
                    id: id.into(),
                    name: r.get(0)?,
                    kind: match &*kind {
                        "personal" => VaultKind::Personal,
                        "shared" => VaultKind::Shared,
                        _ => VaultKind::Local,
                    },
                    role: match &*role {
                        "owner" => Role::Owner,
                        "editor" => Role::Editor,
                        _ => Role::Viewer,
                    },
                    sync_credentials: r.get(3)?,
                    sync_logs: r.get(4)?,
                    state: match (r.get(5)?, r.get(6)?, r.get(7)?) {
                        (_, true, _) => SyncState::Locked,
                        (true, _, _) => SyncState::Active,
                        (_, _, true) => SyncState::Creating,
                        _ => SyncState::Off,
                    },
                })
            })
            .optional()?)
    }

    fn blob(&self, vault: &str, column: &str) -> Result<Option<Vec<u8>>> {
        let sql = format!("SELECT {column} FROM vaults WHERE id=?1");
        Ok(self.conn.prepare_cached(&sql)?.query_row([vault], |r| r.get(0)).optional()?.flatten())
    }

    pub(crate) fn ring(&self, vault: &str) -> Result<Option<OpenedKeyring>> {
        Ok(self.blob(vault, "ring")?.map(|b| OpenedKeyring::from_local_bytes(&b)).transpose()?)
    }
    pub(crate) fn pending_ring(&self, vault: &str) -> Result<Option<OpenedKeyring>> {
        Ok(self.blob(vault, "pending_ring")?.map(|b| OpenedKeyring::from_local_bytes(&b)).transpose()?)
    }
    pub(crate) fn newest_ring(&self, vault: &str) -> Result<Option<OpenedKeyring>> {
        Ok(match self.pending_ring(vault)? {
            Some(r) => Some(r),
            None => self.ring(vault)?,
        })
    }
    pub(crate) fn locked_ring(&self, vault: &str) -> Result<Option<Keyring>> {
        Ok(self.blob(vault, "locked_ring")?.map(|b| Keyring::from_bytes(&b)).transpose()?)
    }
    pub(crate) fn device_secret(&self, vault: &str) -> Result<Option<RecipientSecret>> {
        Ok(self.blob(vault, "device_secret")?.map(|b| RecipientSecret::from_slice(&b)).transpose()?)
    }

    pub(crate) fn accept_ring(&mut self, vault: &str, ring: &OpenedKeyring) -> Result<()> {
        self.conn.execute(
            "UPDATE vaults SET ring=?2, locked_ring=NULL WHERE id=?1",
            params![vault, &*ring.to_local_bytes()],
        )?;
        self.retry_stash(vault)
    }

    fn ops(&self, vault: &str) -> Result<Vec<RingOp>> {
        let s: String = self.conn.query_row("SELECT ring_ops FROM vaults WHERE id=?1", [vault], |r| r.get(0))?;
        Ok(serde_json::from_str(&s)?)
    }

    fn push_op(&mut self, vault: &str, op: RingOp) -> Result<()> {
        let mut ring = self.newest_ring(vault)?.ok_or(StoreError::Locked)?;
        apply_op(&mut ring, &op)?;
        let mut ops = self.ops(vault)?;
        ops.push(op);
        self.set_pending_ring(vault, Some(&ring), &ops)
    }

    pub(crate) fn set_pending_ring(&self, vault: &str, ring: Option<&OpenedKeyring>, ops: &[RingOp]) -> Result<()> {
        self.conn.execute(
            "UPDATE vaults SET pending_ring=?2, ring_ops=?3 WHERE id=?1",
            params![vault, ring.map(|r| r.to_local_bytes().to_vec()), serde_json::to_string(ops)?],
        )?;
        Ok(())
    }

    /// Re-applies unaccepted changes on top of a keyring another device wrote first. Changes that
    /// no longer make sense (removing someone already removed) are dropped.
    pub(crate) fn rebase_ops(&mut self, vault: &str, mut ring: OpenedKeyring) -> Result<()> {
        let mut kept = vec![];
        for op in self.ops(vault)? {
            if apply_op(&mut ring, &op).is_ok() {
                kept.push(op);
            }
        }
        self.set_pending_ring(vault, (!kept.is_empty()).then_some(&ring), &kept)
    }
}

fn kind_str(k: VaultKind) -> &'static str {
    match k {
        VaultKind::Local => "local",
        VaultKind::Personal => "personal",
        VaultKind::Shared => "shared",
    }
}
fn role_str(r: Role) -> &'static str {
    match r {
        Role::Owner => "owner",
        Role::Editor => "editor",
        Role::Viewer => "viewer",
    }
}
