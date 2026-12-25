use crate::{new_id, Db, Result, Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use vault_model::{resolve, Group, Host, Item, Kind};

/// Fields holding the id (or ids) of another item in the same vault.
const REFERENCES: &[&str] = &[
    "identity_id", "key_id", "startup_snippet_id", "theme_id", "jump_host_ids", "folder_id", "host_id",
    "target_host_ids", "cloud_account_id",
];

#[derive(Serialize, Deserialize)]
struct Export {
    version: u32,
    vaults: Vec<ExportVault>,
}
#[derive(Serialize, Deserialize)]
struct ExportVault {
    name: String,
    items: BTreeMap<String, ExportItem>,
}
#[derive(Serialize, Deserialize)]
struct ExportItem {
    kind: Kind,
    values: Map<String, Value>,
}

impl Store {
    /// Also copies what the items need. Inherited settings are written onto the copy, as its group stays
    /// behind. Returns the new ids in the order given.
    pub fn copy_items(&self, from: &str, ids: &[String], to: &str) -> Result<Vec<String>> {
        self.write(|db| {
            db.require_writable(to)?;
            let mut done = HashMap::new();
            ids.iter().map(|id| db.copy_item(from, id, to, &mut done, None)).collect()
        })
    }

    pub fn move_items(&self, from: &str, ids: &[String], to: &str) -> Result<Vec<String>> {
        let new = self.copy_items(from, ids, to)?;
        self.write(|db| ids.iter().try_for_each(|id| db.delete_tree(from, id)))?;
        Ok(new)
    }

    /// Everything in the given vaults, including secrets, as a passphrase-protected file.
    /// Secure Enclave keys export only their public half: the private one cannot leave the chip.
    pub fn export(&self, vaults: &[String], passphrase: &str, include_logs: bool) -> Result<Vec<u8>> {
        let db = self.db.lock();
        let vaults = vaults
            .iter()
            .map(|id| {
                let v = db.vault(id)?.ok_or(StoreError::NotFound)?;
                let filter = if include_logs { "deleted=0" } else { "deleted=0 AND kind NOT IN ('session_log','log_chunk')" };
                let items = db
                    .items_where(id, filter)?
                    .into_iter()
                    .map(|(id, i)| (id, ExportItem { kind: i.kind, values: i.values() }))
                    .collect();
                Ok(ExportVault { name: v.name, items })
            })
            .collect::<Result<_>>()?;
        let json = zeroize::Zeroizing::new(serde_json::to_vec(&Export { version: 1, vaults })?);
        Ok(vault_crypto::seal_blob(passphrase, &json)?)
    }

    /// Restores an export into `vault`. Items deleted or missing here come back; items that still
    /// exist are left as they are. Returns how many were added.
    pub fn import_export(&self, vault: &str, file: &[u8], passphrase: &str) -> Result<u32> {
        let json = vault_crypto::open_blob(passphrase, file)?;
        let export: Export = serde_json::from_slice(&json)?;
        if export.version != 1 {
            return Err(vault_crypto::CryptoError::UnsupportedVersion.into());
        }
        self.write(|db| {
            let mut n = 0;
            for (id, item) in export.vaults.into_iter().flat_map(|v| v.items) {
                if db.item(vault, &id)?.is_none_or(|i| i.is_deleted()) {
                    db.put(vault, item.kind, &id, item.values)?;
                    n += 1;
                }
            }
            Ok(n)
        })
    }
}

impl Db {
    fn copy_item(
        &mut self,
        from: &str,
        id: &str,
        to: &str,
        done: &mut HashMap<String, String>,
        parent: Option<&str>,
    ) -> Result<String> {
        if let Some(new) = done.get(id) {
            return Ok(new.clone());
        }
        let item = self.item(from, id)?.filter(|i| !i.is_deleted()).ok_or(StoreError::NotFound)?;
        let new = new_id();
        // Registered first so that circular references end.
        done.insert(id.into(), new.clone());
        let mut values = match item.kind {
            Kind::Host if parent.is_none() => self.flattened_host(from, &item)?,
            _ => item.values(),
        };
        let parent_field = if item.kind == Kind::Group { "parent_id" } else { "group_id" };
        match parent {
            Some(p) => values.insert(parent_field.into(), p.into()),
            None => values.remove(parent_field),
        };
        for field in REFERENCES {
            match values.get(*field).cloned() {
                Some(Value::String(r)) if !r.is_empty() => {
                    let v = self.copy_reference(from, &r, to, done)?.map_or(Value::Null, Value::String);
                    values.insert((*field).into(), v);
                }
                Some(Value::Array(rs)) => {
                    let mut out = vec![];
                    for r in rs.iter().filter_map(Value::as_str) {
                        out.extend(self.copy_reference(from, r, to, done)?.map(Value::String));
                    }
                    values.insert((*field).into(), out.into());
                }
                _ => {}
            }
        }
        self.put(to, item.kind, &new, values)?;
        if item.kind == Kind::Group {
            for child in self.children(from, id)? {
                self.copy_item(from, &child, to, done, Some(&new))?;
            }
        }
        Ok(new)
    }

    fn copy_reference(&mut self, from: &str, id: &str, to: &str, done: &mut HashMap<String, String>) -> Result<Option<String>> {
        match self.item(from, id)? {
            Some(i) if !i.is_deleted() => self.copy_item(from, id, to, done, None).map(Some),
            // Built-in themes are referred to by name and exist everywhere.
            None => Ok(Some(id.into())),
            _ => Ok(None),
        }
    }

    fn flattened_host(&self, vault: &str, item: &Item) -> Result<Map<String, Value>> {
        let mut host: Host = crate::from_values(item.values())?;
        let groups: BTreeMap<String, Group> = self
            .items_where(vault, "kind='group' AND deleted=0")?
            .into_iter()
            .map(|(id, g)| Ok((id, crate::from_values(g.values())?)))
            .collect::<Result<_>>()?;
        host.settings = resolve(&host, &groups).settings;
        let mut values = item.values();
        let Value::Object(flat) = serde_json::to_value(&host)? else { unreachable!() };
        values.extend(flat);
        Ok(values)
    }

    fn children(&self, vault: &str, group: &str) -> Result<Vec<String>> {
        Ok(self
            .items_where(vault, "kind IN ('group','host') AND deleted=0")?
            .into_iter()
            .filter(|(_, i)| {
                let f = if i.kind == Kind::Group { "parent_id" } else { "group_id" };
                i.get(f).and_then(Value::as_str) == Some(group)
            })
            .map(|(id, _)| id)
            .collect())
    }

    fn delete_tree(&mut self, vault: &str, id: &str) -> Result<()> {
        let Some(item) = self.item(vault, id)?.filter(|i| !i.is_deleted()) else { return Ok(()) };
        // Deleted before its children, so a loop of groups ends.
        self.delete(vault, id)?;
        if item.kind == Kind::Group {
            for child in self.children(vault, id)? {
                self.delete_tree(vault, &child)?;
            }
        }
        Ok(())
    }
}
