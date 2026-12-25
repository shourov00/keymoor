use crate::{parse_address, push, Import, ImportError};
use vault_model::{Host, PortRule, Protocol, ProxyKind, RuleKind, SerialSettings};

fn sections(text: &str) -> Vec<(&str, Vec<(&str, &str)>)> {
    let mut out: Vec<(&str, Vec<_>)> = vec![];
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name, vec![]));
        } else if let (Some((k, v)), Some(last)) = (line.split_once('='), out.last_mut()) {
            last.1.push((k.trim().trim_matches('"'), v.trim()));
        }
    }
    out
}

/// PuTTY's sessions, exported with `regedit /e putty.reg HKEY_CURRENT_USER\Software\SimonTatham`.
pub fn putty(text: &str) -> Result<Import, ImportError> {
    let mut out = Import::default();
    let mut seen = false;
    for (section, values) in sections(text) {
        let Some((_, name)) = section.split_once(r"\PuTTY\Sessions\") else {
            if section.ends_with(r"\PuTTY\SshHostKeys") && !values.is_empty() {
                out.warn("PuTTY's saved host keys are not imported: you will be asked once per server.");
            }
            continue;
        };
        seen = true;
        let name = percent(name);
        let get = |k: &str| values.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
        let text = |k: &str| get(k).and_then(|v| v.strip_prefix('"')?.strip_suffix('"')).map(|v| v.replace(r"\\", r"\").replace("\\\"", "\"")).filter(|v| !v.is_empty());
        let number = |k: &str| get(k).and_then(|v| u32::from_str_radix(v.strip_prefix("dword:")?, 16).ok());
        let flag = |k: &str| number(k).filter(|n| *n > 0).map(|_| true);

        let protocol = match text("Protocol").as_deref() {
            None | Some("ssh") => Protocol::Ssh,
            Some("telnet") => Protocol::Telnet,
            Some("serial") => Protocol::Serial,
            Some(other) => {
                out.warn(format!("{name}: {other} sessions are not supported."));
                continue;
            }
        };
        let mut h = Host { label: name.clone(), ..Default::default() };
        let (user, address) = match text("HostName").unwrap_or_default().rsplit_once('@') {
            Some((u, a)) => (Some(u.to_owned()), a.to_owned()),
            None => (None, text("HostName").unwrap_or_default()),
        };
        if protocol == Protocol::Serial {
            h.serial_device = text("SerialLine");
            h.serial = Some(SerialSettings {
                baud_rate: number("SerialSpeed").unwrap_or(9600),
                data_bits: number("SerialDataBits").unwrap_or(8) as u8,
                stop_bits: (number("SerialStopHalfbits").unwrap_or(2) / 2) as u8,
                parity: match number("SerialParity") { Some(1) => "odd", Some(2) => "even", _ => "none" }.into(),
                flow_control: match number("SerialFlowControl") { Some(1) => "software", Some(2) => "hardware", _ => "none" }.into(),
            });
        } else if address.is_empty() {
            // "Default Settings" and sessions that only store colours.
            continue;
        }
        h.address = address;
        let s = &mut h.settings;
        s.protocol = Some(protocol);
        let port = number("PortNumber").and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0);
        if protocol == Protocol::Telnet { s.telnet_port = port } else { s.port = port }
        s.username = user.or(text("UserName"));
        s.compression = flag("Compression");
        s.agent_forwarding = flag("AgentFwd");
        s.startup_command = text("RemoteCommand");
        s.term_type = text("TerminalType").filter(|t| t != "xterm");
        s.keepalive_secs = number("PingIntervalSecs").filter(|n| *n > 0);
        if let Some(k) = text("PublicKeyFile") {
            out.warn(format!("{name}: add its key file {k} under Keys."));
        }
        match number("ProxyMethod") {
            None | Some(0) => {}
            Some(m @ (2 | 3)) => {
                s.proxy_kind = Some(if m == 2 { ProxyKind::Socks5 } else { ProxyKind::Http });
                s.proxy_host = text("ProxyHost");
                s.proxy_port = number("ProxyPort").and_then(|p| u16::try_from(p).ok());
                s.proxy_username = text("ProxyUsername");
                s.proxy_password = text("ProxyPassword");
            }
            Some(_) => out.warn(format!("{name}: its proxy type is not supported.")),
        }
        let id = push(&mut out.hosts, h);
        for f in text("PortForwardings").unwrap_or_default().split(',').filter(|f| !f.is_empty()) {
            let (left, right) = f.split_once('=').unwrap_or((f, ""));
            let left = left.trim_start_matches(['4', '6']);
            let kind = match left.chars().next() {
                Some('L') if !right.is_empty() => RuleKind::Local,
                Some('R') => RuleKind::Remote,
                Some('D' | 'L') => RuleKind::Dynamic,
                _ => continue,
            };
            let left = &left[1..];
            let (bind, port) = match left.parse() {
                Ok(p) => (String::new(), Some(p)),
                Err(_) => { let (_, h, p) = parse_address(left); (h, p) }
            };
            let (_, target_host, target_port) = parse_address(right);
            let (Some(port), true) = (port, kind == RuleKind::Dynamic || target_port.is_some()) else {
                out.warn(format!("{name}: forward “{f}” was not understood."));
                continue;
            };
            let rule = PortRule {
                label: format!("{name} {port}"),
                kind,
                host_id: id.clone(),
                bind_address: if bind.is_empty() { "127.0.0.1".into() } else { bind },
                bind_port: port,
                target_host,
                target_port: target_port.unwrap_or(0),
                auto_start: true,
            };
            push(&mut out.rules, rule);
        }
    }
    if seen { Ok(out) } else { Err(ImportError::Format) }
}

fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    crate::decode(&out)
}

pub fn mobaxterm(text: &str) -> Result<Import, ImportError> {
    let mut out = Import::default();
    let mut seen = false;
    for (section, values) in sections(text) {
        if section != "Bookmarks" && !section.starts_with("Bookmarks_") {
            continue;
        }
        seen = true;
        let folder = values.iter().find(|(k, _)| *k == "SubRep").map_or("", |(_, v)| *v);
        let path: Vec<_> = folder.split('\\').collect();
        for (name, v) in values.iter().filter(|(k, _)| !matches!(*k, "SubRep" | "ImgNum")) {
            // `#icon#type%host%port%user%…#terminal settings#…`
            let Some(v) = v.trim_start().strip_prefix('#').and_then(|v| v.split_once('#')).map(|(_, v)| v) else { continue };
            let plain = |s: &str| s.replace("__DIEZE__", "#").replace("__PTVIRG__", ";").replace("__PERCENT__", "%").replace("__DBLQUO__", "\"");
            let fields: Vec<String> = v.split('#').next().unwrap_or("").split('%').map(plain).collect();
            let field = |i: usize| fields.get(i).map(|f| f.trim()).filter(|f| !f.is_empty() && *f != "-1");
            let protocol = match field(0) {
                Some("0") => Protocol::Ssh,
                Some("1") => Protocol::Telnet,
                // SFTP sessions are ordinary SSH servers.
                Some("7") => Protocol::Ssh,
                Some("12") => Protocol::Mosh,
                _ => {
                    out.warn(format!("{name}: this type of session is not supported."));
                    continue;
                }
            };
            let Some(address) = field(1) else { continue };
            let mut h = Host { label: plain(name), address: address.into(), group_id: out.group(&path), ..Default::default() };
            let s = &mut h.settings;
            s.protocol = Some(protocol);
            let port = field(2).and_then(|p| p.parse().ok());
            if protocol == Protocol::Telnet { s.telnet_port = port } else { s.port = port }
            // `<default>` asks, `[name]` refers to a stored credential.
            s.username = field(3).filter(|u| !u.starts_with(['<', '['])).map(Into::into);
            if let Some(k) = fields.iter().find(|f| [".ppk", ".pem", "id_rsa", "id_ed25519", "id_ecdsa"].iter().any(|e| f.ends_with(e))) {
                out.warn(format!("{name}: add its key file {k} under Keys."));
            }
            push(&mut out.hosts, h);
        }
    }
    if seen { Ok(out) } else { Err(ImportError::Format) }
}

/// SecureCRT's XML export (Tools › Export Settings).
pub fn securecrt(text: &str) -> Result<Import, ImportError> {
    let doc = roxmltree::Document::parse(text).map_err(|_| ImportError::Format)?;
    let named = |n: roxmltree::Node, name: &str| n.attribute("name") == Some(name);
    let root = doc.descendants().find(|n| n.has_tag_name("key") && named(*n, "Sessions")).ok_or(ImportError::Format)?;
    let mut out = Import::default();
    let mut todo = vec![(root, Vec::<String>::new())];
    while let Some((node, path)) = todo.pop() {
        for n in node.children().filter(|n| n.has_tag_name("key")) {
            let name = n.attribute("name").unwrap_or_default().to_owned();
            let get = |k: &str| n.children().find(|c| named(*c, k)).and_then(|c| c.text()).map(str::trim).filter(|t| !t.is_empty());
            let Some(address) = get("Hostname") else {
                if n.children().any(|c| c.has_tag_name("key")) {
                    todo.push((n, path.iter().cloned().chain([name]).collect()));
                }
                continue;
            };
            let kind = get("Protocol Name").unwrap_or("SSH2");
            let (protocol, port) = match kind {
                "SSH2" => (Protocol::Ssh, get("[SSH2] Port")),
                "Telnet" => (Protocol::Telnet, get("Port")),
                _ => {
                    out.warn(format!("{name}: {kind} sessions are not supported."));
                    continue;
                }
            };
            let group_id = out.group(&path.iter().map(String::as_str).collect::<Vec<_>>());
            let mut h = Host { label: name.clone(), address: address.into(), group_id, ..Default::default() };
            h.settings.protocol = Some(protocol);
            let port = port.and_then(|p| p.parse().ok());
            if protocol == Protocol::Telnet { h.settings.telnet_port = port } else { h.settings.port = port }
            h.settings.username = get("Username").map(Into::into);
            if get("Password V2").or(get("Password")).is_some() {
                out.warn("Saved SecureCRT passwords are encrypted and were not imported.");
            }
            push(&mut out.hosts, h);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn putty_sessions() {
        let reg = "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Default%20Settings]\r\n\"HostName\"=\"\"\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\My%20web]\r\n\"HostName\"=\"root@web.example.com\"\r\n\"PortNumber\"=dword:000008ae\r\n\"Protocol\"=\"ssh\"\r\n\"PublicKeyFile\"=\"C:\\\\keys\\\\a.ppk\"\r\n\"PortForwardings\"=\"L8080=db:5432,4R9000=localhost:80,D1080=,Lbad=x\"\r\n\"ProxyMethod\"=dword:00000002\r\n\"ProxyHost\"=\"px\"\r\n\"ProxyPort\"=dword:00000438\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\sw]\r\n\"HostName\"=\"10.0.0.2\"\r\n\"PortNumber\"=dword:00000017\r\n\"Protocol\"=\"telnet\"\r\n";
        let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain(reg.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let i = putty(&crate::decode(&bytes)).unwrap();
        assert_eq!(i.hosts.len(), 2);
        let h = &i.hosts[0].value;
        assert_eq!((h.label.as_str(), h.address.as_str(), h.settings.port, h.settings.username.as_deref()), ("My web", "web.example.com", Some(2222), Some("root")));
        assert_eq!((h.settings.proxy_kind, h.settings.proxy_port), (Some(ProxyKind::Socks5), Some(1080)));
        assert_eq!(i.hosts[1].value.settings.telnet_port, Some(23));
        let kinds: Vec<_> = i.rules.iter().map(|r| (r.value.kind, r.value.bind_port, r.value.target_port)).collect();
        assert_eq!(kinds, [(RuleKind::Local, 8080, 5432), (RuleKind::Remote, 9000, 80), (RuleKind::Dynamic, 1080, 0)]);
        assert!(i.warnings.iter().any(|w| w.contains(r"C:\keys\a.ppk")));
        assert!(putty("hello").is_err());
    }

    #[test]
    fn mobaxterm_sessions() {
        let i = mobaxterm("[Bookmarks]\r\nSubRep=\r\nImgNum=42\r\ntop= #109#0%1.2.3.4%22%<default>%%-1%-1%#x\r\n[Bookmarks_1]\r\nSubRep=Work\\Web\r\nImgNum=41\r\nw=#109#0%w.example.com%2222%deploy%%-1%-1%%%%%0%0%0%_ProfileDir_\\k.ppk%#MobaFont%10\r\ndesk= #91#4%rdp%3389%x%\r\nold= #98#1%tel%23%%\r\n").unwrap();
        assert_eq!(i.hosts.len(), 3);
        assert_eq!(i.hosts[0].value.settings.username, None);
        assert_eq!(i.groups.iter().map(|g| g.value.label.as_str()).collect::<Vec<_>>(), ["Work", "Web"]);
        let w = &i.hosts[1].value;
        assert_eq!((w.settings.port, w.settings.username.as_deref(), w.group_id.as_ref()), (Some(2222), Some("deploy"), Some(&i.groups[1].id)));
        assert_eq!(i.hosts[2].value.settings.telnet_port, Some(23));
        assert_eq!(i.warnings.len(), 2);
    }

    #[test]
    fn securecrt_export() {
        let s = |n: &str, h: &str, p: &str| format!(r#"<key name="{n}"><string name="Hostname">{h}</string><string name="Username">me</string><string name="Protocol Name">{p}</string><dword name="[SSH2] Port">2022</dword><string name="Password V2">02:ab</string></key>"#);
        let xml = format!(r#"<?xml version="1.0"?><VanDyke version="3.0"><key name="Sessions">{}<key name="Lab">{}{}</key></key></VanDyke>"#, s("a", "a.example.com", "SSH2"), s("b", "10.1.1.1", "SSH2"), s("c", "x", "RDP"));
        let i = securecrt(&xml).unwrap();
        assert_eq!(i.hosts.len(), 2);
        assert_eq!((i.hosts[1].value.settings.port, i.hosts[1].value.group_id.as_ref()), (Some(2022), Some(&i.groups[0].id)));
        assert_eq!(i.warnings.len(), 2);
        assert!(securecrt("<a/>").is_err());
    }
}
