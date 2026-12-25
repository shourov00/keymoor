#[cfg(windows)]
mod windows {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONERROR, MB_OK, SW_RESTORE};

    pub const NEEDS: &str = "It needs Microsoft Edge WebView2, which comes with Windows 11 and is free for Windows 10: https://go.microsoft.com/fwlink/p/?LinkId=2124703";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    pub fn complain(title: &str, text: &str) {
        let (title, text) = (wide(title), wide(text));
        // SAFETY: both texts end with a zero and live until the box is closed.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    }
    pub fn bring_forward(title: &str) {
        let title = wide(title);
        // SAFETY: the title ends with a zero; a window that is gone by now is ignored by both calls.
        unsafe {
            let w = FindWindowW(std::ptr::null(), title.as_ptr());
            if !w.is_null() {
                ShowWindow(w, SW_RESTORE);
                SetForegroundWindow(w);
            }
        }
    }
}
#[cfg(windows)]
pub use windows::{bring_forward, complain, NEEDS};

#[cfg(not(windows))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod other {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub const NEEDS: &str = "It needs WebKitGTK 4.1 (libwebkit2gtk-4.1-0 on Debian and Ubuntu, webkit2gtk4.1 on Fedora).";

    /// Started from a menu, nobody sees what is printed, so the usual programs for a message are tried too.
    pub fn complain(title: &str, text: &str) {
        eprintln!("{title}: {text}");
        let shown = Command::new("zenity").args(["--error", "--no-markup", "--title", title, "--text", text]).status().is_ok_and(|s| s.success());
        if !shown {
            let _ = Command::new("notify-send").args([title, text]).status();
        }
    }
    /// Linux does not let a program move the window of another to the front.
    pub fn bring_forward(title: &str) {
        complain(title, "It is open already.");
    }

    pub fn downloads() -> PathBuf {
        let asked = Command::new("xdg-user-dir").arg("DOWNLOAD").output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| PathBuf::from(s.trim()));
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        asked.filter(|d| d.is_dir()).unwrap_or(home)
    }
    /// `name`, or `name (2)` and so on, so that nothing is written over.
    pub fn free_name(folder: &Path, wanted: &Path) -> PathBuf {
        let name = wanted.file_name().map_or("download".into(), |n| n.to_string_lossy().into_owned());
        let (stem, end) = match name.rfind('.') {
            Some(i) if i > 0 => name.split_at(i),
            _ => (&name[..], ""),
        };
        let mut to = folder.join(&name);
        for n in 2.. {
            if !to.exists() {
                break;
            }
            to = folder.join(format!("{stem} ({n}){end}"));
        }
        to
    }

    #[cfg(test)]
    mod tests {
        use super::free_name;
        use std::path::Path;

        #[test]
        fn nothing_is_written_over() {
            let d = std::env::temp_dir().join(format!("kodescape-names-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let next = || free_name(&d, Path::new("/elsewhere/../a.tar"));
            assert_eq!(next(), d.join("a.tar"));
            std::fs::write(next(), "").unwrap();
            assert_eq!(next(), d.join("a (2).tar"));
            assert_eq!(free_name(&d, Path::new(".profile")), d.join(".profile"));
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
#[cfg(not(windows))]
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
pub use other::{bring_forward, complain, downloads, free_name, NEEDS};
