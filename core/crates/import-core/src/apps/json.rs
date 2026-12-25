use super::{json_of, list, owned, port, protocol, secrets, text, App, New, Reader};
use crate::export::{LISTS, MARK, OLD_MARK};
use crate::{decode, Entry};
use serde_json::Value;
use std::collections::HashMap;
use vault_model::{PortRule, Protocol, ProxyKind, RuleKind};

pub(super) fn kind(v: &Value) -> Option<App> {
    let first = v.as_array().and_then(|l| l.iter().find(|e| e.is_object()));
    let any = |list: &[Value], key: &str| list.iter().any(|e| e.get(key).is_some());
    Some(match v {
        _ if v["format"] == MARK || v["format"] == OLD_MARK => App::Keymoor,
        _ if any(list(v, "hosts"), "ip") => App::Termix,
        _ if v.get("bookmarks").is_some_and(Value::is_array) => App::Electerm,
        _ if v.get("conection_type").is_some() => App::FinalShell,
        _ if v["folder"].get("items").is_some() => App::Muon,
        _ if v.get("Profiles").is_some_and(Value::is_array) => App::ITerm,
        _ if v["profiles"].get("list").is_some() || any(list(v, "profiles"), "guid") => App::WindowsTerminal,
        _ if any(list(v, "Objects"), "Type") => App::RoyalTs,
        _ if first.is_some_and(|f| f.get("session.protocol").is_some()) => App::WindTerm,
        _ if first.is_some_and(|f| f.get("host").is_some() && (f.get("title").is_some() || f.get("authType").is_some())) => App::Electerm,
        _ => return None,
    })
}

/// Our own file. Its entries get new ids, because deleted ones may never come back under the old.
pub(crate) fn own(r: &mut Reader, v: &Value) {
    fn take<T: serde::de::DeserializeOwned>(r: &mut Reader, v: &Value, name: &str, into: fn(&mut crate::Import) -> &mut Vec<Entry<T>>) {
        let mut broken = 0;
        for e in list(v, name) {
            match (text(e, "id"), serde_json::from_value(e.clone())) {
                (Some(id), Ok(value)) => into(&mut r.out).push(Entry { id: id.into(), value }),
                _ => broken += 1,
            }
        }
        if broken > 0 {
            r.warn(format!("{broken} of the {} could not be read.", name.replace('_', " ")));
        }
    }
    let [groups, hosts, keys, identities, folders, snippets, rules, known] = LISTS.map(|(n, _)| n);
    take(r, v, groups, |i| &mut i.groups);
    take(r, v, hosts, |i| &mut i.hosts);
    take(r, v, keys, |i| &mut i.keys);
    take(r, v, identities, |i| &mut i.identities);
    take(r, v, folders, |i| &mut i.snippet_folders);
    take(r, v, snippets, |i| &mut i.snippets);
    take(r, v, rules, |i| &mut i.rules);
    take(r, v, known, |i| &mut i.known_hosts);
    r.out.renew();
    if v["version"].as_u64() > Some(1) {
        r.warn("This file comes from a newer version of this app. Something may be missing.");
    }
}

pub(crate) fn termix(r: &mut Reader, v: &Value) {
    let mut ids = HashMap::new();
    let mut jumps = vec![];
    for (n, h) in list(v, "hosts").iter().enumerate() {
        let kind = text(h, "connectionType").unwrap_or("ssh");
        let (Some(p), Some(address)) = (protocol(kind), owned(h, "ip")) else {
            r.skip(kind);
            continue;
        };
        let path: Vec<_> = text(h, "folder").filter(|f| *f != "Default").unwrap_or("").split(" / ").collect();
        let label = owned(h, "name").unwrap_or_default();
        let key = text(h, "key").and_then(|k| r.key_text(if label.is_empty() { &address } else { &label }, k, text(h, "keyPassword")));
        let new = New {
            label,
            address,
            protocol: p,
            port: port(h, "port"),
            user: owned(h, "username"),
            password: owned(h, "password"),
            key,
            group: r.group(&path),
            tags: list(h, "tags").iter().filter_map(|t| t.as_str().map(Into::into)).collect(),
            notes: owned(h, "notes").unwrap_or_default(),
        };
        let id = r.add(new);
        if h["useSocks5"] == true {
            let s = r.settings(&id);
            (s.proxy_kind, s.proxy_host, s.proxy_port) = (Some(ProxyKind::Socks5), owned(h, "socks5Host"), port(h, "socks5Port"));
            (s.proxy_username, s.proxy_password) = (owned(h, "socks5Username"), owned(h, "socks5Password"));
        }
        let number = h["exportId"].as_u64().or(h["id"].as_u64()).unwrap_or(n as u64 + 1);
        ids.insert(number, id.clone());
        let hops: Vec<_> = list(h, "jumpHosts").iter().filter_map(|j| j["hostId"].as_u64()).collect();
        jumps.push((id, hops));
    }
    for (id, hops) in jumps {
        let hops: Vec<_> = hops.iter().filter_map(|h| ids.get(h).cloned()).filter(|h| *h != id).collect();
        if !hops.is_empty() {
            r.settings(&id).jump_host_ids = Some(hops);
        }
    }
}

pub(crate) fn electerm(r: &mut Reader, v: &Value) {
    let groups = list(v, "bookmarkGroups");
    let title = |g: &Value| text(g, "title").unwrap_or_default().to_owned();
    // A group lists what is in it.
    let holder = |id: &str, field: &str| groups.iter().find(|g| list(g, field).iter().any(|i| i == id));
    let path = |id: &str| {
        let mut path = vec![];
        let mut at = holder(id, "bookmarkIds");
        while let Some(g) = at.filter(|g| g["id"] != "default" && path.len() < 32) {
            path.insert(0, title(g));
            at = text(g, "id").and_then(|id| holder(id, "bookmarkGroupIds"));
        }
        path
    };
    let login = |r: &mut Reader, b: &Value, label: &str| {
        let hidden = b["passwordEncrypted"] == true && text(b, "password").is_some();
        let password = if hidden { r.open(None) } else { owned(b, "password") };
        let phrase = text(b, "passphrase");
        let key = text(b, "privateKey").and_then(|k| r.key_text(label, k, phrase)).or_else(|| text(b, "privateKeyPath").and_then(|k| r.key_file(k, phrase)));
        New { address: owned(b, "host").unwrap_or_default(), port: port(b, "port"), user: owned(b, "username"), password, key, ..Default::default() }
    };
    for b in v.as_array().map_or(list(v, "bookmarks"), |l| l) {
        let kind = text(b, "type").unwrap_or("ssh");
        let (Some(p), Some(address)) = (protocol(kind), text(b, "host")) else {
            r.skip(kind);
            continue;
        };
        let label = text(b, "title").unwrap_or(address);
        let path = text(b, "id").map(path).unwrap_or_default();
        let group = r.group(&path.iter().map(String::as_str).collect::<Vec<_>>());
        let new = New { label: label.into(), protocol: p, group, notes: owned(b, "description").unwrap_or_default(), ..login(r, b, label) };
        let id = r.add(new);
        let scripts: Vec<_> = list(b, "runScripts").iter().filter_map(|s| text(s, "script")).collect();
        let s = r.settings(&id);
        s.startup_command = (!scripts.is_empty()).then(|| scripts.join("\n"));
        s.sftp_path = owned(b, "startDirectory");
        if let Some((kind, rest)) = text(b, "proxy").and_then(|p| p.split_once("://")) {
            let (user, host, port) = crate::parse_address(rest.trim_end_matches('/'));
            let (user, password) = user.map_or((None, None), |u| match u.split_once(':') {
                Some((u, p)) => (Some(u.to_owned()), Some(p.to_owned())),
                None => (Some(u), None),
            });
            s.proxy_kind = Some(if kind.starts_with("http") { ProxyKind::Http } else { ProxyKind::Socks5 });
            (s.proxy_host, s.proxy_port, s.proxy_username, s.proxy_password) = (Some(host), port, user, password);
        }
        if b["hasHopping"] != false {
            let hops: Vec<_> = list(b, "connectionHoppings").iter().filter(|h| text(h, "host").is_some()).collect();
            let ids: Vec<_> = hops.into_iter().map(|h| { let n = login(r, h, text(h, "host").unwrap_or_default()); r.hop(n) }).collect();
            if !ids.is_empty() {
                r.settings(&id).jump_host_ids = Some(ids);
            }
        }
        for t in list(b, "sshTunnels") {
            let (local, remote) = (|k| (owned(t, "sshTunnelLocalHost"), port(t, k)), |k| (owned(t, "sshTunnelRemoteHost"), port(t, k)));
            let (local, remote) = (local("sshTunnelLocalPort"), remote("sshTunnelRemotePort"));
            let (kind, bind, target) = match text(t, "sshTunnel") {
                Some("forwardLocalToRemote") => (RuleKind::Local, local, remote),
                Some("forwardRemoteToLocal") => (RuleKind::Remote, remote, local),
                Some("dynamicForward") => (RuleKind::Dynamic, local, (None, None)),
                _ => continue,
            };
            let Some(bind_port) = bind.1 else { continue };
            let rule = PortRule {
                label: owned(t, "name").unwrap_or_default(),
                kind,
                bind_port,
                bind_address: bind.0.unwrap_or_default(),
                target_host: target.0.unwrap_or_else(|| if kind == RuleKind::Dynamic { String::new() } else { "127.0.0.1".into() }),
                target_port: target.1.unwrap_or_default(),
                auto_start: true,
                ..Default::default()
            };
            r.rule(&id, rule);
        }
    }
}

pub(crate) fn windterm(r: &mut Reader, v: &Value) {
    for s in v.as_array().into_iter().flatten() {
        let kind = text(s, "session.protocol").unwrap_or_default();
        let (Some(p), Some(target)) = (protocol(kind), text(s, "session.target")) else {
            r.skip(kind);
            continue;
        };
        let (user, address, in_target) = crate::parse_address(target);
        let path: Vec<_> = text(s, "session.group").unwrap_or("").split('>').collect();
        let key = text(s, "ssh.identityFilePath").and_then(|k| r.key_file(k, None));
        if text(s, "session.autoLogin").is_some() {
            r.open(None);
        }
        let new = New {
            label: owned(s, "session.label").unwrap_or_default(),
            address,
            protocol: p,
            port: port(s, "session.port").or(in_target),
            user,
            key,
            group: r.group(&path),
            notes: owned(s, "session.description").unwrap_or_default(),
            ..Default::default()
        };
        r.add(new);
    }
}

pub(crate) fn muon(r: &mut Reader, v: &Value) {
    fn folder(r: &mut Reader, f: &Value, path: &[&str]) {
        for s in list(f, "items") {
            let Some(address) = owned(s, "host") else { continue };
            let key = text(s, "privateKeyFile").and_then(|k| r.key_file(k, None));
            let group = r.group(path);
            let id = r.add(New { label: owned(s, "name").unwrap_or_default(), address, port: port(s, "port"), user: owned(s, "user"), password: owned(s, "password"), key, group, ..Default::default() });
            let o = r.settings(&id);
            o.sftp_path = owned(s, "remoteFolder");
            if let (Some(kind @ (1 | 2)), Some(host)) = (s["proxyType"].as_u64(), owned(s, "proxyHost")) {
                o.proxy_kind = Some(if kind == 1 { ProxyKind::Http } else { ProxyKind::Socks5 });
                (o.proxy_host, o.proxy_port, o.proxy_username, o.proxy_password) = (Some(host), port(s, "proxyPort"), owned(s, "proxyUser"), owned(s, "proxyPassword"));
            }
            if s["useJumpHosts"] == true {
                let mut hops = vec![];
                for h in list(s, "jumpHosts") {
                    let Some(address) = owned(h, "host") else { continue };
                    let key = text(h, "keypath").and_then(|k| r.key_file(k, None));
                    hops.push(r.hop(New { address, port: port(h, "port"), user: owned(h, "user"), password: owned(h, "password"), key, ..Default::default() }));
                }
                r.settings(&id).jump_host_ids = Some(hops).filter(|h| !h.is_empty());
            }
            for f in list(s, "portForwardingRules") {
                let Some((bind_port, target_port)) = port(f, "sourcePort").zip(port(f, "targetPort")) else { continue };
                let kind = if text(f, "type") == Some("Remote") { RuleKind::Remote } else { RuleKind::Local };
                r.rule(&id, PortRule { kind, bind_port, target_port, bind_address: owned(f, "bindHost").unwrap_or_default(), target_host: owned(f, "host").unwrap_or_default(), auto_start: true, ..Default::default() });
            }
        }
        for f in list(f, "folders") {
            folder(r, f, &[path, &[text(f, "name").unwrap_or_default()]].concat());
        }
    }
    folder(r, &v["folder"], &[]);
    r.warn("Muon keeps passwords in a file of its own, which was not read.");
}

pub(crate) fn finalshell(r: &mut Reader, s: &Value) {
    if s["delete_time"].as_i64().is_some_and(|t| t != 0) {
        return;
    }
    let (Some(address), true) = (owned(s, "host"), s["conection_type"].as_u64().unwrap_or(100) == 100) else {
        return r.skip("RDP");
    };
    let mut path = vec![];
    let folders: Vec<Value> = r.files.iter().filter(|(n, _)| super::last(n) == "folder.json").filter_map(|(_, d)| json_of(&decode(d))).collect();
    let mut at = text(s, "parent_id");
    while let Some(f) = at.and_then(|id| folders.iter().find(|f| f["id"] == id)).filter(|_| path.len() < 32) {
        path.insert(0, text(f, "name").unwrap_or_default());
        at = text(f, "parent_id");
    }
    let password = text(s, "password").and_then(|p| r.open(secrets::finalshell(p)));
    let group = r.group(&path);
    r.add(New { label: owned(s, "name").unwrap_or_default(), address, port: port(s, "port"), user: owned(s, "user_name"), password, group, notes: owned(s, "description").unwrap_or_default(), ..Default::default() });
    if text(s, "secret_key_id").is_some() {
        r.warn("FinalShell keeps its keys elsewhere. Add them under Keys.");
    }
}

/// iTerm2 and Windows Terminal only know commands, some of which are `ssh`.
pub(crate) fn terminals(r: &mut Reader, v: &Value) {
    for p in list(v, "Profiles") {
        let group = list(p, "Tags").first().and_then(Value::as_str).map(|t| t.split('/').collect::<Vec<_>>());
        let group = group.and_then(|g| r.group(&g));
        let line = text(p, "Command").unwrap_or_default();
        let line = if text(p, "Custom Command") == Some("SSH") { format!("ssh {}", line.trim_start_matches("ssh ")) } else { line.into() };
        r.command(text(p, "Name").unwrap_or_default(), &line, group);
    }
    for p in v["profiles"].get("list").and_then(Value::as_array).map_or(list(v, "profiles"), |l| l) {
        r.command(text(p, "name").unwrap_or_default(), text(p, "commandline").unwrap_or_default(), None);
    }
    if r.out.hosts.is_empty() {
        r.warn("No profile in this file runs ssh.");
    }
}

/// The JSON that Royal TS documents. Its own documents are XML.
pub(crate) fn royal(r: &mut Reader, v: &Value) {
    fn all<'v>(v: &'v Value, out: &mut Vec<&'v Value>) {
        for o in list(v, "Objects") {
            out.push(o);
            all(o, out);
        }
    }
    let mut known = vec![];
    all(v, &mut known);
    fn folder(r: &mut Reader, v: &Value, path: &[&str], known: &[&Value]) {
        for o in list(v, "Objects") {
            let kind = text(o, "Type").unwrap_or_default();
            let name = text(o, "Name").unwrap_or_default();
            if kind == "Folder" {
                folder(r, o, &[path, &[name]].concat(), known);
                continue;
            }
            if kind == "Credential" {
                continue;
            }
            let sort = text(o, "TerminalConnectionType").or(text(o, "FileTransferConnectionType")).unwrap_or(kind);
            let (Some(p), Some(address)) = (protocol(sort), owned(o, "ComputerName")) else {
                r.skip(sort);
                continue;
            };
            let login = known.iter().find(|c| ["CredentialID", "CredentialName"].iter().zip(["ID", "Name"]).any(|(a, b)| text(c, "Type") == Some("Credential") && text(o, a).is_some() && text(o, a) == text(c, b)));
            let get = |k: &str| owned(o, k).or_else(|| owned(login?, k));
            let key = get("KeyFilePath").and_then(|k| r.key_file(&k, get("KeyFilePassphrase").as_deref()));
            let mut inside = path.to_vec();
            inside.extend(text(o, "Path").unwrap_or("").split('/'));
            let group = r.group(&inside);
            r.add(New { label: name.into(), address, protocol: p, port: port(o, "Port"), user: get("Username"), password: get("Password"), key, group, notes: owned(o, "Description").unwrap_or_default(), ..Default::default() });
        }
    }
    folder(r, v, &[], &known);
}

pub(crate) fn is_ssh(p: Protocol) -> bool {
    matches!(p, Protocol::Ssh | Protocol::Mosh)
}
