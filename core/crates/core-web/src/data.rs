//! Operations on stored items, by name. Arguments and results are JSON.

use crate::{core_error, failed, json, JsResult};
use core_ffi::Core;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use vault_model::*;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Args {
    vault: Option<String>,
    from: String,
    to: String,
    kind: Option<Kind>,
    id: Option<String>,
    ids: Vec<String>,
    value: Value,
    name: String,
    text: String,
    passphrase: Option<String>,
    limit: Option<u32>,
    flag: bool,
    rules: Vec<term_core::HighlightRule>,
    values: Vec<VariableValue>,
    key_type: Option<net_ssh::keys::KeyType>,
}

macro_rules! by_kind {
    ($kind:expr, $t:ident => $body:expr) => {
        match $kind {
            Kind::Host => { type $t = Host; $body }
            Kind::Group => { type $t = Group; $body }
            Kind::Identity => { type $t = Identity; $body }
            Kind::Key => { type $t = SshKey; $body }
            Kind::Snippet => { type $t = Snippet; $body }
            Kind::SnippetFolder => { type $t = SnippetFolder; $body }
            Kind::PortRule => { type $t = PortRule; $body }
            Kind::KnownHost => { type $t = KnownHost; $body }
            Kind::Workspace => { type $t = Workspace; $body }
            Kind::Theme => { type $t = Theme; $body }
            Kind::SessionLog => { type $t = SessionLog; $body }
            Kind::CloudAccount => { type $t = CloudAccount; $body }
            _ => return Err(failed("this kind has no list")),
        }
    };
}

fn plain(v: &impl serde::Serialize) -> Value {
    serde_json::to_value(v).unwrap_or_default()
}

/// What a list shows: private keys stay in the vault until one is asked for by id.
fn without_private(kind: Kind, mut v: Value) -> Value {
    if kind == Kind::Key {
        if let Some(m) = v.as_object_mut() {
            let has = |m: &Map<String, Value>, k: &str| m.get(k).is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()));
            let (private, phrase) = (has(m, "private_key"), has(m, "passphrase"));
            m.remove("private_key");
            m.remove("passphrase");
            m.insert("has_private".into(), private.into());
            m.insert("has_passphrase".into(), phrase.into());
        }
    }
    v
}

pub fn run(core: &Arc<Core>, op: &str, a: Args) -> JsResult<String> {
    let store = core.store();
    let kind = || a.kind.ok_or_else(|| failed("no kind given"));
    let id = || a.id.clone().ok_or_else(|| failed("no id given"));
    let vault = a.vault.clone().unwrap_or(core_ffi::PERSONAL.into());
    let entry = |vault: &str, id: &str, value: Value| json!({ "vault": vault, "id": id, "value": value });
    Ok(match op {
        "list" => {
            let kind = kind()?;
            let list: Vec<Value> = by_kind!(kind, T => store
                .list::<T>(a.vault.as_deref(), kind)
                .map_err(failed)?
                .into_iter()
                .map(|e| entry(&e.vault_id, &e.id, without_private(kind, plain(&e.value))))
                .collect());
            json(&list)?
        }
        "get" => {
            let kind = kind()?;
            by_kind!(kind, T => json(&store.find::<T>(kind, &id()?).map_err(failed)?.map(|e| entry(&e.vault_id, &e.id, plain(&e.value))))?)
        }
        // A new item, or all of an item's fields.
        "save" => {
            let kind = kind()?;
            let id = a.id.clone().unwrap_or_else(vault_store::new_id);
            by_kind!(kind, T => {
                let v: T = serde_json::from_value(a.value.clone()).map_err(failed)?;
                store.put(&vault, kind, &id, &v).map_err(failed)?;
            });
            // Telling the page is part of an update; an empty one only does that.
            core.update_fields(vault, kind, id.clone(), "{}".into()).map_err(core_error)?;
            json(&id)?
        }
        // Only the given fields; what another device changed meanwhile stays.
        "update" => {
            core.update_fields(vault, kind()?, id()?, a.value.to_string()).map_err(core_error)?;
            "null".into()
        }
        "delete" => {
            core.delete(vault, id()?, a.flag).map_err(core_error)?;
            "null".into()
        }
        "copy" => json(&core.copy_items(a.from, a.ids, a.to).map_err(core_error)?)?,
        "move" => json(&core.move_items(a.from, a.ids, a.to).map_err(core_error)?)?,
        // What a host ends up with after its groups. Works on unsaved edits.
        "effective" => {
            let h: Host = serde_json::from_value(a.value).map_err(failed)?;
            json(&core.effective_settings(h).map_err(core_error)?)?
        }
        "machine_hosts" => json(&core.machine_hosts().map_err(core_error)?)?,
        "vaults" => json(&core.vaults().map_err(core_error)?)?,
        "preference" => json(&core.preference(a.name).map_err(core_error)?)?,
        "set_preference" => {
            core.set_preference(a.name, a.text).map_err(core_error)?;
            "null".into()
        }
        "local" => json(&core.local_preference(a.name).map_err(core_error)?)?,
        "set_local" => {
            core.set_local_preference(a.name, a.text).map_err(core_error)?;
            "null".into()
        }
        "recent" => json(&core.recent_hosts(a.limit.unwrap_or(12)).map_err(core_error)?)?,
        "commands" => json(&core.search_commands(a.id, a.text, a.limit.unwrap_or(50)).map_err(core_error)?)?,
        "clear_commands" => {
            core.clear_commands(a.id).map_err(core_error)?;
            "null".into()
        }
        "log_text" => json(&core.read_log_text(vault, id()?).map_err(core_error)?)?,
        "import_sources" => json(&core_ffi::import_sources())?,
        "export_targets" => json(&core_ffi::export_targets())?,
        "keeps_logs" => json(&core.keeps_logs(vault))?,
        "set_keeps_logs" => {
            core.set_keeps_logs(vault, a.flag).map_err(core_error)?;
            "null".into()
        }
        "search_logs" => json(&core.search_logs(a.text).map_err(core_error)?.into_iter().map(|e| entry(&e.vault_id, &e.id, plain(&e.value))).collect::<Vec<_>>())?,
        "risks" => json(&core.security_risks().map_err(core_error)?)?,
        "device_id" => json(&core.device_id())?,

        "variables" => json(&parse_variables(&a.text))?,
        "render" => json(&render(&a.text, &a.values))?,

        "generate_key" => {
            let t = a.key_type.ok_or_else(|| failed("no key type given"))?;
            json(&core_ffi::generate_key(t, a.text, a.passphrase).map_err(core_error)?)?
        }
        "security_key_file" => {
            #[derive(serde::Deserialize)]
            struct Made {
                point: Vec<u8>,
                handle: Vec<u8>,
                application: String,
            }
            let m: Made = serde_json::from_value(a.value).map_err(failed)?;
            json(&core_ffi::security_key_file(&m.point, &m.handle, &m.application, a.flag, &a.name).map_err(core_error)?)?
        }
        "inspect_key" => json(&core_ffi::inspect_key(a.text, a.passphrase).map_err(core_error)?)?,
        "key_needs_passphrase" => json(&core_ffi::key_needs_passphrase(a.text))?,
        "inspect_certificate" => json(&core_ffi::inspect_certificate(a.text, a.passphrase).map_err(core_error)?)?,
        "fingerprint" => json(&core_ffi::key_fingerprint(a.text).map_err(core_error)?)?,

        "themes" => json(&core_ffi::builtin_themes())?,
        "parse_theme" => json(&core_ffi::parse_theme(a.name, a.text))?,
        "default_rules" => json(&core_ffi::default_highlight_rules())?,
        "set_rules" => json(&core.set_highlight_rules(a.rules))?,
        "assistant_name" => json(&core_ffi::assistant_name(a.text))?,
        "is_destructive" => json(&core_ffi::is_destructive_command(a.text))?,

        _ => return Err(failed(format!("unknown operation {op}"))),
    })
}
