use crate::{NetError, Result, SshConnection};
use futures::{stream, StreamExt, TryStreamExt};
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::rawsession::{Limits, RawSftpSession};
use russh_sftp::client::Config;
use russh_sftp::protocol::{FileAttributes, FileType, OpenFlags, StatusCode};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    File,
    Directory,
    Symlink,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub kind: FileKind,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: Option<u32>,
    /// Permission bits only, for example `0o644`.
    pub mode: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub owner: Option<String>,
    pub group: Option<String>,
    /// For links: what it points to, and whether that is a folder.
    pub link_target: Option<String>,
    pub links_to_directory: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct DiskSpace {
    pub total: u64,
    pub available: u64,
}

/// A file session. Clones share it.
#[derive(Clone)]
pub struct SftpClient {
    inner: Arc<Inner>,
}
struct Inner {
    raw: RawSftpSession,
    chunk: u32,
    home: String,
    _conn: SshConnection,
}

pub(crate) const IN_FLIGHT: usize = 64;

impl SftpClient {
    pub(crate) async fn open(conn: &SshConnection, command: Option<&str>) -> Result<Self> {
        let ch = conn.handle().channel_open_session().await?;
        match command {
            Some(c) => ch.exec(false, c).await?,
            None => ch.request_subsystem(false, "sftp").await?,
        }
        let config = Config { request_timeout_secs: 60, ..Default::default() };
        let mut raw = RawSftpSession::new_with_config(ch.into_stream(), config);
        let version = raw.init().await.map_err(|_| NetError::Refused("SFTP is not available on this server".into()))?;
        let mut chunk = 32 * 1024;
        if version.extensions.contains_key("limits@openssh.com") {
            if let Ok(l) = raw.limits().await {
                let max = |n: u64| if n == 0 { 32 * 1024 } else { n.min(255 * 1024) };
                chunk = max(l.max_read_len).min(max(l.max_write_len)) as u32;
                raw.set_limits(Limits::from(l));
            }
        }
        let home = raw.realpath(".").await.map_err(|e| fail(e, "."))?;
        let home = home.files.first().map(|f| decode(&f.filename)).unwrap_or_else(|| "/".into());
        Ok(Self { inner: Arc::new(Inner { raw, chunk, home, _conn: conn.clone() }) })
    }

    pub(crate) fn raw(&self) -> &RawSftpSession {
        &self.inner.raw
    }
    pub(crate) fn chunk(&self) -> u32 {
        self.inner.chunk
    }
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
    pub fn home(&self) -> &str {
        &self.inner.home
    }

    /// Folder contents, folders first. Links are followed to tell folders from files.
    pub async fn list(&self, path: &str) -> Result<Vec<FileEntry>> {
        let mut all = self.list_raw(path).await?;
        let links = stream::iter(all.iter_mut().filter(|e| e.kind == FileKind::Symlink));
        links
            .for_each_concurrent(32, |e| async {
                e.link_target = self.read_link(&e.path).await.ok();
                e.links_to_directory = self.stat(&e.path).await.is_ok_and(|t| t.kind == FileKind::Directory);
            })
            .await;
        all.sort_by_cached_key(|e| (e.kind != FileKind::Directory && !e.links_to_directory, e.name.to_lowercase()));
        Ok(all)
    }

    pub(crate) async fn list_raw(&self, path: &str) -> Result<Vec<FileEntry>> {
        let h = self.raw().opendir(encode(path)).await.map_err(|e| fail(e, path))?.handle;
        let mut all = vec![];
        let r = loop {
            match self.raw().readdir(h.clone()).await {
                Ok(n) => all.extend(n.files.iter().filter_map(|f| {
                    let name = decode(&f.filename);
                    // A name with a slash could write outside the folder being copied.
                    (name != "." && name != ".." && !name.is_empty() && !name.contains('/'))
                        .then(|| entry(name.clone(), join(path, &name), &f.attrs, &f.longname))
                })),
                Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => break Ok(all),
                Err(e) => break Err(fail(e, path)),
            }
        };
        let _ = self.raw().close(h).await;
        r
    }

    pub async fn stat(&self, path: &str) -> Result<FileEntry> {
        let a = self.raw().stat(encode(path)).await.map_err(|e| fail(e, path))?;
        Ok(entry(file_name(path).into(), path.into(), &a.attrs, ""))
    }
    pub async fn lstat(&self, path: &str) -> Result<FileEntry> {
        let a = self.raw().lstat(encode(path)).await.map_err(|e| fail(e, path))?;
        Ok(entry(file_name(path).into(), path.into(), &a.attrs, ""))
    }
    pub async fn exists(&self, path: &str) -> Result<bool> {
        match self.lstat(path).await {
            Ok(_) => Ok(true),
            Err(NetError::NotFound(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }
    pub async fn real_path(&self, path: &str) -> Result<String> {
        let path = match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", self.home()),
            _ => path.to_owned(),
        };
        let n = self.raw().realpath(encode(&path)).await.map_err(|e| fail(e, &path))?;
        n.files.first().map(|f| decode(&f.filename)).ok_or(NetError::NotFound(path))
    }
    pub async fn read_link(&self, path: &str) -> Result<String> {
        let n = self.raw().readlink(encode(path)).await.map_err(|e| fail(e, path))?;
        n.files.first().map(|f| decode(&f.filename)).ok_or_else(|| NetError::NotFound(path.into()))
    }
    pub async fn make_dir(&self, path: &str) -> Result<()> {
        self.raw().mkdir(encode(path), FileAttributes::empty()).await.map_err(|e| fail(e, path))?;
        Ok(())
    }
    /// Creates an empty file; fails if the name is taken.
    pub async fn create_file(&self, path: &str) -> Result<()> {
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE;
        let h = self.raw().open(encode(path), flags, FileAttributes::empty()).await.map_err(|e| fail(e, path))?;
        self.raw().close(h.handle).await.map_err(|e| fail(e, path))?;
        Ok(())
    }
    pub async fn symlink(&self, target: &str, link: &str) -> Result<()> {
        // OpenSSH has these the other way round from the standard, and everyone follows it.
        self.raw().symlink(encode(target), encode(link)).await.map_err(|e| fail(e, link))?;
        Ok(())
    }
    pub async fn rename(&self, from: &str, to: &str) -> Result<()> {
        if self.exists(to).await? {
            return Err(NetError::Refused(format!("“{}” already exists", file_name(to))));
        }
        self.raw().rename(encode(from), encode(to)).await.map_err(|e| fail(e, from))?;
        Ok(())
    }
    pub(crate) async fn replace(&self, from: &str, to: &str) -> Result<()> {
        if self.raw().posix_rename(encode(from), encode(to)).await.is_ok() {
            return Ok(());
        }
        if self.raw().rename(encode(from), encode(to)).await.is_ok() {
            return Ok(());
        }
        // Old servers refuse to rename over a file.
        self.raw().remove(encode(to)).await.map_err(|e| fail(e, to))?;
        self.raw().rename(encode(from), encode(to)).await.map_err(|e| fail(e, from))?;
        Ok(())
    }
    pub async fn set_mode(&self, path: &str, mode: u32) -> Result<()> {
        let a = FileAttributes { permissions: Some(mode & 0o7777), ..FileAttributes::empty() };
        self.raw().setstat(encode(path), a).await.map_err(|e| fail(e, path))?;
        Ok(())
    }
    /// Applies permissions to a folder and everything in it. Folders also get the execute bit
    /// wherever they get the read bit, or they could not be opened.
    pub async fn set_mode_recursive(&self, path: &str, mode: u32) -> Result<()> {
        let all = self.walk(path).await?;
        stream::iter(all.iter().filter(|e| e.kind != FileKind::Symlink).map(Ok))
            .try_for_each_concurrent(32, |e| async {
                let dir = if e.kind == FileKind::Directory { (mode & 0o444) >> 2 } else { 0 };
                self.set_mode(&e.path, mode | dir).await
            })
            .await
    }
    pub async fn set_owner(&self, path: &str, uid: u32, gid: u32) -> Result<()> {
        let a = FileAttributes { uid: Some(uid), gid: Some(gid), ..FileAttributes::empty() };
        self.raw().setstat(encode(path), a).await.map_err(|e| fail(e, path))?;
        Ok(())
    }
    pub(crate) async fn set_times(&self, path: &str, modified: u32) -> Result<()> {
        let a = FileAttributes { atime: Some(modified), mtime: Some(modified), ..FileAttributes::empty() };
        self.raw().setstat(encode(path), a).await.map_err(|e| fail(e, path))?;
        Ok(())
    }

    /// Everything below `path` and `path` itself, parents before children. Links are not followed.
    pub(crate) async fn walk(&self, path: &str) -> Result<Vec<FileEntry>> {
        let mut all = vec![self.lstat(path).await?];
        let mut level: Vec<_> = all.iter().filter(|e| e.kind == FileKind::Directory).map(|e| e.path.clone()).collect();
        while !level.is_empty() {
            let found: Vec<Vec<FileEntry>> =
                stream::iter(level).map(|d| async move { self.list_raw(&d).await }).buffered(16).try_collect().await?;
            let found: Vec<_> = found.into_iter().flatten().collect();
            level = found.iter().filter(|e| e.kind == FileKind::Directory).map(|e| e.path.clone()).collect();
            all.extend(found);
        }
        Ok(all)
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        if is_root(path) {
            return Err(NetError::Refused("the root folder cannot be deleted".into()));
        }
        let all = self.walk(path).await?;
        let (dirs, files): (Vec<_>, Vec<_>) = all.iter().partition(|e| e.kind == FileKind::Directory);
        stream::iter(files.into_iter().map(Ok))
            .try_for_each_concurrent(IN_FLIGHT, |e| async {
                self.raw().remove(encode(&e.path)).await.map_err(|x| fail(x, &e.path)).map(drop)
            })
            .await?;
        for d in dirs.iter().rev() {
            self.raw().rmdir(encode(&d.path)).await.map_err(|e| fail(e, &d.path))?;
        }
        Ok(())
    }

    pub async fn read_file(&self, path: &str, limit: u64) -> Result<Vec<u8>> {
        let size = self.stat(path).await?.size;
        if size > limit {
            return Err(NetError::Refused(format!("“{}” is too large to open here", file_name(path))));
        }
        let h = self.raw().open(encode(path), OpenFlags::READ, FileAttributes::empty()).await.map_err(|e| fail(e, path))?.handle;
        let mut out = vec![];
        // Read to the real end: files in /proc and /sys report a size of zero.
        let r = loop {
            match self.raw().read(h.clone(), out.len() as u64, self.chunk()).await {
                Ok(d) => out.extend(d.data),
                Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => break Ok(out),
                Err(e) => break Err(fail(e, path)),
            }
            if out.len() as u64 > limit {
                break Err(NetError::Refused(format!("“{}” is too large to open here", file_name(path))));
            }
        };
        let _ = self.raw().close(h).await;
        r
    }

    pub async fn write_file(&self, path: &str, data: &[u8]) -> Result<()> {
        crate::transfer::save(self, path, data).await
    }

    pub async fn disk_space(&self, path: &str) -> Result<DiskSpace> {
        let v = self.raw().statvfs(encode(path)).await.map_err(|e| fail(e, path))?;
        Ok(DiskSpace { total: v.blocks * v.fragment_size, available: v.blocks_avail * v.fragment_size })
    }
}

fn entry(name: String, path: String, a: &FileAttributes, longname: &str) -> FileEntry {
    // Owner names only come in the `ls -l` style line: mode, links, owner, group, …
    let mut words = longname.split_whitespace();
    let (owner, group) = (words.nth(2), words.next());
    FileEntry {
        name,
        path,
        kind: match a.permissions.map(|_| a.file_type()) {
            Some(FileType::Dir) => FileKind::Directory,
            Some(FileType::Symlink) => FileKind::Symlink,
            Some(FileType::Other) => FileKind::Other,
            _ => FileKind::File,
        },
        size: a.size.unwrap_or(0),
        modified: a.mtime,
        mode: a.permissions.map(|p| p & 0o7777),
        uid: a.uid,
        gid: a.gid,
        owner: owner.map(Into::into),
        group: group.map(Into::into),
        link_target: None,
        links_to_directory: false,
    }
}

pub(crate) fn fail(e: SftpError, path: &str) -> NetError {
    match e {
        SftpError::Status(s) => match s.status_code {
            StatusCode::NoSuchFile => NetError::NotFound(path.into()),
            StatusCode::PermissionDenied => NetError::PermissionDenied(path.into()),
            StatusCode::NoConnection | StatusCode::ConnectionLost => NetError::Lost(s.error_message),
            StatusCode::Failure if matches!(s.error_message.as_str(), "" | "Failure") => {
                NetError::Sftp(format!("the server could not complete this for “{path}”"))
            }
            StatusCode::OpUnsupported => NetError::Sftp("the server does not support this".into()),
            _ => NetError::Sftp(format!("{}: {path}", s.error_message)),
        },
        SftpError::Timeout => NetError::Lost("the server stopped responding".into()),
        SftpError::IO(e) | SftpError::UnexpectedBehavior(e) => NetError::Lost(e),
        e => NetError::Sftp(e.to_string()),
    }
}

fn is_root(path: &str) -> bool {
    let mut depth = 0u32;
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => depth = depth.saturating_sub(1),
            _ => depth += 1,
        }
    }
    depth == 0
}

pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}
pub(crate) fn file_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}
pub(crate) fn parent(path: &str) -> &str {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) => "/",
        Some((p, _)) => p,
        None => ".",
    }
}

// Server file names are bytes. Invalid UTF-8 bytes map to U+F780..U+F7FF and back when sent, so such
// files can still be opened, renamed and deleted.
const RAW: u32 = 0xF700;

pub(crate) fn decode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let raw = |out: &mut String, bytes: &[u8]| out.extend(bytes.iter().map(|b| char::from_u32(RAW + *b as u32).unwrap()));
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c as u32 {
                0xF780..=0xF7FF => raw(&mut out, c.encode_utf8(&mut [0; 4]).as_bytes()),
                _ => out.push(c),
            }
        }
        raw(&mut out, chunk.invalid());
    }
    out
}
pub(crate) fn encode(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len());
    for c in name.chars() {
        match c as u32 {
            n @ 0xF780..=0xF7FF => out.push((n - RAW) as u8),
            _ => out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_is_recognised() {
        for p in ["", "/", "//", "/.", "/./", "/a/..", "/a/../..", ".", "..", "../.."] {
            assert!(is_root(p), "{p}");
        }
        for p in ["/a", "a", "/a/b/..", "/..a", "../a"] {
            assert!(!is_root(p), "{p}");
        }
    }

    #[test]
    fn any_name_survives() {
        for name in [&b"plain"[..], "f\u{f7e9}é".as_bytes(), b"caf\xe9.txt", b"\xff\xfe\x80", "日本".as_bytes()] {
            assert_eq!(encode(&decode(name)), name);
        }
        assert_eq!(decode("naïve".as_bytes()), "naïve");
        assert_eq!((parent("/a/b/"), parent("/a"), parent("a"), file_name("/x/y/")), ("/a", "/", ".", "y"));
    }
}
