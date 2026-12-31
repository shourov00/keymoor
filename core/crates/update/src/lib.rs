//! Whether a newer Keymoor is out, and its file for this system. Each release carries `update.json`, which
//! lists its files with their SHA-256, and a signature of it made with the key of whoever makes the releases.
//! A file is only used once both match, so a changed file or list on the releases page is refused.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use reqwest;

pub const REPOSITORY: &str = "https://github.com/shourov00/keymoor";
pub const MANIFEST: &str = "update.json";
/// The public half of the release key, written by `release-key new`. Empty in a build that cannot update itself.
const PUBLIC_KEY: &str = include_str!("../release.pub");
const NOT_SET_UP: &str = "This copy of Keymoor was built without the key that checks updates. Get the new version from the releases page.";

/// How this copy was installed, which decides the file it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mac,
    Windows,
    Deb,
    Rpm,
    Tar,
    Android,
    Ios,
}

impl Kind {
    pub fn file(self, version: &str) -> String {
        let arm = cfg!(target_arch = "aarch64");
        match self {
            Kind::Mac => format!("Keymoor-{version}.dmg"),
            Kind::Windows => format!("Keymoor-{version}-Setup.exe"),
            Kind::Deb => format!("keymoor_{version}_{}.deb", if arm { "arm64" } else { "amd64" }),
            Kind::Rpm => format!("keymoor-{version}-1.{}.rpm", if arm { "aarch64" } else { "x86_64" }),
            Kind::Tar => format!("Keymoor-{version}-linux-{}.tar.gz", if arm { "aarch64" } else { "x86_64" }),
            Kind::Android => format!("Keymoor-{version}.apk"),
            Kind::Ios => format!("Keymoor-{version}.ipa"),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub files: BTreeMap<String, Entry>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    pub sha256: String,
    pub size: u64,
}

/// A newer version, and the file of it that this copy would install.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// The release on GitHub, with what is new.
    pub page: String,
    pub file: String,
    pub size: u64,
    #[serde(skip)]
    pub sha256: String,
}
impl Update {
    pub fn url(&self) -> String {
        format!("{REPOSITORY}/releases/download/v{}/{}", self.version, self.file)
    }
}

pub fn can_update() -> bool {
    key().is_some()
}
fn key() -> Option<VerifyingKey> {
    let bytes: [u8; 32] = STANDARD.decode(PUBLIC_KEY.trim()).ok()?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

/// Whether `a` is a later version than `b`, both like `0.15.0`.
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.trim_start_matches('v').split(['-', '+']).next().unwrap_or_default().split('.').map(|n| n.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (mut a, mut b) = (parts(a), parts(b));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// The update in a signed list, if it is newer than `current` and signed with `key`.
pub fn read(list: &[u8], signature: &str, key: &VerifyingKey, current: &str, kind: Kind) -> Result<Option<Update>, String> {
    let bytes: [u8; 64] = STANDARD.decode(signature.trim()).ok().and_then(|b| b.try_into().ok()).ok_or("The signature of the update list is damaged.")?;
    key.verify(list, &Signature::from_bytes(&bytes)).map_err(|_| "The update list is not signed with the key of Keymoor's releases. It was not used.")?;
    let m: Manifest = serde_json::from_slice(list).map_err(|e| format!("The update list could not be read: {e}"))?;
    if !newer(&m.version, current) {
        return Ok(None);
    }
    let file = kind.file(&m.version);
    let entry = m.files.get(&file).ok_or_else(|| format!("Version {} has no file for this system yet.", m.version))?;
    Ok(Some(Update { page: format!("{REPOSITORY}/releases/tag/v{}", m.version), version: m.version, file, size: entry.size, sha256: entry.sha256.clone() }))
}

/// `base` is where the caller set up certificates, such as Android, which only shows its own to Java.
fn client(base: reqwest::ClientBuilder) -> Result<reqwest::Client, String> {
    let agent = format!("Keymoor/{}", env!("CARGO_PKG_VERSION"));
    base.user_agent(agent).connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(60)).build().map_err(|e| e.to_string())
}
fn failed(e: reqwest::Error) -> String {
    format!("GitHub could not be reached: {}", e.without_url())
}

/// Asks the latest release on GitHub. `None` when this copy is the newest, or when a release has no list yet.
pub async fn check(base: reqwest::ClientBuilder, current: &str, kind: Kind) -> Result<Option<Update>, String> {
    let key = key().ok_or(NOT_SET_UP)?;
    let http = client(base)?;
    let get = |name: &str| http.get(format!("{REPOSITORY}/releases/latest/download/{name}")).send();
    let list = get(MANIFEST).await.map_err(failed)?;
    if list.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let list = list.error_for_status().map_err(failed)?.bytes().await.map_err(failed)?;
    let signature = get(&format!("{MANIFEST}.sig")).await.map_err(failed)?.error_for_status().map_err(failed)?.text().await.map_err(failed)?;
    read(&list, &signature, &key, current, kind)
}

fn hash_of(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let (mut h, mut f, mut b) = (Sha256::new(), std::fs::File::open(path)?, vec![0u8; 1 << 16]);
    loop {
        match f.read(&mut b)? {
            0 => return Ok(hex::encode(h.finalize())),
            n => h.update(&b[..n]),
        }
    }
}

/// Downloads the file into `folder` and returns it once its SHA-256 matches the signed list.
pub async fn fetch(base: reqwest::ClientBuilder, u: &Update, folder: &Path) -> Result<PathBuf, String> {
    use tokio::io::AsyncWriteExt;
    let words = |e: std::io::Error| format!("The update could not be saved: {e}");
    tokio::fs::create_dir_all(folder).await.map_err(words)?;
    let to = folder.join(&u.file);
    if hash_of(&to).is_ok_and(|h| h == u.sha256) {
        return Ok(to);
    }
    let half = folder.join(format!("{}.part", u.file));
    let mut r = client(base)?.get(u.url()).send().await.map_err(failed)?.error_for_status().map_err(failed)?;
    let mut out = tokio::fs::File::create(&half).await.map_err(words)?;
    let (mut h, mut got) = (Sha256::new(), 0u64);
    while let Some(piece) = r.chunk().await.map_err(failed)? {
        got += piece.len() as u64;
        if got > u.size {
            break;
        }
        h.update(&piece);
        out.write_all(&piece).await.map_err(words)?;
    }
    out.flush().await.map_err(words)?;
    drop(out);
    if got != u.size || hex::encode(h.finalize()) != u.sha256 {
        let _ = tokio::fs::remove_file(&half).await;
        return Err("The downloaded file does not match the signed list, so it was thrown away.".into());
    }
    tokio::fs::rename(&half, &to).await.map_err(words)?;
    Ok(to)
}

/// For `release-key`: the list of the files of `version` in `folder`, and its signature.
pub fn sign_folder(secret: &[u8; 32], folder: &Path, version: &str) -> std::io::Result<(String, String)> {
    let mut files = BTreeMap::new();
    for e in std::fs::read_dir(folder)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if e.file_type()?.is_file() && name.contains(version) && !name.ends_with(".part") {
            files.insert(name, Entry { sha256: hash_of(&e.path())?, size: e.metadata()?.len() });
        }
    }
    let list = serde_json::to_string_pretty(&Manifest { version: version.into(), files }).map_err(std::io::Error::other)? + "\n";
    let signature = STANDARD.encode(SigningKey::from_bytes(secret).sign(list.as_bytes()).to_bytes());
    Ok((list, signature))
}
pub fn public_of(secret: &[u8; 32]) -> String {
    STANDARD.encode(SigningKey::from_bytes(secret).verifying_key().to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("0.16.0", "0.15.0"));
        assert!(newer("0.15.10", "0.15.9"));
        assert!(newer("1.0", "0.99.99"));
        assert!(!newer("0.15.0", "0.15.0"));
        assert!(!newer("v0.15.0", "0.15"));
        assert!(!newer("0.14.9", "0.15.0"));
    }

    #[test]
    fn takes_only_what_the_key_signed() {
        let secret = [7u8; 32];
        let key = VerifyingKey::from_bytes(&STANDARD.decode(public_of(&secret)).unwrap().try_into().unwrap()).unwrap();
        let folder = std::env::temp_dir().join(format!("keymoor-update-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Keymoor-0.16.0.apk"), b"new app").unwrap();
        std::fs::write(folder.join("Keymoor-0.15.0.apk"), b"old app").unwrap();
        let (list, signature) = sign_folder(&secret, &folder, "0.16.0").unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(!list.contains("0.15.0.apk"));

        let u = read(list.as_bytes(), &signature, &key, "0.15.0", Kind::Android).unwrap().unwrap();
        assert_eq!((u.file.as_str(), u.size), ("Keymoor-0.16.0.apk", 7));
        assert_eq!(u.sha256, hex::encode(Sha256::digest(b"new app")));
        assert_eq!(u.url(), format!("{REPOSITORY}/releases/download/v0.16.0/Keymoor-0.16.0.apk"));
        assert_eq!(read(list.as_bytes(), &signature, &key, "0.16.0", Kind::Android), Ok(None));
        assert!(read(list.as_bytes(), &signature, &key, "0.15.0", Kind::Windows).unwrap_err().contains("no file"));

        let changed = list.replace("\"size\": 7", "\"size\": 8");
        assert!(read(changed.as_bytes(), &signature, &key, "0.15.0", Kind::Android).unwrap_err().contains("not signed"));
        let other = SigningKey::from_bytes(&[8u8; 32]).verifying_key();
        assert!(read(list.as_bytes(), &signature, &other, "0.15.0", Kind::Android).is_err());
    }
}
