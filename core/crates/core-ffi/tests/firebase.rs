#[path = "../../net-ssh/tests/common/mod.rs"]
mod common;
#[path = "support/google.rs"]
mod google;
#[path = "support/people.rs"]
mod people;
mod support;

use core_ffi::*;
use google::{Google, PROJECT};
use people::*;
use serde_json::{json, Value};
use vault_model::*;
use vault_store::SyncState;

fn device(g: &Google, who: &str) -> World {
    let w = world();
    w.core.use_firebase_endpoints(g.endpoints.clone());
    w.core.describe_device(DeviceInfo { label: "Device".into(), system: "TestOS 1".into(), app: "1.0".into() });
    w.core.set_firebase_project(format!(r#"const firebaseConfig = {{ apiKey: "key", projectId: "{PROJECT}" }};"#)).unwrap();
    let s = g.wait(w.core.clone().sign_in_to_firebase(who.into())).unwrap();
    assert_eq!((s.uid.as_str(), s.syncs), (who, false));
    w
}
fn start(g: &Google, w: &World, name: &str) -> FirebaseStart {
    g.wait(w.core.clone().start_firebase_sync(name.into(), false)).unwrap()
}
fn sync(g: &Google, w: &World) -> FirebaseRound {
    g.wait(w.core.clone().sync_with_firebase()).unwrap()
}
fn add(w: &World, label: &str) -> String {
    w.core.save_host(PERSONAL.into(), None, Host { label: label.into(), address: "secret-address.example".into(), ..Default::default() }).unwrap()
}
fn change(w: &World, id: &str, fields: Value) {
    w.core.update_fields(PERSONAL.into(), Kind::Host, id.into(), fields.to_string()).unwrap();
}
fn labels(w: &World) -> Vec<String> {
    let mut v: Vec<_> = w.core.hosts(None).unwrap().into_iter().map(|h| h.value.label).collect();
    v.sort();
    v
}

#[test]
fn devices_join_and_stay_in_step() {
    let Some(g) = Google::start("ann") else { return };
    let (a, b, c) = (device(&g, "ann"), device(&g, "ann"), device(&g, "ann"));
    let ids: Vec<_> = (0..450).map(|i| add(&a, &format!("h{i:03}"))).collect();
    a.core.set_preference("fontSize".into(), "[15]".into()).unwrap();
    let first = start(&g, &a, "Chrome on Windows");
    assert_eq!(first.state, SyncState::Active);
    assert!(a.core.firebase_status().unwrap().unwrap().syncs && !a.core.has_pending_records(PERSONAL.into()).unwrap());
    let holders = a.core.key_holders(PERSONAL.into()).unwrap();
    assert_eq!(holders.iter().map(|h| h.label.as_str()).collect::<Vec<_>>(), ["Recovery key", "Chrome on Windows"]);

    add(&b, "only on b");
    let second = start(&g, &b, "Safari on iPad");
    assert_eq!((second.state, second.recovery_key), (SyncState::Locked, None));
    assert!(b.core.unlock_with_recovery_key(PERSONAL.into(), "WRONG".into(), "x".into()).is_err());
    b.core.unlock_with_recovery_key(PERSONAL.into(), first.recovery_key.unwrap(), "Safari on iPad".into()).unwrap();
    assert_eq!(sync(&g, &b).state, SyncState::Active);
    sync(&g, &a);
    assert_eq!((labels(&a).len(), labels(&b).len()), (451, 451));
    assert_eq!(b.core.preference("fontSize".into()).unwrap().as_deref(), Some("[15]"));

    assert_eq!(start(&g, &c, "Mac").state, SyncState::Locked);
    let code = g.wait(c.core.clone().ask_to_join_firebase("Mac".into())).unwrap();
    assert_eq!((sync(&g, &c).state, sync(&g, &c).waiting), (SyncState::Locked, vec![]));
    let waiting = sync(&g, &a).waiting;
    assert_eq!(waiting[0].label, "Mac");
    let answer = |w: &World, code: Option<String>| g.wait(w.core.clone().answer_waiting_device(waiting[0].id.clone(), code));
    assert!(answer(&a, Some("000000".into())).unwrap_err().to_string().contains("not the code"));
    assert_eq!(sync(&g, &c).state, SyncState::Locked);
    answer(&a, Some(code)).unwrap();
    assert_eq!((sync(&g, &c).state, labels(&c).len()), (SyncState::Active, 451));
    assert_eq!((sync(&g, &a).waiting, sync(&g, &b).waiting), (vec![], vec![]));
    let d = device(&g, "ann");
    start(&g, &d, "Unknown");
    g.wait(d.core.clone().ask_to_join_firebase("Unknown".into())).unwrap();
    let id = sync(&g, &b).waiting[0].id.clone();
    g.wait(b.core.clone().answer_waiting_device(id, None)).unwrap();
    assert_eq!((sync(&g, &a).waiting, sync(&g, &d).state), (vec![], SyncState::Locked));

    change(&a, &ids[7], json!({ "label": "renamed" }));
    change(&b, &ids[7], json!({ "port": 2200 }));
    b.core.delete(PERSONAL.into(), ids[8].clone(), false).unwrap();
    change(&c, &ids[9], json!({ "label": "from c" }));
    for w in [&a, &b, &c, &a, &b] {
        sync(&g, w);
    }
    for w in [&a, &b, &c] {
        let h = w.core.host(ids[7].clone()).unwrap().unwrap().value;
        assert_eq!((h.label.as_str(), h.settings.port), ("renamed", Some(2200)));
        assert!(w.core.host(ids[8].clone()).unwrap().is_none());
        assert_eq!(w.core.host(ids[9].clone()).unwrap().unwrap().value.label, "from c");
    }

    let stored = g.everything("ann").to_string();
    assert!(stored.len() > 100_000);
    for text in ["secret-address", "renamed", "setting", "fontSize", ids[7].as_str()] {
        assert!(!stored.contains(text), "{text} is readable");
    }
    sync(&g, &a);
    let before = a.core.store().revision();
    sync(&g, &a);
    assert_eq!(a.core.store().revision(), before);

    let lost = a.core.key_holders(PERSONAL.into()).unwrap().into_iter().find(|h| h.label == "Mac").unwrap();
    assert!(a.core.revoke_access(PERSONAL.into(), lost.id).unwrap().is_none());
    add(&a, "after the loss");
    sync(&g, &a);
    assert_eq!((sync(&g, &b).state, sync(&g, &c).state), (SyncState::Active, SyncState::Locked));
    assert!(labels(&b).contains(&"after the loss".into()) && !labels(&c).contains(&"after the loss".into()));

    // The user ends the sign-in at Google.
    g.ended.lock().unwrap().push("refresh-ann-1".into());
    let e = device(&g, "ann");
    e.core.sign_out_of_firebase().unwrap();
    assert!(matches!(g.wait(e.core.clone().sync_with_firebase()), Err(CoreError::Login(_))));
    assert!(matches!(g.wait(e.core.clone().resume_firebase("ann".into(), "".into(), "refresh-ann-1".into())), Err(CoreError::Login(_))));
}

#[test]
fn a_vault_can_move_and_can_be_deleted() {
    let Some(g) = Google::start("ann") else { return };
    let (a, b) = (device(&g, "ann"), device(&g, "ann"));
    add(&a, "a");
    add(&b, "b");
    b.core.enable_sync(PERSONAL.into(), "Mac with iCloud".into()).unwrap();
    let key = start(&g, &a, "A").recovery_key.unwrap();
    assert_eq!(start(&g, &b, "B").state, SyncState::Locked);
    b.core.unlock_with_recovery_key(PERSONAL.into(), key, "B".into()).unwrap();
    sync(&g, &b);
    sync(&g, &a);
    assert_eq!((labels(&a), labels(&b)), (vec!["a".into(), "b".into()], vec!["a".into(), "b".into()]));

    b.core.stop_firebase_sync().unwrap();
    add(&a, "meanwhile");
    sync(&g, &a);
    assert_eq!(start(&g, &b, "B").state, SyncState::Active);
    assert_eq!(labels(&b).len(), 3);

    // Recordings are removed outright, and that reaches the others too.
    let many = Snippet { label: "big".into(), script: "x".repeat(300_000), ..Default::default() };
    let ids: Vec<_> = (0..20).map(|_| a.core.save_snippet(PERSONAL.into(), None, many.clone()).unwrap()).collect();
    sync(&g, &a);
    sync(&g, &b);
    assert_eq!(b.core.snippets(None).unwrap().len(), 20);
    a.core.delete(PERSONAL.into(), ids[0].clone(), false).unwrap();
    sync(&g, &a);
    assert_eq!(a.core.store().purge_tombstones(PERSONAL, u64::MAX).unwrap(), 1);
    sync(&g, &a);
    sync(&g, &b);
    assert_eq!(b.core.snippets(None).unwrap().len(), 19);

    g.wait(a.core.clone().erase_firebase()).unwrap();
    assert_eq!(g.everything("ann").as_array().unwrap().iter().filter(|r| r["document"].is_object()).count(), 0);
    assert!(!a.core.firebase_status().unwrap().unwrap().syncs);
    add(&b, "too late");
    assert!(g.wait(b.core.clone().sync_with_firebase()).unwrap_err().to_string().contains("was deleted"));
    assert!(!b.core.firebase_status().unwrap().unwrap().syncs && labels(&b).len() == 4);
    assert_eq!(start(&g, &b, "B").state, SyncState::Active);
    assert_eq!(start(&g, &a, "A").state, SyncState::Active);
}

#[test]
fn the_rules_let_in_nobody_else() {
    let Some(g) = Google::start("ann") else { return };
    let a = device(&g, "ann");
    add(&a, "a");
    start(&g, &a, "A");
    let eve = device(&g, "eve");
    let e = g.wait(eve.core.clone().start_firebase_sync("E".into(), false)).unwrap_err();
    assert!(e.to_string().contains("rules"), "{e}");
    assert!(!eve.core.firebase_status().unwrap().unwrap().syncs);
    let docs = format!("projects/{PROJECT}/databases/(default)/documents");
    let query = json!({ "structuredQuery": { "from": [{ "collectionId": "records" }] } });
    let everywhere = json!({ "structuredQuery": { "from": [{ "collectionId": "records", "allDescendants": true }] } });
    for who in [None, Some("eve")] {
        assert_eq!(g.call(who, &format!("{docs}/users/ann:runQuery"), query.clone()).0, 403);
        assert_eq!(g.call(who, &format!("{docs}:runQuery"), everywhere.clone()).0, 403);
    }
    let write = |who: Option<&str>, path: &str, fields: Value, stamped: bool| {
        let mut w = json!({ "update": { "name": format!("{docs}/{path}"), "fields": fields } });
        if stamped {
            w["updateTransforms"] = json!([{ "fieldPath": "at", "setToServerValue": "REQUEST_TIME" }]);
        }
        g.call(who, &format!("{docs}:commit"), json!({ "writes": [w] })).0
    };
    let data = json!({ "data": { "bytesValue": "AAAA" } });
    // The right account, but this sign-in is not on the list of devices.
    assert_eq!(write(Some("ann"), "users/ann/records/x", data.clone(), true), 403);
    assert_eq!(g.call(Some("ann"), &format!("{docs}/users/ann:runQuery"), query.clone()).0, 403);
    let session = |who: Option<&str>, id: &str, fields: Value, mask: Option<Value>, now: &[&str]| {
        let mut w = json!({ "update": { "name": format!("{docs}/users/ann/sessions/{id}"), "fields": fields } });
        w["updateTransforms"] = now.iter().map(|f| json!({ "fieldPath": f, "setToServerValue": "REQUEST_TIME" })).collect();
        if let Some(m) = mask {
            w["updateMask"] = json!({ "fieldPaths": m });
        }
        g.call(who, &format!("{docs}:commit"), json!({ "writes": [w] })).0
    };
    let hello = json!({ "info": { "bytesValue": "AAAA" } });
    assert_eq!(session(Some("ann"), "1001", hello.clone(), None, &["began", "seen"]), 403);
    assert_eq!(session(Some("ann"), "1000", hello.clone(), None, &["seen"]), 403);
    assert_eq!(session(Some("eve"), "1000", hello.clone(), None, &["began", "seen"]), 403);
    assert_eq!(session(None, "1000", hello.clone(), None, &["began", "seen"]), 403);
    assert_eq!(session(Some("ann"), "1000", hello.clone(), None, &["began", "seen"]), 200);
    assert_eq!(write(Some("ann"), "users/ann/records/x", data.clone(), true), 200);
    assert_eq!(write(Some("ann"), "users/ann/records/x", data.clone(), false), 403);
    assert_eq!(write(Some("ann"), "users/ann/records/x", json!({ "data": { "stringValue": "plain" } }), true), 403);
    assert_eq!(write(Some("ann"), "users/ann/records/x", json!({ "data": { "bytesValue": "AAAA" }, "more": { "booleanValue": true } }), true), 403);
    assert_eq!(write(Some("ann"), "users/ann/other/x", data.clone(), true), 403);
    for who in [None, Some("eve")] {
        assert_eq!(write(who, "users/ann/records/x", data.clone(), true), 403);
        assert_eq!(write(who, "users/eve/records/x", data.clone(), true), 403);
    }
    let listed = g.wait(a.core.clone().firebase_sessions()).unwrap();
    assert_eq!(listed.iter().map(|s| s.is_this_device).collect::<Vec<_>>(), [true, false]);
    g.wait(a.core.clone().end_firebase_sessions(vec!["1000".into()], false)).unwrap();
    assert_eq!(write(Some("ann"), "users/ann/records/x", data.clone(), true), 403);
    assert_eq!(g.call(Some("ann"), &format!("{docs}/users/ann:runQuery"), query.clone()).0, 403);
    assert_eq!(g.call(Some("ann"), &format!("{docs}/users/ann:runQuery"), json!({ "structuredQuery": { "from": [{ "collectionId": "sessions" }] } })).0, 403);
    assert_eq!(session(Some("ann"), "1000", hello.clone(), None, &["began", "seen"]), 403);
    assert_eq!(session(Some("ann"), "1000", hello.clone(), Some(json!(["info"])), &["seen"]), 403);
    assert_eq!(session(Some("ann"), "1000", json!({}), Some(json!(["ended"])), &[]), 403);
    assert_eq!(session(Some("ann"), "1000", json!({ "erased": { "booleanValue": true } }), Some(json!(["erased"])), &[]), 403);
    let delete = json!({ "writes": [{ "delete": format!("{docs}/users/ann/sessions/1000") }] });
    assert_eq!(g.call(Some("ann"), &format!("{docs}:commit"), delete).0, 403);
    let other = listed[0].id.clone();
    assert_eq!(session(Some("ann"), &other, json!({ "by": { "stringValue": "1000" }, "erase": { "booleanValue": true } }), Some(json!(["by", "erase"])), &["ended"]), 403);
    // It may only see that it was ended.
    let own = json!({ "documents": [format!("{docs}/users/ann/sessions/1000")] });
    assert_eq!(g.call(Some("ann"), &format!("{docs}:batchGet"), own).0, 200);
    let others = json!({ "documents": [format!("{docs}/users/ann/sessions/{other}")] });
    assert_eq!(g.call(Some("ann"), &format!("{docs}:batchGet"), others).0, 403);
    assert_eq!(sync(&g, &a).state, SyncState::Active);
    let refused = g.wait(eve.core.clone().sign_in_to_firebase("stranger".into())).unwrap_err();
    assert!(refused.to_string().contains("did not accept"));
}

#[test]
fn many_people_share_a_project() {
    let Some(g) = Google::start_for_everyone() else { return };
    let (ann, ann2, eve) = (device(&g, "ann"), device(&g, "ann"), device(&g, "eve"));
    add(&ann, "ann's");
    add(&eve, "eve's");
    let key = start(&g, &ann, "A").recovery_key.unwrap();
    assert!(start(&g, &eve, "E").recovery_key.is_some());
    start(&g, &ann2, "A2");
    ann2.core.unlock_with_recovery_key(PERSONAL.into(), key, "A2".into()).unwrap();
    for w in [&ann2, &ann, &eve, &ann2] {
        sync(&g, w);
    }
    assert_eq!((labels(&ann), labels(&ann2), labels(&eve)), (vec!["ann's".to_owned()], vec!["ann's".to_owned()], vec!["eve's".to_owned()]));

    let docs = format!("projects/{PROJECT}/databases/(default)/documents");
    let query = |of: &str, all: bool| json!({ "structuredQuery": { "from": [{ "collectionId": of, "allDescendants": all }] } });
    let now = |f: &str| json!({ "fieldPath": f, "setToServerValue": "REQUEST_TIME" });
    let commit = |who: Option<&str>, write: Value| g.call(who, &format!("{docs}:commit"), json!({ "writes": [write] })).0;
    let hello = |of: &str| json!({ "update": { "name": format!("{docs}/users/{of}/sessions/1000"), "fields": { "info": { "bytesValue": "AAAA" } } }, "updateTransforms": [now("began"), now("seen")] });
    // Eve talks to the database without the app, properly signed in to an account of her own.
    assert_eq!(commit(Some("eve"), hello("eve")), 200);
    assert_eq!(g.call(Some("eve"), &format!("{docs}/users/eve:runQuery"), query("records", false)).0, 200);
    let ring = format!("{docs}/users/ann/records/keyring");
    let session = g.wait(ann.core.clone().firebase_sessions()).unwrap()[0].id.clone();
    for who in [None, Some("eve")] {
        for of in ["records", "sessions"] {
            assert_eq!(g.call(who, &format!("{docs}/users/ann:runQuery"), query(of, false)).0, 403);
            assert_eq!(g.call(who, &format!("{docs}:runQuery"), query(of, true)).0, 403);
        }
        assert_eq!(g.call(who, &format!("{docs}:runQuery"), query("users", false)).0, 403);
        assert_eq!(g.call(who, &format!("{docs}:batchGet"), json!({ "documents": [ring] })).0, 403);
        assert_eq!(commit(who, json!({ "update": { "name": ring, "fields": { "data": { "bytesValue": "AAAA" } } }, "updateTransforms": [now("at")] })), 403);
        assert_eq!(commit(who, json!({ "delete": ring })), 403);
        assert_eq!(commit(who, hello("ann")), 403);
        assert_eq!(commit(who, json!({ "delete": format!("{docs}/users/ann/sessions/{session}") })), 403);
        assert_eq!(commit(who, json!({ "update": { "name": format!("{docs}/anything/x"), "fields": {} } })), 403);
    }
    assert_eq!(commit(Some("eve"), json!({ "update": { "name": format!("{docs}/users/eve/other/x"), "fields": {} } })), 403);
    // While there is a vault, nobody leaves the list, not even its owner.
    assert_eq!(commit(Some("eve"), json!({ "delete": format!("{docs}/users/eve/sessions/1000") })), 403);

    g.wait(ann.core.clone().delete_firebase_account()).unwrap();
    let left = |who: &str, of: &str| {
        let all = g.call(Some("owner"), &format!("{docs}/users/{who}:runQuery"), query(of, false)).1;
        all.as_array().unwrap().iter().filter(|r| r["document"].is_object()).count()
    };
    assert_eq!((left("ann", "records"), left("ann", "sessions")), (0, 0));
    assert!(left("eve", "records") > 1 && left("eve", "sessions") == 2);
    assert_eq!((ann.core.firebase_status().unwrap().unwrap().uid, labels(&ann)), (String::new(), vec!["ann's".to_owned()]));
    let e = g.wait(ann2.core.clone().sync_with_firebase()).unwrap_err();
    assert!(e.to_string().contains("was deleted"), "{e}");
    assert_eq!((ann2.core.firebase_status().unwrap().unwrap().uid, labels(&ann2)), (String::new(), vec!["ann's".to_owned()]));
    assert_eq!((left("ann", "records"), left("ann", "sessions")), (0, 0));
    assert_eq!(sync(&g, &eve).state, SyncState::Active);
}

#[test]
fn a_quiet_device_misses_nothing() {
    let Some(g) = Google::start("ann") else { return };
    let (a, b) = (device(&g, "ann"), device(&g, "ann"));
    let key = start(&g, &a, "A").recovery_key.unwrap();
    start(&g, &b, "B");
    b.core.unlock_with_recovery_key(PERSONAL.into(), key, "B".into()).unwrap();
    let ids: Vec<_> = (0..150).map(|i| add(&a, &format!("h{i:03}"))).collect();
    for w in [&b, &a, &b] {
        sync(&g, w);
    }
    for round in 0..3 {
        // The second of these no longer looks back.
        for _ in 0..2 {
            b.core.forget_firebase_timers();
            sync(&g, &b);
        }
        change(&a, &ids[round], json!({ "label": format!("round {round}") }));
        sync(&g, &a);
        sync(&g, &b);
        assert_eq!(b.core.host(ids[round].clone()).unwrap().unwrap().value.label, format!("round {round}"));
    }
    assert_eq!(labels(&a), labels(&b));
}

#[test]
fn devices_are_listed_and_signed_out() {
    let Some(g) = Google::start("ann") else { return };
    let named = |label: &str| {
        let w = device(&g, "ann");
        w.core.describe_device(DeviceInfo { label: label.into(), system: "TestOS 1".into(), app: "1.0".into() });
        w
    };
    let sessions = |w: &World| g.wait(w.core.clone().firebase_sessions()).unwrap();
    let end = |w: &World, s: &FirebaseSession, erase: bool| g.wait(w.core.clone().end_firebase_sessions(vec![s.id.clone()], erase)).unwrap();
    let find = |w: &World, label: &str| sessions(w).into_iter().find(|s| s.about.label == label).unwrap();

    let a = named("Mac");
    add(&a, "a");
    let key = start(&g, &a, "Mac").recovery_key.unwrap();
    assert_eq!(sync(&g, &a).arrivals, vec![]);
    let (b, c) = (named("iPad"), named("Browser"));
    for (w, name) in [(&b, "iPad"), (&c, "Browser")] {
        start(&g, w, name);
    }
    b.core.unlock_with_recovery_key(PERSONAL.into(), key.clone(), "iPad".into()).unwrap();
    sync(&g, &b);

    a.core.forget_firebase_timers();
    let mut new: Vec<_> = sync(&g, &a).arrivals.into_iter().map(|s| (s.about.label, s.opens_vault)).collect();
    new.sort();
    assert_eq!(new, [("Browser".to_owned(), false), ("iPad".to_owned(), true)]);
    a.core.forget_firebase_timers();
    assert_eq!(sync(&g, &a).arrivals, vec![]);
    let all = sessions(&a);
    assert_eq!((all.len(), all[0].is_this_device, all[0].about.label.as_str()), (3, true, "Mac"));
    assert!(all.iter().all(|s| s.ended.is_none() && s.seen >= s.began && support::now() as i64 - s.began < 60));

    assert!(end(&a, &find(&a, "iPad"), false).is_none());
    add(&a, "later");
    sync(&g, &a);
    let e = g.wait(b.core.clone().sync_with_firebase()).unwrap_err();
    assert!(matches!(&e, CoreError::Login(t) if t.contains("signed this one out") && !t.contains("erased")), "{e}");
    let status = b.core.firebase_status().unwrap().unwrap();
    assert_eq!((status.uid.as_str(), status.syncs, labels(&b)), ("", false, vec!["a".to_owned()]));
    let past = find(&a, "iPad");
    assert_eq!((past.ended_by.as_deref(), past.ended.is_some(), past.opens_vault, past.erase), (Some("Mac"), true, false, false));
    g.wait(b.core.clone().sign_in_to_firebase("ann".into())).unwrap();
    assert_eq!(start(&g, &b, "iPad").state, SyncState::Locked);
    assert!(!labels(&b).contains(&"later".into()));
    b.core.unlock_with_recovery_key(PERSONAL.into(), key, "iPad".into()).unwrap();
    sync(&g, &b);
    assert!(labels(&b).contains(&"later".into()));

    let ipad = sessions(&a).into_iter().find(|s| s.about.label == "iPad" && s.ended.is_none()).unwrap();
    end(&a, &ipad, true);
    let e = g.wait(b.core.clone().sync_with_firebase()).unwrap_err();
    assert!(e.to_string().contains("erased"), "{e}");
    assert_eq!((labels(&b), b.core.vaults().unwrap().len()), (vec![], 1));
    let gone = sessions(&a).into_iter().find(|s| s.id == ipad.id).unwrap();
    assert!(gone.erase && gone.erased);
    add(&b, "usable again");
    assert_eq!(labels(&b), ["usable again"]);

    add(&c, "own");
    let browser = find(&a, "Browser");
    assert_eq!(sessions(&c).len(), sessions(&a).len());
    end(&a, &browser, true);
    assert!(g.wait(c.core.clone().firebase_sessions()).unwrap_err().to_string().contains("erased"));
    assert_eq!(labels(&c), Vec::<String>::new());

    g.wait(a.core.clone().sign_in_to_firebase("ann".into())).unwrap();
    sync(&g, &a);
    let macs: Vec<_> = sessions(&a).into_iter().filter(|s| s.about.label == "Mac").collect();
    assert_eq!(macs.iter().map(|s| (s.is_this_device, s.ended.is_some())).collect::<Vec<_>>(), [(true, false), (false, true)]);
    let mine = macs[0].id.clone();
    g.wait(a.core.clone().leave_firebase()).unwrap();
    assert!(labels(&a).contains(&"later".into()));
    g.wait(b.core.clone().sign_in_to_firebase("ann".into())).unwrap();
    start(&g, &b, "iPad");
    let left = sessions(&b).into_iter().find(|s| s.id == mine).unwrap();
    assert!(left.ended.is_some() && left.ended_by.is_none());
}
