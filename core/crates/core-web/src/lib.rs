//! All security-relevant work happens here, in the browser; the relay only carries encrypted bytes.
//! One worker owns the [`Engine`]; structured values cross as JSON text, contents as byte arrays.
#![cfg(target_arch = "wasm32")]

mod data;
mod files;
mod here;
mod inspect;
mod page;
mod relay;
mod sync;

pub use page::Page;

use core_ffi::{Core, CoreError, RemoteFiles, Terminal, TerminalOptions};
use net_ssh::{PtySize, TransferControl};
use page::{Changes, Events, Prompts};
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use vault_crypto::{open_record, seal_record, RecordContext, SymmetricKey};
use vault_store::Store;
use wasm_bindgen::prelude::*;

type JsResult<T> = Result<T, JsValue>;

/// A JavaScript error whose name says what kind it is.
pub(crate) fn error(kind: &str, text: &str) -> JsValue {
    let e = js_sys::Error::new(text);
    e.set_name(kind);
    e.into()
}
pub(crate) fn failed(e: impl std::fmt::Display) -> JsValue {
    error("failed", &e.to_string())
}
pub(crate) fn core_error(e: CoreError) -> JsValue {
    let kind = match &e {
        CoreError::Cancelled => "cancelled",
        CoreError::Locked(_) => "locked",
        CoreError::ReadOnly(_) => "read_only",
        CoreError::Login(_) => "login",
        CoreError::Offline(_) => "offline",
        CoreError::NeedsRoot(_) => "needs_root",
        CoreError::Failed(_) => "failed",
    };
    error(kind, &e.to_string())
}
pub(crate) fn net_error(e: net_ssh::NetError) -> JsValue {
    core_error(e.into())
}
pub(crate) fn json(v: &impl serde::Serialize) -> JsResult<String> {
    serde_json::to_string(v).map_err(failed)
}
pub(crate) fn parse<'a, T: Deserialize<'a>>(text: &'a str) -> JsResult<T> {
    serde_json::from_str(text).map_err(failed)
}

const SNAPSHOT: RecordContext = RecordContext { vault_id: "browser", record_id: "snapshot" };

#[wasm_bindgen(start)]
fn start() {
    console_error_panic_hook::set_once();
}

#[wasm_bindgen]
pub fn new_key() -> Vec<u8> {
    SymmetricKey::generate().as_bytes().to_vec()
}
/// Seals the vault's key with a password. Slow on purpose.
#[wasm_bindgen]
pub fn wrap_key(password: &str, key: &[u8]) -> JsResult<Vec<u8>> {
    vault_crypto::seal_blob(password, key).map_err(failed)
}
#[wasm_bindgen]
pub fn unwrap_key(password: &str, wrapped: &[u8]) -> JsResult<Vec<u8>> {
    vault_crypto::open_blob(password, wrapped).map(|k| k.to_vec()).map_err(|_| error("login", "This password is not right."))
}

#[derive(Deserialize)]
struct Open {
    host_id: String,
    cols: u16,
    rows: u16,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    directory: Option<String>,
    #[serde(default)]
    startup: Option<String>,
    #[serde(default)]
    plain: bool,
}

#[wasm_bindgen]
pub struct Engine {
    core: Arc<Core>,
    page: Page,
    key: SymmetricKey,
    relay: String,
    terminals: RefCell<HashMap<u32, Arc<Terminal>>>,
    files: RefCell<HashMap<u32, Arc<RemoteFiles>>>,
    transfers: RefCell<HashMap<u32, Arc<TransferControl>>>,
    imports: RefCell<Option<Arc<core_ffi::ImportPreview>>>,
    inspectors: RefCell<HashMap<u32, inspect::Inspecting>>,
    logs: RefCell<HashMap<u32, Arc<core_ffi::Watch>>>,
    tunnels: RefCell<HashMap<u32, Arc<core_ffi::PortTunnel>>>,
    doors: RefCell<HashMap<u32, Arc<core_ffi::Door>>>,
}

#[wasm_bindgen]
impl Engine {
    /// `snapshot` is what [`Engine::save`] returned earlier; nothing for a new vault. `relay` is the
    /// address of the relay (`wss://…`).
    #[wasm_bindgen(constructor)]
    pub fn new(page: Page, relay: String, key: &[u8], snapshot: Option<Vec<u8>>) -> JsResult<Engine> {
        let key = SymmetricKey::from_slice(key).map_err(failed)?;
        let store = match snapshot {
            Some(s) => {
                let data = open_record(|_| Some(&key), SNAPSHOT, &s).map_err(|_| error("login", "The saved vault could not be opened with this key."))?;
                Store::from_snapshot(&data).map_err(failed)?
            }
            None => Store::open_in_memory().map_err(failed)?,
        };
        relay::install(relay.clone());
        let core = Core::with_store(store, Arc::new(Changes::new(&page))).map_err(core_error)?;
        Ok(Self {
            core,
            page,
            key,
            relay,
            terminals: Default::default(),
            files: Default::default(),
            transfers: Default::default(),
            imports: Default::default(),
            inspectors: Default::default(),
            logs: Default::default(),
            tunnels: Default::default(),
            doors: Default::default(),
        })
    }

    /// Goes up with every change, so the caller knows when to save.
    pub fn revision(&self) -> f64 {
        self.core.store().revision() as f64
    }
    /// The whole vault, encrypted, to be kept by the browser.
    pub fn save(&self) -> JsResult<Vec<u8>> {
        let data = self.core.store().snapshot().map_err(failed)?;
        Ok(seal_record(&self.key, 0, SNAPSHOT, &data))
    }

    /// Everything about stored items. See `data.rs` for the operations.
    pub fn data(&self, op: &str, args: &str) -> JsResult<String> {
        data::run(&self.core, op, parse(args)?)
    }

    /// Everything about syncing. See `sync.rs` for the operations.
    pub async fn sync(&self, op: String, args: String) -> JsResult<String> {
        sync::run(self.core.clone(), &op, parse(&args)?).await
    }

    pub async fn check_leaks(&self) -> JsResult<String> {
        json(&self.core.clone().check_leaks().await.map_err(core_error)?)
    }
    pub async fn times_leaked(&self, password: String) -> JsResult<f64> {
        core_ffi::times_leaked(password).await.map(|n| n as f64).map_err(core_error)
    }

    pub fn open_terminal(&self, id: u32, options: &str) -> JsResult<()> {
        let o: Open = parse(options)?;
        let options = TerminalOptions {
            size: PtySize { cols: o.cols, rows: o.rows, ..Default::default() },
            command: o.command,
            directory: o.directory,
            startup: o.startup,
            plain: o.plain,
        };
        let (prompts, events) = (Arc::new(Prompts::new(&self.page, id)), Arc::new(Events::new(&self.page, id)));
        let t = self.core.clone().open_terminal(o.host_id, options, prompts, events).map_err(core_error)?;
        self.terminals.borrow_mut().insert(id, t);
        Ok(())
    }
    fn terminal(&self, id: u32) -> JsResult<Arc<Terminal>> {
        self.terminals.borrow().get(&id).cloned().ok_or_else(|| failed("this terminal is closed"))
    }
    pub fn terminal_write(&self, id: u32, data: Vec<u8>) {
        if let Ok(t) = self.terminal(id) {
            t.write(data);
        }
    }
    pub fn terminal_resize(&self, id: u32, cols: u16, rows: u16) {
        if let Ok(t) = self.terminal(id) {
            t.resize(PtySize { cols, rows, ..Default::default() });
        }
    }
    /// Holds the server back while the screen catches up.
    pub fn terminal_hold(&self, id: u32, hold: bool) {
        if let Ok(t) = self.terminal(id) {
            t.hold_output(hold);
        }
    }
    pub fn terminal_reconnect(&self, id: u32) {
        if let Ok(t) = self.terminal(id) {
            t.reconnect();
        }
    }
    pub fn terminal_close(&self, id: u32) {
        let t = self.terminals.borrow_mut().remove(&id);
        if let Some(t) = t {
            t.close();
        }
    }
    pub fn terminal_directory(&self, id: u32) -> Option<String> {
        self.terminal(id).ok()?.directory()
    }
    pub fn terminal_type_password(&self, id: u32) -> bool {
        self.terminal(id).is_ok_and(|t| t.type_password())
    }
    /// After the page was in the background: finds dead connections at once.
    pub async fn terminal_check(&self, id: u32) -> bool {
        match self.terminal(id) {
            Ok(t) => t.check().await,
            Err(_) => false,
        }
    }
    pub async fn terminal_suggestions(&self, id: u32) -> JsResult<String> {
        json(&self.terminal(id)?.suggestions().await)
    }
    pub async fn terminal_import_history(&self, id: u32) -> JsResult<u32> {
        self.terminal(id)?.import_history().await.map_err(core_error)
    }
    pub fn terminal_accept(&self, id: u32, suggestion: &str, run: bool) -> JsResult<()> {
        self.terminal(id)?.accept(parse(suggestion)?, run);
        Ok(())
    }
    pub async fn terminal_upload(&self, id: u32, name: String, data: Vec<u8>) -> JsResult<String> {
        self.terminal(id)?.send_for_paste(&name, &data).await.map_err(core_error)
    }
    pub fn terminal_is_recording(&self, id: u32) -> JsResult<bool> {
        Ok(self.terminal(id)?.is_recording())
    }
    pub fn terminal_record(&self, id: u32, on: bool) -> JsResult<Option<String>> {
        let t = self.terminal(id)?;
        if on {
            t.start_recording();
            return Ok(None);
        }
        Ok(t.stop_recording())
    }

    /// Runs a command without a terminal. `id` is where questions are asked.
    pub async fn run_command(&self, id: u32, host_id: String, command: String) -> JsResult<String> {
        let prompts = Arc::new(Prompts::new(&self.page, id));
        json(&self.core.clone().run_command(host_id, command, prompts).await.map_err(core_error)?)
    }
    pub async fn install_key(&self, id: u32, key_id: String, host_id: String) -> JsResult<()> {
        let prompts = Arc::new(Prompts::new(&self.page, id));
        self.core.clone().install_key(key_id, host_id, prompts).await.map_err(core_error)
    }

    /// Reads files of other apps and returns what is in them. Nothing is stored yet. `files` maps
    /// names, or paths in a chosen folder, to byte arrays.
    pub fn import_preview(&self, vault: String, files: js_sys::Map, password: Option<String>) -> JsResult<String> {
        let mut all = std::collections::HashMap::new();
        files.for_each(&mut |v, k| {
            all.insert(k.as_string().unwrap_or_default(), js_sys::Uint8Array::new(&v).to_vec());
        });
        let p = self.core.preview_import(vault, all, password).map_err(core_error)?;
        self.show_import(p)
    }
    /// A name and the bytes.
    pub fn export_files(&self, vault: String, format: &str, secrets: bool) -> JsResult<js_sys::Array> {
        let format = serde_json::from_value(format.into()).map_err(failed)?;
        let f = self.core.export_files(vault, format, secrets).map_err(core_error)?;
        Ok(js_sys::Array::of2(&f.name.into(), &js_sys::Uint8Array::from(f.data.as_slice()).into()))
    }
    fn show_import(&self, p: Arc<core_ffi::ImportPreview>) -> JsResult<String> {
        let text = json(&p.summary());
        *self.imports.borrow_mut() = Some(p);
        text
    }
    pub fn import_finish(&self, vault: String) -> JsResult<()> {
        let p = self.imports.borrow_mut().take().ok_or_else(|| failed("there is nothing to import"))?;
        self.core.finish_import(vault, p).map_err(core_error)
    }

    pub fn export_backup(&self, vaults: Vec<String>, passphrase: String, logs: bool) -> JsResult<Vec<u8>> {
        self.core.export_backup(vaults, passphrase, logs).map_err(core_error)
    }
    pub fn restore_backup(&self, vault: String, file: Vec<u8>, passphrase: String) -> JsResult<u32> {
        self.core.restore_backup(vault, file, passphrase).map_err(core_error)
    }
    pub fn read_log(&self, vault: String, id: String) -> JsResult<Vec<u8>> {
        self.core.read_log(vault, id).map_err(core_error)
    }
}
