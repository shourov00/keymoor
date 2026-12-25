use super::{folders, last, list, owned, port, protocol, secrets, text, yaml_of, New, Reader};
use crate::managers::{percent, sections};
use crate::{decode, parse_address, ImportError};
use serde_json::Value;
use std::collections::HashMap;
use vault_model::{PortRule, Protocol, ProxyKind, RuleKind};

type Values<'a> = Vec<(&'a str, &'a str)>;
fn value<'a>(all: &Values<'a>, key: &str) -> Option<&'a str> {
    all.iter().find(|(k, _)| *k == key).map(|(_, v)| *v).filter(|v| !v.is_empty())
}
fn proxy(r: &mut Reader, id: &str, kind: ProxyKind, host: Option<String>, port: Option<u16>, user: Option<String>, password: Option<String>) {
    if host.is_some() {
        let s = r.settings(id);
        (s.proxy_kind, s.proxy_host, s.proxy_port, s.proxy_username, s.proxy_password) = (Some(kind), host, port, user, password);
    }
}

pub(crate) fn winscp(r: &mut Reader, text: &str) {
    // Texts that are not plain ASCII start with a mark.
    let plain = |t: &str| percent(t.trim_start_matches("%EF%BB%BF")).trim_start_matches('\u{feff}').to_owned();
    for (section, values) in sections(text) {
        let Some(name) = section.strip_prefix(r"Sessions\").filter(|n| *n != "Default%20Settings") else { continue };
        let get = |k: &str| value(&values, k).map(plain);
        let (Some(address), None) = (get("HostName"), get("IsWorkspace").filter(|w| w == "1")) else { continue };
        if !matches!(get("FSProtocol").as_deref(), None | Some("0" | "1" | "2")) {
            r.skip("FTP");
            continue;
        }
        let user = get("UserName");
        let secret = |r: &mut Reader, open: &str, hidden: &str, known: String| get(open).or_else(|| get(hidden).and_then(|p| r.open(secrets::winscp(&p, &known))));
        let name = plain(name);
        let mut path: Vec<_> = name.split('/').collect();
        let label = path.pop().unwrap_or_default();
        let new = New {
            label: label.into(),
            port: get("PortNumber").and_then(|p| p.parse().ok()),
            password: secret(r, "PasswordPlain", "Password", user.clone().unwrap_or_default() + &address),
            key: get("PublicKeyFile").and_then(|k| r.key_file(&k, None)),
            group: r.group(&path),
            notes: get("Note").unwrap_or_default(),
            address,
            user,
            ..Default::default()
        };
        let id = r.add(new);
        r.settings(&id).sftp_path = get("RemoteDirectory");
        r.settings(&id).agent_forwarding = get("AgentFwd").map(|a| a == "1");
        if let (Some("1"), Some(address)) = (get("Tunnel").as_deref(), get("TunnelHostName")) {
            let user = get("TunnelUserName");
            let password = secret(r, "TunnelPasswordPlain", "TunnelPassword", user.clone().unwrap_or_default() + &address);
            let key = get("TunnelPublicKeyFile").and_then(|k| r.key_file(&k, None));
            let hop = r.hop(New { address, port: get("TunnelPortNumber").and_then(|p| p.parse().ok()), user, password, key, ..Default::default() });
            r.settings(&id).jump_host_ids = Some(vec![hop]);
        }
        let kind = match get("ProxyMethod").as_deref() {
            Some("2") => ProxyKind::Socks5,
            Some("3") => ProxyKind::Http,
            None | Some("0") => continue,
            Some(_) => {
                r.warn(format!("{label}: its proxy type is not supported."));
                continue;
            }
        };
        let (host, user) = (get("ProxyHost"), get("ProxyUsername"));
        let password = secret(r, "ProxyPassword", "ProxyPasswordEnc", user.clone().unwrap_or_default() + host.as_deref().unwrap_or_default());
        proxy(r, &id, kind, host, get("ProxyPort").and_then(|p| p.parse().ok()).or(Some(80)), user, password);
    }
}

pub(crate) fn xshell(r: &mut Reader, name: &str, text: &str) {
    let all: HashMap<&str, Values> = sections(text).into_iter().collect();
    let get = |section: &str, key: &str| all.get(section).and_then(|v| value(v, key)).map(str::to_owned);
    let kind = get("CONNECTION", "Protocol").unwrap_or_default();
    let (Some(p), Some(address)) = (protocol(&kind), get("CONNECTION", "Host")) else { return r.skip(&kind) };
    // An exported archive also names the account that made it.
    let archive = r.files.iter().find(|(n, _)| last(n) == "xts.zcf").map(|(_, d)| decode(d));
    let account = archive.as_ref().and_then(|t| {
        let all = sections(t);
        let info = &all.iter().find(|(s, _)| *s == "SessionInfo")?.1;
        secrets::xshell_account(value(info, "UN")?, value(info, "SI")?)
    });
    const LOGIN: &str = "CONNECTION:AUTHENTICATION";
    let password = get(LOGIN, "Password").and_then(|t| {
        let open = secrets::xshell(&t, r.password, account.as_ref());
        r.out.locked |= open.is_none();
        r.open(open)
    });
    let label = last(name).trim_end_matches(".xsh").trim_end_matches(".utf8");
    let new = New {
        label: label.into(),
        address,
        protocol: p,
        port: get("CONNECTION", "Port").and_then(|p| p.parse().ok()),
        user: get(LOGIN, "UserName"),
        password,
        // The name of a key in Xshell's own list.
        key: get(LOGIN, "UserKey").and_then(|k| r.key_file(&k, None)),
        group: r.group(&folders(name)),
        notes: get("CONNECTION", "Description").filter(|d| d != "Xshell session file").unwrap_or_default(),
        ..Default::default()
    };
    let id = r.add(new);
    const SSH: &str = "CONNECTION:SSH";
    r.settings(&id).startup_command = get(SSH, "RemoteCommand");
    if get(SSH, "FwdReqCount").is_some_and(|n| n != "0") {
        r.warn(format!("{label}: its port forwardings were not imported."));
    }
}

pub(crate) fn remmina(r: &mut Reader, text: &str) {
    let all = sections(text);
    let Some((_, values)) = all.iter().find(|(s, _)| *s == "remmina") else { return };
    let get = |k: &str| {
        let v = value(values, k)?.replace(r"\s", " ").replace(r"\n", "\n").replace(r"\t", "\t").replace(r"\r", "").replace(r"\\", r"\");
        Some(v).filter(|v| !v.trim().is_empty())
    };
    let kind = get("protocol").unwrap_or_default();
    let (Some(p), Some(server)) = (protocol(&kind), get("server")) else { return r.skip(&kind) };
    let settings = r.files.iter().find(|(n, _)| last(n) == "remmina.pref").map(|(_, d)| decode(d));
    let secret = settings.as_ref().and_then(|t| t.lines().find_map(|l| l.strip_prefix("secret=")));
    let mut outside = false;
    let mut secret = |r: &mut Reader, key: &str| match get(key) {
        // It is in the desktop's keyring.
        Some(p) if p == "." => {
            outside = true;
            None
        }
        Some(p) => r.open(secret.and_then(|s| secrets::remmina(&p, s))),
        None => None,
    };
    let phrase = secret(r, "ssh_passphrase");
    let (user, address, port) = parse_address(&server);
    let path = get("group").unwrap_or_default();
    let new = New {
        label: get("name").unwrap_or_default(),
        address,
        protocol: p,
        port,
        user: get("username").or(user),
        password: secret(r, "password"),
        key: get("ssh_privatekey").and_then(|k| r.key_file(&k, phrase.as_deref())),
        group: r.group(&path.split('/').collect::<Vec<_>>()),
        ..Default::default()
    };
    let id = r.add(new);
    r.settings(&id).startup_command = get("run_line");
    let old = get("ssh_enabled").is_some_and(|v| v == "1");
    if old || get("ssh_tunnel_enabled").is_some_and(|v| v == "1") {
        let part = |k: &str| get(&format!("ssh_tunnel_{k}")).or_else(|| get(&format!("ssh_{k}")).filter(|_| old));
        if let Some(s) = part("server") {
            let (user, address, port) = parse_address(&s);
            let password = secret(r, "ssh_tunnel_password");
            let key = part("privatekey").and_then(|k| r.key_file(&k, None));
            let hop = r.hop(New { address, port, user: part("username").or(user), password, key, ..Default::default() });
            r.settings(&id).jump_host_ids = Some(vec![hop]);
        }
    }
    if outside {
        r.warn("Remmina keeps passwords in the desktop's keyring, so they are not in its files.");
    }
}

/// One `.ini` for each session: `S:"Hostname"=…`, and numbers as eight hexadecimal digits.
pub(crate) fn securecrt_folder(r: &mut Reader, name: &str, text: &str) {
    let label = last(name).trim_end_matches(".ini");
    if ["__FolderData__", "Default"].contains(&label) {
        return;
    }
    let get = |k: &str| text.lines().find_map(|l| l.get(2..)?.strip_prefix('"')?.strip_prefix(k)?.strip_prefix("\"=")).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    securecrt_session(r, label, &folders(name), get, 16);
}
pub(super) fn securecrt_session(r: &mut Reader, name: &str, path: &[&str], get: impl Fn(&str) -> Option<String>, base: u32) {
    let kind = get("Protocol Name").unwrap_or("SSH2".into());
    let (Some(p), Some(address)) = (protocol(&kind), get("Hostname")) else { return r.skip(&kind) };
    let password = match (get("Password V2"), get("Password")) {
        (Some(t), _) => {
            let open = secrets::securecrt(&t, r.password.unwrap_or_default()).or_else(|| secrets::securecrt(&t, ""));
            r.out.locked |= open.is_none();
            r.open(open)
        }
        (None, Some(t)) => r.open(secrets::securecrt_old(&t)),
        _ => None,
    };
    let number = |k: &str| get(k).and_then(|p| u16::from_str_radix(&p, base).ok().or_else(|| u32::from_str_radix(&p, base).ok()?.try_into().ok()));
    let new = New {
        label: name.into(),
        address,
        protocol: p,
        port: if p == Protocol::Ssh && kind != "SSH1" { number("[SSH2] Port") } else { number("Port").or_else(|| number("[SSH1] Port")) },
        user: get("Username"),
        password,
        key: get("Identity Filename V2").and_then(|k| r.key_file(k.split("::").next().unwrap_or(&k), None)),
        group: r.group(path),
        ..Default::default()
    };
    r.add(new);
}

pub(crate) fn mobaxterm(r: &mut Reader, text: &str) {
    for (section, values) in sections(text) {
        if section != "Bookmarks" && !section.starts_with("Bookmarks_") {
            continue;
        }
        let path: Vec<_> = value(&values, "SubRep").unwrap_or("").split('\\').collect();
        for (name, v) in values.iter().filter(|(k, _)| !matches!(*k, "SubRep" | "ImgNum")) {
            // `#icon#type%host%port%user%…#terminal settings#…`
            let Some(v) = v.trim_start().strip_prefix('#').and_then(|v| v.split_once('#')).map(|(_, v)| v) else { continue };
            let plain = |s: &str| s.replace("__DIEZE__", "#").replace("__PTVIRG__", ";").replace("__PERCENT__", "%").replace("__DBLQUO__", "\"");
            let fields: Vec<String> = v.split('#').next().unwrap_or("").split('%').map(plain).collect();
            let field = |i: usize| fields.get(i).map(|f| f.trim()).filter(|f| !f.is_empty() && *f != "-1");
            let p = match field(0) {
                // SFTP sessions are ordinary SSH servers.
                Some("0" | "7") => Protocol::Ssh,
                Some("1") => Protocol::Telnet,
                Some("12") => Protocol::Mosh,
                Some("4") => { r.skip("RDP"); continue }
                Some("5") => { r.skip("VNC"); continue }
                Some("6") => { r.skip("FTP"); continue }
                _ => { r.skip("other"); continue }
            };
            let Some(address) = field(1) else { continue };
            let key = fields.iter().find(|f| [".ppk", ".pem", "id_rsa", "id_ed25519", "id_ecdsa"].iter().any(|e| f.ends_with(e))).and_then(|k| r.key_file(k, None));
            let group = r.group(&path);
            // `<default>` asks, `[name]` refers to a stored credential.
            let user = field(3).filter(|u| !u.starts_with(['<', '['])).map(Into::into);
            r.add(New { label: plain(name), address: address.into(), protocol: p, port: field(2).and_then(|p| p.parse().ok()), user, key, group, ..Default::default() });
        }
    }
}

pub(crate) fn tabby(r: &mut Reader, all: &str) -> Result<(), ImportError> {
    let mut v = yaml_of(all).ok_or(ImportError::Format)?;
    let mut saved = vec![];
    let vault = &v["vault"];
    if let (Some(contents), Some(salt), Some(iv)) = (text(vault, "contents"), text(vault, "keySalt"), text(vault, "iv")) {
        match r.password.and_then(|p| secrets::tabby(contents, salt, iv, p)) {
            Some(open) => {
                saved = list(&open, "secrets").to_vec();
                if v["encrypted"] == true {
                    v = open["config"].clone();
                }
            }
            None => r.out.locked = true,
        }
    }
    let groups = list(&v, "groups");
    let path = |id: &str| {
        let mut path = vec![];
        let mut at = groups.iter().find(|g| g["id"] == id);
        // Older files name the group instead.
        if at.is_none() {
            return vec![id.to_owned()];
        }
        while let Some(g) = at.filter(|_| path.len() < 32) {
            path.insert(0, text(g, "name").unwrap_or_default().to_owned());
            at = text(g, "parentGroupId").and_then(|p| groups.iter().find(|g| g["id"] == p));
        }
        path
    };
    let (mut ids, mut jumps) = (HashMap::new(), vec![]);
    for p in list(&v, "profiles") {
        let (kind, o) = (text(p, "type").unwrap_or_default(), &p["options"]);
        let (Some(what), Some(address)) = (protocol(kind).filter(|_| !kind.is_empty()), owned(o, "host")) else {
            if kind != "local" {
                r.skip(kind);
            }
            continue;
        };
        let user = owned(o, "user").or_else(|| (what == Protocol::Ssh).then(|| "root".into()));
        let secret = |of: &str, fits: &dyn Fn(&Value) -> bool| saved.iter().find(|s| s["type"] == of && fits(&s["key"])).and_then(|s| owned(s, "value"));
        let number = port(o, "port");
        let same = |k: &Value| k["host"] == address.as_str() && k["user"].as_str() == user.as_deref() && port(k, "port").unwrap_or(22) == number.unwrap_or(22);
        let password = owned(o, "password").or_else(|| secret("ssh:password", &same));
        let label = owned(p, "name").unwrap_or_default();
        let mut key = None;
        for k in list(o, "privateKeys").iter().filter_map(Value::as_str) {
            key = match k.strip_prefix("vault://") {
                Some(id) => secret("file", &|k| k["id"] == id).and_then(|t| {
                    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &t).map(|b| decode(&b));
                    r.key_text(&label, bytes.as_deref().unwrap_or(&t), None).or_else(|| r.key_text(&label, &t, None))
                }),
                None => r.key_file(k, None),
            };
            if key.is_some() {
                break;
            }
        }
        let path = text(p, "group").map(path).unwrap_or_default();
        let group = r.group(&path.iter().map(String::as_str).collect::<Vec<_>>());
        let id = r.add(New { label, address, protocol: what, port: number, user, password, key, group, ..Default::default() });
        let s = r.settings(&id);
        s.agent_forwarding = o["agentForward"].as_bool();
        s.keepalive_secs = o["keepaliveInterval"].as_u64().map(|ms| (ms / 1000) as u32).filter(|n| *n > 0);
        for (kind, name) in [(ProxyKind::Socks5, "socks"), (ProxyKind::Http, "http")] {
            proxy(r, &id, kind, owned(o, &format!("{name}ProxyHost")), port(o, &format!("{name}ProxyPort")), None, None);
        }
        for f in list(o, "forwardedPorts") {
            let kind = match text(f, "type") {
                Some("Local") => RuleKind::Local,
                Some("Remote") => RuleKind::Remote,
                _ => RuleKind::Dynamic,
            };
            let (Some(bind_port), target_port) = (port(f, "port"), port(f, "targetPort").unwrap_or(0)) else { continue };
            let get = |k: &str| owned(f, k).unwrap_or_default();
            r.rule(&id, PortRule { label: get("description"), kind, bind_port, bind_address: get("host"), target_host: get("targetAddress"), target_port, auto_start: true, ..Default::default() });
        }
        if let Some(j) = text(o, "jumpHost") {
            jumps.push((id.clone(), j.to_owned()));
        }
        for name in ["id", "name"].iter().filter_map(|k| text(p, k)) {
            ids.entry(name.to_owned()).or_insert(id.clone());
        }
    }
    for (id, jump) in jumps {
        match ids.get(&jump).filter(|j| **j != id) {
            Some(j) => r.settings(&id).jump_host_ids = Some(vec![j.clone()]),
            None => r.warn("A jump host is missing in the file."),
        }
    }
    if saved.is_empty() && !r.out.locked {
        r.warn("Tabby keeps passwords in the system's keychain, so they are not in its file.");
    }
    Ok(())
}
