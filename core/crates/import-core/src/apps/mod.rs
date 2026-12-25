//! What other programs save, recognised by its content, so nobody has to know what a file is called.

mod ansible;
mod asbru;
mod command;
mod files;
mod json;
mod putty;
mod secrets;

mod trees;

pub(crate) use {json::is_ssh, secrets::to_winscp};


use crate::{decode, push, Files, Import, ImportError};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use vault_model::{Host, Protocol, Settings};

/// In the order they are read: when several name the same server, the first one counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    KodescapeShell,
    Termix,
    Electerm,
    Tabby,
    MRemoteNg,
    WinScp,
    FileZilla,
    SecureCrtFolder,
    SecureCrt,
    Xshell,
    FinalShell,
    Remmina,
    RoyalTs,
    Asbru,
    MobaXterm,
    SshConfig,
    Putty,
    PuttyFiles,
    SuperPutty,
    WindTerm,
    Muon,
    Cyberduck,
    ITerm,
    WindowsTerminal,
    Ansible,
    Csv,
    KnownHosts,
}
impl App {
    pub fn name(self) -> &'static str {
        match self {
            Self::KodescapeShell => "Kodescape Shell",
            Self::Termix => "Termix",
            Self::Electerm => "electerm",
            Self::Tabby => "Tabby",
            Self::MRemoteNg => "mRemoteNG",
            Self::WinScp => "WinSCP",
            Self::FileZilla => "FileZilla",
            Self::SecureCrt | Self::SecureCrtFolder => "SecureCRT",
            Self::Xshell => "Xshell",
            Self::FinalShell => "FinalShell",
            Self::Remmina => "Remmina",
            Self::RoyalTs => "Royal TS",
            Self::Asbru => "Ásbrú",
            Self::MobaXterm => "MobaXterm",
            Self::SshConfig => "SSH config",
            Self::Putty | Self::PuttyFiles => "PuTTY",
            Self::SuperPutty => "SuperPuTTY",
            Self::WindTerm => "WindTerm",
            Self::Muon => "Muon",
            Self::Cyberduck => "Cyberduck",
            Self::ITerm => "iTerm2",
            Self::WindowsTerminal => "Windows Terminal",
            Self::Ansible => "Ansible",
            Self::Csv => "CSV",
            Self::KnownHosts => "known hosts",
        }
    }
}

#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(Clone, Debug, serde::Serialize)]
pub struct ImportSource {
    pub name: String,
    /// Where its files are, or how to get them.
    pub hint: String,
}
/// What can be read, for the user to look up. Nobody has to choose one.
pub fn sources() -> Vec<ImportSource> {
    [
        ("Ansible", "The inventory, as INI or YAML."),
        ("Ásbrú Connection Manager", "An exported .yml file, or asbru.yml from ~/.config/asbru."),
        ("CSV table", "The first line names the columns, such as Label, Address, Port, Username, Password, Group and Tags."),
        ("Cyberduck", "The .duck files from its bookmarks folder, or bookmarks that you dragged out of its window."),
        ("electerm", "Bookmarks, Export."),
        ("FileZilla", "File, Export, Site Manager entries. Or the file sitemanager.xml."),
        ("FinalShell", "The folder conn, which holds one JSON file for every connection."),
        ("iTerm2", "Settings, Profiles, Other Actions, Save All Profiles as JSON. Profiles that run ssh are read."),
        ("Kodescape Shell", "The JSON file or the archive that Export writes."),
        ("known_hosts", "The file from your .ssh folder. Only servers that are in your vault are taken over."),
        ("MobaXterm", "Export the sessions as .mxtsessions, or choose MobaXterm.ini. Its saved passwords cannot be read."),
        ("mRemoteNG", "File, Export, or the file confCons.xml."),
        ("Muon and Snowflake", "The file session-store.json from the folder muon-ssh or snowflake-ssh in your home folder."),
        ("PuTTY and KiTTY", "In Windows, export HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY with regedit. On Linux, choose the folder ~/.putty; for a portable KiTTY, its folder Sessions."),
        ("Remmina", "The folder ~/.local/share/remmina. Choose remmina.pref from ~/.config/remmina too, so that passwords can be read."),
        ("Royal TS and TSX", "The .rtsz document without encryption, or an export as JSON."),
        ("SecureCRT", "Tools, Export Settings. Or the folder Config, which also holds the passwords."),
        ("SSH config", "The folder .ssh in your home folder, with its config, keys and known hosts. It is hidden: Shift-Command-Period shows it on a Mac, Ctrl-H on Linux."),
        ("SuperPuTTY", "The file Sessions.XML."),
        ("Tabby", "The file config.yaml. With a vault, also its passwords, once you enter the vault's own password."),
        ("Termix", "Its export of hosts as JSON."),
        ("Windows Terminal", "Settings, Open JSON file. Profiles that run ssh are read."),
        ("WindTerm", "The file user.sessions from its profile folder."),
        ("WinSCP", "Tools, Export Configuration, or the file WinSCP.ini."),
        ("Xshell", "File, Export, which makes an .xts file, or its folder Sessions."),
    ]
    .map(|(name, hint)| ImportSource { name: name.into(), hint: hint.into() })
    .into()
}

/// A host as most programs describe one.
#[derive(Default)]
pub(crate) struct New {
    pub label: String,
    pub address: String,
    pub protocol: Protocol,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub password: Option<String>,
    /// The id of an imported key.
    pub key: Option<String>,
    pub group: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
}

pub(crate) struct Reader<'a> {
    pub out: Import,
    pub files: &'a Files,
    pub password: Option<&'a str>,
    keys: HashMap<String, Option<String>>,
    hops: Vec<String>,
    missing: BTreeSet<String>,
    skipped: BTreeMap<String, usize>,
    unread: usize,
}
impl<'a> Reader<'a> {
    fn new(files: &'a Files, password: Option<&'a str>) -> Self {
        let password = password.filter(|p| !p.is_empty());
        Self { out: Import::default(), files, password, keys: HashMap::new(), hops: vec![], missing: BTreeSet::new(), skipped: BTreeMap::new(), unread: 0 }
    }

    pub fn add(&mut self, n: New) -> String {
        let some = |t: Option<String>| t.filter(|t| !t.is_empty());
        let (user, password, port) = (some(n.user), some(n.password), n.port.filter(|p| *p > 0));
        let mut s = Settings { protocol: Some(n.protocol), key_id: n.key, ..Default::default() };
        if n.protocol == Protocol::Telnet {
            (s.telnet_port, s.telnet_username, s.telnet_password) = (port, user, password);
        } else {
            (s.port, s.username, s.password) = (port, user, password);
        }
        let label = if n.label.trim().is_empty() { n.address.clone() } else { n.label.trim().into() };
        push(&mut self.out.hosts, Host { label, address: n.address.trim().into(), group_id: n.group, tags: n.tags, notes: n.notes, settings: s, ..Default::default() })
    }
    pub fn settings(&mut self, id: &str) -> &mut Settings {
        let i = self.out.hosts.iter().position(|h| h.id == id).expect("a host that was just added");
        &mut self.out.hosts[i].value.settings
    }
    /// The host to hop through: one that is there already, or a new one.
    pub fn hop(&mut self, n: New) -> String {
        let port = n.port.unwrap_or(22);
        let same = |h: &Host| h.address == n.address && h.settings.port.unwrap_or(22) == port && (n.user.is_none() || h.settings.username == n.user);
        match self.out.hosts.iter().find(|h| same(&h.value)) {
            Some(h) => h.id.clone(),
            None => {
                let id = self.add(n);
                self.hops.push(id.clone());
                id
            }
        }
    }
    pub fn group(&mut self, path: &[&str]) -> Option<String> {
        self.out.group(path)
    }
    pub fn warn(&mut self, text: impl Into<String>) {
        self.out.warn(text);
    }
    /// An entry that is no SSH or Telnet server.
    pub fn skip(&mut self, kind: &str) {
        *self.skipped.entry(kind.to_uppercase()).or_default() += 1;
    }
    /// Notes that a password is there but cannot be read.
    pub fn open(&mut self, opened: Option<String>) -> Option<String> {
        self.unread += opened.is_none() as usize;
        opened
    }

    pub fn key_text(&mut self, label: &str, text: &str, passphrase: Option<&str>) -> Option<String> {
        if !is_key(text) {
            return None;
        }
        let text = format!("{}\n", text.trim());
        let known = self.out.keys.iter().find(|k| k.value.private_key.as_deref() == Some(&text));
        if let Some(k) = known {
            return Some(k.id.clone());
        }
        let k = crate::ssh_config::key(label.into(), text, None, passphrase.filter(|p| !p.is_empty()).map(Into::into));
        Some(push(&mut self.out.keys, k))
    }
    /// A key by the path it has on the other computer, if its file was chosen too.
    pub fn key_file(&mut self, path: &str, passphrase: Option<&str>) -> Option<String> {
        let path = path.trim().trim_start_matches("file://");
        let name = last(path);
        if name.is_empty() {
            return None;
        }
        if let Some(id) = self.keys.get(name) {
            return id.clone();
        }
        let files = self.files;
        let text = files.iter().filter(|(n, _)| last(n) == name).map(|(_, b)| decode(b)).find(|t| is_key(t));
        let id = text.and_then(|t| self.key_text(name, &t, passphrase));
        if id.is_none() {
            self.missing.insert(name.into());
        }
        self.keys.insert(name.into(), id.clone());
        id
    }

    /// A file may only describe a host after others already hop through it.
    fn join_hops(&mut self) {
        for hop in std::mem::take(&mut self.hops) {
            let Some(at) = self.out.hosts.iter().position(|h| h.id == hop) else { continue };
            let h = self.out.hosts[at].value.clone();
            let port = |h: &Host| h.settings.port.unwrap_or(22);
            let same = |e: &&crate::Entry<Host>| {
                let v = &e.value;
                e.id != hop && v.address == h.address && port(v) == port(&h) && (h.settings.username.is_none() || v.settings.username == h.settings.username)
            };
            let uses = |id: &str| self.out.hosts.iter().any(|e| e.id == id && e.value.settings.jump_host_ids.iter().flatten().any(|j| *j == hop));
            let Some(real) = self.out.hosts.iter().find(same).map(|e| e.id.clone()).filter(|id| !uses(id)) else { continue };
            self.out.hosts.remove(at);
            let all = self.out.hosts.iter_mut().flat_map(|e| e.value.settings.jump_host_ids.iter_mut().flatten());
            all.filter(|j| **j == hop).for_each(|j| j.clone_from(&real));
        }
    }

    fn finish(mut self) -> Import {
        self.join_hops();
        if !self.missing.is_empty() {
            let names = self.missing.iter().take(8).map(|m| format!("“{m}”")).collect::<Vec<_>>().join(", ");
            let more = self.missing.len().saturating_sub(8);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            self.out.warn(format!("Keys that some hosts use were not among the chosen files: {names}{more}. Choose them together with this file, or add them under Keys."));
        }
        if !self.skipped.is_empty() {
            let kinds = self.skipped.iter().map(|(k, n)| if *n > 1 { format!("{n} × {k}") } else { k.clone() }).collect::<Vec<_>>().join(", ");
            self.out.warn(format!("Left out, because this app cannot open them: {kinds}."));
        }
        if self.unread > 0 {
            let some = if self.unread == 1 { "One saved password".into() } else { format!("{} saved passwords", self.unread) };
            self.out.warn(format!("{some} could not be read."));
        }
        self.out
    }
}

fn is_key(text: &str) -> bool {
    text.lines().any(|l| l.starts_with("-----BEGIN ") && l.trim_end().ends_with("PRIVATE KEY-----")) || text.trim_start().starts_with("PuTTY-User-Key-File-")
}
/// The last part of a path from any system.
fn last(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
/// The folders a session's file is in, without those the program itself makes.
fn folders(path: &str) -> Vec<&str> {
    let mut all: Vec<_> = path.split('/').collect();
    all.pop();
    match all.iter().rposition(|p| p.eq_ignore_ascii_case("sessions")) {
        Some(at) => all.split_off(at + 1),
        None => all,
    }
}
pub(crate) fn protocol(name: &str) -> Option<Protocol> {
    match name.trim().to_lowercase().as_str() {
        "ssh" | "ssh1" | "ssh2" | "sshnet" | "sftp" | "scp" | "" => Some(Protocol::Ssh),
        "telnet" => Some(Protocol::Telnet),
        "mosh" => Some(Protocol::Mosh),
        _ => None,
    }
}
fn text<'v>(v: &'v Value, key: &str) -> Option<&'v str> {
    v.get(key)?.as_str().filter(|t| !t.trim().is_empty())
}
fn owned(v: &Value, key: &str) -> Option<String> {
    text(v, key).map(Into::into)
}
fn port(v: &Value, key: &str) -> Option<u16> {
    let v = v.get(key)?;
    v.as_u64().and_then(|n| n.try_into().ok()).or_else(|| v.as_str()?.trim().parse().ok()).filter(|p| *p > 0)
}
fn list<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v.get(key).and_then(Value::as_array).map_or(&[], |l| l)
}
/// JSON as people write it by hand: with comments, and commas after the last entry.
fn json_of(text: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str(text) {
        return Some(v);
    }
    let (mut out, mut chars) = (String::with_capacity(text.len()), text.chars().peekable());
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                out.push(c);
                out.extend(chars.next());
            }
            '"' => {
                quoted = !quoted;
                out.push(c);
            }
            '/' if !quoted && chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            '/' if !quoted && chars.peek() == Some(&'*') => {
                chars.next();
                let mut before = ' ';
                for c in chars.by_ref() {
                    if before == '*' && c == '/' {
                        break;
                    }
                    before = c;
                }
            }
            ']' | '}' if !quoted => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                }
                out.push(c);
            }
            c => out.push(c),
        }
    }
    serde_json::from_str(&out).ok()
}
fn yaml_of(text: &str) -> Option<Value> {
    serde_saphyr::from_str(text).ok()
}
fn xml_of(text: &str) -> Option<roxmltree::Document<'_>> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    roxmltree::Document::parse_with_options(text, options).ok()
}

fn detect(name: &str, text: &str) -> Option<App> {
    let t = text.trim_start();
    let has = |s: &str| text.contains(s);
    let line = |s: &str| text.lines().any(|l| l.trim_start().starts_with(s));
    if t.starts_with(['{', '[']) {
        if let Some(v) = json_of(text) {
            return json::kind(&v);
        }
    }
    if t.starts_with('<') {
        let doc = xml_of(text)?;
        let root = doc.root_element();
        return match root.tag_name().name() {
            "Connections" => Some(App::MRemoteNg),
            "FileZilla3" => Some(App::FileZilla),
            "ArrayOfSessionData" => Some(App::SuperPutty),
            "VanDyke" => Some(App::SecureCrt),
            "RTSZDocument" => Some(App::RoyalTs),
            "plist" if has("<key>Hostname</key>") && has("<key>Protocol</key>") => Some(App::Cyberduck),
            _ => None,
        };
    }
    if has(r"\PuTTY\Sessions\") || has(r"\KiTTY\Sessions\") {
        return Some(App::Putty);
    }
    if line(r"[Sessions\") {
        return Some(App::WinScp);
    }
    if line("[Bookmarks]") || line("[Bookmarks_") {
        return Some(App::MobaXterm);
    }
    if line("[CONNECTION]") && line("[SessionInfo]") {
        return Some(App::Xshell);
    }
    if line("[remmina]") {
        return Some(App::Remmina);
    }
    if line("S:\"Hostname\"=") {
        return Some(App::SecureCrtFolder);
    }
    if !line("[") && ((line("HostName=") && line("Protocol=")) || (line(r"HostName\") && line(r"Protocol\"))) {
        return Some(App::PuttyFiles);
    }
    if line("environments:") && has("__PAC__") {
        return Some(App::Asbru);
    }
    if line("profiles:") && (has("ssh:") || has("type: ssh") || has("type: telnet")) || line("vault:") && has("keySalt:") {
        return Some(App::Tabby);
    }
    if ansible::is_one(name, text) {
        return Some(App::Ansible);
    }
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let mut real = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let first = words(real.clone().next()?);
    let is_type = |w: Option<&String>| w.is_some_and(|w| ["ssh-", "ecdsa-", "sk-"].iter().any(|t| w.starts_with(t)));
    if is_type(first.get(1)) || (first[0].starts_with('@') && is_type(first.get(2))) {
        return Some(App::KnownHosts);
    }
    if real.any(|l| matches!(words(&l.replace('=', " ").to_lowercase())[0].as_str(), "host" | "include" | "match")) {
        return Some(App::SshConfig);
    }
    crate::csv(text).is_ok_and(|i| !i.is_empty()).then_some(App::Csv)
}

const MOST: u64 = 64 << 20;
/// Opens archives, such as those Xshell makes.
fn unpacked(files: &Files) -> Files {
    let mut all = Files::new();
    let mut left = MOST;
    for (name, data) in files {
        if !data.starts_with(b"PK\x03\x04") {
            all.insert(name.clone(), data.clone());
            continue;
        }
        let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(data)) else { continue };
        for i in 0..zip.len() {
            let Ok(f) = zip.by_index(i) else { continue };
            if f.is_dir() {
                continue;
            }
            let Ok(name) = f.name().map(|n| n.replace('\\', "/")) else { continue };
            let mut data = vec![];
            use std::io::Read;
            if f.take(left).read_to_end(&mut data).is_ok() {
                left -= data.len() as u64;
                all.insert(name, data);
            }
        }
    }
    all
}

/// Reads files of any known program, also several at once, a folder or an archive. `password` is
/// the one the other program protects its file with. `addresses` are those of [`crate::known_hosts`].
pub fn read(files: &Files, password: Option<&str>, addresses: &[String]) -> Result<(Vec<&'static str>, Import), ImportError> {
    let files = &unpacked(files);
    let mut found: BTreeMap<App, Vec<&str>> = BTreeMap::new();
    for (name, data) in files {
        let text = decode(data);
        if let Some(app) = (!is_key(&text)).then(|| detect(name, &text)).flatten() {
            found.entry(app).or_default().push(name);
        }
    }
    // Our own file holds all that the others next to it in an export do.
    if found.contains_key(&App::KodescapeShell) {
        found.retain(|a, _| *a == App::KodescapeShell);
    }
    let mut all = Import::default();
    let mut apps = vec![];
    for (app, names) in found {
        let mut one = one_app(files, app, &names, password, addresses)?;
        one.skip_existing_as(&all, false);
        all.append(one);
        if !apps.contains(&app.name()) {
            apps.push(app.name());
        }
    }
    // Keys on their own are worth having too.
    let mut r = Reader::new(files, password);
    for (name, data) in files {
        r.key_text(last(name), &decode(data), None);
    }
    r.out.skip_existing_as(&all, false);
    if !r.out.keys.is_empty() && apps.is_empty() {
        apps.push("keys");
    }
    all.append(r.out);
    if apps.is_empty() { Err(ImportError::Unknown) } else { Ok((apps, all)) }
}

fn one_app(files: &Files, app: App, names: &[&str], password: Option<&str>, addresses: &[String]) -> Result<Import, ImportError> {
    let mut r = Reader::new(files, password);
    if app == App::SshConfig {
        return ssh_files(files, names);
    }
    if app == App::KnownHosts {
        let mut all = Import::default();
        names.iter().for_each(|n| all.append(crate::known_hosts(&decode(&files[*n]), addresses)));
        return Ok(all);
    }
    for name in names {
        let text = &decode(&files[*name]);
        let json = || json_of(text).ok_or(ImportError::Format);
        match app {
            App::KodescapeShell => json::own(&mut r, &json()?),
            App::Termix => json::termix(&mut r, &json()?),
            App::Electerm => json::electerm(&mut r, &json()?),
            App::WindTerm => json::windterm(&mut r, &json()?),
            App::Muon => json::muon(&mut r, &json()?),
            App::FinalShell => json::finalshell(&mut r, &json()?),
            App::ITerm | App::WindowsTerminal => json::terminals(&mut r, &json()?),
            App::RoyalTs if text.trim_start().starts_with('{') => json::royal(&mut r, &json()?),
            App::RoyalTs => trees::royal(&mut r, text)?,
            App::MRemoteNg => trees::mremoteng(&mut r, text)?,
            App::FileZilla => trees::filezilla(&mut r, text)?,
            App::SuperPutty => trees::superputty(&mut r, text)?,
            App::SecureCrt => trees::securecrt(&mut r, text)?,
            App::Cyberduck => trees::cyberduck(&mut r, text)?,
            App::Tabby => files::tabby(&mut r, text)?,
            App::WinScp => files::winscp(&mut r, text),
            App::SecureCrtFolder => files::securecrt_folder(&mut r, name, text),
            App::Xshell => files::xshell(&mut r, name, text),
            App::Remmina => files::remmina(&mut r, text),
            App::MobaXterm => files::mobaxterm(&mut r, text),
            App::Putty => putty::registry(&mut r, text),
            App::PuttyFiles => putty::file(&mut r, name, text),
            App::Asbru => asbru::asbru(&mut r, text)?,
            App::Ansible => ansible::ansible(&mut r, text)?,
            App::Csv => r.out.append(crate::csv(text)?),
            App::SshConfig | App::KnownHosts => {}
        }
    }
    Ok(r.finish())
}

/// A folder has one `config`, which includes the others. Files without one stand for themselves.
fn ssh_files(files: &Files, names: &[&str]) -> Result<Import, ImportError> {
    let depth = |n: &&&str| n.matches('/').count();
    let main = names.iter().filter(|n| last(n) == "config").min_by_key(depth);
    let mut all = Import::default();
    for name in main.map_or(names, std::slice::from_ref) {
        let root = &name[..name.len() - last(name).len()];
        let near = files.iter().filter_map(|(n, d)| Some((n.strip_prefix(root)?.into(), d.clone()))).collect();
        let one = crate::ssh_config::ssh_config(&near, last(name))?;
        all.append(one);
    }
    Ok(all)
}
