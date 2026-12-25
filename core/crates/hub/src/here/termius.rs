//! Hands the page the database of Termius and the key it keeps in the system's keychain. The page
//! reads them, so nothing of it stays here.

use crate::access::User;
use crate::{Error, Result};
use axum::http::header;
use axum::response::IntoResponse;
use std::path::PathBuf;

const DATABASE: &str = "IndexedDB/file__0.indexeddb.leveldb";

fn places() -> Vec<PathBuf> {
    let from = |name: &str, rest: &str| std::env::var_os(name).map(|v| PathBuf::from(v).join(rest));
    if cfg!(windows) {
        let mut all: Vec<_> = from("APPDATA", "Termius").into_iter().collect();
        // The one from the Microsoft Store has a folder of its own.
        let packages = from("LOCALAPPDATA", "Packages").and_then(|p| std::fs::read_dir(p).ok());
        let store = packages.into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().contains("Termius"));
        all.extend(store.map(|e| e.path().join("LocalCache/Roaming/Termius")));
        return all;
    }
    if cfg!(target_os = "macos") {
        return from("HOME", "Library/Application Support/Termius").into_iter().collect();
    }
    let config = from("XDG_CONFIG_HOME", "Termius");
    let home = ["snap/termius-app/current/.config/Termius", ".config/Termius", ".var/app/com.termius.Termius/config/Termius"];
    config.into_iter().chain(home.iter().filter_map(|p| from("HOME", p))).collect()
}
pub fn folder() -> Option<PathBuf> {
    places().into_iter().map(|p| p.join(DATABASE)).find(|p| p.join("CURRENT").is_file())
}

/// The length of a JSON text with the key and each file's name and length, that text, and the files.
pub async fn fetch(_: User) -> Result<impl IntoResponse> {
    let words = |t: &str| Error::Invalid(t.into());
    let folder = folder().ok_or_else(|| words("There is no data of Termius on this computer. Install Termius, sign in, wait until your hosts appear, and try again."))?;
    let files = tokio::task::spawn_blocking(move || import_core::database_files(&folder)).await;
    let files = files.map_err(|e| Error::Internal(e.to_string()))?.map_err(|e| Error::Invalid(format!("Termius's data could not be read: {e}")))?;
    let key = key().await.map_err(Error::Invalid)?.ok_or_else(|| words("The key to Termius's data was not found. Open Termius once and try again."))?;
    let names: Vec<_> = files.iter().map(|(n, f)| (n, f.len())).collect();
    let head = serde_json::json!({ "key": key, "files": names }).to_string();
    let mut all = (head.len() as u32).to_le_bytes().to_vec();
    all.extend(head.as_bytes());
    files.values().for_each(|f| all.extend(f));
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], all))
}

#[cfg(windows)]
async fn key() -> Result<Option<String>, String> {
    use windows_sys::Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC};
    let name: Vec<u16> = "Termius/localKey\0".encode_utf16().collect();
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // Safe: Windows fills `found` only when it succeeds, and it is freed once.
    unsafe {
        if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
            return Ok(None);
        }
        let c = &*found;
        let secret = if c.CredentialBlobSize == 0 { vec![] } else { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec() };
        CredFree(found.cast());
        Ok(readable(secret))
    }
}
#[cfg(target_os = "linux")]
async fn key() -> Result<Option<String>, String> {
    use secret_service::{EncryptionType, SecretService};
    let words = |e: secret_service::Error| format!("the system's keychain did not open: {e}");
    let service = SecretService::connect(EncryptionType::Dh).await.map_err(words)?;
    for name in ["Termius", "termius-app"] {
        let found = service.search_items([("service", name), ("account", "localKey")].into()).await.map_err(words)?;
        for item in found.unlocked.iter().chain(&found.locked) {
            // Asks the user when the keychain is locked.
            item.unlock().await.map_err(words)?;
            if let Some(k) = readable(item.get_secret().await.map_err(words)?) {
                return Ok(Some(k));
            }
        }
    }
    Ok(None)
}
/// The app for the Mac is another one, which asks the Keychain itself. This is for trying out the rest.
#[cfg(target_os = "macos")]
async fn key() -> Result<Option<String>, String> {
    Ok(None)
}

/// Written by different versions as UTF-8 or as UTF-16.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn readable(secret: Vec<u8>) -> Option<String> {
    let text: Vec<u8> = secret.into_iter().filter(|b| *b != 0).collect();
    String::from_utf8(text).ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}
