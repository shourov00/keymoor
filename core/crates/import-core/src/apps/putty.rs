use super::{folders, last, New, Reader};
use crate::managers::{percent, sections};
use crate::parse_address;
use std::collections::HashMap;
use vault_model::{PortRule, Protocol, ProxyKind, RuleKind, SerialSettings};

/// Exported with `regedit /e putty.reg HKEY_CURRENT_USER\Software\SimonTatham`. KiTTY has the same in a place of its own.
pub(crate) fn registry(r: &mut Reader, text: &str) {
    for (section, values) in sections(text) {
        let Some((_, name)) = section.split_once(r"TTY\Sessions\") else {
            if section.ends_with(r"TTY\SshHostKeys") && !values.is_empty() {
                r.warn("PuTTY's saved host keys are not imported: you will be asked once per server.");
            }
            continue;
        };
        let plain = |v: &str| match v.strip_prefix("dword:") {
            Some(n) => u32::from_str_radix(n, 16).ok().map(|n| n.to_string()),
            None => v.strip_prefix('"')?.strip_suffix('"').map(|v| v.replace(r"\\", r"\").replace("\\\"", "\"")),
        };
        let values = values.iter().filter_map(|(k, v)| Some((k.to_string(), plain(v)?))).collect();
        session(r, &percent(name), &[], &values);
    }
}

/// One file for each session: `Key=value` for PuTTY on Linux, `Key\value\` for a portable KiTTY.
pub(crate) fn file(r: &mut Reader, name: &str, text: &str) {
    let line = |l: &str| match l.split_once(['=', '\\']) {
        Some((k, v)) if l[k.len()..].starts_with('\\') => Some((k.into(), percent(v.strip_suffix('\\')?))),
        Some((k, v)) => Some((k.into(), v.into())),
        None => None,
    };
    session(r, &percent(last(name)), &folders(name), &text.lines().filter_map(line).collect());
}

fn session(r: &mut Reader, name: &str, path: &[&str], values: &HashMap<String, String>) {
    let text = |k: &str| values.get(k).filter(|v| !v.is_empty()).cloned();
    let number = |k: &str| values.get(k).and_then(|v| v.parse::<u32>().ok());
    let small = |k: &str| number(k).and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0);
    let flag = |k: &str| number(k).filter(|n| *n > 0).map(|_| true);

    let protocol = match text("Protocol").as_deref() {
        None | Some("ssh") => Protocol::Ssh,
        Some("telnet") => Protocol::Telnet,
        Some("serial") => Protocol::Serial,
        Some(other) => return r.skip(other),
    };
    let (user, address) = match text("HostName").unwrap_or_default().rsplit_once('@') {
        Some((u, a)) => (Some(u.to_owned()), a.to_owned()),
        None => (None, text("HostName").unwrap_or_default()),
    };
    // "Default Settings" and sessions that only store colours.
    if address.is_empty() && protocol != Protocol::Serial {
        return;
    }
    let inside = text("Folder").filter(|f| f != "Default").unwrap_or_default();
    let path = [path, &inside.split(['\\', '/']).collect::<Vec<_>>()].concat();
    let new = New {
        label: name.into(),
        address,
        protocol,
        port: small("PortNumber"),
        user: user.or(text("UserName")),
        key: text("PublicKeyFile").and_then(|k| r.key_file(&k, None)),
        group: r.group(&path),
        notes: text("Comment").unwrap_or_default(),
        ..Default::default()
    };
    if text("Password").is_some() {
        r.open(None);
    }
    let id = r.add(new);
    if protocol == Protocol::Serial {
        let h = &mut r.out.hosts.last_mut().expect("just added").value;
        h.settings.port = None;
        h.serial_device = text("SerialLine");
        h.serial = Some(SerialSettings {
            baud_rate: number("SerialSpeed").unwrap_or(9600),
            data_bits: number("SerialDataBits").unwrap_or(8) as u8,
            stop_bits: (number("SerialStopHalfbits").unwrap_or(2) / 2) as u8,
            parity: match number("SerialParity") { Some(1) => "odd", Some(2) => "even", _ => "none" }.into(),
            flow_control: match number("SerialFlowControl") { Some(1) => "software", Some(2) => "hardware", _ => "none" }.into(),
        });
    }
    let s = r.settings(&id);
    s.compression = flag("Compression");
    s.agent_forwarding = flag("AgentFwd");
    s.startup_command = text("RemoteCommand").or(text("Autocommand"));
    s.term_type = text("TerminalType").filter(|t| t != "xterm");
    s.keepalive_secs = number("PingIntervalSecs").filter(|n| *n > 0);
    match number("ProxyMethod") {
        None | Some(0) => {}
        Some(m @ (2 | 3)) => {
            s.proxy_kind = Some(if m == 2 { ProxyKind::Socks5 } else { ProxyKind::Http });
            (s.proxy_host, s.proxy_port) = (text("ProxyHost"), small("ProxyPort"));
            (s.proxy_username, s.proxy_password) = (text("ProxyUsername"), text("ProxyPassword"));
        }
        Some(_) => r.warn(format!("{name}: its proxy type is not supported.")),
    }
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
        let (Some(bind_port), true) = (port, kind == RuleKind::Dynamic || target_port.is_some()) else {
            r.warn(format!("{name}: forward “{f}” was not understood."));
            continue;
        };
        r.rule(&id, PortRule { kind, bind_address: bind, bind_port, target_host, target_port: target_port.unwrap_or(0), auto_start: true, ..Default::default() });
    }
}
