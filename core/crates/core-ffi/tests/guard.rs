//! Looking at how a real server is locked, locking it better, and a hub on it that tells about
//! logins and changes. The server is started by scripts/test-guard.sh.

use async_trait::async_trait;
use core_ffi::*;
use insight::{Fix, Level};
use net_ssh::{HostKeyInfo, KeyboardPrompt, StepKind};
use std::collections::HashMap;
use std::sync::Arc;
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
struct Quiet;
impl InstallEvents for Quiet {
    fn sent(&self, _: u64, _: u64) {}
}

fn docker(script: &str) -> String {
    let o = std::process::Command::new("docker").args(["exec", "hub-test-server", "sh", "-c", script]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a server: scripts/test-guard.sh"]
async fn looks_locks_and_watches() {
    let var = |n| std::env::var(n).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("db").to_str().unwrap().into(), vec![3; 32], Arc::new(App)).unwrap();
    let path = var("HUB_TEST_KEY");
    let read = |p: String| std::fs::read_to_string(p).unwrap();
    let key = SshKey { label: "id".into(), public_key: read(format!("{path}.pub")), private_key: Some(read(path)), ..Default::default() };
    let key = core.save_key(PERSONAL.into(), None, key).unwrap();
    let host = |user: &str, key: Option<String>| {
        let settings = Settings { port: Some(var("HUB_TEST_PORT").parse().unwrap()), username: Some(user.into()), key_id: key, ..Default::default() };
        core.save_host(PERSONAL.into(), None, Host { label: user.into(), address: "127.0.0.1".into(), settings, ..Default::default() }).unwrap()
    };
    let (root, worker) = (host("root", Some(key.clone())), host("worker", None));
    let user = Arc::new(User);
    let level = |look: &insight::SecurityLook, id: &str| look.findings.iter().find(|f| f.id == id).map(|f| f.level);

    let w = core.clone().inspect(worker.clone(), user.clone());
    let some = w.clone().security().await.unwrap();
    assert!(!some.facts.complete && !some.facts.from.is_empty(), "{:?}", some.facts);
    assert_eq!(level(&some, "complete"), Some(Level::Notice));
    assert!(some.facts.accounts.iter().any(|a| a.name == "worker" && a.admin), "{:?}", some.facts.accounts);
    let e = w.clone().fix_security(Fix::Guard).await.err().unwrap();
    assert!(matches!(e, CoreError::NeedsRoot(_)), "{e}");

    let i = core.clone().inspect(root.clone(), user.clone());
    i.clone().become_root().await.unwrap();
    let first = i.clone().security().await.unwrap();
    // The quick look tells the same, except for the updates that this server would have to count.
    let quick = i.clone().security_quick().await.unwrap();
    assert_eq!((quick.facts.security_updates, quick.facts.auto_updates), (None, first.facts.auto_updates));
    assert!(first.facts.security_updates.is_some());
    assert_eq!((quick.facts.keys.len(), &quick.facts.firewall), (first.facts.keys.len(), &first.facts.firewall));
    println!("{:#?}", first.findings);
    assert!(first.facts.complete);
    assert_eq!(first.facts.ssh["passwordauthentication"], "yes");
    assert_eq!((level(&first, "ssh_passwords"), level(&first, "guard"), level(&first, "firewall")), (Some(Level::Warning), Some(Level::Warning), Some(Level::Warning)));
    assert_eq!(first.facts.keys.iter().map(|k| (&*k.user, &*k.kind, &*k.comment)).collect::<Vec<_>>(), [("root", "ED25519", "hub-test"), ("worker", "ED25519", "hub-test")]);
    assert!(first.facts.files.iter().any(|f| f.path == "/etc/shadow") && first.facts.ports.iter().any(|p| p.port == 22 && p.public));
    assert!(first.facts.security_updates.is_some() && first.facts.auto_updates == Some(false), "{:?}", first.facts);

    // Somebody who logs in with a password would lock himself out: it is taken back.
    w.clone().become_root().await.unwrap();
    let e = w.clone().fix_security(Fix::KeysOnly).await.err().unwrap();
    assert!(e.to_string().contains("passwords are accepted as before"), "{e}");
    assert_eq!(docker("sshd -T | grep -i '^passwordauthentication'; ls /etc/ssh/sshd_config.d"), "passwordauthentication yes");
    i.clone().fix_security(Fix::KeysOnly).await.unwrap();
    assert_eq!(docker("sshd -T | grep -iE '^(passwordauthentication|kbdinteractiveauthentication)' | sort"), "kbdinteractiveauthentication no\npasswordauthentication no");
    let stranger = core.clone().inspect(host("worker", None), user.clone());
    assert!(stranger.security().await.is_err(), "a password still got in");
    i.clone().fix_security(Fix::KeysOnly).await.unwrap();
    assert_eq!(docker("ls /etc/ssh/sshd_config.d | wc -l"), "1", "doing it twice changes nothing");

    i.clone().fix_security(Fix::Guard).await.unwrap();
    i.clone().fix_security(Fix::AutoUpdates).await.unwrap();
    let e = i.clone().block_address(first.facts.from.clone()).await.err().unwrap();
    assert!(e.to_string().contains("the address you are connected from"), "{e}");
    assert!(i.clone().block_address("not one".into()).await.is_err());
    i.clone().block_address("203.0.113.7".into()).await.unwrap();
    docker("fail2ban-client set sshd banip 203.0.113.8");
    let locked = i.clone().security().await.unwrap();
    println!("{:#?}", locked.findings);
    assert_eq!((level(&locked, "ssh_passwords"), level(&locked, "guard"), level(&locked, "auto_updates")), (Some(Level::Fine), Some(Level::Fine), Some(Level::Fine)));
    assert_eq!(locked.facts.blocked.iter().map(|b| (&*b.address, &*b.by)).collect::<Vec<_>>(), [("203.0.113.7", "iptables"), ("203.0.113.8", "fail2ban")]);
    for a in ["203.0.113.7", "203.0.113.8"] {
        i.clone().unblock_address(a.into()).await.unwrap();
    }
    assert!(i.clone().security().await.unwrap().facts.blocked.is_empty());

    let program = std::fs::read(var("HUB_TEST_PROGRAM")).unwrap();
    let a = i.clone().install_hub(program, Arc::new(Quiet)).await.unwrap();
    let door = core.clone().door(root.clone(), a.port);
    let ask = |method: &str, path: &str, cookie: &str, body: String| {
        let headers: HashMap<_, _> = [("Origin", format!("http://127.0.0.1:{}", a.port)), ("Content-Type", "application/json".into()), ("Cookie", cookie.to_owned())].into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        let (door, method, path, user) = (door.clone(), method.to_owned(), path.to_owned(), user.clone());
        async move {
            let r = door.ask(method, path, headers, body.into_bytes(), user).await.unwrap();
            assert!(r.status < 300, "{} {}", r.status, String::from_utf8_lossy(&r.body));
            (r.headers.get("set-cookie").cloned().unwrap_or_default(), serde_json::from_slice::<serde_json::Value>(&r.body).unwrap_or_default())
        }
    };
    let (cookie, _) = ask("POST", "/api/session", "", format!(r#"{{"key":"{}","label":"test"}}"#, a.key)).await;
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let (_, made) = ask("POST", "/api/monitors", &cookie, r#"{"kind":"server","name":"itself","every":60,"security":true}"#.into()).await;
    let (id, token) = (made["id"].as_i64().unwrap(), made["token"].as_str().unwrap().to_owned());
    i.clone().report_to(Some(format!("http://127.0.0.1:{}/api/agent/{token}", a.port)), true).await.unwrap();
    let (_, seen) = ask("GET", &format!("/api/monitors/{id}/security"), &cookie, String::new()).await;
    assert_eq!(seen["events"][0]["title"], "Watching began", "{seen}");
    assert_eq!(seen["facts"]["complete"], true);
    assert_eq!(seen["facts"]["guard"], "fail2ban");

    docker("useradd -m -s /bin/bash -G sudo eve && mkdir -p /home/eve/.ssh && ssh-keygen -q -t ed25519 -N '' -C eve -f /tmp/eve && cp /tmp/eve.pub /home/eve/.ssh/authorized_keys");
    docker("systemd-run -q --unit listens --property=Type=exec systemd-socket-activate -l 0.0.0.0:6379 cat");
    docker("ssh -o StrictHostKeyChecking=no -o BatchMode=yes -i /tmp/eve -b 127.0.0.9 eve@127.0.0.1 true");
    // What the timer does every minute; the test does not wait for it.
    docker("rm -f /root/.config/hub-agent/seen; sh /root/.config/hub-agent/agent.sh");
    let (_, seen) = ask("GET", &format!("/api/monitors/{id}/security"), &cookie, String::new()).await;
    let titles: Vec<_> = seen["events"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_owned()).collect();
    println!("{titles:#?}");
    for t in ["eve logged in from a new address", "New user eve", "New SSH key for eve", "Port 6379 is open now"] {
        assert!(titles.iter().any(|x| x == t), "{t}: {titles:?}");
    }
    assert!(seen["findings"].as_array().unwrap().iter().any(|f| f["id"] == "port_6379"), "{}", seen["findings"]);

    i.clone().report_to(None, false).await.unwrap();
    assert_eq!(docker("ls /root/.config/hub-agent; crontab -l | grep hub-agent"), "");
    i.clone().remove_hub().await.unwrap();

    assert!(!i.clone().security().await.unwrap().wazuh.installed);
    i.clone().wazuh_install("127.0.0.1".into(), "test server".into(), "secret".into(), String::new()).await.unwrap();
    let w = i.clone().security().await.unwrap().wazuh;
    println!("{w:#?}");
    assert!(w.installed && w.known && !w.server && w.running && !w.version.is_empty(), "{w:?}");
    assert_eq!(w.manager, "127.0.0.1");
    assert_eq!(docker("cat /var/ossec/etc/authd.pass; grep -c '<agent_name>test-server</agent_name>' /var/ossec/etc/ossec.conf"), "secret\n1");
    i.clone().wazuh_install("127.0.0.2".into(), String::new(), String::new(), String::new()).await.unwrap();
    assert_eq!(i.clone().security().await.unwrap().wazuh.manager, "127.0.0.2");
    assert!(i.clone().wazuh_install("$(reboot)".into(), String::new(), String::new(), String::new()).await.is_err());
    i.clone().wazuh_remove().await.unwrap();
    assert!(!i.clone().security().await.unwrap().wazuh.installed);
}
