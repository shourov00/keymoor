use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use term_core::{integrated_shell, ShellEvent, ShellTracker};

fn check(shell: &str, launch: &str) {
    if !std::path::Path::new(shell).exists() {
        eprintln!("{shell} is not installed here; not checked");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_owned();
    let work = home.join("a b%");
    std::fs::create_dir_all(&work).unwrap();
    // The user's own start files must still run.
    for f in [".bash_profile", ".zshrc", ".profile"] {
        std::fs::write(home.join(f), "export MINE=loaded\n").unwrap();
    }
    std::fs::create_dir_all(home.join(".config/fish")).unwrap();
    std::fs::write(home.join(".config/fish/config.fish"), "set -gx MINE loaded\n").unwrap();
    let tmp = home.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();

    let pty = native_pty_system().openpty(PtySize { rows: 24, cols: 200, ..Default::default() }).unwrap();
    let mut c = CommandBuilder::new("/bin/sh");
    c.args(["-c", launch]);
    for (k, v) in [("HOME", home.to_str().unwrap()), ("SHELL", shell), ("TMPDIR", tmp.to_str().unwrap()), ("TERM", "xterm-256color")] {
        c.env(k, v);
    }
    // What the machine running the tests has set up must not matter: another folder for fish's
    // settings, or Ubuntu's zshrc asking about folders others may write to.
    c.env_remove("XDG_CONFIG_HOME");
    c.env("skip_global_compinit", "1");
    let mut child = pty.slave.spawn_command(c).unwrap();
    drop(pty.slave);
    let mut r = pty.master.try_clone_reader().unwrap();
    let mut w = pty.master.take_writer().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut b = [0; 4096];
        while let Ok(n @ 1..) = r.read(&mut b) {
            let _ = tx.send(b[..n].to_vec());
        }
    });
    let (mut t, mut events, mut text) = (ShellTracker::default(), vec![], String::new());
    let mut wait = |events: &mut Vec<ShellEvent>, text: &mut String, what: &str, f: &dyn Fn(&[ShellEvent], &str) -> bool| {
        let end = Instant::now() + Duration::from_secs(15);
        while !f(events, text) {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(d) => {
                    text.push_str(&String::from_utf8_lossy(&d));
                    events.extend(t.feed(&d));
                }
                Err(_) => panic!("{shell}: {what}\n{events:?}\n{text}"),
            }
        }
        events.clear();
        text.clear();
    };
    wait(&mut events, &mut text, "first prompt", &|e, _| e.contains(&ShellEvent::PromptStart));
    write!(w, "cd 'a b%'\r").unwrap();
    let dir = ShellEvent::Directory(work.to_str().unwrap().into());
    wait(&mut events, &mut text, "directory", &|e, _| e.contains(&dir) && e.contains(&ShellEvent::PromptStart));
    write!(w, "echo is-$MINE; false\r").unwrap();
    wait(&mut events, &mut text, "command", &|e, t| {
        e.contains(&ShellEvent::CommandStart(Some("echo is-$MINE; false".into())))
            && e.contains(&ShellEvent::CommandEnd(Some(1)))
            && t.contains("is-loaded")
    });
    write!(w, "\r").unwrap();
    wait(&mut events, &mut text, "empty line", &|e, _| {
        e.contains(&ShellEvent::PromptStart) && !e.iter().any(|e| matches!(e, ShellEvent::CommandStart(_)))
    });
    write!(w, "exit\r").unwrap();
    child.wait().unwrap();
    let left: Vec<_> = std::fs::read_dir(&tmp).unwrap().map(|e| e.unwrap().file_name()).collect();
    // fish keeps a runtime folder of its own there.
    let left: Vec<_> = left.into_iter().filter(|n| !n.to_string_lossy().starts_with("fish.")).collect();
    assert!(left.is_empty(), "{shell} left files behind: {left:?}");
}

#[test]
fn bash() {
    check("/bin/bash", &integrated_shell());
}
/// The way that bash before 4.4 needs, which macOS and old servers have. New ones understand it too.
#[test]
fn old_bash() {
    let old = integrated_shell().replace("-ge 44", "-ge 999");
    assert_ne!(old, integrated_shell());
    check("/bin/bash", &old);
}
#[test]
fn zsh() {
    check("/usr/bin/zsh", &integrated_shell());
}
#[test]
fn fish() {
    check("/usr/bin/fish", &integrated_shell());
}
