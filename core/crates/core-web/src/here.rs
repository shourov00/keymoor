//! What works only inside an app that brings the page, and what only such an app shows.

use crate::page::{Events, Link, Prompts};
use crate::{core_error, failed, json, parse, Engine, JsResult};
use core_ffi::{InstallEvents, LocalShellOptions, TunnelEvents};
use net_ssh::{ForwardState, PtySize};
use serde::Deserialize;
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use web_clients::{AssistContext, CloudClient};

struct Told(Link);
impl TunnelEvents for Told {
    fn state(&self, state: ForwardState) {
        self.0.tell("tunnel", &state);
    }
}
impl InstallEvents for Told {
    fn sent(&self, done: u64, total: u64) {
        self.0.tell("sent", &(done, total));
    }
}

#[derive(Deserialize)]
struct Local {
    cols: u16,
    rows: u16,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    directory: Option<String>,
}
#[derive(Deserialize)]
struct Request {
    method: String,
    path: String,
    headers: std::collections::HashMap<String, String>,
}

#[wasm_bindgen]
impl Engine {
    pub fn open_local_terminal(&self, id: u32, options: &str) -> JsResult<()> {
        let o: Local = parse(options)?;
        let options = LocalShellOptions { size: PtySize { cols: o.cols, rows: o.rows, ..Default::default() }, program: o.program, directory: o.directory };
        let t = self.core.clone().open_local_terminal(options, Arc::new(Events::new(&self.page, id)));
        self.terminals.borrow_mut().insert(id, t);
        Ok(())
    }

    /// `id` is where questions are asked and its state is told.
    pub fn start_tunnel(&self, id: u32, rule_id: String) -> JsResult<()> {
        let (prompts, events) = (Arc::new(Prompts::new(&self.page, id)), Arc::new(Told(Link::new(&self.page, id))));
        let t = self.core.clone().start_tunnel(rule_id, prompts, events).map_err(core_error)?;
        self.tunnels.borrow_mut().insert(id, t);
        Ok(())
    }
    pub fn stop_tunnel(&self, id: u32) {
        if let Some(t) = self.tunnels.borrow_mut().remove(&id) {
            t.stop();
        }
    }
    pub fn tunnel_stats(&self, id: u32) -> JsResult<Option<String>> {
        self.tunnels.borrow().get(&id).map(|t| json(&(t.stats(), t.last_error()))).transpose()
    }

    /// `files` maps names to byte arrays. `key` is not kept.
    pub fn import_termius(&self, vault: &str, key: &str, files: js_sys::Map) -> JsResult<String> {
        let mut all = std::collections::BTreeMap::new();
        files.for_each(&mut |v, k| {
            all.insert(k.as_string().unwrap_or_default(), js_sys::Uint8Array::new(&v).to_vec());
        });
        let p = self.core.preview_termius_files(vault, &all, key).map_err(core_error)?;
        self.show_import(p)
    }

    pub async fn suggest_command(&self, key: String, request: String, context: String) -> JsResult<String> {
        let c: AssistContext = parse(&context)?;
        json(&self.core.suggest_command(key, request, c).await.map_err(core_error)?)
    }
    pub async fn explain_output(&self, key: String, question: String, context: String) -> JsResult<String> {
        let c: AssistContext = parse(&context)?;
        self.core.explain_output(key, question, c).await.map_err(core_error)
    }

    pub async fn refresh_cloud(&self, account: String) -> JsResult<String> {
        let address = self.relay.replacen("ws", "http", 1);
        let client = CloudClient::through(&format!("{}/here/cloud", address.trim_end_matches("/relay")));
        json(&self.core.refresh_cloud(&account, &client).await.map_err(core_error)?)
    }

    /// Puts the monitor on the server of an inspector. `program` is packed with gzip.
    pub async fn install_hub(&self, id: u32, program: Vec<u8>) -> JsResult<String> {
        let i = self.inspector(id)?;
        json(&i.install_hub(program, Arc::new(Told(Link::new(&self.page, id)))).await.map_err(core_error)?)
    }
    pub fn hub_build(&self, program: Vec<u8>) -> String {
        core_ffi::hub_build(program)
    }
    /// A port of a server that only the server itself reaches. `id` is where questions are asked.
    pub fn open_door(&self, id: u32, host_id: String, port: u16) {
        self.doors.borrow_mut().insert(id, self.core.clone().door(host_id, port));
    }
    pub async fn close_door(&self, id: u32) {
        let d = self.doors.borrow_mut().remove(&id);
        if let Some(d) = d {
            d.close().await;
        }
    }
    /// Answers with the status, the headers and the body.
    pub async fn ask_door(&self, id: u32, request: String, body: Vec<u8>) -> JsResult<js_sys::Array> {
        let door = self.doors.borrow().get(&id).cloned().ok_or_else(|| failed("this monitor is closed"))?;
        let q: Request = parse(&request)?;
        let a = door.ask(q.method, q.path, q.headers, body, Arc::new(Prompts::new(&self.page, id))).await.map_err(core_error)?;
        Ok(js_sys::Array::of3(&a.status.into(), &json(&a.headers)?.into(), &js_sys::Uint8Array::from(&a.body[..]).into()))
    }
}
