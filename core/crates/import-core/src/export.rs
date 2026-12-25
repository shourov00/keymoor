use crate::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use vault_model::{Effective, Group, Host, PortRule, Protocol, ProxyKind, RuleKind};

pub struct ExportSource<'a> {
    pub hosts: &'a [Entry<Host>],
    pub groups: &'a BTreeMap<String, Group>,
    pub rules: &'a [Entry<PortRule>],
}
impl ExportSource<'_> {
    fn resolve(&self, h: &Host) -> Effective {
        vault_model::resolve(h, self.groups)
    }
}

/// Same columns that `csv` reads. Passwords only on request: the file is not protected.
pub fn to_csv(src: &ExportSource, passwords: bool) -> String {
    let mut w = csv::Writer::from_writer(vec![]);
    let mut head = vec!["Groups", "Label", "Tags", "Hostname/IP", "Protocol", "Port", "Username", "Notes"];
    head.extend(passwords.then_some("Password"));
    let _ = w.write_record(&head);
    for h in src.hosts.iter().map(|h| &h.value) {
        let s = src.resolve(h).settings;
        let telnet = s.protocol == Some(Protocol::Telnet);
        let protocol = match s.protocol {
            Some(Protocol::Telnet) => "telnet",
            Some(Protocol::Mosh) => "mosh",
            Some(Protocol::Serial | Protocol::Local) => continue,
            _ => "ssh",
        };
        let mut path = vec![];
        let (mut at, mut seen) = (h.group_id.clone(), HashSet::new());
        while let Some(id) = at.filter(|id| seen.insert(id.clone())) {
            let Some(g) = src.groups.get(&id) else { break };
            // The path uses slashes, so names cannot contain them.
            path.insert(0, g.label.replace(['/', '\\'], "-"));
            at = g.parent_id.clone();
        }
        let port = if telnet { s.telnet_port } else { s.port };
        let mut row = vec![
            path.join("/"),
            h.label.clone(),
            h.tags.join(";"),
            h.address.clone(),
            protocol.into(),
            port.map(|p| p.to_string()).unwrap_or_default(),
            if telnet { s.telnet_username } else { s.username }.unwrap_or_default(),
            h.notes.clone(),
        ];
        row.extend(passwords.then(|| if telnet { s.telnet_password } else { s.password }.unwrap_or_default()));
        let _ = w.write_record(&row);
    }
    String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
}

/// An OpenSSH client configuration. Passwords and keys have no place in one and are left out.
pub fn to_ssh_config(src: &ExportSource) -> String {
    let (mut names, mut used) = (HashMap::new(), HashSet::new());
    for h in src.hosts {
        let base: String = h.value.label.trim().chars().map(|c| if c.is_alphanumeric() || "._-@".contains(c) { c } else { '-' }).collect();
        let base = if base.trim_matches('-').is_empty() { "host".to_owned() } else { base.trim_start_matches('-').to_owned() };
        let mut name = base.clone();
        let mut n = 2;
        while !used.insert(name.to_lowercase()) {
            name = format!("{base}-{n}");
            n += 1;
        }
        names.insert(h.id.as_str(), name);
    }
    let mut out = String::new();
    for h in src.hosts {
        let s = src.resolve(&h.value).settings;
        if !matches!(s.protocol, None | Some(Protocol::Ssh | Protocol::Mosh)) {
            continue;
        }
        let mut line = |key: &str, value: String| {
            // A line break in a shared label or address must not become a new instruction.
            if !value.chars().any(char::is_control) && !value.is_empty() {
                out.push_str(&format!("{}{key} {value}\n", if key == "Host" { "" } else { "    " }));
            }
        };
        line("Host", names[h.id.as_str()].clone());
        line("HostName", word(&h.value.address));
        s.port.into_iter().for_each(|p| line("Port", p.to_string()));
        s.username.iter().for_each(|u| line("User", word(u)));
        let jumps: Vec<_> = s.jump_host_ids.iter().flatten().filter_map(|j| names.get(j.as_str()).cloned()).collect();
        line("ProxyJump", jumps.join(","));
        if let (Some(p), true) = (s.proxy_host.as_deref().filter(|p| plain(p)), jumps.is_empty()) {
            let kind = if s.proxy_kind == Some(ProxyKind::Http) { "connect" } else { "5" };
            line("ProxyCommand", format!("nc -X {kind} -x {p}:{} %h %p", s.proxy_port.unwrap_or(1080)));
        }
        for (key, on) in [("ForwardAgent", s.agent_forwarding), ("Compression", s.compression)] {
            on.into_iter().for_each(|v| line(key, if v { "yes" } else { "no" }.into()));
        }
        s.keepalive_secs.into_iter().for_each(|n| line("ServerAliveInterval", n.to_string()));
        s.connect_timeout_secs.into_iter().for_each(|n| line("ConnectTimeout", n.to_string()));
        let env: Vec<_> = s.env.iter().flatten().map(|e| word(&format!("{}={}", e.name, e.value))).collect();
        line("SetEnv", env.join(" "));
        for r in src.rules.iter().map(|r| &r.value).filter(|r| r.host_id == h.id) {
            let at = |host: &str, port: u16| if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
            let bind = if r.bind_address.is_empty() { "127.0.0.1" } else { &r.bind_address };
            let (key, target) = match r.kind {
                RuleKind::Local => ("LocalForward", at(&r.target_host, r.target_port)),
                RuleKind::Remote => ("RemoteForward", at(&r.target_host, r.target_port)),
                RuleKind::Dynamic => ("DynamicForward", String::new()),
            };
            line(key, format!("{} {target}", at(bind, r.bind_port)).trim_end().into());
        }
        out.push('\n');
    }
    out
}

fn plain(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-:[]".contains(c)) && !s.starts_with('-')
}
fn word(s: &str) -> String {
    if s.chars().all(|c| !c.is_whitespace() && !"\"'\\#".contains(c)) { s.into() } else { format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{csv, ssh_config, Import};
    use vault_model::{EnvVar, Settings};

    fn source() -> Import {
        let mut i = Import::default();
        let group_id = i.group(&["Work", "Web"]);
        i.groups[0].value.settings.username = Some("deploy".into());
        let host = |label: &str, address: &str, settings| Host { label: label.into(), address: address.into(), group_id: group_id.clone(), settings, ..Default::default() };
        let jump = crate::push(&mut i.hosts, host("My jump", "j.example.com", Settings { port: Some(2200), password: Some("secret".into()), ..Default::default() }));
        let env = vec![EnvVar { name: "A".into(), value: "x \"y\" # z".into() }];
        let a = crate::push(&mut i.hosts, host("app", "a.example.com", Settings { jump_host_ids: Some(vec![jump]), env: Some(env), ..Default::default() }));
        crate::push(&mut i.hosts, host("app", "evil\nProxyCommand touch /tmp/x", Settings::default()));
        crate::push(&mut i.rules, PortRule { kind: RuleKind::Local, host_id: a, bind_port: 81, bind_address: "::1".into(), target_host: "db".into(), target_port: 82, ..Default::default() });
        i
    }

    #[test]
    fn ssh_config_survives_a_round_trip() {
        let i = source();
        let groups = i.groups.iter().map(|g| (g.id.clone(), g.value.clone())).collect();
        let text = to_ssh_config(&ExportSource { hosts: &i.hosts, groups: &groups, rules: &i.rules });
        assert!(!text.contains("secret") && !text.contains("ProxyCommand"), "{text}");
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("config");
        std::fs::write(&file, &text).unwrap();
        let back = ssh_config(d.path(), "config").unwrap();
        assert_eq!(back.hosts.iter().map(|h| h.value.label.as_str()).collect::<Vec<_>>(), ["My-jump", "app", "app-2"]);
        let app = &back.hosts[1].value;
        assert_eq!(app.settings.username.as_deref(), Some("deploy"));
        assert_eq!(app.settings.jump_host_ids, Some(vec![back.hosts[0].id.clone()]));
        assert_eq!(app.settings.env.as_ref().unwrap()[0].value, "x \"y\" # z");
        assert_eq!((back.rules[0].value.bind_address.as_str(), back.rules[0].value.target_port), ("::1", 82));

        match std::process::Command::new("ssh").arg("-G").arg("-F").arg(&file).arg("app").output() {
            Ok(o) => {
                let got = String::from_utf8_lossy(&o.stdout).into_owned();
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
                for want in ["hostname a.example.com", "user deploy", "proxyjump My-jump", "localforward [::1]:81 [db]:82", "setenv A=x \"y\" # z"] {
                    assert!(got.lines().any(|l| l == want), "missing {want} in {got}");
                }
            }
            Err(_) => eprintln!("skipped: ssh is not installed"),
        }
    }

    #[test]
    fn csv_survives_a_round_trip() {
        let i = source();
        let groups = i.groups.iter().map(|g| (g.id.clone(), g.value.clone())).collect();
        let src = ExportSource { hosts: &i.hosts, groups: &groups, rules: &[] };
        assert!(!to_csv(&src, false).contains("secret"));
        let back = csv(&to_csv(&src, true)).unwrap();
        assert_eq!((back.hosts.len(), back.groups.len()), (3, 2));
        assert_eq!(back.hosts[0].value.settings.password.as_deref(), Some("secret"));
    }

    #[test]
    fn importing_twice_adds_nothing() {
        let mut first = source();
        let existing = first.clone();
        assert_eq!(first.clone().skip_existing(&Import::default()), 0);
        assert_eq!(first.skip_existing(&Import { hosts: existing.hosts[..1].to_vec(), ..Default::default() }), 1);
        assert_eq!(first.hosts[0].value.settings.jump_host_ids, Some(vec![existing.hosts[0].id.clone()]));
        assert_eq!((first.hosts.len(), first.groups.len(), first.rules.len()), (2, 2, 1));
        let mut again = source();
        again.skip_existing(&existing);
        assert!(again.is_empty() && again.groups.is_empty() && again.rules.is_empty());
        assert!(again.into_items().is_empty());
    }
}
