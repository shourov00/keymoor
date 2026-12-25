use crate::{Core, Result, PERSONAL};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use vault_model::*;
use vault_store::{new_id, Role, Vault, VaultKind};

macro_rules! items {
    ($($kind:ident: $t:ident, $entry:ident, $list:ident, $get:ident, $save:ident, $blank:ident;)*) => {
        $(
            #[derive(Clone, Debug, PartialEq, serde::Serialize, uniffi::Record)]
            pub struct $entry {
                pub vault_id: String,
                pub id: String,
                pub value: $t,
            }
            impl From<vault_store::Entry<$t>> for $entry {
                fn from(e: vault_store::Entry<$t>) -> Self {
                    Self { vault_id: e.vault_id, id: e.id, value: e.value }
                }
            }
            #[uniffi::export]
            pub fn $blank() -> $t {
                Default::default()
            }
            #[uniffi::export]
            impl Core {
                /// All of them, in one vault or in every vault.
                pub fn $list(&self, vault_id: Option<String>) -> Result<Vec<$entry>> {
                    Ok(self.store.list::<$t>(vault_id.as_deref(), Kind::$kind)?.into_iter().map(Into::into).collect())
                }
                pub fn $get(&self, id: String) -> Result<Option<$entry>> {
                    Ok(self.store.find::<$t>(Kind::$kind, &id)?.map(Into::into))
                }
                /// Without an id a new item is made. Returns the id.
                pub fn $save(&self, vault_id: String, id: Option<String>, value: $t) -> Result<String> {
                    let id = id.unwrap_or_else(new_id);
                    self.store.put(&vault_id, Kind::$kind, &id, &value)?;
                    self.platform.data_changed(vec![Kind::$kind]);
                    Ok(id)
                }
            }
        )*
    };
}

items! {
    Host: Host, HostEntry, hosts, host, save_host, blank_host;
    Group: Group, GroupEntry, groups, group, save_group, blank_group;
    Identity: Identity, IdentityEntry, identities, identity, save_identity, blank_identity;
    Key: SshKey, KeyEntry, keys, key, save_key, blank_key;
    Snippet: Snippet, SnippetEntry, snippets, snippet, save_snippet, blank_snippet;
    SnippetFolder: SnippetFolder, SnippetFolderEntry, snippet_folders, snippet_folder, save_snippet_folder, blank_snippet_folder;
    PortRule: PortRule, PortRuleEntry, port_rules, port_rule, save_port_rule, blank_port_rule;
    KnownHost: KnownHost, KnownHostEntry, known_hosts, known_host, save_known_host, blank_known_host;
    Workspace: Workspace, WorkspaceEntry, workspaces, workspace, save_workspace, blank_workspace;
    Theme: Theme, ThemeEntry, themes, theme, save_theme, blank_theme;
    SessionLog: SessionLog, SessionLogEntry, session_logs, session_log, save_session_log, blank_session_log;
    CloudAccount: CloudAccount, CloudAccountEntry, cloud_accounts, cloud_account, save_cloud_account, blank_cloud_account;
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, uniffi::Record)]
pub struct RecentHost {
    pub vault_id: String,
    pub host_id: String,
    pub at: i64,
}

fn override_id(host_id: &str) -> String {
    format!("override:{host_id}")
}

#[uniffi::export]
impl Core {
    /// Deletes an item. Deleting a group also removes its subgroups; hosts in them move up unless
    /// `with_contents` is set.
    pub fn delete(&self, vault_id: String, id: String, with_contents: bool) -> Result<()> {
        let kind = self.store.kind_of(&vault_id, &id)?;
        if kind == Some(Kind::Group) {
            let groups = self.store.list::<Group>(Some(&vault_id), Kind::Group)?;
            let parent = groups.iter().find(|g| g.id == id).and_then(|g| g.value.parent_id.clone());
            let mut gone = vec![id.clone()];
            let mut i = 0;
            while i < gone.len() {
                let inside = groups.iter().filter(|g| g.value.parent_id.as_ref() == Some(&gone[i]) && !gone.contains(&g.id));
                let inside: Vec<_> = inside.map(|g| g.id.clone()).collect();
                gone.extend(inside);
                i += 1;
            }
            for h in self.store.list::<Host>(Some(&vault_id), Kind::Host)? {
                if !h.value.group_id.as_ref().is_some_and(|g| gone.contains(g)) {
                    continue;
                }
                if with_contents {
                    self.store.delete(&vault_id, &h.id)?;
                } else {
                    let values = Map::from_iter([("group_id".into(), json!(parent))]);
                    self.store.put_values(&vault_id, Kind::Host, &h.id, values)?;
                }
            }
            for g in &gone[1..] {
                self.store.delete(&vault_id, g)?;
            }
        }
        self.store.delete(&vault_id, &id)?;
        self.platform.data_changed(vec![kind.unwrap_or_default(), Kind::Host]);
        Ok(())
    }

    /// Changes only the given fields, so an edit made at the same time on another device keeps
    /// its other fields. `json` is an object with the names used in the data model.
    pub fn update_fields(&self, vault_id: String, kind: Kind, id: String, json: String) -> Result<()> {
        let Ok(Value::Object(values)) = serde_json::from_str(&json) else { return crate::fail("fields must be an object") };
        self.store.put_values(&vault_id, kind, &id, values)?;
        self.platform.data_changed(vec![kind]);
        Ok(())
    }

    pub fn copy_items(&self, from_vault: String, ids: Vec<String>, to_vault: String) -> Result<Vec<String>> {
        let new = self.store.copy_items(&from_vault, &ids, &to_vault)?;
        self.platform.data_changed(vec![Kind::Host, Kind::Group, Kind::Key, Kind::Identity, Kind::Snippet, Kind::PortRule]);
        Ok(new)
    }
    pub fn move_items(&self, from_vault: String, ids: Vec<String>, to_vault: String) -> Result<Vec<String>> {
        let new = self.store.move_items(&from_vault, &ids, &to_vault)?;
        self.platform.data_changed(vec![Kind::Host, Kind::Group, Kind::Key, Kind::Identity, Kind::Snippet, Kind::PortRule]);
        Ok(new)
    }

    /// The settings a host ends up with, and which group each came from. Works on unsaved edits,
    /// so the editor can show inherited values as placeholders.
    pub fn effective_settings(&self, host: Host) -> Result<Effective> {
        Ok(resolve(&host, &self.group_map()?))
    }

    /// This user's own login for a host in a shared vault. Other members never see it.
    pub fn own_login(&self, host_id: String) -> Result<Option<CredentialOverride>> {
        Ok(self.store.get(PERSONAL, &override_id(&host_id))?)
    }
    pub fn set_own_login(&self, host_id: String, login: Option<CredentialOverride>) -> Result<()> {
        match login {
            Some(l) => self.store.put(PERSONAL, Kind::CredentialOverride, &override_id(&host_id), &l)?,
            None => self.store.delete(PERSONAL, &override_id(&host_id))?,
        }
        Ok(())
    }

    pub fn vaults(&self) -> Result<Vec<Vault>> {
        Ok(self.store.vaults()?)
    }
    pub fn create_vault(&self, id: Option<String>, name: String, kind: VaultKind, role: Role) -> Result<String> {
        let id = id.unwrap_or_else(new_id);
        self.store.create_vault(&id, &name, kind, role)?;
        Ok(id)
    }
    pub fn update_vault(&self, id: String, name: String, sync_credentials: bool, sync_logs: bool) -> Result<()> {
        Ok(self.store.update_vault(&id, &name, sync_credentials, sync_logs)?)
    }
    pub fn set_vault_role(&self, id: String, role: Role) -> Result<()> {
        Ok(self.store.set_role(&id, role)?)
    }
    /// Removes the vault from this device.
    pub fn delete_vault(&self, id: String) -> Result<()> {
        self.store.delete_vault(&id)?;
        self.platform.data_changed(vec![Kind::Host, Kind::Group, Kind::Key, Kind::Identity, Kind::Snippet, Kind::PortRule]);
        Ok(())
    }

    /// A preference that follows the user to their other devices, as JSON.
    pub fn preference(&self, name: String) -> Result<Option<String>> {
        let v: Option<Map<String, Value>> = self.store.get(PERSONAL, &format!("setting:{name}"))?;
        Ok(v.and_then(|v| v.get("value").and_then(Value::as_str).map(Into::into)))
    }
    pub fn set_preference(&self, name: String, value: String) -> Result<()> {
        let v = Map::from_iter([("value".to_owned(), Value::String(value))]);
        self.store.put_values(PERSONAL, Kind::Setting, &format!("setting:{name}"), v)?;
        self.platform.data_changed(vec![Kind::Setting]);
        Ok(())
    }
    /// A preference of this device only.
    pub fn local_preference(&self, name: String) -> Result<Option<String>> {
        Ok(self.store.local_setting(&name)?)
    }
    pub fn set_local_preference(&self, name: String, value: String) -> Result<()> {
        Ok(self.store.set_local_setting(&name, &value)?)
    }

    pub fn recent_hosts(&self, limit: u32) -> Result<Vec<RecentHost>> {
        let list = self.store.recent_connections(limit)?;
        Ok(list.into_iter().map(|(vault_id, host_id, at)| RecentHost { vault_id, host_id, at }).collect())
    }
    pub fn search_commands(&self, host_id: Option<String>, query: String, limit: u32) -> Result<Vec<String>> {
        Ok(self.store.search_commands(host_id.as_deref(), &query, limit)?)
    }
    pub fn clear_commands(&self, host_id: Option<String>) -> Result<()> {
        Ok(self.store.clear_commands(host_id.as_deref())?)
    }

    pub fn keeps_logs(&self, vault_id: String) -> bool {
        !self.vaults_without_logs().contains(&vault_id)
    }
    /// Counts on all devices. Off also deletes every log of the vault, bookmarked or not.
    pub fn set_keeps_logs(&self, vault_id: String, on: bool) -> Result<()> {
        let mut off = self.vaults_without_logs();
        off.retain(|v| *v != vault_id);
        if !on {
            off.push(vault_id.clone());
        }
        self.set_preference(WITHOUT_LOGS.into(), off.join(" "))?;
        if !on {
            self.store.delete_logs(&vault_id)?;
        }
        self.platform.data_changed(vec![Kind::SessionLog]);
        Ok(())
    }
    /// Completes the logs of all open terminals, for the moment before the app ends.
    pub fn finish_logs(&self) {
        self.recorders.finish();
    }

    pub fn read_log(&self, vault_id: String, id: String) -> Result<Vec<u8>> {
        Ok(self.store.read_log(&vault_id, &id)?)
    }
    pub fn read_log_text(&self, vault_id: String, id: String) -> Result<String> {
        Ok(vault_store::strip_escapes(&self.store.read_log(&vault_id, &id)?))
    }
    pub fn search_logs(&self, query: String) -> Result<Vec<SessionLogEntry>> {
        Ok(self.store.search_logs(&query)?.into_iter().map(Into::into).collect())
    }
}

const WITHOUT_LOGS: &str = "vaultsWithoutLogs";

impl Core {
    fn vaults_without_logs(&self) -> Vec<String> {
        let list = self.preference(WITHOUT_LOGS.into()).ok().flatten().unwrap_or_default();
        list.split_whitespace().map(Into::into).collect()
    }
    pub(crate) fn group_map(&self) -> Result<BTreeMap<String, Group>> {
        Ok(self.store.list::<Group>(None, Kind::Group)?.into_iter().map(|g| (g.id, g.value)).collect())
    }
}

#[uniffi::export]
pub fn snippet_variables(script: String) -> Vec<SnippetVariable> {
    parse_variables(&script)
}
#[uniffi::export]
pub fn render_snippet(script: String, values: Vec<VariableValue>) -> String {
    render(&script, &values)
}
