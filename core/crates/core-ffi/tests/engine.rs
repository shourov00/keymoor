#[path = "../../net-ssh/tests/common/mod.rs"]
mod common;
#[path = "support/people.rs"]
mod people;

use async_trait::async_trait;
use common::{free_port, Sshd};
use people::*;
use core_ffi::*;
use net_ssh::{Conflict, ConflictInfo, ForwardState, Progress, PtySize, SessionState};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use term_core::ShellEvent;
use vault_model::*;
use vault_store::Applied;

#[test]
fn a_session_from_saved_host_to_suggestions() {
    let s = Sshd::start("");
    let w = world();
    let host = w.add_host(&s, &w.add_key(&s, None));
    let work = tempfile::tempdir().unwrap();
    std::fs::create_dir(work.path().join("projects")).unwrap();
    std::fs::write(work.path().join("two words.txt"), "x").unwrap();

    let folder = work.path().to_str().unwrap().to_owned();
    let (t, screen) = w.open(&host, |o| (o.directory, o.startup) = (Some(folder.clone()), Some("echo started-$((40+2))".into())));
    screen.wait("started-42\r\n");
    assert_eq!(*w.user.host_keys.lock().unwrap(), 1);
    // The system was recognised, so shell integration is on and reports the folder.
    let icon = w.core.host(host.clone()).unwrap().unwrap().value.icon.unwrap();
    assert!(!icon.is_empty() && icon != "unknown", "{icon}");
    wait("the folder", || t.directory().as_deref() == Some(&*folder));
    let n = screen.prompts();
    t.write(b"echo hello-there\r".to_vec());
    screen.wait("\x07hello-there\r\n");
    wait("the next prompt", || screen.prompts() > n);
    wait("the history", || w.core.search_commands(Some(host.clone()), "".into(), 9).unwrap().contains(&"echo hello-there".into()));

    let suggest = |typed: &str| {
        t.write(b"\x15".to_vec());
        for b in typed.bytes() {
            t.write(vec![b]);
        }
        let t0 = Instant::now();
        loop {
            let v = rt().block_on(t.clone().suggestions());
            if !v.is_empty() {
                return v;
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "no suggestions for {typed}: {:?}", screen.text.lock().unwrap());
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    assert_eq!(format!("echo hel{}", suggest("echo hel")[0].insert.trim_start_matches("echo hel")).trim(), "echo hello-there");
    let path = suggest("cat two").into_iter().find(|s| s.insert.contains("words")).expect("the file");
    t.accept(path, true);
    screen.wait("\x07x");

    let known = w.core.search_commands(Some(host.clone()), "".into(), 9).unwrap();
    rt().block_on(t.clone().import_history()).unwrap();
    assert!(known.iter().all(|c| w.core.search_commands(Some(host.clone()), c.clone(), 9).unwrap().contains(c)));

    assert_eq!(w.user.connects(), 1);
    let (_t2, screen2) = w.open(&host, |o| o.command = Some("echo second-$((1+1)); sleep 30".into()));
    screen2.wait("second-2");
    assert_eq!((w.user.connects(), *w.user.host_keys.lock().unwrap()), (1, 1));
    assert_eq!(w.core.recent_hosts(5).unwrap()[0].host_id, host);
}

#[test]
fn password_prompts_status_and_paste_upload() {
    let s = Sshd::start("");
    let w = world();
    let host = w.add_host(&s, &w.add_key(&s, None));
    w.core.update_fields(PERSONAL.into(), Kind::Host, host.clone(), r#"{"password":"s3cret"}"#.into()).unwrap();
    let script = r#"echo an error here; printf 'Password: '; read -s p; echo; echo "got ${#p}"; printf '\033]7501;state=blocked:app=claude-code\007'; sleep 20"#;
    assert!(w.core.set_highlight_rules(default_highlight_rules()).is_empty());
    let (t, screen) = w.open(&host, |o| o.command = Some(format!("exec bash -c {}", shell_quote(script))));
    screen.wait("an \x1b[31merror\x1b[39m here");
    wait("the password prompt", || *screen.asking.lock().unwrap());
    assert!(t.type_password());
    screen.wait("got 6");
    wait("the prompt to be over", || !*screen.asking.lock().unwrap());
    wait("the status", || screen.shell.lock().unwrap().iter().any(|e| matches!(e, ShellEvent::Status { app, .. } if app == "claude-code")));

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("my shot.png");
    std::fs::write(&file, b"png").unwrap();
    let path = rt().block_on(t.clone().upload_for_paste(file.to_str().unwrap().into())).unwrap();
    assert!(path.starts_with("/tmp/") && path.ends_with("-my_shot.png"), "{path}");
    assert_eq!(std::fs::read(&path).unwrap(), b"png");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    std::fs::remove_file(&path).unwrap();
}
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[test]
fn recording_reconnecting_and_passphrases() {
    let mut s = Sshd::start("");
    let w = world();
    let key = w.add_key(&s, Some("open sesame"));
    let host = w.add_host(&s, &key);
    for (text, save) in [("wrong", true), ("open sesame", true)] {
        w.user.passphrases.lock().unwrap().push_back(Secret { text: text.into(), save });
    }
    let (t, screen) = w.open(&host, |_| {});
    wait("a prompt", || screen.prompts() > 0);
    assert_eq!(w.core.key(key.clone()).unwrap().unwrap().value.passphrase.as_deref(), Some("open sesame"));
    assert!(t.is_recording());

    let n = screen.prompts();
    s.restart();
    wait("the reconnect", || screen.prompts() > n);
    t.write(b"echo back-$((3*3))\r".to_vec());
    screen.wait("back-9");
    assert!(rt().block_on(t.clone().check()));
    let log = t.stop_recording().unwrap();
    let text = w.core.read_log_text(PERSONAL.into(), log).unwrap();
    assert!(text.contains("back-9"), "{text}");
    let logs = w.core.search_logs("box".into()).unwrap();
    assert_eq!((logs.len(), logs[0].value.username.as_deref()), (1, Some(&*s.user)));
    assert!(logs[0].value.ended_at >= logs[0].value.started_at && !t.is_recording());
    t.close();
    wait("the end", || screen.states.lock().unwrap().last() == Some(&SessionState::Closed));
}

#[test]
fn jump_hosts_and_groups() {
    let (a, b) = (Sshd::start(""), Sshd::start(""));
    let w = world();
    let jump = w.add_host(&a, &w.add_key(&a, None));
    let inner = w.add_host(&b, &w.add_key(&b, None));
    let group = Group { label: "inside".into(), settings: Settings { jump_host_ids: Some(vec![jump.clone()]), ..Default::default() }, ..Default::default() };
    let group = w.core.save_group(PERSONAL.into(), None, group).unwrap();
    w.core.update_fields(PERSONAL.into(), Kind::Host, inner.clone(), format!(r#"{{"group_id":"{group}"}}"#)).unwrap();
    let run = |cmd: &str| rt().block_on(w.core.clone().run_command(inner.clone(), cmd.into(), w.user.clone()));
    let out = run("echo via $SSH_CONNECTION; exit 3").unwrap();
    assert!(out.code == Some(3) && out.text.contains(&b.port.to_string()), "{out:?}");
    assert_eq!(w.user.connects(), 2);
    assert_eq!(w.core.known_hosts(None).unwrap().len(), 2);

    w.core.update_fields(PERSONAL.into(), Kind::Host, jump.clone(), format!(r#"{{"jump_host_ids":["{inner}"]}}"#)).unwrap();
    assert!(run("true").unwrap_err().to_string().contains("lead back"));

    w.core.delete(PERSONAL.into(), group, false).unwrap();
    assert_eq!(w.core.host(inner).unwrap().unwrap().value.group_id, None);
}

#[derive(Default)]
struct Copying(Mutex<Vec<Progress>>);
#[async_trait]
impl TransferEvents for Copying {
    fn progress(&self, p: Progress) {
        self.0.lock().unwrap().push(p);
    }
    async fn conflict(&self, _: ConflictInfo) -> ConflictAnswer {
        ConflictAnswer { choice: Conflict::KeepBoth, for_all: true }
    }
}
struct Tun(Mutex<Vec<ForwardState>>);
impl TunnelEvents for Tun {
    fn state(&self, s: ForwardState) {
        self.0.lock().unwrap().push(s);
    }
}

#[test]
fn starts_with_snippet_command_and_agent() {
    let s = Sshd::start("");
    let w = world();
    let host = w.add_host(&s, &w.add_key(&s, None));
    let snippet = Snippet { label: "start".into(), script: "echo one-$((40+2))\necho two-$((40+3))".into(), ..Default::default() };
    let snippet = w.core.save_snippet(PERSONAL.into(), None, snippet).unwrap();
    let fields = format!(r#"{{"startup_snippet_id":"{snippet}","startup_command":"echo three-$((40+4))","agent_command":"echo agent-$((40+5))"}}"#);
    w.core.update_fields(PERSONAL.into(), Kind::Host, host.clone(), fields).unwrap();
    let (_t, screen) = w.open(&host, |_| {});
    screen.wait("agent-45");
    let text = screen.text.lock().unwrap().clone();
    let at = ["one-42", "two-43", "three-44", "agent-45"].map(|x| text.find(x).unwrap_or_else(|| panic!("no {x} in {text}")));
    assert!(at.is_sorted(), "{text}");
}

#[test]
fn files_as_root() {
    // Only where the user may do that without a password, as the feature demands.
    if !std::process::Command::new("sudo").args(["-n", "true"]).status().is_ok_and(|s| s.success()) {
        eprintln!("skipped: sudo wants a password here");
        return;
    }
    let s = Sshd::start("");
    let w = world();
    let host = w.add_host(&s, &w.add_key(&s, None));
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("made").to_str().unwrap().to_owned();
    rt().block_on(async {
        let files = w.core.clone().open_files(host, true, w.user.clone()).await.unwrap();
        files.write_file(path.clone(), b"x".to_vec()).await.unwrap();
    });
    use std::os::unix::fs::MetadataExt;
    assert_eq!(std::fs::metadata(&path).unwrap().uid(), 0);
}

#[test]
fn files_transfers_and_tunnels() {
    let s = Sshd::start("");
    let w = world();
    let host = w.add_host(&s, &w.add_key(&s, None));
    let d = tempfile::tempdir().unwrap();
    let p = |n: &str| d.path().join(n).to_str().unwrap().to_owned();
    std::fs::write(p("a"), vec![7; 300_000]).unwrap();
    rt().block_on(async {
        let files = w.core.clone().open_files(host.clone(), false, w.user.clone()).await.unwrap();
        assert!(files.home().starts_with('/'));
        for _ in 0..2 {
            let t = Transfer::new(Place::Local { path: p("a") }, Place::Remote { files: files.clone(), path: p("b") }, Conflict::Ask);
            let r = t.run(Arc::new(Copying::default())).await.unwrap();
            assert_eq!((r.files, r.failed.len()), (1, 0));
        }
        let names: Vec<_> = files.list(p("")).await.unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names.len(), 3, "{names:?}");
        files.write_file(p("c"), b"text".to_vec()).await.unwrap();
        assert_eq!(files.read_file(p("c"), 100).await.unwrap(), b"text");
        assert!(files.read_file(p("missing"), 100).await.is_err());
    });

    let port = free_port();
    let rule = PortRule { label: "ssh".into(), host_id: host, bind_port: port, target_host: "127.0.0.1".into(), target_port: s.port, ..Default::default() };
    let rule = w.core.save_port_rule(PERSONAL.into(), None, rule).unwrap();
    let states = Arc::new(Tun(Default::default()));
    let t = w.core.clone().start_tunnel(rule, w.user.clone(), states.clone()).unwrap();
    wait("the tunnel", || t.state() == ForwardState::Active { port });
    let mut hello = [0; 8];
    use std::io::Read;
    std::net::TcpStream::connect(("127.0.0.1", port)).unwrap().read_exact(&mut hello).unwrap();
    assert_eq!(&hello, b"SSH-2.0-");
    assert_eq!(t.stats().total, 1);
    t.stop();
    wait("the stop", || matches!(states.0.lock().unwrap().last(), Some(ForwardState::Stopped { reason: None })));
}

#[test]
fn local_shell_has_suggestions_too() {
    let w = world();
    let screen = Arc::new(Screen::default());
    let d = tempfile::tempdir().unwrap();
    let o = LocalShellOptions { size: PtySize::default(), program: None, directory: Some(d.path().to_str().unwrap().into()) };
    let t = w.core.clone().open_local_terminal(o, screen.clone());
    wait("the shell", || screen.states.lock().unwrap().contains(&SessionState::Connected));
    t.write(b"echo local-$((6*7))\r".to_vec());
    screen.wait("local-42");
    let logs = || w.core.search_logs("local-42".into()).unwrap();
    w.core.finish_logs();
    assert_eq!((logs().len(), logs()[0].value.protocol), (1, Some(Protocol::Local)));
    w.core.set_keeps_logs(PERSONAL.into(), false).unwrap();
    assert!(logs().is_empty() && !w.core.keeps_logs(PERSONAL.into()));
    w.core.set_keeps_logs(PERSONAL.into(), true).unwrap();
    assert!(w.core.keeps_logs(PERSONAL.into()));
}

#[test]
fn imports_and_exports() {
    let w = world();
    let csv = b"Label,Address,Group,Port\none,1.1.1.1,Lab,22\ntwo,2.2.2.2,Lab,2222\n".to_vec();
    let files = std::collections::HashMap::from([("hosts.csv".to_owned(), csv)]);
    let p = w.core.preview_import(PERSONAL.into(), files.clone(), None).unwrap();
    assert_eq!((p.summary().apps, p.summary().hosts.len(), p.summary().groups), (vec!["CSV".to_owned()], 2, 1));
    assert!(w.core.hosts(None).unwrap().is_empty());
    w.core.finish_import(PERSONAL.into(), p).unwrap();
    assert_eq!(w.core.hosts(None).unwrap().len(), 2);
    let again = w.core.preview_import(PERSONAL.into(), files, None).unwrap();
    assert_eq!((again.summary().hosts.len(), again.summary().already_there), (0, 2));
    let export = |format| String::from_utf8(w.core.export_files(PERSONAL.into(), format, false).unwrap().data).unwrap();
    assert!(export(import_core::ExportFormat::SshConfig).contains("Port 2222"));
    assert!(export(import_core::ExportFormat::Csv).contains("Lab,two"));
    let all = w.core.export_files(PERSONAL.into(), import_core::ExportFormat::Everything, true).unwrap();
    assert_eq!((all.name.as_str(), all.private), ("kodescape-shell.zip", true));
}

#[test]
fn two_devices_sync() {
    let (a, b) = (world(), world());
    let v = || PERSONAL.to_owned();
    let secrets = a.core.enable_sync(v(), "Mac".into()).unwrap();
    let host = Host { label: "web".into(), address: "h".into(), ..Default::default() };
    let id = a.core.save_host(v(), None, host).unwrap();
    // Moves everything waiting on one device to the other, as CloudKit would.
    let push = |from: &Core, to: &Core| {
        let mut results = vec![];
        for _ in 0..5 {
            for r in from.pending_records(v(), 100).unwrap() {
                if let Some(blob) = r.blob {
                    results.push(to.apply_remote(v(), r.id.clone(), blob, None).unwrap());
                }
                from.mark_sent(v(), r.id, r.revision, Some(vec![1])).unwrap();
            }
        }
        results
    };
    let r = push(&a.core, &b.core);
    assert!(r.contains(&Applied::Locked), "{r:?}");
    assert!(b.core.hosts(None).unwrap().is_empty());
    b.core.unlock_with_keychain(v(), secrets.keychain_secret, "iPad".into()).unwrap();
    assert_eq!(b.core.hosts(None).unwrap()[0].value.label, "web");
    a.core.update_fields(v(), Kind::Host, id.clone(), r#"{"label":"web 1"}"#.into()).unwrap();
    b.core.update_fields(v(), Kind::Host, id.clone(), r#"{"port":2222}"#.into()).unwrap();
    push(&a.core, &b.core);
    push(&b.core, &a.core);
    for w in [&a, &b] {
        let h = w.core.host(id.clone()).unwrap().unwrap().value;
        assert_eq!((h.label.as_str(), h.settings.port), ("web 1", Some(2222)));
    }
    assert!(!a.core.key_holders(v()).unwrap().is_empty());
}
