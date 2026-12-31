//! Updates the app around the page: Windows and Linux here, Android with the page's help.

use crate::access::User;
use crate::{Error, Hub, Result};
use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use update::Kind;

/// The version of the app, which the hub itself does not know.
pub static VERSION: OnceLock<String> = OnceLock::new();
static BUSY: AtomicBool = AtomicBool::new(false);

fn current() -> &'static str {
    VERSION.get().map_or("0.0.0", String::as_str)
}

/// How this copy was installed, or `None` where it cannot update itself.
fn kind() -> Option<Kind> {
    if cfg!(windows) {
        return Some(Kind::Windows);
    }
    if cfg!(target_os = "android") {
        return Some(Kind::Android);
    }
    if !cfg!(target_os = "linux") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let ok = |program: &str, args: &[&Path]| std::process::Command::new(program).args(args).output().is_ok_and(|o| o.status.success());
    if ok("dpkg-query", &[Path::new("-S"), &exe]) {
        Some(Kind::Deb)
    } else if ok("rpm", &[Path::new("-qf"), &exe]) {
        Some(Kind::Rpm)
    } else if exe.parent()?.ends_with("bin") && exe.parent()?.join("../share/keymoor/web").is_dir() {
        Some(Kind::Tar)
    } else {
        None
    }
}

pub async fn check(_: User) -> Result<Json<Value>> {
    let Some(kind) = tokio::task::spawn_blocking(kind).await.ok().flatten() else {
        return Ok(Json(json!({ "current": current(), "latest": null, "can": false })));
    };
    let latest = update::check(crate::watch::client(), current(), kind).await.map_err(Error::Invalid)?;
    Ok(Json(json!({ "current": current(), "latest": latest, "can": update::can_update() })))
}

/// Downloads the update and installs it. The app then restarts, except on Android, where the page
/// hands the file to the system's installer.
pub async fn install(_: User, State(hub): State<Arc<Hub>>) -> Result<Json<Value>> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err(Error::Invalid("An update is already on its way.".into()));
    }
    let done = run(&hub).await;
    BUSY.store(false, Ordering::SeqCst);
    done.map(Json)
}

async fn run(hub: &Hub) -> Result<Value> {
    let kind = tokio::task::spawn_blocking(kind).await.ok().flatten().ok_or_else(|| Error::Invalid("This copy of Keymoor cannot update itself. Get the new version from the releases page.".into()))?;
    let u = update::check(crate::watch::client(), current(), kind).await.map_err(Error::Invalid)?.ok_or_else(|| Error::Invalid("This is the newest version.".into()))?;
    let folder = hub.config.data.join("update");
    // Only the newest download is kept.
    if let Ok(old) = std::fs::read_dir(&folder) {
        for e in old.flatten().filter(|e| e.file_name().to_string_lossy() != u.file) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let file = update::fetch(crate::watch::client(), &u, &folder).await.map_err(Error::Invalid)?;
    if kind == Kind::Android {
        return Ok(json!({ "file": file, "version": u.version }));
    }
    let exe = std::env::current_exe().map_err(|e| Error::Invalid(e.to_string()))?;
    tokio::task::spawn_blocking(move || put_in(kind, &file, &exe)).await.map_err(|e| Error::Internal(e.to_string()))?.map_err(Error::Invalid)?;
    Ok(json!({ "version": u.version, "restart": true }))
}

#[cfg(windows)]
fn put_in(_: Kind, file: &Path, _: &Path) -> Result<(), String> {
    // The installer closes this window itself, as it does when somebody installs over a running copy, and opens the new one.
    std::process::Command::new(file).args(["/S", "/UPDATE"]).spawn().map(drop).map_err(|e| format!("The installer could not be started: {e}"))
}

#[cfg(not(windows))]
fn put_in(kind: Kind, file: &Path, exe: &Path) -> Result<(), String> {
    use std::process::Command;
    let run = |program: &str, args: &[&std::ffi::OsStr]| -> Result<(), String> {
        let s = Command::new(program).args(args).status().map_err(|e| format!("{program} could not be started: {e}"))?;
        match s.code() {
            Some(0) => Ok(()),
            // pkexec: the password was not given.
            Some(126) | Some(127) if program == "pkexec" => Err("The password was not given, so nothing was installed.".into()),
            _ => Err(format!("{program} stopped with {s}.")),
        }
    };
    let has = |program: &str| Command::new("sh").args(["-c", &format!("command -v {program}")]).output().is_ok_and(|o| o.status.success());
    let f = file.as_os_str();
    match kind {
        Kind::Deb if has("apt-get") => run("pkexec", &["apt-get".as_ref(), "install".as_ref(), "-y".as_ref(), f])?,
        Kind::Deb => run("pkexec", &["dpkg".as_ref(), "-i".as_ref(), f])?,
        Kind::Rpm if has("dnf") => run("pkexec", &["dnf".as_ref(), "install".as_ref(), "-y".as_ref(), f])?,
        Kind::Rpm => run("pkexec", &["rpm".as_ref(), "-U".as_ref(), f])?,
        Kind::Tar => {
            let into = file.with_extension("unpacked");
            let _ = std::fs::remove_dir_all(&into);
            std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
            run("tar", &["xzf".as_ref(), f, "-C".as_ref(), into.as_os_str()])?;
            let script = std::fs::read_dir(&into).map_err(|e| e.to_string())?.flatten().map(|e| e.path().join("install.sh")).find(|s| s.is_file()).ok_or("The download has no install.sh.")?;
            let prefix = exe.parent().and_then(Path::parent).ok_or("The app's folder was not found.")?;
            let s = Command::new("sh").arg(&script).env("PREFIX", prefix).status().map_err(|e| e.to_string())?;
            let _ = std::fs::remove_dir_all(&into);
            if !s.success() {
                return Err(format!("install.sh stopped with {s}."));
            }
        }
        _ => return Err("This copy of Keymoor cannot update itself.".into()),
    }
    restart(exe)
}

/// Opens the new version once this one has ended, because two cannot share the port.
#[cfg(not(windows))]
fn restart(exe: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let exe: std::path::PathBuf = exe.to_string_lossy().trim_end_matches(" (deleted)").into();
    std::process::Command::new("sh")
        .args(["-c", "while kill -0 \"$0\" 2>/dev/null; do sleep 0.2; done; exec \"$1\""])
        .arg(std::process::id().to_string())
        .arg(&exe)
        .stdin(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(1));
        std::process::exit(0);
    });
    Ok(())
}
