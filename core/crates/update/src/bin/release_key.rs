//! The key that signs releases, so that installed apps accept their updates.
//!
//! release-key new <secret file>                 makes the key once; keep a backup of the file
//! release-key sign <secret file> <folder> <version>  writes update.json and update.json.sig into the folder

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use std::path::{Path, PathBuf};
use std::process::exit;

const PUBLIC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/release.pub");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["new", secret] => new(Path::new(secret)),
        ["sign", secret, folder, version] => sign(Path::new(secret), Path::new(folder), version),
        _ => Err("release-key new <secret file> | release-key sign <secret file> <folder> <version>".into()),
    };
    if let Err(e) = done {
        eprintln!("{e}");
        exit(1);
    }
}

fn new(secret: &Path) -> Result<(), String> {
    if secret.exists() {
        return Err(format!("{} exists already. A new key would stop every installed app from updating.", secret.display()));
    }
    if std::fs::read_to_string(PUBLIC).is_ok_and(|p| !p.trim().is_empty()) {
        return Err(format!("{PUBLIC} holds a key already. Installed apps only accept that one."));
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
    write_private(secret, &STANDARD.encode(seed))?;
    std::fs::write(PUBLIC, update::public_of(&seed) + "\n").map_err(|e| e.to_string())?;
    println!("Made {}. Back it up somewhere safe: without it, installed apps can never be updated again.", secret.display());
    println!("The public half is in {PUBLIC}; commit it.");
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}
#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| e.to_string())
}

fn sign(secret: &Path, folder: &Path, version: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(secret).map_err(|e| format!("{}: {e}", secret.display()))?;
    let seed: [u8; 32] = STANDARD.decode(text.trim()).ok().and_then(|b| b.try_into().ok()).ok_or("The secret file is damaged.")?;
    let public = std::fs::read_to_string(PUBLIC).unwrap_or_default();
    if public.trim() != update::public_of(&seed) {
        return Err(format!("This key is not the one in {PUBLIC}, so installed apps would refuse what it signs."));
    }
    let (list, signature) = update::sign_folder(&seed, folder, version).map_err(|e| e.to_string())?;
    let to = |name: &str| -> PathBuf { folder.join(name) };
    std::fs::write(to(update::MANIFEST), &list).map_err(|e| e.to_string())?;
    std::fs::write(to(&format!("{}.sig", update::MANIFEST)), signature + "\n").map_err(|e| e.to_string())?;
    println!("Signed {} files of {version}.", list.matches("\"sha256\"").count());
    Ok(())
}
