use core_ffi::*;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use vault_model::*;
use web_clients::LeakCheck;

struct App;
#[async_trait::async_trait]
impl Platform for App {
    fn data_changed(&self, _: Vec<Kind>) {}
    async fn sign_with_enclave(&self, _: String, _: String, _: Vec<u8>) -> Result<Vec<u8>, PlatformError> {
        Err(PlatformError::Cancelled)
    }
    async fn sign_with_security_key(&self, _: SecurityKeyRequest) -> Result<SecurityKeySignature, PlatformError> {
        Err(PlatformError::Cancelled)
    }
}
fn core(dir: &tempfile::TempDir) -> Arc<Core> {
    Core::open(dir.path().join("db").to_str().unwrap().into(), vec![3; 32], Arc::new(App)).unwrap()
}
fn host(core: &Core, label: &str, settings: Settings) -> String {
    core.save_host(PERSONAL.into(), None, Host { label: label.into(), address: "192.0.2.1".into(), settings, ..Default::default() }).unwrap()
}
fn key(core: &Core, label: &str, kind: net_ssh::keys::KeyType) -> String {
    let k = generate_key(kind, label.into(), None).unwrap();
    core.save_key(PERSONAL.into(), None, SshKey { label: label.into(), public_key: k.public_key, private_key: Some(k.private_key), ..Default::default() }).unwrap()
}

#[test]
fn finds_what_could_be_safer() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(&dir);
    assert_eq!(core.security_risks().unwrap(), vec![]);

    let good = key(&core, "good", net_ssh::keys::KeyType::Ed25519);
    let small = key(&core, "small", net_ssh::keys::KeyType::Rsa { bits: 2048 });
    key(&core, "spare", net_ssh::keys::KeyType::Rsa { bits: 3072 });
    let person = Identity { label: "me".into(), username: "me".into(), password: Some("same".into()), key_id: Some(small) };
    let person = core.save_identity(PERSONAL.into(), None, person).unwrap();
    let group = Group { label: "gear".into(), settings: Settings { legacy_algorithms: Some(true), ..Default::default() }, ..Default::default() };
    let group = core.save_group(PERSONAL.into(), None, group).unwrap();

    host(&core, "with a key", Settings { key_id: Some(good), agent_forwarding: Some(true), ..Default::default() });
    host(&core, "by identity", Settings { identity_id: Some(person), ..Default::default() });
    host(&core, "by password", Settings { password: Some("same".into()), ..Default::default() });
    host(&core, "old", Settings { protocol: Some(Protocol::Telnet), telnet_password: Some("other".into()), ..Default::default() });
    let inside = Host { label: "inherits".into(), group_id: Some(group), ..Default::default() };
    core.save_host(PERSONAL.into(), None, inside).unwrap();

    let found: Vec<(RiskKind, Vec<String>)> =
        core.security_risks().unwrap().into_iter().map(|r| (r.kind, { let mut t: Vec<_> = r.items.into_iter().map(|i| i.title).collect(); t.sort(); t })).collect();
    let expected = [
        (RiskKind::Telnet, vec!["old"]),
        (RiskKind::SamePassword, vec!["by password", "me"]),
        (RiskKind::OldAlgorithms, vec!["inherits"]),
        (RiskKind::WeakKey, vec!["small"]),
        (RiskKind::AgentForwarding, vec!["with a key"]),
        (RiskKind::PasswordLogin, vec!["by password"]),
        (RiskKind::UnusedKey, vec!["spare"]),
    ];
    assert_eq!(found, expected.map(|(k, t)| (k, t.into_iter().map(String::from).collect::<Vec<_>>())));
}

#[tokio::test]
async fn looks_up_each_password_once() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(&dir);
    for (label, password) in [("a", "password"), ("b", "password"), ("c", "K3-not in any list-9x")] {
        host(&core, label, Settings { password: Some(password.into()), ..Default::default() });
    }
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let check = LeakCheck::at(&format!("http://{}", l.local_addr().unwrap()));
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let _ = s.read(&mut [0; 4096]).await;
            let body = "1E4C9B93F3F0682250B6CF8331B7EE68FD8:7";
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
        }
    });
    let r = core.check_leaks_with(&check).await.unwrap();
    assert_eq!((r.checked, r.leaked.len(), r.leaked[0].times), (2, 1, 7));
    assert_eq!(r.leaked[0].items.iter().map(|i| &*i.title).collect::<std::collections::BTreeSet<_>>(), ["a", "b"].into());
}
