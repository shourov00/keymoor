//! Syncing through the user's Firebase project, by name. Arguments and results are JSON.

use crate::{core_error, failed, json, JsResult};
use core_ffi::{Core, DeviceInfo, PERSONAL};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Args {
    device: String,
    text: String,
    id: String,
    code: Option<String>,
    uid: String,
    email: String,
    token: String,
    credentials: bool,
    logs: bool,
    ids: Vec<String>,
    erase: bool,
    about: Option<DeviceInfo>,
}

pub async fn run(core: Arc<Core>, op: &str, a: Args) -> JsResult<String> {
    let vault = || PERSONAL.to_owned();
    match op {
        "status" => return json(&core.firebase_status().map_err(core_error)?),
        "project" => return json(&core.set_firebase_project(a.text).map_err(core_error)?),
        "resume" => return json(&core.resume_firebase(a.uid, a.email, a.token).await.map_err(core_error)?),
        "start" => return json(&core.start_firebase_sync(a.device, false).await.map_err(core_error)?),
        "round" => return json(&core.sync_with_firebase().await.map_err(core_error)?),
        "ask" => return json(&core.ask_to_join_firebase(a.device).await.map_err(core_error)?),
        "holders" => return json(&core.key_holders(vault()).map_err(core_error)?),
        "recovery_key" => return json(&core.new_recovery_key(vault()).map_err(core_error)?),
        "pending" => return json(&core.has_pending_records(vault()).map_err(core_error)?),
        "sessions" => return json(&core.firebase_sessions().await.map_err(core_error)?),
        "end_sessions" => core.end_firebase_sessions(a.ids, a.erase).await.map(|_| ()),
        "describe" => {
            core.describe_device(a.about.unwrap_or_default());
            Ok(())
        }
        "sign_out" => core.leave_firebase().await,
        "stop" => core.stop_firebase_sync(),
        "answer" => core.answer_waiting_device(a.id, a.code).await,
        "erase" => core.erase_firebase().await,
        "delete_account" => core.delete_firebase_account().await,
        "unlock" => core.unlock_with_recovery_key(vault(), a.text, a.device),
        "unlock_passphrase" => core.unlock_with_passphrase(vault(), a.text, a.device),
        "set_passphrase" => core.set_vault_passphrase(vault(), a.text),
        "revoke" => core.revoke_access(vault(), a.id).map(|_| ()),
        "contents" => core.vaults().and_then(|v| {
            let name = v.into_iter().find(|v| v.id == PERSONAL).map(|v| v.name).unwrap_or_default();
            core.update_vault(vault(), name, a.credentials, a.logs)
        }),
        _ => return Err(failed(format!("unknown operation {op}"))),
    }
    .map_err(core_error)?;
    Ok("null".into())
}
