use crate::connect::ConnectionPrompts;
use crate::{run, Core, Result};
use async_trait::async_trait;
use net_ssh::{copy_between, Conflict, ConflictInfo, DiskSpace, Endpoint, FileEntry, Progress, SftpClient, TransferControl, TransferObserver, TransferReport};
use std::sync::Arc;

/// Files on a server. Listing, transfers and edits can run at the same time.
#[derive(uniffi::Object)]
pub struct RemoteFiles {
    pub sftp: SftpClient,
}

/// Starts the server's SFTP program as root, for users who may do so without a password.
const AS_ROOT: &str = "for p in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server /usr/lib/ssh/sftp-server \
    /usr/libexec/sftp-server /usr/lib/sftp-server; do [ -x \"$p\" ] && exec sudo -n \"$p\"; done; exit 1";

#[uniffi::export]
impl Core {
    pub async fn open_files(self: Arc<Self>, host_id: String, as_root: bool, prompts: Arc<dyn ConnectionPrompts>) -> Result<Arc<RemoteFiles>> {
        run(async move {
            let open = |c: net_ssh::SshConnection| async move { if as_root { c.open_sftp_with(AS_ROOT).await } else { c.open_sftp().await } };
            let sftp = match open(self.connection(&host_id, prompts.clone(), false).await?).await {
                Err(e) if !as_root && crate::connect::channel_refused(&e) => open(self.connection(&host_id, prompts, true).await?).await?,
                r => r?,
            };
            Ok(Arc::new(RemoteFiles { sftp }))
        })
        .await
    }
}

trait Pass {
    type As<'a>
    where
        Self: 'a;
    fn pass(&self) -> Self::As<'_>;
}
impl Pass for String {
    type As<'a> = &'a str;
    fn pass(&self) -> &str {
        self
    }
}
impl Pass for Vec<u8> {
    type As<'a> = &'a [u8];
    fn pass(&self) -> &[u8] {
        self
    }
}
impl Pass for u32 {
    type As<'a> = u32;
    fn pass(&self) -> u32 {
        *self
    }
}
impl Pass for u64 {
    type As<'a> = u64;
    fn pass(&self) -> u64 {
        *self
    }
}

macro_rules! forward {
    ($($(#[$m:meta])* $name:ident($($a:ident: $t:ty),*) -> $r:ty;)*) => {
        #[uniffi::export]
        impl RemoteFiles {
            $($(#[$m])* pub async fn $name(&self, $($a: $t),*) -> Result<$r> {
                let sftp = self.sftp.clone();
                run(async move { Ok(sftp.$name($($a.pass()),*).await?) }).await
            })*
        }
    };
}
forward! {
    list(path: String) -> Vec<FileEntry>;
    stat(path: String) -> FileEntry;
    exists(path: String) -> bool;
    real_path(path: String) -> String;
    make_dir(path: String) -> ();
    create_file(path: String) -> ();
    symlink(target: String, link: String) -> ();
    rename(from: String, to: String) -> ();
    set_mode(path: String, mode: u32) -> ();
    /// Applies to everything inside a folder too.
    set_mode_recursive(path: String, mode: u32) -> ();
    set_owner(path: String, uid: u32, gid: u32) -> ();
    /// Deletes a file, or a folder with everything in it.
    delete(path: String) -> ();
    /// Fails for files larger than `limit`.
    read_file(path: String, limit: u64) -> Vec<u8>;
    /// Replaces the file only once all of it has arrived.
    write_file(path: String, data: Vec<u8>) -> ();
    disk_space(path: String) -> DiskSpace;
}
#[uniffi::export]
impl RemoteFiles {
    pub fn home(&self) -> String {
        self.sftp.home().to_owned()
    }
}

#[derive(Clone, uniffi::Enum)]
pub enum Place {
    Local { path: String },
    Remote { files: Arc<RemoteFiles>, path: String },
}
impl Place {
    fn endpoint(self) -> Endpoint {
        match self {
            Self::Local { path } => Endpoint::Local(path.into()),
            Self::Remote { files, path } => Endpoint::Remote(files.sftp.clone(), path),
        }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ConflictAnswer {
    /// Anything but `ask`.
    pub choice: Conflict,
    /// For all further conflicts of this transfer.
    pub for_all: bool,
}

#[uniffi::export(with_foreign)]
#[async_trait]
pub trait TransferEvents: Send + Sync {
    fn progress(&self, progress: Progress);
    async fn conflict(&self, info: ConflictInfo) -> ConflictAnswer;
}
struct Observer(Arc<dyn TransferEvents>);
#[async_trait]
impl TransferObserver for Observer {
    fn progress(&self, p: Progress) {
        self.0.progress(p);
    }
    async fn conflict(&self, info: ConflictInfo) -> (Conflict, bool) {
        let a = self.0.conflict(info).await;
        (if a.choice == Conflict::Ask { Conflict::Skip } else { a.choice }, a.for_all)
    }
}

#[derive(uniffi::Object)]
pub struct Transfer {
    from: Place,
    to: Place,
    conflict: Conflict,
    control: Arc<TransferControl>,
}

#[uniffi::export]
impl Transfer {
    /// `to` is the full destination path, including the new name.
    #[uniffi::constructor]
    pub fn new(from: Place, to: Place, conflict: Conflict) -> Arc<Self> {
        Arc::new(Self { from, to, conflict, control: Default::default() })
    }
    /// Copies until finished or cancelled. Running a cancelled or failed transfer again continues
    /// where it stopped, if it is a new `Transfer` with the same places.
    pub async fn run(&self, events: Arc<dyn TransferEvents>) -> Result<TransferReport> {
        let (from, to) = (self.from.clone().endpoint(), self.to.clone().endpoint());
        let (conflict, control) = (self.conflict, self.control.clone());
        run(async move { Ok(copy_between(from, to, conflict, control, Arc::new(Observer(events))).await?) }).await
    }
    pub fn pause(&self) {
        self.control.pause();
    }
    pub fn resume(&self) {
        self.control.resume();
    }
    pub fn cancel(&self) {
        self.control.cancel();
    }
}
