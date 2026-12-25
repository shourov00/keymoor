//! Writes the vault as files that other programs read.

use crate::{writers, Entry, Import};
use std::collections::{BTreeMap, HashMap, HashSet};
use vault_model::{Group, Host, Kind, PortRule, Protocol, ProxyKind, RuleKind, Settings, SshKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    /// All that follow, in one archive.
    Everything,
    /// With its keys and known hosts.
    SshConfig,
    Csv,
    Json,
    KnownHosts,
    Putty,
    Tabby,
    RoyalTs,
    ITerm,
    Termix,
    Electerm,
    FileZilla,
    WinScp,
    Remmina,
    Ansible,
}

#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(Clone, Debug, serde::Serialize)]
pub struct ExportTarget {
    pub format: ExportFormat,
    pub name: String,
    pub hint: String,
}
pub fn targets() -> Vec<ExportTarget> {
    use ExportFormat::*;
    [
        (Everything, "Everything, for all programs", "An archive with all formats of this list and every key as a file of its own. A README in it says which program wants which file."),
        (Json, "Keymoor (JSON)", "One file with all there is: hosts, groups, keys, logins, snippets, port forwardings and known hosts. This app reads it back."),
        (SshConfig, "OpenSSH", "A config with the keys next to it, for ssh, scp, rsync, Git and every editor that uses them."),
        (Csv, "CSV table", "For spreadsheets, and for Termius: Import, CSV."),
        (Ansible, "Ansible inventory", "Groups become groups of the inventory."),
        (Electerm, "electerm", "Import it under Bookmarks. Keys are inside."),
        (FileZilla, "FileZilla", "File, Import."),
        (ITerm, "iTerm2", "One profile for each host. Put the file into ~/Library/Application Support/iTerm2/DynamicProfiles."),
        (KnownHosts, "known_hosts", "The servers you trust, for ~/.ssh/known_hosts."),
        (Putty, "PuTTY and KiTTY", "Open the file on Windows. PuTTY has no place for passwords and wants keys as .ppk, which PuTTYgen makes from the OpenSSH ones."),
        (Remmina, "Remmina", "Unpack it into ~/.local/share/remmina. Remmina asks for the passwords again."),
        (RoyalTs, "Royal TS and TSX", "File, Import, Royal JSON."),
        (Tabby, "Tabby", "Add its groups and profiles to config.yaml."),
        (Termix, "Termix", "Import it under Hosts. Keys are inside."),
        (WinScp, "WinSCP", "Tools, Import/Restore Configuration."),
    ]
    .map(|(format, name, hint)| ExportTarget { format, name: name.into(), hint: hint.into() })
    .into()
}

#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct ExportedFile {
    pub name: String,
    pub data: Vec<u8>,
    /// Must not be readable for other users.
    pub private: bool,
}
fn file(name: impl Into<String>, data: impl Into<Vec<u8>>, private: bool) -> ExportedFile {
    ExportedFile { name: name.into(), data: data.into(), private }
}

/// Where the files of an SSH config are expected to be put.
pub(crate) const PLACE: &str = "~/.ssh/keymoor";

/// A host with everything it inherits, and the login it really uses.
pub(crate) struct Flat<'a> {
    pub id: &'a str,
    pub host: &'a Host,
    pub settings: Settings,
    pub key: Option<&'a Entry<SshKey>>,
    /// Names of its groups, the outermost first.
    pub path: Vec<String>,
    /// Unlike the label only once in a vault, and without spaces.
    pub alias: String,
}
impl Flat<'_> {
    pub fn protocol(&self) -> Protocol {
        self.settings.protocol.unwrap_or_default()
    }
    pub fn is_ssh(&self) -> bool {
        matches!(self.protocol(), Protocol::Ssh | Protocol::Mosh)
    }
    pub fn label(&self) -> &str {
        if self.host.label.is_empty() { &self.host.address } else { &self.host.label }
    }
    /// The settings that count for its protocol: user, password and port.
    pub fn login(&self) -> (Option<&str>, Option<&str>, u16) {
        let s = &self.settings;
        if self.protocol() == Protocol::Telnet {
            (s.telnet_username.as_deref(), s.telnet_password.as_deref(), s.telnet_port.unwrap_or(23))
        } else {
            (s.username.as_deref(), s.password.as_deref(), s.port.unwrap_or(22))
        }
    }
}

pub(crate) struct Source<'a> {
    pub all: &'a Import,
    pub hosts: Vec<Flat<'a>>,
    /// File names of keys that can be written, by id.
    pub keys: BTreeMap<&'a str, String>,
    /// Whether passwords and private keys may be written.
    pub secrets: bool,
}
impl<'a> Source<'a> {
    fn new(all: &'a Import, secrets: bool) -> Self {
        let groups: BTreeMap<String, Group> = all.groups.iter().map(|g| (g.id.clone(), g.value.clone())).collect();
        let mut used = HashSet::new();
        let hosts = all.hosts.iter().map(|h| {
            let mut settings = vault_model::resolve(&h.value, &groups).settings;
            if let Some(i) = settings.identity_id.take().and_then(|id| all.identities.iter().find(|i| i.id == id)) {
                settings.username = Some(i.value.username.clone()).filter(|u| !u.is_empty());
                settings.password.clone_from(&i.value.password);
                settings.key_id.clone_from(&i.value.key_id);
            }
            if !secrets {
                (settings.password, settings.telnet_password, settings.proxy_password) = (None, None, None);
            }
            let key = settings.key_id.as_ref().and_then(|id| all.keys.iter().find(|k| k.id == *id));
            let alias = once(&mut used, &h.value.label, &h.value.address);
            Flat { id: &h.id, host: &h.value, key, path: path(&h.value, &groups), alias, settings }
        });
        let hosts = hosts.collect();
        let mut used = HashSet::new();
        let written = all.keys.iter().filter(|k| secrets && private(&k.value).is_some());
        let keys = written.map(|k| (k.id.as_str(), once(&mut used, &k.value.label, "key"))).collect();
        Self { all, hosts, keys, secrets }
    }
    pub fn host(&self, id: &str) -> Option<&Flat<'a>> {
        self.hosts.iter().find(|h| h.id == id)
    }
    pub fn rules(&self, host: &'a str) -> impl Iterator<Item = &'a PortRule> {
        self.all.rules.iter().map(|r| &r.value).filter(move |r| r.host_id == host)
    }
    /// The text of a host's private key.
    pub fn key(&self, h: &Flat<'a>) -> Option<&'a str> {
        h.key.filter(|_| self.secrets).and_then(|k| private(&k.value))
    }
}
/// Keys made in a security chip or on a security key have no private half that could be written.
fn private(k: &SshKey) -> Option<&str> {
    k.private_key.as_deref().filter(|p| !p.trim().is_empty())
}
fn once(used: &mut HashSet<String>, name: &str, fallback: &str) -> String {
    let clean = |s: &str| {
        let s: String = s.trim().chars().map(|c| if c.is_alphanumeric() || "._-@".contains(c) { c } else { '-' }).collect();
        s.trim_matches(['-', '.']).to_owned()
    };
    let base = [name, fallback, "host"].into_iter().map(clean).find(|s| !s.is_empty()).unwrap_or_default();
    let mut name = base.clone();
    let mut n = 2;
    while !used.insert(name.to_lowercase()) {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}
fn path(h: &Host, groups: &BTreeMap<String, Group>) -> Vec<String> {
    let mut path = vec![];
    let (mut at, mut seen) = (h.group_id.clone(), HashSet::new());
    while let Some(id) = at.filter(|id| seen.insert(id.clone())) {
        let Some(g) = groups.get(&id) else { break };
        path.insert(0, g.label.clone());
        at = g.parent_id.clone();
    }
    path
}

pub fn export(all: &Import, format: ExportFormat, secrets: bool) -> Vec<ExportedFile> {
    let src = Source::new(all, secrets);
    let one = |name: &str, text: String| vec![file(name, text, secrets)];
    match format {
        ExportFormat::Everything => everything(&src),
        ExportFormat::SshConfig => ssh_files(&src),
        ExportFormat::Csv => one("hosts.csv", to_csv(&src)),
        ExportFormat::Json => one("keymoor.json", to_json(&src)),
        ExportFormat::KnownHosts => one("known_hosts", to_known_hosts(&src)),
        ExportFormat::Putty => vec![file("putty.reg", utf16(&writers::putty(&src)), secrets)],
        ExportFormat::Tabby => one("tabby-profiles.yaml", writers::tabby(&src)),
        ExportFormat::RoyalTs => one("royal-ts.rjson", writers::royal(&src)),
        ExportFormat::ITerm => one("iterm2-profiles.json", writers::iterm(&src)),
        ExportFormat::Termix => writers::termix(&src).into_iter().map(|(n, t)| file(n, t, secrets)).collect(),
        ExportFormat::Electerm => one("electerm-bookmarks.json", writers::electerm(&src)),
        ExportFormat::FileZilla => one("filezilla-sites.xml", writers::filezilla(&src)),
        ExportFormat::WinScp => one("winscp.ini", writers::winscp(&src)),
        ExportFormat::Remmina => writers::remmina(&src).into_iter().map(|(n, t)| file(n, t, secrets)).collect(),
        ExportFormat::Ansible => one("inventory.ini", writers::ansible(&src)),
    }
}

/// One file as it is, several as an archive.
pub fn pack(mut files: Vec<ExportedFile>, name: &str) -> std::io::Result<ExportedFile> {
    use std::io::Write;
    if files.len() == 1 {
        return Ok(files.remove(0));
    }
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for f in &files {
        let options = zip::write::SimpleFileOptions::default().unix_permissions(if f.private { 0o600 } else { 0o644 });
        zip.start_file(f.name.as_str(), options)?;
        zip.write_all(&f.data)?;
    }
    Ok(file(format!("{name}.zip"), zip.finish()?.into_inner(), files.iter().any(|f| f.private)))
}

fn everything(src: &Source) -> Vec<ExportedFile> {
    let mut out = vec![file("README.txt", readme(src), false)];
    let inside = |folder: &str, files: Vec<ExportedFile>| files.into_iter().map(|f| ExportedFile { name: format!("{folder}/{}", f.name), ..f }).collect::<Vec<_>>();
    out.extend(inside("ssh", ssh_files(src)));
    use ExportFormat::*;
    for f in [Json, Csv, Putty, Tabby, RoyalTs, ITerm, Termix, Electerm, FileZilla, WinScp, Ansible] {
        out.extend(export(src.all, f, src.secrets));
    }
    out.extend(inside("remmina", export(src.all, Remmina, src.secrets)));
    out
}
fn readme(src: &Source) -> String {
    let all = src.all;
    let mut t = format!(
        "Exported from Keymoor: {} hosts, {} keys, {} logins, {} snippets, {} port forwardings, {} known hosts.\n\n",
        all.hosts.len(), all.keys.len(), all.identities.len(), all.snippets.len(), all.rules.len(), all.known_hosts.len()
    );
    t += if src.secrets {
        "THESE FILES ARE NOT ENCRYPTED. They contain your passwords and private keys. Delete them once you are done.\n\n"
    } else {
        "Passwords and private keys were left out.\n\n"
    };
    t += &format!(
        "ssh/                      For OpenSSH. Put the contents into {PLACE} and write this as the\n                          first line of ~/.ssh/config:  Include keymoor/config\n\
         keymoor.json      Everything, also what the others cannot hold. Keymoor reads it back.\n\
         hosts.csv                 A table, also for Termius: Import, CSV.\n\
         putty.reg                 PuTTY and KiTTY: open it on Windows. PuTTY wants keys as .ppk; PuTTYgen converts them.\n\
         tabby-profiles.yaml       Tabby: add its groups and profiles to config.yaml.\n\
         royal-ts.rjson            Royal TS and TSX: File, Import, Royal JSON.\n\
         iterm2-profiles.json      iTerm2: put it into ~/Library/Application Support/iTerm2/DynamicProfiles.\n\
         termix-hosts.json         Termix: import hosts from JSON. It takes 100 at a time, so there may be more files.\n\
         electerm-bookmarks.json   electerm: import bookmarks.\n\
         filezilla-sites.xml       FileZilla: File, Import.\n\
         winscp.ini                WinSCP: Tools, Import/Restore Configuration.\n\
         inventory.ini             Ansible.\n\
         remmina/                  Remmina: put the files into ~/.local/share/remmina.\n\n\
         Programs that want the path of a key expect it in {PLACE}/keys. If one does not find it there,\n\
         choose the key in that program again.\n"
    );
    let stuck: Vec<_> = all.keys.iter().filter(|k| private(&k.value).is_none()).map(|k| k.value.label.as_str()).collect();
    if !stuck.is_empty() {
        t += &format!("\nThese keys cannot leave the device they were made on: {}.\n", stuck.join(", "));
    }
    t
}

fn ssh_files(src: &Source) -> Vec<ExportedFile> {
    let mut out = vec![file("config", to_ssh_config(src), false)];
    let used: HashSet<_> = src.hosts.iter().filter_map(|h| h.key).map(|k| k.id.as_str()).collect();
    for k in &src.all.keys {
        let Some((name, text)) = src.keys.get(k.id.as_str()).zip(private(&k.value)) else { continue };
        let at = if used.contains(k.id.as_str()) { format!("keys/{name}") } else { format!("keys/unused/{name}") };
        out.push(file(at.clone(), format!("{}\n", text.trim_end()), true));
        for (end, text) in [(".pub", Some(&k.value.public_key)), ("-cert.pub", k.value.certificate.as_ref())] {
            if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
                out.push(file(format!("{at}{end}"), format!("{}\n", t.trim()), false));
            }
        }
    }
    if !src.all.known_hosts.is_empty() {
        out.push(file("known_hosts", to_known_hosts(src), false));
    }
    out
}

/// Same columns that `csv` reads, and Termius too.
fn to_csv(src: &Source) -> String {
    let mut w = csv::Writer::from_writer(vec![]);
    let mut head = vec!["Groups", "Label", "Tags", "Hostname/IP", "Protocol", "Port", "Username", "Notes"];
    head.extend(src.secrets.then_some("Password"));
    let _ = w.write_record(&head);
    for h in &src.hosts {
        let protocol = match h.protocol() {
            Protocol::Telnet => "telnet",
            Protocol::Mosh => "mosh",
            Protocol::Serial | Protocol::Local => continue,
            Protocol::Ssh => "ssh",
        };
        let (user, password, port) = h.login();
        // The path uses slashes, so names cannot contain them.
        let groups: Vec<_> = h.path.iter().map(|g| g.replace(['/', '\\'], "-")).collect();
        let mut row = vec![
            groups.join("/"),
            h.host.label.clone(),
            h.host.tags.join(";"),
            h.host.address.clone(),
            protocol.into(),
            port.to_string(),
            user.unwrap_or_default().into(),
            h.host.notes.clone(),
        ];
        row.extend(src.secrets.then(|| password.unwrap_or_default().into()));
        let _ = w.write_record(&row);
    }
    String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
}

pub(crate) const MARK: &str = "keymoor";
/// Version 0.9 wrote this.
pub(crate) const OLD_MARK: &str = "kodescape-shell";
pub(crate) const LISTS: [(&str, Kind); 8] = [
    ("groups", Kind::Group), ("hosts", Kind::Host), ("keys", Kind::Key), ("identities", Kind::Identity),
    ("snippet_folders", Kind::SnippetFolder), ("snippets", Kind::Snippet), ("port_forwardings", Kind::PortRule), ("known_hosts", Kind::KnownHost),
];
fn to_json(src: &Source) -> String {
    use serde_json::Value;
    let mut all = serde_json::Map::from_iter([("format".to_owned(), MARK.into()), ("version".to_owned(), 1.into())]);
    let mut lists: HashMap<Kind, Vec<Value>> = HashMap::new();
    for (kind, id, mut m) in src.all.clone().into_items() {
        m.retain(|k, v| {
            let secret = ["password", "proxy_password", "telnet_password", "private_key", "passphrase"].contains(&k.as_str());
            !v.is_null() && (src.secrets || !secret) && k != "cloud_account_id"
        });
        m.insert("id".into(), id.into());
        lists.entry(kind).or_default().push(m.into());
    }
    for (name, kind) in LISTS {
        all.insert(name.into(), lists.remove(&kind).unwrap_or_default().into());
    }
    serde_json::to_string_pretty(&all).unwrap_or_default()
}

fn to_known_hosts(src: &Source) -> String {
    let lines = src.all.known_hosts.iter().map(|k| &k.value).filter(|k| !k.address.contains(char::is_whitespace));
    // Older entries keep the words after the key.
    let key = |k: &str| k.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    lines.map(|k| format!("{} {}\n", k.address, key(&k.public_key))).collect()
}

pub(crate) fn at(host: &str, port: u16) -> String {
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
}
pub(crate) fn bind(r: &PortRule) -> &str {
    if r.bind_address.is_empty() { "127.0.0.1" } else { &r.bind_address }
}

/// An OpenSSH client configuration. Passwords have no place in one and are left out.
fn to_ssh_config(src: &Source) -> String {
    let mut out = String::new();
    for h in src.hosts.iter().filter(|h| h.is_ssh()) {
        let s = &h.settings;
        let mut line = |key: &str, value: String| {
            // A line break in a shared label or address must not become a new instruction.
            if !value.chars().any(char::is_control) && !value.is_empty() {
                out.push_str(&format!("{}{key} {value}\n", if key == "Host" { "" } else { "    " }));
            }
        };
        // Some versions of ssh refuse names that are not ASCII, so the address works as well.
        let second = if h.alias.is_ascii() || !plain(&h.host.address) { String::new() } else { format!(" {}", h.host.address) };
        line("Host", h.alias.clone() + &second);
        line("HostName", word(&h.host.address));
        s.port.into_iter().for_each(|p| line("Port", p.to_string()));
        s.username.iter().for_each(|u| line("User", word(u)));
        if let Some(name) = h.key.and_then(|k| src.keys.get(k.id.as_str())) {
            line("IdentityFile", word(&format!("{PLACE}/keys/{name}")));
        }
        let jumps: Vec<_> = s.jump_host_ids.iter().flatten().filter_map(|j| src.host(j)).map(|j| j.alias.clone()).collect();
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
        for r in src.rules(h.id) {
            let (key, target) = match r.kind {
                RuleKind::Local => ("LocalForward", at(&r.target_host, r.target_port)),
                RuleKind::Remote => ("RemoteForward", at(&r.target_host, r.target_port)),
                RuleKind::Dynamic => ("DynamicForward", String::new()),
            };
            line(key, format!("{} {target}", at(bind(r), r.bind_port)).trim_end().into());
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
/// What the registry editor of Windows expects.
fn utf16(text: &str) -> Vec<u8> {
    [0xfeff].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{csv, ssh_config::ssh_config, Import};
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

    fn text(i: &Import, format: ExportFormat, secrets: bool) -> String {
        crate::decode(&export(i, format, secrets)[0].data)
    }

    #[test]
    fn a_line_of_only_an_equals_sign_is_no_app() {
        let files = [("a.txt".into(), b"a\n=\nb".to_vec())].into();
        assert!(crate::apps::read(&files, None, &[]).map_or(true, |(apps, _)| apps.is_empty()));
    }

    #[test]
    fn reads_an_export_from_before_the_rename() {
        let old = text(&source(), ExportFormat::Json, true).replace(MARK, OLD_MARK);
        assert!(old.contains(OLD_MARK) && !old.contains(MARK));
        let files = [("kodescape-shell.json".into(), old.into_bytes())].into();
        let (apps, back) = crate::apps::read(&files, None, &[]).unwrap();
        assert_eq!(apps, ["Keymoor"]);
        assert_eq!(back.hosts[0].value.settings.password.as_deref(), Some("secret"));
        assert_eq!(back.rules.len(), 1);
    }

    #[test]
    fn ssh_config_survives_a_round_trip() {
        let i = source();
        let files: BTreeMap<_, _> = export(&i, ExportFormat::SshConfig, true).into_iter().map(|f| (f.name.into(), f.data)).collect();
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("config");
        std::fs::write(&file, &files[std::path::Path::new("config")]).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("secret") && !text.contains("ProxyCommand"), "{text}");
        let back = ssh_config(&files, "config").unwrap();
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
        assert!(!text(&i, ExportFormat::Csv, false).contains("secret"));
        let back = csv(&text(&i, ExportFormat::Csv, true)).unwrap();
        assert_eq!((back.hosts.len(), back.groups.len()), (3, 2));
        assert_eq!(back.hosts[0].value.settings.password.as_deref(), Some("secret"));
    }

    const KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nNOT-A-REAL-KEY\n-----END OPENSSH PRIVATE KEY-----\n";
    /// With a key, a login of its own, and texts that are special somewhere.
    fn hard() -> Import {
        let mut i = Import::default();
        let group_id = i.group(&["Büro & Co", "a <b> #1"]);
        let key = crate::push(&mut i.keys, SshKey { label: "my key".into(), private_key: Some(KEY.into()), passphrase: Some("hidden-phrase".into()), ..Default::default() });
        let login = crate::push(&mut i.identities, vault_model::Identity { label: "ops".into(), username: "ops".into(), password: Some("hidden-one".into()), ..Default::default() });
        let host = |label: &str, address: &str, settings| Host { label: label.into(), address: address.into(), settings, ..Default::default() };
        let jump = crate::push(&mut i.hosts, host("jump", "2001:db8::1", Settings { port: Some(2200), identity_id: Some(login), ..Default::default() }));
        let odd = r#"hidden "ä" 'q' \\ %20 & <x> #;=, $a `b`"#;
        let web = Settings { username: Some("deploy".into()), password: Some(odd.into()), jump_host_ids: Some(vec![jump]), ..Default::default() };
        let web = crate::push(&mut i.hosts, Host { group_id, notes: "one\ntwo".into(), ..host("wéb 1: \"x\"", "web.example.com", web) });
        crate::push(&mut i.hosts, host("key host", "k.example.com", Settings { username: Some("me".into()), key_id: Some(key), ..Default::default() }));
        crate::push(&mut i.hosts, host("switch", "10.0.0.9", Settings { protocol: Some(Protocol::Telnet), ..Default::default() }));
        crate::push(&mut i.rules, PortRule { label: "db".into(), kind: RuleKind::Local, host_id: web, bind_port: 81, bind_address: "127.0.0.1".into(), target_host: "db".into(), target_port: 82, ..Default::default() });
        i
    }

    #[test]
    fn every_format_can_be_read_back() {
        use ExportFormat::*;
        let i = hard();
        let odd = i.hosts[1].value.settings.password.clone();
        for format in [SshConfig, Csv, Json, Putty, Tabby, RoyalTs, ITerm, Termix, Electerm, FileZilla, WinScp, Remmina, Ansible, Everything] {
            let zip = pack(export(&i, format, true), "x").unwrap();
            let (apps, back) = crate::read(&BTreeMap::from([(zip.name.clone(), zip.data)]), None, &[]).unwrap_or_else(|e| panic!("{format:?}: {e}"));
            assert_eq!(apps.len(), 1, "{format:?}: {apps:?}");
            let find = |a: &str| back.hosts.iter().find(|h| h.value.address == a).unwrap_or_else(|| panic!("{format:?} lost {a}"));
            let (web, jump, key) = (find("web.example.com"), find("2001:db8::1"), find("k.example.com"));
            let s = &web.value.settings;
            assert_eq!(s.username.as_deref(), Some("deploy"), "{format:?}");
            assert_eq!((jump.value.settings.port, key.value.settings.username.as_deref()), (Some(2200), Some("me")), "{format:?}");
            // The others have no place for a password.
            if !matches!(format, SshConfig | Putty | ITerm | Remmina) {
                assert_eq!(s.password, odd, "{format:?}");
            }
            if !matches!(format, Csv | Putty | RoyalTs | FileZilla) {
                assert_eq!(s.jump_host_ids, Some(vec![jump.id.clone()]), "{format:?}");
            }
            if !matches!(format, SshConfig | Putty | Ansible) {
                let last = back.groups.iter().find(|g| Some(&g.id) == web.value.group_id.as_ref()).unwrap_or_else(|| panic!("{format:?} lost the group"));
                assert_eq!(last.value.label, "a <b> #1", "{format:?}");
            }
            if matches!(format, Json | Everything | SshConfig | Termix | Electerm) {
                assert_eq!(back.keys.len(), 1, "{format:?}");
                assert_eq!(key.value.settings.key_id.as_ref(), Some(&back.keys[0].id), "{format:?}");
                assert_eq!(back.keys[0].value.private_key.as_deref(), Some(KEY), "{format:?}");
            }
            if matches!(format, Json | Everything | SshConfig | Putty | Tabby | Electerm) {
                assert_eq!((back.rules.len(), back.rules[0].value.target_port), (1, 82), "{format:?}");
            }
        }
    }

    #[test]
    fn without_secrets_there_are_none() {
        let i = hard();
        for f in export(&i, ExportFormat::Everything, false) {
            let text = crate::decode(&f.data);
            assert!(!text.contains("hidden") && !text.contains("PRIVATE KEY-") && !f.private, "{}: {text}", f.name);
        }
    }

    #[test]
    fn termix_gets_a_hundred_at_a_time() {
        let mut i = Import::default();
        let jump = crate::push(&mut i.hosts, Host { label: "j".into(), address: "j".into(), ..Default::default() });
        for n in 0..250 {
            let settings = Settings { jump_host_ids: (n % 2 == 0).then(|| vec![jump.clone()]), ..Default::default() };
            crate::push(&mut i.hosts, Host { label: n.to_string(), address: format!("h{n}"), settings, ..Default::default() });
        }
        let files = export(&i, ExportFormat::Termix, true);
        let mut all = 0;
        for f in &files {
            let v: serde_json::Value = serde_json::from_slice(&f.data).unwrap();
            let hosts = v["hosts"].as_array().unwrap();
            assert!(hosts.len() <= 100, "{}", hosts.len());
            assert!(hosts.iter().all(|h| h["name"] == "j" || h["name"].as_str().unwrap().parse::<u32>().unwrap() % 2 == 1 || h["jumpHosts"].as_array().unwrap().len() == 1));
            all += hosts.iter().filter(|h| h["name"] != "j").count();
        }
        assert_eq!((files.len(), all), (3, 250));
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
