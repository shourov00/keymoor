#[path = "../../net-ssh/tests/common/mod.rs"]
mod common;
#[path = "support/people.rs"]
mod people;
mod support;

use common::Sshd;
use core_ffi::*;
use net_ssh::PtySize;
use people::*;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::*;
use vault_model::*;
use vault_store::{Role, SyncState};
use web_clients::{LoginProvider, Participant};

const NONCE: &str = "a long random text from the app";

fn device(cloud: &Cloud, who: &str) -> World {
    let w = world();
    w.core.use_server(cloud.url.clone(), None).unwrap();
    let r = cloud.wait(w.core.clone().sign_in(LoginProvider::Google, cloud.token("google", who, NONCE), NONCE.into(), None, "Mac".into())).unwrap();
    assert!(r.token.is_some());
    w
}
fn host(label: &str) -> Host {
    Host { label: label.into(), address: "secret-address.example".into(), ..Default::default() }
}
fn labels(w: &World) -> Vec<String> {
    let mut v: Vec<_> = w.core.hosts(None).unwrap().into_iter().map(|h| h.value.label).collect();
    v.sort();
    v
}

#[test]
fn only_real_sign_ins_work() {
    let c = Cloud::start();
    let send = |provider: &str, token: String, nonce: &str| c.http("POST", &format!("/v1/auth/{provider}"), None, Some(json!({ "id_token": token, "nonce": nonce }))).0;
    assert_eq!(send("google", c.token("google", "ann", NONCE), NONCE), 200);
    assert_eq!(send("google", c.token("google", "ann", NONCE), "a different long random text"), 400);
    assert_eq!(send("apple", c.token("google", "ann", NONCE), NONCE), 400);
    let mut claims = json!({ "iss": "https://accounts.google.com", "aud": "other-app", "sub": "ann", "nonce": sha(NONCE), "exp": now() + 600 });
    assert_eq!(send("google", c.sign(&claims), NONCE), 400);
    claims["aud"] = json!("google-client");
    assert_eq!(send("google", c.sign(&claims), NONCE), 200);
    claims["exp"] = json!(now() - 600);
    assert_eq!(send("google", c.sign(&claims), NONCE), 400);
    let good = c.token("google", "ann", NONCE);
    let body = good.split('.').nth(1).unwrap();
    use base64::{prelude::BASE64_URL_SAFE_NO_PAD, Engine};
    let none = BASE64_URL_SAFE_NO_PAD.encode(r#"{"alg":"none","kid":"k1"}"#);
    assert_eq!(send("google", format!("{none}.{body}."), NONCE), 400);
    assert_eq!(send("google", Cloud::start().token("google", "ann", NONCE), NONCE), 400);
    assert_eq!(c.http("GET", "/v1/account", Some("made-up"), None).0, 401);
}

#[test]
fn accounts_link_sign_out_and_delete() {
    let c = Cloud::start();
    let w = device(&c, "ann");
    let sign_in = |w: &World, p, name: &str, who: &str| c.wait(w.core.clone().sign_in(p, c.token(name, who, NONCE), NONCE.into(), None, "iPad".into()));
    assert!(c.wait(w.core.clone().remove_login(LoginProvider::Google)).unwrap_err().to_string().contains("only way"));
    assert!(sign_in(&w, LoginProvider::Apple, "apple", "ann-apple").unwrap().token.is_none());
    let other = world();
    other.core.use_server(c.url.clone(), None).unwrap();
    assert!(!sign_in(&other, LoginProvider::Apple, "apple", "ann-apple").unwrap().new_account);
    let bob = device(&c, "bob");
    assert!(sign_in(&bob, LoginProvider::Apple, "apple", "ann-apple").unwrap_err().to_string().contains("another account"));
    let info = c.wait(w.core.clone().account()).unwrap();
    assert_eq!((info.providers, info.sessions.len()), (vec!["apple".into(), "google".into()], 2));

    c.wait(other.core.clone().sign_out()).unwrap();
    assert!(!other.core.is_signed_in());
    c.wait(w.core.clone().delete_account()).unwrap();
    assert!(sign_in(&w, LoginProvider::Google, "google", "ann").unwrap().new_account);
}

#[test]
fn personal_vault_without_icloud() {
    let c = Cloud::start();
    let (a, b) = (device(&c, "ann"), device(&c, "ann"));
    let sync = |w: &World| c.wait(w.core.clone().sync_with_server(PERSONAL.into(), 0));
    let secrets = a.core.enable_sync(PERSONAL.into(), "Mac".into()).unwrap();
    c.wait(a.core.clone().sync_personal_vault_on_server()).unwrap();
    let ids: Vec<_> = (0..1200).map(|i| a.core.save_host(PERSONAL.into(), None, host(&format!("h{i:04}"))).unwrap()).collect();
    sync(&a).unwrap();

    b.core.enable_sync(PERSONAL.into(), "iPad".into()).unwrap();
    c.wait(b.core.clone().sync_personal_vault_on_server()).unwrap();
    sync(&b).unwrap();
    assert_eq!(b.core.vaults().unwrap()[0].state, SyncState::Locked);
    b.core.unlock_with_recovery_key(PERSONAL.into(), secrets.recovery_key, "iPad".into()).unwrap();
    sync(&b).unwrap();
    assert_eq!(labels(&b).len(), 1200);

    a.core.update_fields(PERSONAL.into(), Kind::Host, ids[7].clone(), r#"{"label":"renamed"}"#.into()).unwrap();
    b.core.update_fields(PERSONAL.into(), Kind::Host, ids[7].clone(), r#"{"port":2200}"#.into()).unwrap();
    b.core.delete(PERSONAL.into(), ids[8].clone(), false).unwrap();
    for w in [&a, &b, &a] {
        sync(w).unwrap();
    }
    for w in [&a, &b] {
        let h = w.core.host(ids[7].clone()).unwrap().unwrap().value;
        assert_eq!((h.label.as_str(), h.settings.port), ("renamed", Some(2200)));
        assert!(w.core.host(ids[8].clone()).unwrap().is_none());
    }

    let start = std::time::Instant::now();
    let waiting = b.core.clone();
    let t = std::thread::spawn(move || rt().block_on(waiting.sync_with_server(PERSONAL.into(), 30)));
    std::thread::sleep(Duration::from_millis(300));
    a.core.save_host(PERSONAL.into(), None, host("news")).unwrap();
    sync(&a).unwrap();
    t.join().unwrap().unwrap();
    assert!(labels(&b).contains(&"news".into()) && start.elapsed() < Duration::from_secs(5));

    let mut stored = std::fs::read(&c.database).unwrap();
    stored.extend(std::fs::read(c.database.with_extension("db-wal")).unwrap_or_default());
    assert!(stored.len() > 100_000);
    for text in ["secret-address", "renamed", "Ann's"] {
        assert!(!stored.windows(text.len()).any(|w| w == text.as_bytes()), "{text} is readable on the server");
    }
    for i in 0..30 {
        let s = Snippet { label: format!("s{i}"), script: "x".repeat(200_000), ..Default::default() };
        a.core.save_snippet(PERSONAL.into(), None, s).unwrap();
    }
    assert!(sync(&a).unwrap_err().to_string().contains("full"));
    assert_eq!(a.core.snippets(None).unwrap().len(), 30);
}

#[test]
fn shared_vaults() {
    let c = Cloud::start();
    let (ann, bob, eve) = (device(&c, "ann"), device(&c, "bob"), device(&c, "eve"));
    let v = c.wait(ann.core.clone().create_shared_vault("Ops team".into(), "Ann".into(), "Ann's Mac".into())).unwrap().vault_id;
    let id = ann.core.save_host(v.clone(), None, host("db-1")).unwrap();
    let sync = |w: &World| c.wait(w.core.clone().sync_with_server(v.clone(), 0));
    sync(&ann).unwrap();

    let link = c.wait(ann.core.clone().invite_to_vault(v.clone(), false)).unwrap();
    let joined = c.wait(bob.core.clone().join_shared_vault(link.clone(), "Bob".into(), "Bob's iPad".into())).unwrap();
    assert!(c.wait(eve.core.clone().join_shared_vault(link, "Eve".into(), "x".into())).err().unwrap().to_string().contains("used already"));
    assert!(bob.core.hosts(None).unwrap().is_empty());
    assert_eq!(bob.core.vaults().unwrap().iter().find(|x| x.id == v).unwrap().name, "Ops team");
    let waiting = c.wait(ann.core.clone().waiting_members(v.clone())).unwrap();
    assert_eq!((waiting[0].name.as_str(), waiting[0].device.as_str()), ("Bob", "Bob's iPad"));
    let wrong = c.wait(ann.core.clone().approve_member(v.clone(), waiting[0].clone(), "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA".into()));
    assert!(wrong.is_err());
    c.wait(ann.core.clone().approve_member(v.clone(), waiting[0].clone(), joined.code)).unwrap();
    sync(&bob).unwrap();
    assert_eq!(labels(&bob), ["db-1"]);
    assert!(c.wait(ann.core.clone().waiting_members(v.clone())).unwrap().is_empty());

    let edit = |w: &World, label: &str| w.core.update_fields(v.clone(), Kind::Host, id.clone(), json!({ "label": label }).to_string());
    assert!(matches!(edit(&bob, "mine"), Err(CoreError::ReadOnly(_))));
    let token = c.session("bob");
    let write = json!({ "records": [{ "id": "x", "blob": "AAAA", "base": 0 }] });
    assert_eq!(c.http("POST", &format!("/v1/vaults/{v}/records"), Some(&token), Some(write.clone())).0, 403);
    assert_eq!(c.http("POST", &format!("/v1/vaults/{v}/invites"), Some(&token), Some(json!({ "role": "viewer" }))).0, 403);
    assert_eq!(c.http("GET", &format!("/v1/vaults/{v}/changes"), Some(&c.session("eve")), None).0, 404);
    bob.core.set_own_login(id.clone(), Some(CredentialOverride { username: Some("bob".into()), ..Default::default() })).unwrap();
    assert_eq!(bob.core.effective_settings(bob.core.host(id.clone()).unwrap().unwrap().value).unwrap().settings.username, None);

    let member = c.wait(ann.core.clone().vault_members(v.clone())).unwrap().into_iter().find(|m| m.label == "Bob").unwrap();
    c.wait(ann.core.clone().set_member_role(v.clone(), member.id.clone(), true)).unwrap();
    c.wait(bob.core.clone().refresh_shared_vaults()).unwrap();
    edit(&bob, "db-2").unwrap();
    sync(&bob).unwrap();
    sync(&ann).unwrap();
    assert_eq!(labels(&ann), ["db-2"]);

    c.wait(ann.core.clone().remove_member(v.clone(), member.id)).unwrap();
    assert!(!ann.core.key_holders(v.clone()).unwrap().iter().any(|h| h.kind == KeyHolderKind::Member));
    assert_eq!(c.http("POST", &format!("/v1/vaults/{v}/records"), Some(&token), Some(write)).0, 404);
    c.wait(bob.core.clone().refresh_shared_vaults()).unwrap();
    assert!(bob.core.vaults().unwrap().iter().all(|x| x.id != v));
    assert_eq!(ann.core.vaults().unwrap().iter().find(|x| x.id == v).unwrap().role, Role::Owner);
}

#[test]
fn key_directory() {
    let c = Cloud::start();
    let w = device(&c, "ann");
    let key = generate_key(net_ssh::keys::KeyType::Ed25519, "Ann's MacBook".into(), None).unwrap();
    c.wait(w.core.clone().claim_directory_name("ann-k".into(), None)).unwrap();
    c.wait(w.core.clone().publish_key(key.public_key.clone(), "MacBook".into(), None)).unwrap();
    let mine = c.wait(w.core.clone().key_directory()).unwrap();
    assert_eq!((mine.keys.len(), mine.url.unwrap()), (1, format!("{}/id/ann-k", c.url)));
    let page = c.http("GET", "/id/ann-k", None, None).1.as_str().unwrap().to_owned();
    let material = key.public_key.split(' ').nth(1).unwrap();
    assert_eq!(page, format!("ssh-ed25519 {material} ann-k\n"));

    let token = c.session("mallory");
    for bad in [format!("command=\"sh\" {}", key.public_key), format!("{}\n{}", key.public_key, key.public_key), "ssh-ed25519 AAAA".into()] {
        assert_eq!(c.http("POST", "/v1/id/keys", Some(&token), Some(json!({ "key": bad, "label": "" }))).0, 400, "{bad}");
    }
    assert_eq!(c.http("PUT", "/v1/id", Some(&token), Some(json!({ "handle": "ann-k" }))).0, 409);
    assert_eq!(c.http("PUT", "/v1/id", Some(&token), Some(json!({ "handle": "../x" }))).0, 400);
    c.wait(w.core.clone().give_up_directory_name()).unwrap();
    assert_eq!(c.http("GET", "/id/ann-k", None, None).0, 404);
}

#[derive(Default)]
struct Sharing {
    people: Mutex<Vec<(Vec<Participant>, Option<u32>)>>,
    asked: Mutex<Vec<Participant>>,
    ended: Mutex<Option<Option<String>>>,
}
impl SharingEvents for Sharing {
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>) {
        self.people.lock().unwrap().push((list, controller));
    }
    fn control_requested(&self, guest: Participant) {
        self.asked.lock().unwrap().push(guest);
    }
    fn ended(&self, reason: Option<String>) {
        *self.ended.lock().unwrap() = Some(reason);
    }
}
#[derive(Default)]
struct Watching {
    text: Mutex<String>,
    title: Mutex<String>,
    size: Mutex<(u16, u16)>,
    people: Mutex<(Vec<Participant>, Option<u32>, u32)>,
    ended: Mutex<Option<Option<String>>>,
}
impl WatchEvents for Watching {
    fn welcome(&self, title: String) {
        *self.title.lock().unwrap() = title;
    }
    fn output(&self, data: Vec<u8>) {
        self.text.lock().unwrap().push_str(&String::from_utf8_lossy(&data));
    }
    fn size(&self, columns: u16, rows: u16) {
        *self.size.lock().unwrap() = (columns, rows);
    }
    fn participants(&self, list: Vec<Participant>, controller: Option<u32>, me: u32) {
        *self.people.lock().unwrap() = (list, controller, me);
    }
    fn ended(&self, reason: Option<String>) {
        *self.ended.lock().unwrap() = Some(reason);
    }
}

#[test]
fn shared_terminal() {
    let (c, s) = (Cloud::start(), Sshd::start(""));
    let w = device(&c, "ann");
    let h = w.add_host(&s, &w.add_key(&s, None));
    let (t, screen) = w.open(&h, |_| {});
    wait("a prompt", || screen.prompts() > 0);
    t.write(b"echo before-$((1+1))\r".to_vec());
    screen.wait("before-2");
    let host = Arc::new(Sharing::default());
    let link = c.wait(t.clone().start_sharing(false, host.clone())).unwrap();

    let page = c.http("GET", link.split('#').next().unwrap().strip_prefix(&*c.url).unwrap(), None, None).1.as_str().unwrap().to_owned();
    assert!(page.contains("A &lt;b&gt;") && page.contains("testapp"), "{page}");

    let guests = world(); // no account
    let join = |name: &str| {
        let g = Arc::new(Watching::default());
        (c.wait(guests.core.clone().join_terminal(link.clone(), name.into(), g.clone())).unwrap(), g)
    };
    let sees = |g: &Watching, text: &str| wait(text, || g.text.lock().unwrap().contains(text));
    let (bob, bobs) = join("Bob");
    sees(&bobs, "before-2");
    assert_eq!(*bobs.title.lock().unwrap(), "box");
    wait("the size", || *bobs.size.lock().unwrap() == (80, 24));
    let (_eve, eves) = join("Eve");
    sees(&eves, "before-2");
    t.write(b"echo to-all-$((2+2))\r".to_vec());
    sees(&bobs, "to-all-4");
    sees(&eves, "to-all-4");
    wait("both names", || host.people.lock().unwrap().last().unwrap().0.len() == 2);

    bob.write(b"echo sneaky-$((3+3))\r".to_vec());
    bob.ask_control();
    wait("the question", || !host.asked.lock().unwrap().is_empty());
    let id = host.asked.lock().unwrap()[0].id;
    t.give_control(Some(id));
    wait("control", || bobs.people.lock().unwrap().1 == Some(id));
    assert_eq!(bobs.people.lock().unwrap().2, id);
    bob.write(b"\x1b[5;7R".to_vec()); // an answer by Bob's terminal, not Bob
    bob.write(b"echo from-bob-$((4+4))\r".to_vec());
    screen.wait("from-bob-8");
    assert!(!screen.text.lock().unwrap().contains("sneaky") && !screen.text.lock().unwrap().contains("5;7R"));
    // Typing takes the keyboard back; the terminal's own answers do not.
    t.write(b"\x1b[?6c".to_vec());
    assert_eq!(host.people.lock().unwrap().last().unwrap().1, Some(id));
    t.write(b"\x15echo mine-$((5+5))\r".to_vec());
    screen.wait("mine-10");
    wait("control to end", || bobs.people.lock().unwrap().1.is_none());
    t.resize(PtySize { cols: 100, rows: 40, pixel_width: 0, pixel_height: 0 });
    wait("the new size", || *bobs.size.lock().unwrap() == (100, 40));

    // Much output: guests may skip parts but end up at the end.
    t.write(b"seq 1 900000; echo end-$((6+6))\r".to_vec());
    sees(&bobs, "end-12");
    sees(&eves, "end-12");

    let (address, key) = link.split_once('#').unwrap();
    let wrong = format!("{address}#{}{}", if key.starts_with('A') { "B" } else { "A" }, &key[1..]);
    let g = Arc::new(Watching::default());
    let _m = c.wait(guests.core.clone().join_terminal(wrong, "Mallory".into(), g.clone())).unwrap();
    wait("being sent away", || g.ended.lock().unwrap().is_some());
    assert!(g.text.lock().unwrap().is_empty());

    t.send_guest_away(id);
    wait("Bob to be gone", || bobs.ended.lock().unwrap().is_some());
    t.stop_sharing();
    wait("the end for Eve", || eves.ended.lock().unwrap().is_some());
    wait("the end here", || host.ended.lock().unwrap().is_some());
    assert_eq!(*host.ended.lock().unwrap(), Some(None));
    let r = c.wait(guests.core.clone().join_terminal(link.clone(), "Late".into(), Arc::new(Watching::default())));
    assert!(r.err().unwrap().to_string().contains("no longer shared"));
    t.write(b"echo still-$((7+7))\r".to_vec());
    screen.wait("still-14");
}
