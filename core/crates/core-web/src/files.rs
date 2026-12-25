use crate::page::{Link, Prompts};
use crate::{core_error, failed, json, net_error, parse, Engine, JsResult};
use async_trait::async_trait;
use core_ffi::RemoteFiles;
use js_sys::{Promise, Uint8Array};
use net_ssh::{copy_between, Conflict, ConflictInfo, Endpoint, FileEntry, FileKind, NetError, Outside, Progress, TransferControl, TransferObserver};
use send_wrapper::SendWrapper;
use serde::Deserialize;
use serde_json::json;
use std::future::Future;
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    pub type PageFiles;
    /// Resolves to JSON: the entry itself, then everything in it.
    #[wasm_bindgen(method)]
    fn walk(this: &PageFiles, path: &str) -> Promise;
    /// Resolves to JSON: an entry or null.
    #[wasm_bindgen(method)]
    fn meta(this: &PageFiles, path: &str) -> Promise;
    #[wasm_bindgen(method)]
    fn make_dir(this: &PageFiles, path: &str) -> Promise;
    /// Resolves to a byte array.
    #[wasm_bindgen(method)]
    fn read_at(this: &PageFiles, path: &str, offset: f64, length: u32) -> Promise;
    #[wasm_bindgen(method)]
    fn write_at(this: &PageFiles, path: &str, offset: f64, data: Uint8Array) -> Promise;
    #[wasm_bindgen(method)]
    fn complete(this: &PageFiles, path: &str) -> Promise;
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    #[serde(default)]
    folder: bool,
    #[serde(default)]
    size: u64,
    modified: Option<u32>,
}
impl From<Entry> for FileEntry {
    fn from(e: Entry) -> Self {
        Self {
            name: e.path.rsplit('/').next().unwrap_or_default().to_owned(),
            path: e.path,
            kind: if e.folder { FileKind::Directory } else { FileKind::File },
            size: e.size,
            modified: e.modified,
            mode: None,
            uid: None,
            gid: None,
            owner: None,
            group: None,
            link_target: None,
            links_to_directory: false,
        }
    }
}

struct FromPage(SendWrapper<PageFiles>);
impl FromPage {
    fn wait(&self, p: Promise) -> impl Future<Output = Result<JsValue, NetError>> + Send {
        SendWrapper::new(async move {
            JsFuture::from(p).await.map_err(|e| {
                let text = e.dyn_ref::<js_sys::Error>().map(|e| String::from(e.message()));
                NetError::Other(text.or_else(|| e.as_string()).unwrap_or("the browser could not read or save this file".into()))
            })
        })
    }
    async fn text(&self, p: Promise) -> Result<String, NetError> {
        let p = self.wait(p);
        SendWrapper::new(async move { p.await.map(|v| v.as_string().unwrap_or("null".into())) }).await
    }
    async fn done(&self, p: Promise) -> Result<(), NetError> {
        let p = self.wait(p);
        SendWrapper::new(async move { p.await.map(drop) }).await
    }
}
fn read<T: for<'a> Deserialize<'a>>(text: &str) -> Result<T, NetError> {
    serde_json::from_str(text).map_err(|e| NetError::Other(e.to_string()))
}
// Each promise is made before the first wait and wrapped, so nothing here depends on a thread.
#[async_trait]
impl Outside for FromPage {
    async fn walk(&self, path: &str) -> Result<Vec<FileEntry>, NetError> {
        let p = SendWrapper::new(self.0.walk(path));
        let all: Vec<Entry> = read(&self.text(p.take()).await?)?;
        Ok(all.into_iter().map(Into::into).collect())
    }
    async fn meta(&self, path: &str) -> Result<Option<FileEntry>, NetError> {
        let p = SendWrapper::new(self.0.meta(path));
        Ok(read::<Option<Entry>>(&self.text(p.take()).await?)?.map(Into::into))
    }
    async fn make_dir(&self, path: &str) -> Result<(), NetError> {
        let p = SendWrapper::new(self.0.make_dir(path));
        self.done(p.take()).await
    }
    async fn read_at(&self, path: &str, offset: u64, len: usize) -> Result<Vec<u8>, NetError> {
        let p = self.wait(self.0.read_at(path, offset as f64, len as u32));
        SendWrapper::new(async move { p.await.map(|v| Uint8Array::new(&v).to_vec()) }).await
    }
    async fn write_at(&self, path: &str, offset: u64, data: Vec<u8>) -> Result<(), NetError> {
        let p = SendWrapper::new(self.0.write_at(path, offset as f64, Uint8Array::from(&data[..])));
        self.done(p.take()).await
    }
    async fn complete(&self, path: &str) -> Result<(), NetError> {
        let p = SendWrapper::new(self.0.complete(path));
        self.done(p.take()).await
    }
}

struct Observer(Link);
#[async_trait]
impl TransferObserver for Observer {
    fn progress(&self, p: Progress) {
        self.0.tell("progress", &p);
    }
    async fn conflict(&self, info: ConflictInfo) -> (Conflict, bool) {
        #[derive(Deserialize)]
        struct Answer {
            choice: Conflict,
            for_all: bool,
        }
        let a = self.0.ask(json!({ "ask": "conflict", "info": info })).await;
        a.and_then(|a| serde_json::from_value::<Answer>(a).ok()).map_or((Conflict::Skip, false), |a| (a.choice, a.for_all))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FileArgs {
    path: String,
    to: String,
    mode: u32,
    uid: u32,
    gid: u32,
}

#[wasm_bindgen]
impl Engine {
    /// Opens the files of a host. `id` names them from now on. Returns the home folder.
    pub async fn open_files(&self, id: u32, host_id: String, as_root: bool) -> JsResult<String> {
        let prompts = Arc::new(Prompts::new(&self.page, id));
        let f = self.core.clone().open_files(host_id, as_root, prompts).await.map_err(core_error)?;
        let home = f.home();
        self.files.borrow_mut().insert(id, f);
        Ok(home)
    }
    pub fn close_files(&self, id: u32) {
        self.files.borrow_mut().remove(&id);
    }
    fn remote(&self, id: u32) -> JsResult<Arc<RemoteFiles>> {
        self.files.borrow().get(&id).cloned().ok_or_else(|| failed("these files are closed"))
    }
    pub async fn files(&self, id: u32, op: String, args: String) -> JsResult<String> {
        let sftp = self.remote(id)?.sftp.clone();
        let a: FileArgs = parse(&args)?;
        let done = |r: net_ssh::Result<()>| r.map(|_| "null".to_owned()).map_err(net_error);
        match op.as_str() {
            "list" => json(&sftp.list(&a.path).await.map_err(net_error)?),
            "stat" => json(&sftp.stat(&a.path).await.map_err(net_error)?),
            "exists" => json(&sftp.exists(&a.path).await.map_err(net_error)?),
            "real_path" => json(&sftp.real_path(&a.path).await.map_err(net_error)?),
            "space" => json(&sftp.disk_space(&a.path).await.map_err(net_error)?),
            "make_dir" => done(sftp.make_dir(&a.path).await),
            "create" => done(sftp.create_file(&a.path).await),
            "symlink" => done(sftp.symlink(&a.to, &a.path).await),
            "rename" => done(sftp.rename(&a.path, &a.to).await),
            "mode" => done(sftp.set_mode(&a.path, a.mode).await),
            "mode_all" => done(sftp.set_mode_recursive(&a.path, a.mode).await),
            "owner" => done(sftp.set_owner(&a.path, a.uid, a.gid).await),
            "delete" => done(sftp.delete(&a.path).await),
            _ => Err(failed(format!("unknown operation {op}"))),
        }
    }
    pub async fn read_file(&self, id: u32, path: String, limit: f64) -> JsResult<Vec<u8>> {
        self.remote(id)?.sftp.read_file(&path, limit as u64).await.map_err(net_error)
    }
    pub async fn write_file(&self, id: u32, path: String, data: Vec<u8>) -> JsResult<()> {
        self.remote(id)?.sftp.write_file(&path, &data).await.map_err(net_error)
    }

    /// Copies a file or folder. `from` and `to` are ids of open files, or nothing for the page's own
    /// side, `outside`. Paths are complete, including the new name.
    #[allow(clippy::too_many_arguments)]
    pub async fn transfer(
        &self,
        id: u32,
        from: Option<u32>,
        from_path: String,
        to: Option<u32>,
        to_path: String,
        conflict: String,
        outside: Option<PageFiles>,
    ) -> JsResult<String> {
        let outside = outside.map(|o| Arc::new(FromPage(SendWrapper::new(o))) as Arc<dyn Outside>);
        let place = |id: Option<u32>, path: String| match id {
            Some(id) => Ok(Endpoint::Remote(self.remote(id)?.sftp.clone(), path)),
            None => outside.clone().map(|o| Endpoint::Outside(o, path)).ok_or_else(|| failed("no files were given")),
        };
        let (from, to) = (place(from, from_path)?, place(to, to_path)?);
        let conflict: Conflict = serde_json::from_value(conflict.into()).map_err(failed)?;
        let control = Arc::<TransferControl>::default();
        self.transfers.borrow_mut().insert(id, control.clone());
        let observer = Arc::new(Observer(Link::new(&self.page, id)));
        let r = copy_between(from, to, conflict, control, observer).await;
        self.transfers.borrow_mut().remove(&id);
        json(&r.map_err(net_error)?)
    }
    /// `pause`, `resume` or `cancel`.
    pub fn transfer_control(&self, id: u32, what: &str) {
        if let Some(t) = self.transfers.borrow().get(&id) {
            match what {
                "pause" => t.pause(),
                "resume" => t.resume(),
                _ => t.cancel(),
            }
        }
    }
}
