//! Data goes into a `.part` file named after the source's size and date, so an interrupted copy resumes
//! if the source is unchanged and starts over if not. The final name appears only when complete.

use crate::sftp::{encode, fail, file_name, join, parent, IN_FLIGHT};
use crate::{FileEntry, FileKind, NetError, Result, SftpClient};
use async_trait::async_trait;
use futures::{stream, FutureExt, StreamExt, TryStreamExt};
use parking_lot::Mutex;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, SftpHandle, StatusCode};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use tokio::sync::watch;

#[derive(Clone)]
pub enum Endpoint {
    Local(PathBuf),
    Remote(SftpClient, String),
    Outside(Arc<dyn Outside>, String),
}

/// Files that are neither on a disk this program can open nor on a server: those a web page was
/// given by its user.
#[async_trait]
pub trait Outside: Send + Sync {
    /// The file or folder itself first, then everything in it, folders before their contents.
    async fn walk(&self, path: &str) -> Result<Vec<FileEntry>>;
    async fn meta(&self, path: &str) -> Result<Option<FileEntry>>;
    async fn make_dir(&self, path: &str) -> Result<()>;
    /// Up to `len` bytes; fewer only at the end of the file.
    async fn read_at(&self, path: &str, offset: u64, len: usize) -> Result<Vec<u8>>;
    /// Not necessarily in order.
    async fn write_at(&self, path: &str, offset: u64, data: Vec<u8>) -> Result<()>;
    /// A file is complete. Never called for one that failed.
    async fn complete(&self, path: &str) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    Ask,
    Overwrite,
    IfNewer,
    KeepBoth,
    Skip,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct ConflictInfo {
    pub path: String,
    pub source_size: u64,
    pub source_modified: Option<u32>,
    pub existing_size: u64,
    pub existing_modified: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ffi", uniffi(name = "TransferProgress"))]
#[derive(serde::Serialize)]
pub struct Progress {
    pub current: String,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// Bytes per second over the last moments.
    pub speed: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct TransferReport {
    pub files: u64,
    pub bytes: u64,
    pub skipped: u64,
    pub failed: Vec<FailedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct FailedFile {
    pub path: String,
    pub reason: String,
}

#[async_trait]
pub trait TransferObserver: Send + Sync {
    fn progress(&self, _p: Progress) {}
    /// Must not return [`Conflict::Ask`]. The second value applies the answer to all others.
    async fn conflict(&self, _info: ConflictInfo) -> (Conflict, bool) {
        (Conflict::Skip, false)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Run,
    Pause,
    Cancel,
}
/// Pause, resume and cancel. A cancelled transfer keeps its `.part` files for a later resume.
pub struct TransferControl(watch::Sender<Control>);
impl Default for TransferControl {
    fn default() -> Self {
        Self(watch::channel(Control::Run).0)
    }
}
impl TransferControl {
    pub fn pause(&self) {
        self.set(Control::Pause);
    }
    pub fn resume(&self) {
        self.set(Control::Run);
    }
    pub fn cancel(&self) {
        self.set(Control::Cancel);
    }
    fn set(&self, to: Control) {
        self.0.send_if_modified(|c| *c != Control::Cancel && std::mem::replace(c, to) != to);
    }
    async fn go(&self) -> Result<()> {
        let mut rx = self.0.subscribe();
        let c = *rx.wait_for(|c| *c != Control::Pause).await.map_err(|_| NetError::Cancelled)?;
        if c == Control::Cancel { Err(NetError::Cancelled) } else { Ok(()) }
    }
}

#[derive(Clone)]
enum Fs {
    Local,
    Remote(SftpClient),
    Outside(Arc<dyn Outside>),
}
enum Open {
    Local(Arc<std::fs::File>),
    Remote(SftpClient, SftpHandle, String),
    Outside(Arc<dyn Outside>, String),
}

fn local_err(e: std::io::Error, path: &str) -> NetError {
    match e.kind() {
        std::io::ErrorKind::NotFound => NetError::NotFound(path.into()),
        std::io::ErrorKind::PermissionDenied => NetError::PermissionDenied(path.into()),
        // Never "transient": the disk is at fault, not the network.
        _ => NetError::Other(format!("{path}: {e}")),
    }
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| NetError::Other(e.to_string()))?
}

fn local_entry(path: &Path, follow: bool) -> Result<FileEntry> {
    let text = path.to_string_lossy().into_owned();
    let m = if follow { path.metadata() } else { path.symlink_metadata() }.map_err(|e| local_err(e, &text))?;
    #[cfg(unix)]
    let mode = Some(std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o7777);
    #[cfg(not(unix))]
    let mode = None;
    Ok(FileEntry {
        name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        path: text,
        kind: match m.file_type() {
            t if t.is_dir() => FileKind::Directory,
            t if t.is_symlink() => FileKind::Symlink,
            t if t.is_file() => FileKind::File,
            _ => FileKind::Other,
        },
        size: m.len(),
        modified: m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as u32),
        mode,
        uid: None,
        gid: None,
        owner: None,
        group: None,
        link_target: None,
        links_to_directory: false,
    })
}

impl Fs {
    fn chunk(&self) -> u64 {
        match self {
            Fs::Local => 255 * 1024,
            Fs::Remote(c) => c.chunk() as u64,
            Fs::Outside(_) => 255 * 1024,
        }
    }
    async fn meta(&self, path: &str, follow: bool) -> Result<Option<FileEntry>> {
        let r = match self {
            Fs::Local => {
                let p = PathBuf::from(path);
                blocking(move || local_entry(&p, follow)).await
            }
            Fs::Remote(c) if follow => c.stat(path).await,
            Fs::Remote(c) => c.lstat(path).await,
            Fs::Outside(o) => return o.meta(path).await,
        };
        match r {
            Err(NetError::NotFound(_)) => Ok(None),
            r => r.map(Some),
        }
    }
    async fn walk(&self, path: &str) -> Result<Vec<FileEntry>> {
        match self {
            Fs::Remote(c) => c.walk(path).await,
            Fs::Outside(o) => o.walk(path).await,
            Fs::Local => {
                let root = PathBuf::from(path);
                blocking(move || {
                    let mut all = vec![local_entry(&root, false)?];
                    let mut i = 0;
                    while i < all.len() {
                        if all[i].kind == FileKind::Directory {
                            let dir = all[i].path.clone();
                            for e in std::fs::read_dir(&dir).map_err(|e| local_err(e, &dir))? {
                                all.push(local_entry(&e.map_err(|e| local_err(e, &dir))?.path(), false)?);
                            }
                        }
                        i += 1;
                    }
                    Ok(all)
                })
                .await
            }
        }
    }
    async fn make_dir(&self, path: &str) -> Result<()> {
        if self.meta(path, true).await?.is_some_and(|m| m.kind == FileKind::Directory) {
            return Ok(());
        }
        match self {
            Fs::Local => std::fs::create_dir(path).map_err(|e| local_err(e, path)),
            Fs::Remote(c) => c.make_dir(path).await,
            Fs::Outside(o) => o.make_dir(path).await,
        }
    }
    async fn read_link(&self, path: &str) -> Result<String> {
        match self {
            Fs::Local => Ok(std::fs::read_link(path).map_err(|e| local_err(e, path))?.to_string_lossy().into_owned()),
            Fs::Remote(c) => c.read_link(path).await,
            Fs::Outside(_) => Err(NetError::Refused("links cannot be copied here".into())),
        }
    }
    async fn symlink(&self, target: &str, link: &str) -> Result<()> {
        match self {
            #[cfg(unix)]
            Fs::Local => std::os::unix::fs::symlink(target, link).map_err(|e| local_err(e, link)),
            #[cfg(not(unix))]
            Fs::Local => Err(NetError::Refused("links are not supported here".into())),
            Fs::Remote(c) => c.symlink(target, link).await,
            Fs::Outside(_) => Err(NetError::Refused("links cannot be copied here".into())),
        }
    }
    async fn remove(&self, path: &str) -> Result<()> {
        match self {
            Fs::Local => std::fs::remove_file(path).map_err(|e| local_err(e, path)),
            Fs::Remote(c) => c.raw().remove(encode(path)).await.map(drop).map_err(|e| fail(e, path)),
            Fs::Outside(_) => Ok(()),
        }
    }
    async fn replace(&self, from: &str, to: &str) -> Result<()> {
        match self {
            Fs::Local => std::fs::rename(from, to).map_err(|e| local_err(e, to)),
            Fs::Remote(c) => c.replace(from, to).await,
            Fs::Outside(_) => Ok(()),
        }
    }
    async fn real_path(&self, path: &str) -> Result<String> {
        match self {
            Fs::Local => Ok(std::fs::canonicalize(path).map_err(|e| local_err(e, path))?.to_string_lossy().into_owned()),
            Fs::Remote(c) => c.real_path(path).await,
            Fs::Outside(_) => Ok(path.to_owned()),
        }
    }
    /// Permissions and date; failing to set them does not fail the copy.
    async fn finish(&self, path: &str, mode: Option<u32>, modified: Option<u32>) {
        match self {
            Fs::Local => {
                #[cfg(unix)]
                if let Some(m) = mode {
                    let _ = std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(m));
                }
                if let Some(t) = modified {
                    let time = UNIX_EPOCH + Duration::from_secs(t as u64);
                    let _ = std::fs::File::options().write(true).open(path).and_then(|f| f.set_modified(time));
                }
            }
            Fs::Remote(c) => {
                if let Some(m) = mode {
                    let _ = c.set_mode(path, m).await;
                }
                if let Some(t) = modified {
                    let _ = c.set_times(path, t).await;
                }
            }
            Fs::Outside(_) => {}
        }
    }
    async fn open(&self, path: &str, write: bool, truncate: bool) -> Result<Open> {
        match self {
            Fs::Local => {
                let p = path.to_owned();
                blocking(move || {
                    let mut o = std::fs::File::options();
                    o.read(!write).write(write).create(write).truncate(truncate);
                    // Private until the final permissions are set.
                    #[cfg(unix)]
                    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
                    Ok(Open::Local(Arc::new(o.open(&p).map_err(|e| local_err(e, &p))?)))
                })
                .await
            }
            Fs::Remote(c) => {
                let mut f = if write { OpenFlags::WRITE | OpenFlags::CREATE } else { OpenFlags::READ };
                if truncate {
                    f |= OpenFlags::TRUNCATE;
                }
                let a = if write { FileAttributes { permissions: Some(0o600), ..FileAttributes::empty() } } else { FileAttributes::empty() };
                let h = c.raw().open(encode(path), f, a).await.map_err(|e| fail(e, path))?.handle;
                Ok(Open::Remote(c.clone(), h, path.into()))
            }
            Fs::Outside(o) => Ok(Open::Outside(o.clone(), path.into())),
        }
    }
}

impl Open {
    /// Up to `len` bytes; fewer only at the end of the file.
    async fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        match self {
            Open::Local(f) => {
                let f = f.clone();
                #[cfg(not(unix))]
                let _ = f;
                #[cfg(not(unix))]
                return Err(NetError::Other("there are no files on this device".into()));
                #[cfg(unix)]
                blocking(move || {
                    use std::os::unix::fs::FileExt;
                    let mut buf = vec![0; len];
                    let mut n = 0;
                    while n < len {
                        match f.read_at(&mut buf[n..], offset + n as u64)? {
                            0 => break,
                            k => n += k,
                        }
                    }
                    buf.truncate(n);
                    Ok(buf)
                })
                .await
            }
            Open::Remote(c, h, path) => {
                let mut out = Vec::new();
                while out.len() < len {
                    match c.raw().read(h.clone(), offset + out.len() as u64, (len - out.len()) as u32).await {
                        Ok(d) if out.is_empty() => out = d.data,
                        Ok(d) => out.extend(d.data),
                        Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => break,
                        Err(e) => return Err(fail(e, path)),
                    }
                }
                Ok(out)
            }
            Open::Outside(o, path) => o.read_at(path, offset, len).await,
        }
    }
    async fn write_at(&self, offset: u64, data: Vec<u8>) -> Result<()> {
        match self {
            Open::Local(f) => {
                let f = f.clone();
                #[cfg(not(unix))]
                let _ = (f, data);
                #[cfg(not(unix))]
                return Err(NetError::Other("there are no files on this device".into()));
                #[cfg(unix)]
                blocking(move || {
                    use std::os::unix::fs::FileExt;
                    f.write_all_at(&data, offset).map_err(|e| NetError::Other(e.to_string()))
                })
                .await
            }
            Open::Remote(c, h, path) => c.raw().write(h.clone(), offset, data).await.map(drop).map_err(|e| fail(e, path)),
            Open::Outside(o, path) => o.write_at(path, offset, data).await,
        }
    }
    async fn close(self) -> Result<()> {
        match self {
            Open::Local(_) => Ok(()),
            // Some servers only report a full disk here.
            Open::Remote(c, h, path) => c.raw().close(h).await.map(drop).map_err(|e| fail(e, &path)),
            Open::Outside(..) => Ok(()),
        }
    }
}

impl Endpoint {
    fn split(&self) -> Result<(Fs, String)> {
        match self {
            Endpoint::Local(p) => {
                let p = p.to_str().ok_or_else(|| NetError::Other("this file name is not valid text".into()))?;
                Ok((Fs::Local, p.to_owned()))
            }
            Endpoint::Remote(c, p) => Ok((Fs::Remote(c.clone()), p.clone())),
            Endpoint::Outside(o, p) => Ok((Fs::Outside(o.clone()), p.clone())),
        }
    }
}

struct Job {
    from: Fs,
    to: Fs,
    control: Arc<TransferControl>,
    observer: Arc<dyn TransferObserver>,
    policy: tokio::sync::Mutex<Conflict>,
    bytes: AtomicU64,
    files: AtomicU64,
    skipped: AtomicU64,
    copied: AtomicU64,
    current: Mutex<String>,
    failed: Mutex<Vec<FailedFile>>,
}

/// `to` is the full destination path. Per-file problems go in the report; a lost connection or cancel
/// ends the transfer, and running it again resumes.
pub async fn copy_between(
    from: Endpoint,
    to: Endpoint,
    conflict: Conflict,
    control: Arc<TransferControl>,
    observer: Arc<dyn TransferObserver>,
) -> Result<TransferReport> {
    // Boxed so that callers can run it as a background task.
    run(from, to, conflict, control, observer).boxed().await
}

async fn run(
    from: Endpoint,
    to: Endpoint,
    conflict: Conflict,
    control: Arc<TransferControl>,
    observer: Arc<dyn TransferObserver>,
) -> Result<TransferReport> {
    let (from_fs, source) = from.split()?;
    let (to_fs, target) = to.split()?;
    let same = match (&from_fs, &to_fs) {
        (Fs::Local, Fs::Local) => true,
        (Fs::Remote(a), Fs::Remote(b)) => a.same_as(b),
        _ => false,
    };
    let inside = |a: &str, b: &str| a == b || a.strip_prefix(b).is_some_and(|r| r.starts_with('/'));
    if same && inside(target.trim_end_matches('/'), source.trim_end_matches('/')) && conflict != Conflict::KeepBoth {
        return Err(NetError::Refused("a folder cannot be copied into itself".into()));
    }
    // Links given directly are followed; links found inside a folder are copied as links.
    let mut plan = from_fs.walk(&source).await?;
    if plan[0].kind == FileKind::Symlink {
        let real = from_fs.real_path(&source).await?;
        plan = from_fs.walk(&real).await?;
    }
    let root = plan[0].path.clone();
    let (files_total, bytes_total) = plan
        .iter()
        .filter(|e| e.kind == FileKind::File)
        .fold((0, 0), |(n, b), e| (n + 1, b + e.size));
    let job = Job {
        from: from_fs,
        to: to_fs,
        control: control.clone(),
        observer: observer.clone(),
        policy: tokio::sync::Mutex::new(conflict),
        bytes: AtomicU64::new(0),
        files: AtomicU64::new(0),
        skipped: AtomicU64::new(0),
        copied: AtomicU64::new(0),
        current: Mutex::new(String::new()),
        failed: Mutex::new(vec![]),
    };
    let progress = |speed| Progress {
        current: job.current.lock().clone(),
        files_done: job.files.load(Relaxed),
        files_total,
        bytes_done: job.bytes.load(Relaxed),
        bytes_total,
        speed,
    };
    let report = async {
        let (mut last, mut speed) = (0, 0f64);
        loop {
            let now = job.bytes.load(Relaxed);
            speed = speed * 0.8 + (now.saturating_sub(last) * 5) as f64 * 0.2;
            last = now;
            observer.progress(progress(speed as u64));
            crate::rt::sleep(Duration::from_millis(200)).await;
        }
    };
    let dest = |e: &FileEntry| match e.path[root.len()..].trim_start_matches('/') {
        "" => target.clone(),
        rel => join(&target, rel),
    };
    let work = async {
        // Folders in order (parents first), then files, small ones side by side.
        for d in plan.iter().filter(|e| e.kind == FileKind::Directory) {
            control.go().await?;
            job.note(&d.path, job.to.make_dir(&dest(d)).await)?;
        }
        let rest: Vec<_> =
            plan.iter().filter(|e| e.kind != FileKind::Directory).map(|e| job.copy_one(e.clone(), dest(e)).boxed()).collect();
        stream::iter(rest).buffer_unordered(8).try_collect::<()>().await?;
        // Dates and permissions of folders last: adding files changes the date, and a read-only
        // folder could not be filled.
        for d in plan.iter().rev().filter(|e| e.kind == FileKind::Directory) {
            job.to.finish(&dest(d), d.mode, None).await;
        }
        Ok::<_, NetError>(())
    };
    tokio::select! {
        r = work => r?,
        _ = report => unreachable!("the progress loop never ends"),
    }
    observer.progress(progress(0));
    let failed = std::mem::take(&mut *job.failed.lock());
    Ok(TransferReport {
        files: job.copied.load(Relaxed),
        bytes: job.bytes.load(Relaxed),
        skipped: job.skipped.load(Relaxed),
        failed,
    })
}

impl Job {
    /// Keeps going after a problem with one file, stops when nothing else can succeed either.
    fn note(&self, path: &str, r: Result<()>) -> Result<()> {
        match r {
            Err(e) if matches!(e, NetError::Cancelled) || e.is_transient() => Err(e),
            Err(e) => {
                self.failed.lock().push(FailedFile { path: path.into(), reason: e.to_string() });
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    async fn copy_one(&self, e: FileEntry, to: String) -> Result<()> {
        self.control.go().await?;
        *self.current.lock() = e.name.clone();
        let r = self.copy_entry(&e, to).await;
        self.note(&e.path, r)
    }

    async fn copy_entry(&self, e: &FileEntry, mut to: String) -> Result<()> {
        if e.kind == FileKind::Other {
            return Err(NetError::Refused("devices, sockets and pipes cannot be copied".into()));
        }
        let mut mode = e.mode;
        if let Some(old) = self.to.meta(&to, false).await? {
            match self.decide(e, &old, &to).await {
                Conflict::Skip => {
                    self.skipped.fetch_add(1, Relaxed);
                    self.files.fetch_add(1, Relaxed);
                    self.bytes.fetch_add(e.size, Relaxed);
                    return Ok(());
                }
                Conflict::KeepBoth => to = self.free_name(&to).await?,
                _ if old.kind == FileKind::Directory => {
                    return Err(NetError::Refused("a folder with this name is in the way".into()))
                }
                _ if e.kind == FileKind::Symlink => self.to.remove(&to).await?,
                _ if old.kind == FileKind::Symlink => {
                    // Write through the link, as any editor would.
                    if let Ok(real) = self.to.real_path(&to).await {
                        to = real;
                    }
                }
                // The server's permissions win over those of the copy being uploaded.
                _ => mode = old.mode,
            }
        }
        if e.kind == FileKind::Symlink {
            self.to.symlink(&self.from.read_link(&e.path).await?, &to).await?;
        } else {
            self.copy_file(e, &to, mode).await?;
            self.files.fetch_add(1, Relaxed);
        }
        self.copied.fetch_add(1, Relaxed);
        Ok(())
    }

    async fn decide(&self, new: &FileEntry, old: &FileEntry, to: &str) -> Conflict {
        // Holding the lock asks one question at a time.
        let mut policy = self.policy.lock().await;
        let mut c = *policy;
        if c == Conflict::Ask {
            let info = ConflictInfo {
                path: to.into(),
                source_size: new.size,
                source_modified: new.modified,
                existing_size: old.size,
                existing_modified: old.modified,
            };
            let (answer, all) = self.observer.conflict(info).await;
            c = if answer == Conflict::Ask { Conflict::Skip } else { answer };
            if all {
                *policy = c;
            }
        }
        match c {
            Conflict::IfNewer if new.modified > old.modified => Conflict::Overwrite,
            Conflict::IfNewer => Conflict::Skip,
            c => c,
        }
    }

    async fn free_name(&self, path: &str) -> Result<String> {
        let (dir, name) = (parent(path), file_name(path));
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => name.split_at(i),
            _ => (name, ""),
        };
        for n in 2..10_000 {
            let p = join(dir, &format!("{stem} {n}{ext}"));
            if self.to.meta(&p, false).await?.is_none() {
                return Ok(p);
            }
        }
        Err(NetError::Refused("no free name left".into()))
    }

    async fn copy_file(&self, e: &FileEntry, to: &str, mode: Option<u32>) -> Result<()> {
        let source = self.from.open(&e.path, false, false).await?;
        let chunk = self.from.chunk().min(self.to.chunk());
        // Outside there is nothing to resume from: it keeps a file only when told it is complete.
        let outside = matches!(self.to, Fs::Outside(_));
        let part = if outside { to.to_owned() } else { part_name(to, e.size, e.modified) };
        let window = chunk * IN_FLIGHT as u64;
        // Chunks arrive out of order, but never more than one window apart, so everything before
        // the last window is certainly complete.
        let done = if outside { 0 } else { self.to.meta(&part, false).await.ok().flatten().map_or(0, |m| m.size) };
        let start = if done > e.size { 0 } else { done.saturating_sub(window) / chunk * chunk };
        let (sink, in_place) = match self.to.open(&part, true, start == 0).await {
            Ok(s) => (s, outside),
            // A writable file in a folder that is not: overwrite the file itself.
            Err(NetError::PermissionDenied(_)) if self.to.meta(to, true).await?.is_some() => {
                (self.to.open(to, true, true).await?, true)
            }
            Err(e) => return Err(e),
        };
        let start = if in_place { 0 } else { start };
        self.bytes.fetch_add(start, Relaxed);
        let counted = AtomicU64::new(start);
        let end = AtomicU64::new(u64::MAX);
        let copy = |i: u64| {
            let (source, sink, counted, end) = (&source, &sink, &counted, &end);
            async move {
                let offset = start + i * chunk;
                if offset >= end.load(Relaxed) {
                    return Ok::<_, NetError>(false);
                }
                self.control.go().await?;
                let data = source.read_at(offset, chunk as usize).await?;
                let n = data.len() as u64;
                if n > 0 {
                    sink.write_at(offset, data).await?;
                    self.bytes.fetch_add(n, Relaxed);
                    counted.fetch_add(n, Relaxed);
                }
                if n < chunk {
                    end.fetch_min(offset + n, Relaxed);
                }
                Ok(n == chunk)
            }
        };
        // Reads on past the announced size, so files that grow or report no size come out whole.
        let r: Result<()> = async {
            let expected = (e.size.saturating_sub(start)) / chunk + 1;
            let mut full = stream::iter(0..expected).map(copy).buffered(IN_FLIGHT);
            let mut last = true;
            while let Some(f) = full.try_next().await? {
                last = f;
            }
            let mut i = expected;
            while last {
                last = copy(i).await?;
                i += 1;
            }
            Ok(())
        }
        .await;
        let _ = source.close().await;
        let closed = sink.close().await;
        if let Err(x) = r.and(closed) {
            // Take this file out of the count again: it will be counted when it is retried.
            self.bytes.fetch_sub(counted.load(Relaxed), Relaxed);
            return Err(x);
        }
        if counted.load(Relaxed) < e.size {
            return Err(NetError::Other("the file became shorter while it was being copied".into()));
        }
        if let Fs::Outside(o) = &self.to {
            o.complete(to).await?;
        }
        if !in_place {
            self.to.finish(&part, mode, e.modified).await;
            self.to.replace(&part, to).await?;
        }
        Ok(())
    }
}

fn part_name(to: &str, size: u64, modified: Option<u32>) -> String {
    let name = file_name(to);
    let h = Sha256::digest(format!("{name}\0{size}\0{modified:?}"));
    let cut = name.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|n| *n <= 200).last().unwrap_or(0);
    join(parent(to), &format!(".{}.{:02x}{:02x}{:02x}{:02x}.part", &name[..cut], h[0], h[1], h[2], h[3]))
}

pub(crate) async fn save(c: &SftpClient, path: &str, data: &[u8]) -> Result<()> {
    let fs = Fs::Remote(c.clone());
    let to = if fs.meta(path, false).await?.is_some() { fs.real_path(path).await? } else { path.to_owned() };
    let old = fs.meta(&to, true).await?;
    let part = part_name(&to, data.len() as u64, None);
    let (sink, in_place) = match fs.open(&part, true, true).await {
        Ok(s) => (s, false),
        Err(NetError::PermissionDenied(_)) if old.is_some() => (fs.open(&to, true, true).await?, true),
        Err(e) => return Err(e),
    };
    let chunk = c.chunk() as usize;
    let written: Result<()> = stream::iter(data.chunks(chunk).enumerate().map(Ok))
        .try_for_each_concurrent(IN_FLIGHT, |(i, d)| sink.write_at((i * chunk) as u64, d.to_vec()))
        .await;
    let r = written.and(sink.close().await);
    if in_place {
        return r;
    }
    if r.is_err() {
        let _ = fs.remove(&part).await;
        return r;
    }
    fs.finish(&part, Some(old.and_then(|o| o.mode).unwrap_or(0o644)), None).await;
    fs.replace(&part, &to).await
}
