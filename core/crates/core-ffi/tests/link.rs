//! A machine that calls a server, started by scripts/test-link.sh.

use async_trait::async_trait;
use core_ffi::*;
use net_ssh::{HostKeyInfo, KeyboardPrompt, StepKind};
use std::sync::Arc;
use std::time::{Duration, Instant};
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

fn on(machine: &str, script: &str) -> String {
    let o = std::process::Command::new("docker").args(["exec", machine, "sh", "-c", script]).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().to_owned()
}
const SERVER: &str = "link-test-server";
const HOME: &str = "link-test-home";
/// Tries something with the key that the home machine got.
fn as_machine(arguments: &str) -> String {
    on(HOME, &format!("cd /var/lib/keymoor-connector; timeout 8 ssh -F /dev/null -i key -p 2299 -o BatchMode=yes -o HostKeyAlias=keymoor-server -o UserKnownHostsFile=known_hosts {arguments}"))
}
async fn until(server: &Arc<Inspector>, what: &str, seconds: u64, good: impl Fn(&insight::LinkedMachines) -> bool) -> insight::LinkedMachines {
    let start = Instant::now();
    loop {
        let all = server.clone().machines().await.unwrap();
        if good(&all) {
            println!("{what}: {:.0} s", start.elapsed().as_secs_f64());
            return all;
        }
        assert!(start.elapsed().as_secs() < seconds, "{what}: {all:?}\n{}", on(HOME, "cd /var/lib/keymoor-connector; cat out err"));
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs two machines: scripts/test-link.sh"]
async fn reaches_a_machine_that_calls() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("db").to_str().unwrap().into(), vec![3; 32], Arc::new(App)).unwrap();
    let key = std::env::var("LINK_TEST_KEY").unwrap();
    let read = |p: String| std::fs::read_to_string(p).unwrap();
    let key = SshKey { label: "id".into(), public_key: read(format!("{key}.pub")), private_key: Some(read(key)), ..Default::default() };
    let key = core.save_key(PERSONAL.into(), None, key).unwrap();
    let host = |label: &str, user: &str, port: u16| {
        let settings = Settings { port: Some(port), username: Some(user.into()), key_id: Some(key.clone()), ..Default::default() };
        core.save_host(PERSONAL.into(), None, Host { label: label.into(), address: "127.0.0.1".into(), settings, ..Default::default() }).unwrap()
    };
    let (server, home) = (host("Meeting", "worker", 2299), host("Home", "root", 2298));
    let user = Arc::new(User);
    let s = core.clone().inspect(server.clone(), user.clone());
    let h = core.clone().inspect(home.clone(), user.clone());
    let run = |host: &str| core.clone().run_command(host.to_owned(), "hostname".to_owned(), user.clone());

    let before = s.clone().machines().await.unwrap();
    assert!(!before.ready && before.problem.is_none() && before.machines.is_empty());
    assert!(s.clone().link_machine(s.clone()).await.is_err());

    let linked = s.clone().link_machine(h.clone()).await.unwrap();
    let all = until(&s, "online", 5, |a| a.machines.first().is_some_and(|m| m.online)).await;
    let m = all.machines[0].clone();
    assert!(all.ready && !all.outdated && m.since.is_some(), "{all:?}");
    assert_eq!((&*m.name, &*m.user), ("Home", "root"));
    let found = core.machine_hosts().unwrap();
    assert_eq!(found.iter().map(|f| (&f.server_id, f.port, &f.host_id)).collect::<Vec<_>>(), [(&server, m.port, &linked)]);
    assert_eq!(run(&linked).await.unwrap().text.trim(), "home-pc");
    let hex = format!("{:04X}", m.port);
    let listens = on(SERVER, &format!("sshd -t; cat /proc/net/tcp /proc/net/tcp6 | grep ':{hex} .* 0A '"));
    assert!(listens.lines().count() >= 1 && listens.lines().all(|l| l.contains("0100007F:") || l.contains("00000000000000000000000001000000:")), "only the server itself reaches it: {listens}");
    println!("{}", on(HOME, "ps -o user=,args= -C ssh; systemd-analyze security keymoor-connector --no-pager | tail -1"));
    assert_ne!(on(HOME, "ps -o user= -C ssh"), "root");

    // What a stolen connector key is good for.
    let to = "keymoor-link@127.0.0.1";
    let r = as_machine(&format!("{to} id </dev/null"));
    assert!(!r.contains("uid="), "another command: {r}");
    let r = as_machine(&format!("-o ExitOnForwardFailure=yes -R localhost:15000:127.0.0.1:22 {to} </dev/null"));
    assert!(r.contains("forwarding failed"), "another port: {r}");
    let r = as_machine(&format!("-W 127.0.0.1:22 {to} </dev/null"));
    assert!(!r.contains("SSH-2.0") && r.contains("prohibited"), "a port of the server: {r}");
    let r = as_machine(&format!("-N -L /tmp/way:/run/dbus/system_bus_socket {to} </dev/null & sleep 3; curl -sS -m 3 --unix-socket /tmp/way http://x/"));
    // The answer is the same as for a socket that does not work, so the server's log has to say it.
    let log = on(SERVER, "test -S /run/dbus/system_bus_socket && journalctl -q --no-pager -o cat | grep 'refused streamlocal'");
    assert!(r.contains("open failed") && log.contains("system_bus_socket"), "a socket of the server: {r}\n{log}");
    until(&s, "online again", 40, |a| a.machines[0].online).await;

    // The network breaks without a goodbye.
    std::process::Command::new("docker").args(["pause", HOME]).output().unwrap();
    let off = until(&s, "noticed that it is gone", 60, |a| !a.machines[0].online).await;
    assert!(off.machines[0].seen.is_some() && off.machines[0].since.is_none());
    std::process::Command::new("docker").args(["unpause", HOME]).output().unwrap();
    until(&s, "back by itself", 60, |a| a.machines[0].online).await;
    assert_eq!(run(&linked).await.unwrap().text.trim(), "home-pc");
    on(HOME, "systemctl restart keymoor-connector");
    tokio::time::sleep(Duration::from_secs(2)).await;
    until(&s, "after a restart", 60, |a| a.machines[0].online).await;

    s.clone().drop_machine(m).await.unwrap();
    assert!(s.clone().machines().await.unwrap().machines.is_empty());
    assert!(core.machine_hosts().unwrap().is_empty());
    // It reads the answer after its last pause between two signs of life.
    let stopped = on(HOME, "cd /var/lib/keymoor-connector; n=0; until [ -e gone ] || [ $n = 15 ]; do sleep 1; n=$((n + 1)); done; ls gone; sleep 1; systemctl is-active keymoor-connector; ps -o args= -C ssh");
    assert_eq!(stopped, "gone\ninactive", "it stopped calling");
    assert!(as_machine(&format!("{to} present </dev/null")).contains("Permission denied"));

    // The machine asks by itself.
    let by_hand = |script: String| {
        std::fs::write(dir.path().join("script"), script).unwrap();
        let file = std::fs::File::open(dir.path().join("script")).unwrap();
        let piped = std::process::Stdio::piped;
        std::process::Command::new("docker").args(["exec", "-i", HOME, "sh"]).stdin(file).stdout(piped()).stderr(piped()).spawn().unwrap()
    };
    let end = |c: std::process::Child| {
        let o = c.wait_with_output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    };
    let i = s.clone().invite_machine().await.unwrap();
    let asked = by_hand(i.unix.clone());
    let all = until(&s, "asks", 30, |a| !a.asking.is_empty()).await;
    let a = all.asking[0].clone();
    assert_eq!((&*a.id, &*a.offer.name, &*a.offer.user), (&*i.id, "home-pc", "root"));
    let linked = s.clone().approve_machine(a.clone()).await.unwrap();
    let text = end(asked);
    assert!(text.contains(&a.code) && text.contains("Done."), "{text}");
    let all = until(&s, "online", 20, |a| a.machines.first().is_some_and(|m| m.online)).await;
    assert!(all.asking.is_empty());
    let mut saved = core.host(linked.clone()).unwrap().unwrap().value;
    saved.settings.key_id = Some(key.clone());
    core.save_host(PERSONAL.into(), Some(linked.clone()), saved).unwrap();
    assert_eq!(run(&linked).await.unwrap().text.trim(), "home-pc");

    let text = end(by_hand(i.unix));
    assert!(text.contains("did not get through"), "an invitation works once: {text}");
    let i = s.clone().invite_machine().await.unwrap();
    let asked = by_hand(i.unix);
    until(&s, "asks again", 30, |a| !a.asking.is_empty()).await;
    s.clone().end_invitation(i.id).await.unwrap();
    let text = end(asked);
    assert!(text.contains("not approved"), "{text}");
    assert_eq!(on(HOME, "ls -d /var/lib/keymoor-connector /etc/systemd/system/keymoor-connector.service 2>/dev/null; id keymoor-connector 2>/dev/null; true"), "");

    s.clone().close_machines().await.unwrap();
    assert_eq!(on(SERVER, "sshd -t; ls -d /var/lib/keymoor-link /usr/local/bin/keymoor-link /etc/ssh/sshd_config.d/*keymoor* 2>/dev/null; id keymoor-link 2>/dev/null; true"), "");
    assert!(!s.clone().machines().await.unwrap().ready);
}
