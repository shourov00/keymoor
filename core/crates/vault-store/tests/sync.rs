//! Several devices against a server with CloudKit's rules: a save must carry the current tag or
//! it is refused with the server's copy.
use proptest::prelude::*;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use vault_model::Kind;
use vault_store::*;

const V: &str = "personal";

#[derive(Default)]
struct Server {
    records: BTreeMap<String, (Vec<u8>, u64)>,
    log: Vec<(String, bool)>,
    tag: u64,
}

struct Device {
    store: Store,
    cursor: usize,
}

impl Device {
    fn new() -> Self {
        let store = Store::open_in_memory().unwrap();
        store.create_vault(V, "Personal", VaultKind::Personal, Role::Owner).unwrap();
        Self { store, cursor: 0 }
    }
    fn fetch(&mut self, s: &Server) {
        for (id, deleted) in &s.log[self.cursor..] {
            match s.records.get(id) {
                Some((blob, tag)) if !deleted => {
                    self.store.apply_remote(V, id, blob, Some(&tag.to_le_bytes())).unwrap();
                }
                _ => {
                    self.store.apply_remote_deletion(V, id).unwrap();
                }
            }
        }
        self.cursor = s.log.len();
    }
    fn send(&mut self, s: &mut Server) -> bool {
        let out = self.store.pending(V, 50).unwrap();
        for r in &out {
            let Some(blob) = &r.blob else {
                s.records.remove(&r.id);
                s.log.push((r.id.clone(), true));
                self.store.mark_sent(V, &r.id, r.revision, None).unwrap();
                continue;
            };
            let current = s.records.get(&r.id);
            if current.map(|c| c.1.to_le_bytes().to_vec()) == r.tag {
                s.tag += 1;
                s.records.insert(r.id.clone(), (blob.clone(), s.tag));
                s.log.push((r.id.clone(), false));
                self.store.mark_sent(V, &r.id, r.revision, Some(&s.tag.to_le_bytes())).unwrap();
            } else if let Some((blob, tag)) = current {
                self.store.apply_remote(V, &r.id, blob, Some(&tag.to_le_bytes())).unwrap();
            } else {
                self.store.apply_remote_deletion(V, &r.id).unwrap();
            }
        }
        !out.is_empty()
    }
    fn sync(&mut self, s: &mut Server) {
        self.fetch(s);
        for _ in 0..20 {
            if !self.send(s) {
                return;
            }
        }
        panic!("sync does not settle");
    }
    fn put(&self, id: &str, v: Value) {
        self.store.put(V, Kind::Host, id, &v).unwrap();
    }
    fn hosts(&self) -> BTreeMap<String, Value> {
        let l = self.store.list::<Value>(Some(V), Kind::Host).unwrap();
        l.into_iter().map(|e| (e.id, e.value)).collect()
    }
    fn state(&self) -> SyncState {
        self.store.vault(V).unwrap().state
    }
}

fn pair() -> (Server, Device, Device) {
    let (mut s, mut a, mut b) = (Server::default(), Device::new(), Device::new());
    let k = a.store.enable_sync(V, "Mac").unwrap();
    a.sync(&mut s);
    b.sync(&mut s);
    assert_eq!(b.state(), SyncState::Locked);
    b.store.unlock_with_keychain(V, &k.keychain_secret, "iPad").unwrap();
    b.sync(&mut s);
    a.sync(&mut s);
    (s, a, b)
}

#[test]
fn two_devices_share_data_and_server_sees_none_of_it() {
    let (mut s, mut a, mut b) = pair();
    a.put("h1", json!({"label": "production-db", "password": "hunter2"}));
    a.sync(&mut s);
    b.sync(&mut s);
    assert_eq!(b.hosts()["h1"]["password"], "hunter2");
    // Names are the same on both devices, and nobody else can work out what they stand for.
    let name = s.records.keys().find(|k| *k != KEYRING_RECORD).unwrap();
    assert!(name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit()));
    for (blob, _) in s.records.values() {
        let text = String::from_utf8_lossy(blob);
        assert!(!text.contains("production") && !text.contains("hunter2"));
    }
}

#[test]
fn offline_edits_to_the_same_host_merge() {
    let (mut s, mut a, mut b) = pair();
    a.put("h", json!({"label": "web", "port": 22}));
    a.sync(&mut s);
    b.sync(&mut s);
    a.put("h", json!({"label": "web-1"}));
    b.put("h", json!({"port": 2222}));
    b.sync(&mut s);
    a.sync(&mut s);
    b.sync(&mut s);
    assert_eq!(a.hosts()["h"], json!({"label": "web-1", "port": 2222}));
    assert_eq!(a.hosts(), b.hosts());
}

#[test]
fn simultaneous_setup_ends_with_one_key() {
    let (mut s, mut a, mut b) = (Server::default(), Device::new(), Device::new());
    a.put("a", json!({"label": "from a"}));
    b.put("b", json!({"label": "from b"}));
    let ka = a.store.enable_sync(V, "Mac").unwrap();
    let kb = b.store.enable_sync(V, "iPad").unwrap();
    a.send(&mut s);
    b.send(&mut s);
    assert_eq!((a.state(), b.state()), (SyncState::Active, SyncState::Locked));
    assert!(b.store.unlock_with_keychain(V, &kb.keychain_secret, "iPad").is_err());
    b.store.unlock_with_keychain(V, &ka.keychain_secret, "iPad").unwrap();
    a.sync(&mut s);
    b.sync(&mut s);
    a.sync(&mut s);
    assert_eq!(a.hosts(), b.hosts());
    assert_eq!(a.hosts().len(), 2);
}

#[test]
fn recovery_key_passphrase_and_pairing_unlock() {
    let (mut s, mut a) = (Server::default(), Device::new());
    let k = a.store.enable_sync(V, "Mac").unwrap();
    a.put("h", json!({"label": "x"}));
    a.sync(&mut s);
    a.store.set_passphrase(V, "a long passphrase").unwrap();
    a.sync(&mut s);

    for method in 0..3 {
        let mut d = Device::new();
        d.sync(&mut s);
        match method {
            0 => d.store.unlock_with_recovery_key(V, &k.recovery_key, "R").unwrap(),
            1 => {
                assert!(d.store.unlock_with_passphrase(V, "a wrong passphrase", "P").is_err());
                d.store.unlock_with_passphrase(V, "a long passphrase", "P").unwrap()
            }
            _ => {
                let r = d.store.request_access(V, "New iPad", None).unwrap();
                assert_eq!(Store::describe_request(&r.record).unwrap(), "New iPad");
                a.store.approve_access(V, &r.record, &r.code).unwrap();
                a.sync(&mut s);
            }
        }
        d.sync(&mut s);
        a.sync(&mut s);
        assert_eq!(d.hosts().len(), 1, "method {method}");
    }
    assert_eq!(a.store.ring_entries(V).unwrap().len(), 3 + 1 + 3);
}

#[test]
fn revoked_device_is_locked_out_and_the_rest_carry_on() {
    let (mut s, mut a, mut b) = pair();
    let mut c = Device::new();
    c.sync(&mut s);
    let r = c.store.request_access(V, "Old iPad", None).unwrap();
    a.store.approve_access(V, &r.record, &r.code).unwrap();
    a.sync(&mut s);
    c.sync(&mut s);
    let id = format!("device:{}", c.store.device_id());
    let new_secret = a.store.revoke(V, &id).unwrap().unwrap();
    a.sync(&mut s);
    a.put("secret", json!({"label": "after"}));
    a.sync(&mut s);
    c.sync(&mut s);
    b.sync(&mut s);
    assert_eq!(c.state(), SyncState::Locked);
    assert!(!c.hosts().contains_key("secret"));
    assert!(b.hosts().contains_key("secret"));
    let mut d = Device::new();
    d.sync(&mut s);
    d.store.unlock_with_keychain(V, &new_secret, "New").unwrap();
    d.sync(&mut s);
    assert!(d.hosts().contains_key("secret"));
}

#[test]
fn keyring_changes_made_at_the_same_time_both_apply() {
    let (mut s, mut a, mut b) = pair();
    a.store.set_passphrase(V, "set on device a").unwrap();
    let recovery = b.store.new_recovery_key(V).unwrap();
    a.send(&mut s);
    b.send(&mut s);
    b.sync(&mut s);
    a.sync(&mut s);
    for m in 0..2 {
        let mut d = Device::new();
        d.sync(&mut s);
        if m == 0 { d.store.unlock_with_passphrase(V, "set on device a", "D") } else { d.store.unlock_with_recovery_key(V, &recovery, "D") }.unwrap();
    }
}

#[test]
fn credentials_can_stay_on_the_device() {
    let (mut s, mut a, mut b) = pair();
    a.store.update_vault(V, "Personal", false, true).unwrap();
    a.put("h", json!({"label": "web", "password": "p"}));
    a.store.put(V, Kind::Key, "k", &json!({"private_key": "..."})).unwrap();
    a.sync(&mut s);
    b.sync(&mut s);
    assert_eq!(b.hosts()["h"], json!({"label": "web"}));
    assert_eq!(b.store.kind_of(V, "k").unwrap(), None);
    assert_eq!(a.hosts()["h"]["password"], "p");
    // An edit elsewhere must not erase the password kept here.
    b.put("h", json!({"label": "web2"}));
    b.sync(&mut s);
    a.sync(&mut s);
    assert_eq!(a.hosts()["h"], json!({"label": "web2", "password": "p"}));
    a.store.update_vault(V, "Personal", true, true).unwrap();
    a.sync(&mut s);
    b.sync(&mut s);
    assert_eq!(b.hosts()["h"]["password"], "p");
}

#[test]
fn server_reset_is_refilled_from_devices() {
    let (mut s, mut a, mut b) = pair();
    a.put("h", json!({"label": "x"}));
    a.sync(&mut s);
    b.sync(&mut s);
    s = Server::default();
    a.cursor = 0;
    b.cursor = 0;
    a.store.reset_sync(V).unwrap();
    b.store.reset_sync(V).unwrap();
    a.sync(&mut s);
    b.sync(&mut s);
    a.sync(&mut s);
    assert_eq!(s.records.len(), 2);
    assert_eq!((a.hosts().len(), b.hosts().len()), (1, 1));
}

#[test]
fn tampered_or_replayed_records_change_nothing() {
    let (mut s, mut a, mut b) = pair();
    a.put("h", json!({"label": "v1"}));
    a.sync(&mut s);
    let name = s.records.keys().find(|k| *k != KEYRING_RECORD).unwrap().clone();
    let old = s.records[&name].clone();
    a.put("h", json!({"label": "v2"}));
    a.sync(&mut s);
    b.sync(&mut s);
    assert_eq!(b.store.apply_remote(V, &name, &old.0, None).unwrap(), Applied::Unchanged);
    let mut bad = s.records[&name].0.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(b.store.apply_remote(V, &name, &bad, None).unwrap(), Applied::Rejected);
    assert_eq!(b.store.apply_remote(V, "other", &old.0, None).unwrap(), Applied::Rejected);
    assert_eq!(b.hosts()["h"]["label"], "v2");
}

#[test]
fn shared_vault_roles_and_second_device_of_a_member() {
    let mut s = Server::default();
    let mut owner = Device::new();
    owner.store.enable_sync(V, "Owner").unwrap();
    owner.put("h", json!({"label": "shared"}));
    owner.sync(&mut s);
    let mut guest = Device::new();
    guest.store.set_role(V, Role::Viewer).unwrap();
    guest.sync(&mut s);
    let r = guest.store.request_access(V, "Sam", Some("sam")).unwrap();
    owner.store.approve_access(V, &r.record, &r.code).unwrap();
    owner.sync(&mut s);
    guest.sync(&mut s);
    assert_eq!(guest.hosts().len(), 1);
    assert!(matches!(guest.store.put(V, Kind::Host, "h", &json!({"label": "no"})), Err(StoreError::ReadOnly)));
    let mut second = Device::new();
    second.store.set_role(V, Role::Viewer).unwrap();
    second.sync(&mut s);
    second.store.use_member_credential(V, &r.credential).unwrap();
    assert_eq!(second.hosts().len(), 1);
}

#[test]
fn logs_sync_and_only_the_latest_is_kept() {
    use std::sync::Arc;
    let store = Arc::new(Store::open_in_memory().unwrap());
    store.create_vault(V, "p", VaultKind::Personal, Role::Owner).unwrap();
    let start = |t| vault_model::SessionLog { host_id: Some("h".into()), started_at: t, ..Default::default() };
    let mut text = String::new();
    for i in 0..60_000 {
        text += &format!("line {i}\r\n");
    }
    let mut first = LogWriter::new(store.clone(), V, start(1));
    assert!(first.write(text.as_bytes()).unwrap());
    assert!(!first.write(b"").unwrap());
    let id = first.finish(2).unwrap().unwrap();
    assert_eq!(store.read_log(V, &id).unwrap(), text.as_bytes());
    assert_eq!(store.search_logs("LINE 59999").unwrap().len(), 1);
    let mut log: vault_model::SessionLog = store.get(V, &id).unwrap().unwrap();
    log.bookmarked = true;
    store.put(V, Kind::SessionLog, &id, &log).unwrap();
    for t in [3, 5] {
        let mut w = LogWriter::new(store.clone(), V, start(t));
        w.write(b"\x1b[31mred\x1b[0m").unwrap();
        w.finish(t + 1).unwrap();
    }
    assert_eq!(store.search_logs("").unwrap().len(), 2, "bookmarked + latest");
    assert_eq!(store.search_logs("red").unwrap().len(), 1);
    assert_eq!(LogWriter::new(store.clone(), V, start(9)).finish(9).unwrap(), None);
    assert_eq!(store.search_logs("red").unwrap().len(), 1, "a connection without output replaces nothing");
}

#[test]
fn a_log_survives_a_crash_and_edits_while_it_runs() {
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v.db");
    let id = {
        let store = Arc::new(Store::open(&path, &[1; 32]).unwrap());
        store.create_vault(V, "p", VaultKind::Personal, Role::Owner).unwrap();
        store.enable_sync(V, "Mac").unwrap();
        let ring = store.pending(V, 9).unwrap().remove(0);
        store.mark_sent(V, &ring.id, ring.revision, Some(b"1")).unwrap();
        let log = vault_model::SessionLog { host_id: Some("h".into()), started_at: 5, device: store.device_id(), ..Default::default() };
        let mut w = LogWriter::new(store.clone(), V, log);
        w.write(b"one ").unwrap();
        w.save().unwrap();
        let id = store.search_logs("one").unwrap()[0].id.clone();
        let edit = serde_json::json!({ "bookmarked": true, "comment": "mine" });
        store.put_values(V, Kind::SessionLog, &id, edit.as_object().unwrap().clone()).unwrap();
        w.write(b"two").unwrap();
        w.save().unwrap();
        assert_eq!(store.read_log(V, &id).unwrap(), b"one two");
        store.end_open_logs().unwrap();
        assert_eq!(store.search_logs("").unwrap()[0].value.ended_at, 0, "it is still running");
        assert!(store.pending(V, 9).unwrap().is_empty(), "not sent before it is complete");
        // Nothing ends this one: the app is gone.
        std::mem::forget(w);
        id
    };
    let store = Arc::new(Store::open(&path, &[1; 32]).unwrap());
    store.end_open_logs().unwrap();
    let log = store.search_logs("one two").unwrap().remove(0);
    assert_eq!((log.id, log.value.bookmarked, &*log.value.comment), (id.clone(), true, "mine"));
    assert!(log.value.ended_at > 5);
    assert_eq!(store.pending(V, 9).unwrap().len(), 2);

    let mut w = LogWriter::new(store.clone(), V, vault_model::SessionLog { started_at: 6, ..Default::default() });
    w.write(b"short").unwrap();
    store.delete_logs(V).unwrap();
    w.write(b"more").unwrap();
    assert_eq!(w.finish(7).unwrap(), None);
    assert!(store.search_logs("").unwrap().is_empty(), "a deleted log does not come back");
}

#[test]
fn only_the_end_of_a_huge_log_is_kept() {
    use std::sync::Arc;
    let store = Arc::new(Store::open_in_memory().unwrap());
    store.create_vault(V, "p", VaultKind::Personal, Role::Owner).unwrap();
    let mut w = LogWriter::new(store.clone(), V, Default::default());
    let line = [b'x'; 1024];
    for _ in 0..12 * 1024 {
        w.write(&line).unwrap();
    }
    w.write(b"the end").unwrap();
    let id = w.finish(1).unwrap().unwrap();
    let data = store.read_log(V, &id).unwrap();
    assert!(data.ends_with(b"the end") && data.len() < 11 << 20 && data.len() > 9 << 20, "{}", data.len());
    assert_eq!(store.search_logs("").unwrap()[0].value.byte_count, (12 << 20) + 7);
}

#[test]
fn copying_brings_dependencies_and_inherited_settings() {
    let st = Store::open_in_memory().unwrap();
    for v in ["a", "b"] {
        st.create_vault(v, v, VaultKind::Local, Role::Owner).unwrap();
    }
    st.put("a", Kind::Key, "k", &json!({"label": "key"})).unwrap();
    st.put("a", Kind::Identity, "i", &json!({"username": "root", "key_id": "k"})).unwrap();
    st.put("a", Kind::Group, "g", &json!({"label": "prod", "identity_id": "i", "port": 2200})).unwrap();
    st.put("a", Kind::Host, "j", &json!({"label": "jump", "jump_host_ids": ["h"]})).unwrap();
    st.put("a", Kind::Host, "h", &json!({"label": "web", "group_id": "g", "jump_host_ids": ["j"]})).unwrap();
    let new = st.copy_items("a", &["h".into()], "b").unwrap();
    let h: Value = st.get("b", &new[0]).unwrap().unwrap();
    assert_eq!((&h["port"], &h["group_id"]), (&json!(2200), &Value::Null));
    let i: Value = st.get("b", h["identity_id"].as_str().unwrap()).unwrap().unwrap();
    let k: Value = st.get("b", i["key_id"].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(k["label"], "key");
    let j: Value = st.get("b", h["jump_host_ids"][0].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(j["jump_host_ids"][0], json!(new[0]));

    st.move_items("a", &["g".into()], "b").unwrap();
    assert_eq!(st.list::<Value>(Some("a"), Kind::Host).unwrap().len(), 1, "only the jump host stays");
    assert_eq!(st.list::<Value>(Some("b"), Kind::Group).unwrap().len(), 1);
}

#[test]
fn export_restores_deleted_items_and_needs_the_passphrase() {
    let st = Store::open_in_memory().unwrap();
    st.create_vault("a", "a", VaultKind::Local, Role::Owner).unwrap();
    st.put("a", Kind::Host, "h1", &json!({"label": "one", "password": "p"})).unwrap();
    st.put("a", Kind::Host, "h2", &json!({"label": "two"})).unwrap();
    let file = st.export(&["a".into()], "backup pass", false).unwrap();
    st.delete("a", "h1").unwrap();
    st.put("a", Kind::Host, "h2", &json!({"label": "changed"})).unwrap();
    assert!(st.import_export("a", &file, "nope").is_err());
    assert_eq!(st.import_export("a", &file, "backup pass").unwrap(), 1);
    assert_eq!(st.get::<Value>("a", "h1").unwrap().unwrap()["password"], "p");
    assert_eq!(st.get::<Value>("a", "h2").unwrap().unwrap()["label"], "changed");
}

#[test]
fn file_is_encrypted_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v.db");
    {
        let st = Store::open(&path, &[1; 32]).unwrap();
        st.create_vault("a", "a", VaultKind::Local, Role::Owner).unwrap();
        st.put("a", Kind::Host, "h", &json!({"label": "findme-please"})).unwrap();
        st.add_command("h", "docker ps", 1).unwrap();
        st.add_command("h", "sudo docker logs", 2).unwrap();
        assert_eq!(st.search_commands(Some("h"), "docker", 9).unwrap(), ["docker ps", "sudo docker logs"]);
        let old = [("docker ps".to_owned(), 0), ("uptime".to_owned(), 0), (" ".to_owned(), 0)];
        assert_eq!(st.import_commands("h", &old).unwrap(), 1);
        assert_eq!(st.command_history("h", 9).unwrap(), [("sudo docker logs".to_owned(), 1, 2), ("docker ps".to_owned(), 1, 1), ("uptime".to_owned(), 1, 0)]);
    }
    for f in std::fs::read_dir(dir.path()).unwrap() {
        let raw = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"findme" || w == b"SQLite"));
    }
    assert!(matches!(Store::open(&path, &[2; 32]), Err(StoreError::WrongKey)));
    let st = Store::open(&path, &[1; 32]).unwrap();
    assert_eq!(st.list::<Value>(None, Kind::Host).unwrap().len(), 1);
}

#[derive(Clone, Debug)]
enum Op {
    Edit(usize, u8, u8, u32),
    Delete(usize, u8),
    Sync(usize),
    Fetch(usize),
    SendOnly(usize),
    Rotate(usize),
}

fn op() -> impl Strategy<Value = Op> {
    let d = 0..3usize;
    prop_oneof![
        6 => (d.clone(), 0..4u8, 0..3u8, any::<u32>()).prop_map(|(d, h, f, v)| Op::Edit(d, h, f, v)),
        1 => (d.clone(), 0..4u8).prop_map(|(d, h)| Op::Delete(d, h)),
        3 => d.clone().prop_map(Op::Sync),
        1 => d.clone().prop_map(Op::Fetch),
        2 => d.clone().prop_map(Op::SendOnly),
        1 => d.prop_map(Op::Rotate),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 60, ..Default::default() })]
    #[test]
    fn devices_always_converge(ops in proptest::collection::vec(op(), 1..40)) {
        let (mut s, a, b) = pair();
        let mut c = Device::new();
        c.sync(&mut s);
        let mut devices = [a, b, c];
        let r = devices[2].store.request_access(V, "C", None).unwrap();
        devices[0].store.approve_access(V, &r.record, &r.code).unwrap();
        devices[0].sync(&mut s);
        devices[2].sync(&mut s);
        for o in ops {
            match o {
                Op::Edit(d, h, f, v) => {
                    let m = Map::from_iter([(format!("f{f}"), json!(v))]);
                    devices[d].store.put_values(V, Kind::Host, &format!("h{h}"), m).unwrap();
                }
                Op::Delete(d, h) => devices[d].store.delete(V, &format!("h{h}")).unwrap(),
                Op::Sync(d) => devices[d].sync(&mut s),
                Op::Fetch(d) => devices[d].fetch(&s),
                Op::SendOnly(d) => { devices[d].send(&mut s); }
                Op::Rotate(d) => { devices[d].store.new_recovery_key(V).unwrap(); }
            }
        }
        for _ in 0..3 {
            for d in &mut devices { d.sync(&mut s); }
        }
        prop_assert_eq!(devices[0].hosts(), devices[1].hosts());
        prop_assert_eq!(devices[1].hosts(), devices[2].hosts());
        for d in &devices { prop_assert!(!d.store.has_pending(V).unwrap()); }
    }
}
