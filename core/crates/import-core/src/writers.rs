//! Files in the formats of other programs.

use crate::apps::is_ssh;
use crate::export::{at, bind, Flat, Source, PLACE};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use vault_model::{Protocol, ProxyKind, RuleKind};

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default() + "\n"
}
/// Leaves out what is not set.
fn object<const N: usize>(all: [(&str, Value); N]) -> Value {
    all.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_owned(), v)).collect::<Map<_, _>>().into()
}
fn key_path(src: &Source, h: &Flat) -> Option<String> {
    h.key.and_then(|k| src.keys.get(k.id.as_str())).map(|n| format!("{PLACE}/keys/{n}"))
}
fn jumps<'s, 'a>(src: &'s Source<'a>, h: &Flat) -> Vec<&'s Flat<'a>> {
    h.settings.jump_host_ids.iter().flatten().filter(|j| *j != h.id).filter_map(|j| src.host(j)).collect()
}
/// As `ssh -J` takes it.
fn hop(h: &Flat) -> String {
    let (user, _, port) = h.login();
    user.map_or(String::new(), |u| format!("{u}@")) + &at(&h.host.address, port)
}
/// Values must stay on their line, or a shared label could add lines of its own.
fn line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}
fn escaped(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\t' => out.push(c),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}
fn percent(s: &str, plain: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || plain.as_bytes().contains(&b);
    s.bytes().map(|b| if keep(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn putty(src: &Source) -> String {
    let mut out = "Windows Registry Editor Version 5.00\r\n".to_owned();
    for h in &src.hosts {
        let kind = match h.protocol() {
            Protocol::Telnet => "telnet",
            Protocol::Serial => "serial",
            Protocol::Local => continue,
            _ => "ssh",
        };
        out += &format!("\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\{}]\r\n", percent(&h.alias, "+-.@_"));
        let mut text = |k: &str, v: &str| out += &format!("\"{k}\"=\"{}\"\r\n", line(v).replace('\\', r"\\").replace('"', "\\\""));
        text("Protocol", kind);
        let s = &h.settings;
        let (user, _, port) = h.login();
        let mut numbers = vec![];
        if let (Some(d), Some(o)) = (&h.host.serial_device, &h.host.serial) {
            text("SerialLine", d);
            let place = |all: [&str; 3], v: &str| all.iter().position(|a| *a == v).unwrap_or(0) as u32;
            numbers.extend([("SerialSpeed", o.baud_rate), ("SerialDataBits", o.data_bits.into()), ("SerialStopHalfbits", u32::from(o.stop_bits) * 2)]);
            numbers.extend([("SerialParity", place(["none", "odd", "even"], &o.parity)), ("SerialFlowControl", place(["none", "software", "hardware"], &o.flow_control))]);
        } else {
            text("HostName", &h.host.address);
            numbers.push(("PortNumber", port.into()));
        }
        user.into_iter().for_each(|u| text("UserName", u));
        s.startup_command.iter().for_each(|c| text("RemoteCommand", c));
        if let Some(p) = s.proxy_host.as_ref().filter(|p| !p.is_empty()) {
            text("ProxyHost", p);
            numbers.extend([("ProxyMethod", if s.proxy_kind == Some(ProxyKind::Http) { 3 } else { 2 }), ("ProxyPort", s.proxy_port.unwrap_or(1080).into())]);
            s.proxy_username.iter().for_each(|u| text("ProxyUsername", u));
            s.proxy_password.iter().for_each(|u| text("ProxyPassword", u));
        }
        let rules: Vec<_> = src
            .rules(h.id)
            .map(|r| {
                let from = if ["", "127.0.0.1", "localhost"].contains(&bind(r)) { r.bind_port.to_string() } else { at(bind(r), r.bind_port) };
                match r.kind {
                    RuleKind::Local => format!("L{from}={}", at(&r.target_host, r.target_port)),
                    RuleKind::Remote => format!("R{from}={}", at(&r.target_host, r.target_port)),
                    RuleKind::Dynamic => format!("D{from}="),
                }
            })
            .collect();
        if !rules.is_empty() {
            text("PortForwardings", &rules.join(","));
        }
        numbers.extend([("Compression", s.compression), ("AgentFwd", s.agent_forwarding)].into_iter().filter_map(|(k, v)| Some((k, u32::from(v?)))));
        numbers.extend(s.keepalive_secs.map(|n| ("PingIntervalSecs", n)));
        numbers.iter().for_each(|(k, n)| out += &format!("\"{k}\"=dword:{n:08x}\r\n"));
    }
    out
}

/// YAML with every text in quotes, as in JSON, which YAML understands.
fn yaml(v: &Value, depth: usize, out: &mut String) {
    let space = "  ".repeat(depth);
    match v {
        Value::Object(m) if !m.is_empty() => {
            for (k, v) in m {
                *out += &format!("{space}{k}:");
                below(v, depth + 1, out);
            }
        }
        Value::Array(l) if !l.is_empty() => {
            for v in l {
                let mut one = String::new();
                yaml(v, depth + 1, &mut one);
                *out += &format!("{space}- {}", one.trim_start());
            }
        }
        v => *out += &format!("{space}{v}\n"),
    }
}
fn below(v: &Value, depth: usize, out: &mut String) {
    let nested = v.as_object().is_some_and(|m| !m.is_empty()) || v.as_array().is_some_and(|l| !l.is_empty());
    if nested {
        out.push('\n');
        yaml(v, depth, out);
    } else {
        *out += &format!(" {v}\n");
    }
}

pub fn tabby(src: &Source) -> String {
    // An id of its own for every group, by its path.
    let mut groups: BTreeMap<Vec<String>, String> = BTreeMap::new();
    let ids = |what: &str, id: &str| format!("{what}:custom:{id}");
    let mut profiles = vec![];
    for h in &src.hosts {
        let what = match h.protocol() {
            Protocol::Telnet => "telnet",
            Protocol::Ssh | Protocol::Mosh => "ssh",
            _ => continue,
        };
        for n in 1..=h.path.len() {
            let next = format!("kodescape-shell-{}", groups.len() + 1);
            groups.entry(h.path[..n].to_vec()).or_insert(next);
        }
        let s = &h.settings;
        let (user, password, port) = h.login();
        let mut o = json!({ "host": h.host.address, "port": port });
        if what == "ssh" {
            let keys = key_path(src, h);
            let auth = if keys.is_some() { json!("publicKey") } else if password.is_some() { json!("password") } else { Value::Null };
            let proxy = s.proxy_host.as_ref().filter(|p| !p.is_empty());
            let kind = if s.proxy_kind == Some(ProxyKind::Http) { "http" } else { "socks" };
            let forwards: Vec<_> = src
                .rules(h.id)
                .map(|r| {
                    let kind = match r.kind { RuleKind::Local => "Local", RuleKind::Remote => "Remote", RuleKind::Dynamic => "Dynamic" };
                    json!({ "type": kind, "host": bind(r), "port": r.bind_port, "targetAddress": r.target_host, "targetPort": r.target_port, "description": r.label })
                })
                .collect();
            let more = object([
                ("user", user.into()),
                ("auth", auth),
                ("password", password.into()),
                ("privateKeys", keys.map_or(Value::Null, |k| json!([k]))),
                ("jumpHost", jumps(src, h).last().map_or(Value::Null, |j| ids("ssh", j.id).into())),
                ("agentForward", s.agent_forwarding.into()),
                ("forwardedPorts", if forwards.is_empty() { Value::Null } else { forwards.into() }),
            ]);
            let all = o.as_object_mut().expect("made above");
            all.extend(more.as_object().cloned().unwrap_or_default());
            if let Some(p) = proxy {
                all.insert(format!("{kind}ProxyHost"), json!(p));
                all.insert(format!("{kind}ProxyPort"), json!(s.proxy_port.unwrap_or(1080)));
            }
        }
        profiles.push(object([("id", ids(what, h.id).into()), ("type", what.into()), ("name", h.label().into()), ("group", groups.get(&h.path).cloned().into()), ("options", o)]));
    }
    let groups: Vec<_> = groups.iter().map(|(p, id)| object([("id", id.clone().into()), ("name", p.last().cloned().into()), ("parentGroupId", groups.get(&p[..p.len() - 1]).cloned().into())])).collect();
    let mut out = String::new();
    yaml(&json!({ "groups": groups, "profiles": profiles }), 0, &mut out);
    out
}

pub fn royal(src: &Source) -> String {
    #[derive(Default)]
    struct Folder<'a> {
        folders: BTreeMap<&'a str, Folder<'a>>,
        entries: Vec<Value>,
    }
    fn objects(f: Folder) -> Vec<Value> {
        let inside = f.folders.into_iter().map(|(n, f)| json!({ "Type": "Folder", "Name": n, "Objects": objects(f) }));
        inside.chain(f.entries).collect()
    }
    let mut root = Folder::default();
    for h in src.hosts.iter().filter(|h| !matches!(h.protocol(), Protocol::Serial | Protocol::Local)) {
        let (user, password, port) = h.login();
        let at = h.path.iter().fold(&mut root, |f, p| f.folders.entry(p).or_default());
        let key = key_path(src, h);
        let phrase = key.as_ref().and(h.key).and_then(|k| k.value.passphrase.clone());
        at.entries.push(object([
            ("Type", "TerminalConnection".into()),
            ("TerminalConnectionType", if h.protocol() == Protocol::Telnet { "Telnet" } else { "SSH" }.into()),
            ("Name", h.label().into()),
            ("ComputerName", h.host.address.clone().into()),
            ("Port", port.into()),
            ("Username", user.into()),
            ("Password", password.into()),
            ("KeyFilePath", key.into()),
            ("KeyFilePassphrase", phrase.into()),
            ("Description", Some(h.host.notes.clone()).filter(|n| !n.is_empty()).into()),
        ]));
    }
    pretty(&json!({ "Name": "Kodescape Shell", "Objects": objects(root) }))
}

/// Safe between the words of a shell: anything unusual goes into quotes.
fn quoted(s: &str) -> String {
    let s = line(s);
    let plain = |c: char| c.is_ascii_alphanumeric() || "@%+=:,./-_~".contains(c);
    if !s.is_empty() && s.chars().all(plain) { s } else { format!("'{}'", s.replace('\'', r#"'"'"'"#)) }
}
pub fn iterm(src: &Source) -> String {
    let profiles = src.hosts.iter().filter(|h| h.is_ssh() && !h.host.address.starts_with('-')).map(|h| {
        let (user, _, port) = h.login();
        let mut words = vec!["ssh".to_owned()];
        if port != 22 {
            words.extend(["-p".into(), port.to_string()]);
        }
        if let Some(k) = key_path(src, h) {
            words.extend(["-i".into(), quoted(&k)]);
        }
        let hops: Vec<_> = jumps(src, h).into_iter().map(hop).collect();
        if !hops.is_empty() {
            words.extend(["-J".into(), quoted(&hops.join(","))]);
        }
        // A user's name never starts an option this way.
        words.push(quoted(&user.map_or(h.host.address.clone(), |u| format!("{}@{}", u.trim_start_matches('-'), h.host.address))));
        json!({ "Name": h.label(), "Guid": h.id, "Custom Command": "Yes", "Command": words.join(" "), "Tags": if h.path.is_empty() { vec![] } else { vec![h.path.join("/")] } })
    });
    pretty(&json!({ "Profiles": profiles.collect::<Vec<_>>() }))
}

/// Termix takes 100 hosts at a time, and a host only together with those it hops through.
pub fn termix(src: &Source) -> Vec<(String, String)> {
    const MOST: usize = 100;
    fn with<'s, 'a>(src: &'s Source<'a>, h: &'s Flat<'a>, out: &mut Vec<&'s Flat<'a>>) {
        if !out.iter().any(|o| o.id == h.id) {
            jumps(src, h).into_iter().filter(|j| j.is_ssh()).for_each(|j| if out.len() < MOST { with(src, j, out) });
            out.push(h);
        }
    }
    let mut files: Vec<Vec<&Flat>> = vec![vec![]];
    let mut done = HashSet::new();
    for h in src.hosts.iter().filter(|h| !matches!(h.protocol(), Protocol::Serial | Protocol::Local)) {
        if done.contains(h.id) {
            continue;
        }
        let mut now = files.last().cloned().unwrap_or_default();
        with(src, h, &mut now);
        if now.len() > MOST {
            now = vec![];
            with(src, h, &mut now);
            files.push(vec![]);
        }
        done.extend(now.iter().map(|h| h.id));
        *files.last_mut().expect("never empty") = now;
    }
    let one = |hosts: &Vec<&Flat>| {
        let number = |id: &str| hosts.iter().position(|h| h.id == id).map(|n| n + 1);
        let all = hosts.iter().enumerate().map(|(n, h)| {
            let s = &h.settings;
            let (user, password, port) = h.login();
            let key = src.key(h);
            let phrase = key.and(h.key).and_then(|k| k.value.passphrase.clone());
            // Only hosts before this one: a circle would make Termix refuse the whole file.
            let hops: Vec<_> = jumps(src, h).iter().filter_map(|j| number(j.id)).filter(|j| *j <= n).map(|n| json!({ "hostId": n })).collect();
            let proxy = s.proxy_host.as_ref().filter(|p| !p.is_empty() && s.proxy_kind != Some(ProxyKind::Http));
            object([
                ("exportId", (n + 1).into()),
                ("connectionType", if h.protocol() == Protocol::Telnet { "telnet" } else { "ssh" }.into()),
                ("name", h.label().into()),
                ("ip", h.host.address.clone().into()),
                ("port", port.into()),
                // It does not take a server without one.
                ("username", user.unwrap_or("root").into()),
                ("authType", if key.is_some() { "key" } else if password.is_some() { "password" } else { "none" }.into()),
                ("password", password.filter(|_| key.is_none()).into()),
                ("key", key.into()),
                ("keyPassword", phrase.into()),
                ("keyType", key.map(|_| "auto").into()),
                ("folder", if h.path.is_empty() { "Default".into() } else { h.path.join(" / ") }.into()),
                ("tags", h.host.tags.clone().into()),
                ("pin", h.host.favorite.into()),
                ("notes", h.host.notes.clone().into()),
                ("jumpHosts", hops.into()),
                ("useSocks5", proxy.map(|_| true).into()),
                ("socks5Host", proxy.cloned().into()),
                ("socks5Port", proxy.map(|_| s.proxy_port.unwrap_or(1080)).into()),
                ("socks5Username", proxy.and(s.proxy_username.clone()).into()),
                ("socks5Password", proxy.and(s.proxy_password.clone()).into()),
            ])
        });
        pretty(&json!({ "hosts": all.collect::<Vec<_>>() }))
    };
    let name = |n: usize| if n == 0 { "termix-hosts.json".into() } else { format!("termix-hosts-{}.json", n + 1) };
    files.iter().enumerate().map(|(n, f)| (name(n), one(f))).collect()
}

pub fn electerm(src: &Source) -> String {
    let login = |h: &Flat| {
        let (user, password, port) = h.login();
        let key = src.key(h);
        let phrase = key.and(h.key).and_then(|k| k.value.passphrase.clone());
        [
            ("host", h.host.address.clone().into()),
            ("port", port.into()),
            ("username", user.into()),
            ("authType", if key.is_some() { "privateKey" } else { "password" }.into()),
            ("password", password.into()),
            ("privateKey", key.into()),
            ("passphrase", phrase.into()),
        ]
    };
    let mut groups: BTreeMap<&[String], (String, Vec<&str>)> = BTreeMap::new();
    groups.insert(&[], ("default".into(), vec![]));
    let mut bookmarks = vec![];
    for h in src.hosts.iter().filter(|h| !matches!(h.protocol(), Protocol::Serial | Protocol::Local)) {
        for n in 0..=h.path.len() {
            let next = format!("group-{}", groups.len());
            groups.entry(&h.path[..n]).or_insert((next, vec![]));
        }
        groups.get_mut(&h.path[..]).expect("made above").1.push(h.id);
        let s = &h.settings;
        let hops: Vec<_> = jumps(src, h).into_iter().map(|j| object(login(j))).collect();
        let tunnels: Vec<_> = src
            .rules(h.id)
            .map(|r| {
                let (kind, local, remote) = match r.kind {
                    RuleKind::Local => ("forwardLocalToRemote", (bind(r), r.bind_port), (r.target_host.as_str(), r.target_port)),
                    RuleKind::Remote => ("forwardRemoteToLocal", (r.target_host.as_str(), r.target_port), (bind(r), r.bind_port)),
                    RuleKind::Dynamic => ("dynamicForward", (bind(r), r.bind_port), ("", 0)),
                };
                json!({ "sshTunnel": kind, "sshTunnelLocalHost": local.0, "sshTunnelLocalPort": local.1, "sshTunnelRemoteHost": remote.0, "sshTunnelRemotePort": remote.1, "name": r.label })
            })
            .collect();
        let proxy = s.proxy_host.as_ref().filter(|p| !p.is_empty()).map(|p| {
            let user = s.proxy_username.as_ref().map(|u| format!("{u}{}@", s.proxy_password.as_ref().map_or(String::new(), |p| format!(":{p}"))));
            format!("{}://{}{}", if s.proxy_kind == Some(ProxyKind::Http) { "http" } else { "socks5" }, user.unwrap_or_default(), at(p, s.proxy_port.unwrap_or(1080)))
        });
        let mut one = object(login(h));
        let more = object([
            ("id", h.id.into()),
            ("title", h.label().into()),
            ("type", if h.protocol() == Protocol::Telnet { "telnet" } else { "ssh" }.into()),
            ("description", h.host.notes.clone().into()),
            ("hasHopping", (!hops.is_empty()).into()),
            ("connectionHoppings", hops.into()),
            ("sshTunnels", tunnels.into()),
            ("proxy", proxy.into()),
            ("startDirectory", s.sftp_path.clone().into()),
            ("runScripts", s.startup_command.as_ref().map_or(json!([]), |c| json!([{ "delay": 500, "script": c }]))),
            ("enableSsh", true.into()),
            ("enableSftp", true.into()),
        ]);
        one.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
        bookmarks.push(one);
    }
    let all: Vec<_> = groups
        .iter()
        .map(|(path, (id, inside))| {
            let below: Vec<_> = groups.iter().filter(|(p, _)| p.len() == path.len() + 1 && p.starts_with(path)).map(|(_, (id, _))| id).collect();
            json!({ "id": id, "title": path.last().map_or("default", |t| t), "level": path.len() + 1, "bookmarkIds": inside, "bookmarkGroupIds": below })
        })
        .collect();
    pretty(&json!({ "bookmarkGroups": all, "bookmarks": bookmarks }))
}

pub fn filezilla(src: &Source) -> String {
    #[derive(Default)]
    struct Folder<'s, 'a> {
        folders: BTreeMap<&'s str, Folder<'s, 'a>>,
        hosts: Vec<&'s Flat<'a>>,
    }
    fn write(src: &Source, f: &Folder, out: &mut String) {
        for (name, inside) in &f.folders {
            *out += "<Folder expanded=\"1\">\n";
            write(src, inside, out);
            *out += &format!("{}\n</Folder>\n", escaped(name));
        }
        for h in &f.hosts {
            let (user, password, port) = h.login();
            let key = key_path(src, h);
            let mut tag = |name: &str, text: &str| *out += &format!("\t<{name}>{}</{name}>\n", escaped(text));
            tag("Host", &h.host.address);
            tag("Port", &port.to_string());
            tag("Protocol", "1");
            user.into_iter().for_each(|u| tag("User", u));
            match (&key, password) {
                (Some(k), _) => {
                    tag("Keyfile", k);
                    tag("Logontype", "5");
                }
                (None, Some(p)) => {
                    let p = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, p);
                    *out += &format!("\t<Pass encoding=\"base64\">{p}</Pass>\n");
                    *out += "\t<Logontype>1</Logontype>\n";
                }
                _ => tag("Logontype", "2"),
            }
            let mut tag = |name: &str, text: &str| *out += &format!("\t<{name}>{}</{name}>\n", escaped(text));
            tag("Name", h.label());
            tag("Comments", &h.host.notes);
            let parts: Vec<_> = h.settings.sftp_path.iter().filter(|p| p.starts_with('/')).flat_map(|p| p.split('/')).filter(|p| !p.is_empty()).collect();
            if !parts.is_empty() {
                tag("RemoteDir", &format!("1 0 {}", parts.iter().map(|p| format!("{} {p}", p.chars().count())).collect::<Vec<_>>().join(" ")));
            }
            *out += "</Server>\n";
        }
    }
    let mut root = Folder::default();
    for h in src.hosts.iter().filter(|h| is_ssh(h.protocol())) {
        h.path.iter().fold(&mut root, |f, p| f.folders.entry(p).or_default()).hosts.push(h);
    }
    let mut inside = String::new();
    write(src, &root, &mut inside);
    let inside = inside.replace("\t<Host>", "<Server>\n\t<Host>");
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<FileZilla3>\n<Servers>\n{inside}</Servers>\n</FileZilla3>\n")
}

pub fn winscp(src: &Source) -> String {
    let word = |s: &str| {
        let mark = if s.is_ascii() { "" } else { "%EF%BB%BF" };
        format!("{mark}{}", percent(s, " !\"#$&'()+,-./:;<=>?@[]^_`{|}~"))
    };
    let mut out = String::new();
    for h in src.hosts.iter().filter(|h| h.is_ssh()) {
        let mark = if h.path.iter().chain([&h.alias]).all(|p| p.is_ascii()) { "" } else { "%EF%BB%BF" };
        let name: Vec<_> = h.path.iter().chain([&h.alias]).map(|p| percent(&p.replace('/', "-"), "-._@")).collect();
        out += &format!("[Sessions\\{mark}{}]\n", name.join("/"));
        let mut line = |k: &str, v: &str| out += &format!("{k}={}\n", word(v));
        let mut login = |h: &Flat, tunnel: &str| {
            let (user, password, port) = h.login();
            line(&format!("{tunnel}HostName"), &h.host.address);
            line(&format!("{tunnel}PortNumber"), &port.to_string());
            user.into_iter().for_each(|u| line(&format!("{tunnel}UserName"), u));
            if let Some(p) = password {
                line(&format!("{tunnel}Password"), &crate::apps::to_winscp(p, &(user.unwrap_or_default().to_owned() + &h.host.address)));
            }
        };
        login(h, "");
        if let Some(j) = jumps(src, h).last() {
            login(j, "Tunnel");
            line("Tunnel", "1");
        }
        line("FSProtocol", "2");
        if let Some(p) = h.settings.proxy_host.as_ref().filter(|p| !p.is_empty()) {
            line("ProxyMethod", if h.settings.proxy_kind == Some(ProxyKind::Http) { "3" } else { "2" });
            line("ProxyHost", p);
            line("ProxyPort", &h.settings.proxy_port.unwrap_or(1080).to_string());
            h.settings.proxy_username.iter().for_each(|u| line("ProxyUsername", u));
        }
        h.settings.sftp_path.iter().for_each(|p| line("RemoteDirectory", p));
        if !h.host.notes.is_empty() {
            line("Note", &h.host.notes);
        }
        out.push('\n');
    }
    out
}

/// One file for each server. Passwords stay out: they would have to be encrypted for one computer.
pub fn remmina(src: &Source) -> Vec<(String, String)> {
    let one = |h: &Flat| {
        let (user, _, port) = h.login();
        let mut out = "[remmina]\n".to_owned();
        let mut set = |k: &str, v: &str| out += &format!("{k}={}\n", v.replace('\\', r"\\").replace('\n', r"\n").replace(char::is_control, ""));
        set("name", h.label());
        set("group", &h.path.iter().map(|p| p.replace('/', "-")).collect::<Vec<_>>().join("/"));
        set("protocol", "SSH");
        set("server", &at(&h.host.address, port));
        set("username", user.unwrap_or_default());
        let key = key_path(src, h);
        set("ssh_auth", if key.is_some() { "1" } else { "0" });
        key.iter().for_each(|k| set("ssh_privatekey", k));
        h.settings.startup_command.iter().for_each(|c| set("run_line", c));
        if let Some(j) = jumps(src, h).last() {
            let (user, _, port) = j.login();
            set("ssh_tunnel_enabled", "1");
            set("ssh_tunnel_server", &at(&j.host.address, port));
            set("ssh_tunnel_username", user.unwrap_or_default());
        }
        (format!("{}.remmina", h.alias), out)
    };
    src.hosts.iter().filter(|h| h.is_ssh()).map(one).collect()
}

pub fn ansible(src: &Source) -> String {
    let name = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect::<String>();
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for h in src.hosts.iter().filter(|h| h.is_ssh()) {
        let (user, password, port) = h.login();
        let mut words = vec![h.alias.replace([':', '[', ']'], "-"), format!("ansible_host={}", quoted(&h.host.address))];
        if port != 22 {
            words.push(format!("ansible_port={port}"));
        }
        user.into_iter().for_each(|u| words.push(format!("ansible_user={}", quoted(u))));
        password.into_iter().for_each(|p| words.push(format!("ansible_password={}", quoted(p))));
        key_path(src, h).into_iter().for_each(|k| words.push(format!("ansible_ssh_private_key_file={}", quoted(&k))));
        let hops: Vec<_> = jumps(src, h).into_iter().map(hop).collect();
        if !hops.is_empty() {
            words.push(format!("ansible_ssh_common_args={}", quoted(&format!("-o ProxyJump={}", hops.join(",")))));
        }
        let group = h.path.iter().map(|p| name(p)).collect::<Vec<_>>().join("_");
        groups.entry(group).or_default().push(words.join(" "));
    }
    // Those without a group come first, before any heading.
    groups.iter().map(|(g, l)| format!("{}{}\n\n", if g.is_empty() { String::new() } else { format!("[{g}]\n") }, l.join("\n"))).collect()
}
