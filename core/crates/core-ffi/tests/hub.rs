//! The hub on a real server with systemd, started by scripts/test-hub.sh.

use async_trait::async_trait;
use core_ffi::*;
use net_ssh::{HostKeyInfo, KeyboardPrompt, StepKind};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use vault_model::*;

struct App;
#[async_trait]
impl Platform for App {
    fn data_changed(&self, _: Vec<Kind>) {}
    async fn sign_with_enclave(&self, _: String, _: String, _: Vec<u8>) -> Result<Vec<u8>, PlatformError> {
        Err(PlatformError::Cancelled)
    }
    async fn sign_with_security_key(&self, _: SecurityKeyRequest) -> Result<SecurityKeySignature, PlatformError> {
        Err(PlatformError::Cancelled)
    }
}
struct User;
#[async_trait]
impl ConnectionPrompts for User {
    async fn verify_host_key(&self, _: HostKeyInfo) -> bool {
        true
    }
    async fn username(&self, _: String) -> Option<String> {
        None
    }
    async fn password(&self, _: String, _: String, failed: bool) -> Option<Secret> {
        (!failed).then(|| Secret { text: "only-for-this-test".into(), save: false })
    }
    async fn key_passphrase(&self, _: String, _: bool) -> Option<Secret> {
        None
    }
    async fn keyboard_interactive(&self, _: String, _: String, _: Vec<KeyboardPrompt>) -> Option<Vec<String>> {
        None
    }
    fn banner(&self, _: String) {}
    fn step(&self, _: StepKind, _: String) {}
}
#[derive(Default)]
struct Sent(Mutex<(u64, u64)>);
impl InstallEvents for Sent {
    fn sent(&self, done: u64, total: u64) {
        *self.0.lock().unwrap() = (done, total);
    }
}

fn docker(script: &str) -> String {
    let o = std::process::Command::new("docker").args(["exec", "hub-test-server", "sh", "-c", script]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a server: scripts/test-hub.sh"]
async fn installs_updates_and_removes() {
    let var = |n| std::env::var(n).unwrap();
    let program = std::fs::read(var("HUB_TEST_PROGRAM")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("db").to_str().unwrap().into(), vec![3; 32], Arc::new(App)).unwrap();
    let key = var("HUB_TEST_KEY");
    let read = |p: String| std::fs::read_to_string(p).unwrap();
    let key = SshKey { label: "id".into(), public_key: read(format!("{key}.pub")), private_key: Some(read(key)), ..Default::default() };
    let key = core.save_key(PERSONAL.into(), None, key).unwrap();
    let host = |user: &str| {
        let settings = Settings { port: Some(var("HUB_TEST_PORT").parse().unwrap()), username: Some(user.into()), key_id: Some(key.clone()), ..Default::default() };
        core.save_host(PERSONAL.into(), None, Host { label: user.into(), address: "127.0.0.1".into(), settings, ..Default::default() }).unwrap()
    };
    let (root, worker) = (host("root"), host("worker"));
    let user = Arc::new(User);
    let build = hub_build(program.clone());

    let i = core.clone().inspect(worker.clone(), user.clone());
    let before = i.clone().hub().await.unwrap();
    assert_eq!((before.problem, before.build, before.running), (None, None, false));
    let sent = Arc::new(Sent::default());
    let e = i.clone().install_hub(program.clone(), sent.clone()).await.err().unwrap();
    assert!(matches!(e, CoreError::NeedsRoot(_)), "{e}");
    assert_eq!(docker("ls /usr/local/bin; ls -d /tmp/tmp.*"), "", "nothing is left behind");
    i.clone().become_root().await.unwrap();
    docker("systemd-run -q --unit taken --property=Type=exec systemd-socket-activate -l 127.0.0.1:8484 cat");
    let a = i.clone().install_hub(program.clone(), sent.clone()).await.unwrap();
    assert_eq!((a.port, a.key.len() > 20), (8485, true));
    assert_eq!(*sent.0.lock().unwrap(), (program.len() as u64, program.len() as u64));
    let after = i.clone().hub().await.unwrap();
    assert_eq!((after.build.as_deref(), after.port, after.running), (Some(&*build), Some(8485), true));
    assert_eq!(docker("ls -d /tmp/tmp.*"), "");
    assert_eq!(docker("systemctl is-enabled monitor-hub"), "enabled");
    assert_ne!(docker("ps -o user= -C monitor-hub"), "root");
    assert!(!docker("journalctl -u monitor-hub").contains(&a.key), "the key stays out of the log");
    println!("installed: {}", docker("systemctl show monitor-hub -p MemoryCurrent; systemd-analyze security monitor-hub --no-pager | tail -1"));

    let door = core.clone().door(root.clone(), a.port);
    let origin = ("Origin".to_owned(), format!("http://127.0.0.1:{}", a.port));
    let json = ("Content-Type".to_owned(), "application/json".to_owned());
    let ask = |method: &str, path: &str, more: &[(String, String)], body: String| {
        let headers: HashMap<_, _> = [origin.clone(), json.clone()].into_iter().chain(more.iter().cloned()).collect();
        door.clone().ask(method.into(), path.into(), headers, body.into_bytes(), user.clone())
    };
    let r = ask("GET", "/api/health", &[], String::new()).await.unwrap();
    assert_eq!((r.status, &*r.body), (200, &b"ok"[..]));
    assert_eq!(ask("GET", "/api/monitors", &[], String::new()).await.unwrap().status, 401);
    let r = ask("POST", "/api/session", &[], format!(r#"{{"key":"{}","label":"test"}}"#, a.key)).await.unwrap();
    assert!(r.status < 300, "{}", r.status);
    let cookie = [("Cookie".to_owned(), r.headers["set-cookie"].split(';').next().unwrap().to_owned())];
    for c in [
        r#"{"kind":"port","name":"its own SSH","host":"127.0.0.1","port":22,"every":20}"#,
        r#"{"kind":"ping","name":"ping","host":"127.0.0.1","every":20}"#,
        r#"{"kind":"web","name":"website","url":"https://example.com","every":20}"#,
    ] {
        let r = ask("POST", "/api/monitors", &cookie, c.into()).await.unwrap();
        assert!(r.status < 300, "{c}: {} {}", r.status, String::from_utf8_lossy(&r.body));
    }
    let list = || async { String::from_utf8(ask("GET", "/api/monitors", &cookie, String::new()).await.unwrap().body).unwrap() };
    let mut seen = String::new();
    for _ in 0..40 {
        seen = list().await;
        if seen.matches(r#""state":"up""#).count() >= 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert_eq!(seen.matches(r#""state":"up""#).count(), 3, "{seen}");

    docker("systemctl kill -s KILL monitor-hub");
    tokio::time::sleep(std::time::Duration::from_secs(7)).await;
    assert!(list().await.contains("its own SSH"), "it starts again by itself");
    docker("pkill -f 'sshd-session: root'");
    assert!(list().await.contains("its own SSH"), "connects again");
    let i = core.clone().inspect(root.clone(), user.clone());
    i.clone().become_root().await.unwrap();
    let b = i.clone().install_hub(program.clone(), sent.clone()).await.unwrap();
    assert!(b.port == a.port && b.key == a.key, "an update keeps what it knows");
    assert!(list().await.contains("its own SSH"));
    let c = i.clone().hub_access().await.unwrap();
    assert!(c.key == a.key);

    let broken = std::process::Command::new("sh").args(["-c", "printf '#!/bin/sh\\nexit 3\\n' | gzip -c"]).output().unwrap().stdout;
    let e = i.clone().install_hub(broken, sent.clone()).await.err().unwrap();
    assert!(e.to_string().contains("the old one is back"), "{e}");
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert!(list().await.contains("its own SSH"));
    let e = i.clone().install_hub(b"nonsense".to_vec(), sent).await.err().unwrap();
    assert!(e.to_string().contains("did not arrive"), "{e}");

    i.clone().remove_hub().await.unwrap();
    assert_eq!(docker("ls /usr/local/bin /etc/systemd/system | grep monitor-hub; ls -d /var/lib/monitor-hub /var/lib/private/monitor-hub; ps -C monitor-hub -o pid="), "");
    let e = ask("GET", "/api/health", &[], String::new()).await.err().unwrap();
    assert!(matches!(e, CoreError::Offline(_)), "{e}");
    i.remove_hub().await.unwrap();
}
