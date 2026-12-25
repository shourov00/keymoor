use crate::{Core, Result};
use vault_crypto::RecipientKind;
use vault_model::Kind;
use vault_store::{AccessRequest, Applied, EnableSync, OutRecord, RecordKind, Store};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum KeyHolderKind {
    Keychain,
    RecoveryKey,
    Passphrase,
    Device,
    Member,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, uniffi::Record)]
pub struct KeyHolder {
    pub id: String,
    pub label: String,
    pub kind: KeyHolderKind,
    pub is_this_device: bool,
}

#[uniffi::export]
impl Core {
    pub fn enable_sync(&self, vault_id: String, device_label: String) -> Result<EnableSync> {
        Ok(self.store.enable_sync(&vault_id, &device_label)?)
    }
    pub fn disable_sync(&self, vault_id: String) -> Result<()> {
        Ok(self.store.disable_sync(&vault_id)?)
    }
    /// Forgets what was sent, so everything is sent again. For a server that lost its data.
    pub fn reset_sync(&self, vault_id: String) -> Result<()> {
        Ok(self.store.reset_sync(&vault_id)?)
    }

    pub fn pending_records(&self, vault_id: String, limit: u32) -> Result<Vec<OutRecord>> {
        Ok(self.store.pending(&vault_id, limit as usize)?)
    }
    pub fn has_pending_records(&self, vault_id: String) -> Result<bool> {
        Ok(self.store.has_pending(&vault_id)?)
    }
    pub fn mark_sent(&self, vault_id: String, id: String, revision: i64, tag: Option<Vec<u8>>) -> Result<()> {
        Ok(self.store.mark_sent(&vault_id, &id, revision, tag.as_deref())?)
    }
    pub fn apply_remote(&self, vault_id: String, id: String, blob: Vec<u8>, tag: Option<Vec<u8>>) -> Result<Applied> {
        let r = self.store.apply_remote(&vault_id, &id, &blob, tag.as_deref())?;
        if let Applied::Merged(kind) = &r {
            self.platform.data_changed(kind.map_or_else(|| vec![Kind::Host, Kind::Group, Kind::Key, Kind::Identity, Kind::Snippet, Kind::PortRule], |k| vec![k]));
        }
        Ok(r)
    }
    pub fn apply_remote_deletion(&self, vault_id: String, id: String) -> Result<()> {
        if let Some(kind) = self.store.apply_remote_deletion(&vault_id, &id)? {
            self.platform.data_changed(vec![kind]);
        }
        Ok(())
    }
    pub fn sync_cursor(&self, vault_id: String) -> Result<Option<Vec<u8>>> {
        Ok(self.store.cursor(&vault_id)?)
    }
    pub fn set_sync_cursor(&self, vault_id: String, cursor: Option<Vec<u8>>) -> Result<()> {
        Ok(self.store.set_cursor(&vault_id, cursor.as_deref())?)
    }

    pub fn unlock_with_keychain(&self, vault_id: String, secret: Vec<u8>, device_label: String) -> Result<()> {
        self.store.unlock_with_keychain(&vault_id, &secret, &device_label)?;
        self.unlocked()
    }
    pub fn unlock_with_recovery_key(&self, vault_id: String, text: String, device_label: String) -> Result<()> {
        self.store.unlock_with_recovery_key(&vault_id, &text, &device_label)?;
        self.unlocked()
    }
    pub fn unlock_with_passphrase(&self, vault_id: String, passphrase: String, device_label: String) -> Result<()> {
        self.store.unlock_with_passphrase(&vault_id, &passphrase, &device_label)?;
        self.unlocked()
    }
    /// Asks the holder of a vault to let this device (or, with `member_id`, this person) in.
    pub fn request_access(&self, vault_id: String, device_label: String, member_id: Option<String>) -> Result<AccessRequest> {
        Ok(self.store.request_access(&vault_id, &device_label, member_id.as_deref())?)
    }
    pub fn use_member_credential(&self, vault_id: String, credential: Vec<u8>) -> Result<()> {
        self.store.use_member_credential(&vault_id, &credential)?;
        self.unlocked()
    }
    pub fn approve_access(&self, vault_id: String, request: Vec<u8>, code: String) -> Result<()> {
        Ok(self.store.approve_access(&vault_id, &request, &code)?)
    }

    pub fn set_vault_passphrase(&self, vault_id: String, passphrase: String) -> Result<()> {
        Ok(self.store.set_passphrase(&vault_id, &passphrase)?)
    }
    pub fn new_recovery_key(&self, vault_id: String) -> Result<String> {
        Ok(self.store.new_recovery_key(&vault_id)?)
    }
    pub fn new_keychain_secret(&self, vault_id: String) -> Result<Vec<u8>> {
        Ok(self.store.new_keychain_secret(&vault_id)?)
    }
    /// Shuts a device or person out. New records use a new key; a new Keychain secret comes back
    /// when the old one had to be replaced too.
    pub fn revoke_access(&self, vault_id: String, holder_id: String) -> Result<Option<Vec<u8>>> {
        Ok(self.store.revoke(&vault_id, &holder_id)?)
    }
    pub fn key_holders(&self, vault_id: String) -> Result<Vec<KeyHolder>> {
        let list = self.store.ring_entries(&vault_id)?;
        Ok(list
            .into_iter()
            .map(|e| KeyHolder {
                kind: match e.kind {
                    RecipientKind::Keychain => KeyHolderKind::Keychain,
                    RecipientKind::Recovery => KeyHolderKind::RecoveryKey,
                    RecipientKind::Passphrase(_) => KeyHolderKind::Passphrase,
                    RecipientKind::Device { .. } => KeyHolderKind::Device,
                    RecipientKind::Member { .. } => KeyHolderKind::Member,
                },
                id: e.id,
                label: e.label,
                is_this_device: e.is_this_device,
            })
            .collect())
    }

    pub fn export_backup(&self, vault_ids: Vec<String>, passphrase: String, include_logs: bool) -> Result<Vec<u8>> {
        Ok(self.store.export(&vault_ids, &passphrase, include_logs)?)
    }
    /// Returns how many items were added.
    pub fn restore_backup(&self, vault_id: String, file: Vec<u8>, passphrase: String) -> Result<u32> {
        let n = self.store.import_export(&vault_id, &file, &passphrase)?;
        self.unlocked()?;
        Ok(n)
    }
}

impl Core {
    pub(crate) fn outgoing(&self, vault: &str) -> Result<Vec<OutRecord>> {
        let mut pending = self.store.pending(vault, 200)?;
        let mut size = 0;
        pending.retain(|r| {
            let own = r.blob.as_ref().map_or(0, Vec::len);
            size += own;
            size < 4 << 20 || size == own
        });
        // The rest may be sealed with a key that only the new keyring explains.
        if pending.first().is_some_and(|r| r.kind == RecordKind::Keyring) {
            pending.truncate(1);
        }
        Ok(pending)
    }
    fn unlocked(&self) -> Result<()> {
        self.platform.data_changed(vec![Kind::Host, Kind::Group, Kind::Key, Kind::Identity, Kind::Snippet, Kind::PortRule, Kind::Setting]);
        Ok(())
    }
}

#[uniffi::export]
pub fn describe_access_request(request: Vec<u8>) -> Result<String> {
    Ok(Store::describe_request(&request)?)
}
