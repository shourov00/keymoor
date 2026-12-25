//! The database in `tests/termius` holds made-up servers. Chromium 1255 of Playwright wrote it, with
//! fields sealed by Termius's own library and a key of 32 sevens.

use base64::{engine::general_purpose::STANDARD, Engine};
use import_core::{termius, Entry, Import, ImportError};
use std::path::Path;
use vault_model::{Host, Protocol, ProxyKind, RuleKind};

fn folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/termius")
}
fn import() -> Import {
    termius(&folder(), &STANDARD.encode([7; 32])).unwrap()
}
fn host<'a>(i: &'a Import, address: &str) -> &'a Entry<Host> {
    i.hosts.iter().find(|h| h.value.address == address).unwrap()
}

#[test]
fn takes_over_hosts_and_groups() {
    let i = import();
    let labels: Vec<_> = i.hosts.iter().map(|h| h.value.label.as_str()).collect();
    assert_eq!(labels, ["web", "bastion", "192.0.2.7", "renamed", "team"]);
    let groups: Vec<_> = i.groups.iter().map(|g| g.value.label.as_str()).collect();
    assert_eq!(groups, ["Work", "Web"]);
    assert_eq!(i.groups[1].value.parent_id.as_ref(), Some(&i.groups[0].id));
    let group = &i.groups[1].value.settings;
    assert_eq!((group.port, group.username.as_deref(), group.password.as_deref()), (Some(2200), Some("root"), Some("grüße")));

    let web = &host(&i, "web.example.com").value;
    assert_eq!(web.group_id.as_ref(), Some(&i.groups[1].id));
    assert_eq!((web.tags.as_slice(), web.icon.as_deref()), (["prod".to_owned(), "eu".to_owned()].as_slice(), Some("ubuntu")));
    let s = &web.settings;
    assert_eq!((s.port, s.protocol, s.mosh_command.as_deref()), (Some(2222), Some(Protocol::Mosh), Some("mosh-server new -s")));
    assert_eq!((s.agent_forwarding, s.charset.as_deref()), (Some(true), Some("ISO-8859-1")));
    let mut env: Vec<_> = s.env.iter().flatten().map(|e| (e.name.as_str(), e.value.as_str())).collect();
    env.sort();
    assert_eq!(env, [("A", "b c"), ("LANG", "C")]);
    assert_eq!(s.jump_host_ids, Some(vec![host(&i, "bastion.example.com").id.clone(), host(&i, "new.example.com").id.clone()]));
    assert_eq!((s.proxy_kind, s.proxy_host.as_deref(), s.proxy_port), (Some(ProxyKind::Socks5), Some("proxy.example.com"), Some(1081)));
    assert_eq!((s.proxy_username.as_deref(), s.proxy_password.as_deref()), (Some("proxy"), Some("proxy pass")));

    let t = &host(&i, "192.0.2.7").value.settings;
    assert_eq!((t.protocol, t.telnet_port), (Some(Protocol::Telnet), Some(2323)));
    assert_eq!((t.telnet_username.as_deref(), t.telnet_password.as_deref()), (Some("admin"), Some("telnet!")));
    assert_eq!(host(&i, "team.example.com").value.settings.username.as_deref(), Some("shared"));
}

#[test]
fn takes_over_logins_and_keys() {
    let i = import();
    let [main, locked] = i.keys.as_slice() else { panic!("{} keys", i.keys.len()) };
    for k in [main, locked] {
        assert_eq!(k.value.algorithm, "ssh-ed25519");
        assert!(k.value.public_key.starts_with("ssh-ed25519 ") && k.value.private_key.as_ref().unwrap().starts_with("-----BEGIN"));
    }
    assert!(main.value.certificate.as_ref().unwrap().starts_with("ssh-ed25519-cert-v01@openssh.com "));
    assert_eq!((main.value.passphrase.as_deref(), locked.value.passphrase.as_deref()), (None, Some("open sesame")));

    let [deploy] = i.identities.as_slice() else { panic!("{} identities", i.identities.len()) };
    let d = &deploy.value;
    assert_eq!((d.label.as_str(), d.username.as_str(), d.password.as_deref(), d.key_id.as_ref()), ("Deploy", "deploy", Some("p@ss"), Some(&main.id)));
    let web = &host(&i, "web.example.com").value.settings;
    assert_eq!((web.identity_id.as_ref(), web.username.as_ref()), (Some(&deploy.id), None));
    let bastion = &host(&i, "bastion.example.com").value.settings;
    assert_eq!((bastion.username.as_deref(), bastion.key_id.as_ref(), bastion.identity_id.as_ref()), (Some("root"), Some(&locked.id), None));
}

#[test]
fn takes_over_snippets_rules_and_known_hosts() {
    let i = import();
    let [uptime, long] = i.snippets.as_slice() else { panic!("{} snippets", i.snippets.len()) };
    assert_eq!((uptime.value.label.as_str(), uptime.value.script.as_str()), ("Uptime", "uptime\nwho"));
    assert_eq!(long.value.script, "echo long\n".repeat(3000));
    assert_eq!((i.snippet_folders[0].value.label.as_str(), uptime.value.folder_id.as_ref()), ("Ops", Some(&i.snippet_folders[0].id)));
    let (web, bastion) = (host(&i, "web.example.com"), host(&i, "bastion.example.com"));
    assert_eq!(uptime.value.target_host_ids, [web.id.clone(), bastion.id.clone()]);
    assert_eq!(web.value.settings.startup_snippet_id.as_ref(), Some(&uptime.id));

    let rules: Vec<_> = i.rules.iter().map(|r| (r.value.label.as_str(), r.value.kind, &r.value.host_id, r.value.bind_port, r.value.target_host.as_str(), r.value.target_port)).collect();
    assert_eq!(rules, [
        ("Database", RuleKind::Local, &web.id, 5433, "db.internal", 5432),
        ("1080", RuleKind::Dynamic, &bastion.id, 1080, "", 0),
        ("9000 → localhost:3000", RuleKind::Remote, &bastion.id, 9000, "localhost", 3000),
    ]);
    assert_eq!(i.known_hosts[0].value.address, "[web.example.com]:2222");
    assert_eq!(i.warnings.len(), 5, "{:#?}", i.warnings);
}

#[test]
fn importing_twice_adds_nothing() {
    let first = import();
    let mut again = import();
    assert_eq!(again.skip_existing(&first), 5);
    assert!(again.into_items().is_empty());

    let mut later = import();
    let mut some = first.clone();
    some.hosts.retain(|h| h.value.label != "web");
    some.snippets.clear();
    assert_eq!(later.skip_existing(&some), 4);
    let web = &later.hosts[0].value;
    assert_eq!(web.settings.identity_id.as_ref(), Some(&first.identities[0].id));
    assert_eq!(web.settings.jump_host_ids, first.hosts[0].value.settings.jump_host_ids);
    assert_eq!(web.group_id.as_ref(), Some(&first.groups[1].id));
    assert_eq!((later.hosts.len(), later.snippets.len(), later.rules.len(), later.groups.len(), later.keys.len()), (1, 2, 1, 0, 0));
}

#[test]
fn says_what_is_wrong() {
    assert!(matches!(termius(&folder(), &STANDARD.encode([8; 32])), Err(ImportError::Key)));
    assert!(matches!(termius(&folder(), "short"), Err(ImportError::Key)));
    assert!(matches!(termius(tempfile::tempdir().unwrap().path(), &STANDARD.encode([7; 32])), Err(ImportError::Read(_))));
}
