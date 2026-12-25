//! Importers never fail as a whole: what cannot be understood is left out and listed in `warnings`.

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();

mod apps;
mod chromium;
mod export;
mod known;
mod managers;
mod ssh_config;
mod table;
mod termius;
mod writers;

pub use apps::{read, sources, ImportSource};
pub use export::{export, pack, targets, ExportFormat, ExportTarget, ExportedFile};
pub use known::known_hosts;
pub use table::csv;
pub use chromium::{database_files, Files};
pub use termius::{termius, termius_files};

use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use vault_model::{Group, Host, Identity, Kind, KnownHost, PortRule, Settings, Snippet, SnippetFolder, SshKey};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("this file is not in the expected format")]
    Format,
    #[error("the file could not be read: {0}")]
    Read(#[from] std::io::Error),
    #[error("the key does not fit this data")]
    Key,
    #[error("no program that this app knows writes files like this")]
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry<T> {
    pub id: String,
    pub value: T,
}

#[derive(Clone, Debug, Default)]
pub struct Import {
    pub groups: Vec<Entry<Group>>,
    pub hosts: Vec<Entry<Host>>,
    pub keys: Vec<Entry<SshKey>>,
    pub identities: Vec<Entry<Identity>>,
    pub snippet_folders: Vec<Entry<SnippetFolder>>,
    pub snippets: Vec<Entry<Snippet>>,
    pub rules: Vec<Entry<PortRule>>,
    pub known_hosts: Vec<Entry<KnownHost>>,
    pub warnings: Vec<String>,
    /// Passwords are missing because the other program protects them with one of its own.
    pub locked: bool,
}

/// New ids of entries that turned out to be in the vault, with the ids they have there.
#[derive(Default)]
struct Moved(HashMap<String, String>);

impl Moved {
    fn keep(&mut self, id: &str, existing: Option<&String>) -> bool {
        self.0.extend(existing.map(|e| (id.to_owned(), e.clone())));
        existing.is_none()
    }
    fn leave_out<T>(&mut self, list: &mut Vec<Entry<T>>, existing: &[Entry<T>], same: impl Fn(&T, &T) -> bool) {
        list.retain(|a| self.keep(&a.id, existing.iter().find(|b| same(&a.value, &b.value)).map(|b| &b.id)));
    }
    fn update<'a>(&self, ids: impl IntoIterator<Item = &'a mut String>) {
        for id in ids {
            if let Some(n) = self.0.get(id) {
                id.clone_from(n);
            }
        }
    }
    fn settings(&self, s: &mut Settings) {
        self.update([&mut s.identity_id, &mut s.key_id, &mut s.startup_snippet_id].into_iter().flatten());
        self.update(s.jump_host_ids.iter_mut().chain(&mut s.agent_key_ids).flatten());
    }
}

impl Import {
    pub fn is_empty(&self) -> bool {
        self.hosts.is_empty() && self.keys.is_empty() && self.known_hosts.is_empty() && self.identities.is_empty() && self.snippets.is_empty()
    }

    fn warn(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.warnings.contains(&text) {
            self.warnings.push(text);
        }
    }

    fn group(&mut self, path: &[&str]) -> Option<String> {
        let mut parent: Option<String> = None;
        for name in path.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
            let found = self.groups.iter().find(|g| g.value.parent_id == parent && g.value.label == name);
            parent = Some(match found {
                Some(g) => g.id.clone(),
                None => push(&mut self.groups, Group { label: name.into(), parent_id: parent, ..Default::default() }),
            });
        }
        parent
    }

    /// Leaves out what is already in the vault, so importing twice adds nothing. The rest then refers
    /// to the existing entries. Returns the number of hosts left out.
    pub fn skip_existing(&mut self, existing: &Import) -> usize {
        self.skip_existing_as(existing, true)
    }
    /// Programs shorten names in different ways, so between their files only the login counts.
    fn skip_existing_as(&mut self, existing: &Import, by_name: bool) -> usize {
        let label = |h: &Host| if by_name { h.label.clone() } else { String::new() };
        let same = |h: &Host| (h.address.to_lowercase(), h.settings.port.unwrap_or(22), h.settings.username.clone().unwrap_or_default(), label(h));
        let known: HashMap<_, _> = existing.hosts.iter().map(|e| (same(&e.value), e.id.clone())).collect();
        let mut moved = Moved::default();
        self.hosts.retain(|h| moved.keep(&h.id, known.get(&same(&h.value))));
        let hosts = moved.0.len();

        moved.leave_out(&mut self.keys, &existing.keys, |a, b| a.private_key == b.private_key && a.public_key == b.public_key);
        moved.leave_out(&mut self.snippet_folders, &existing.snippet_folders, |a, b| a.label == b.label);
        for s in &mut self.snippets {
            moved.update(s.value.folder_id.iter_mut().chain(&mut s.value.target_host_ids));
        }
        moved.leave_out(&mut self.snippets, &existing.snippets, |a, b| (&a.label, &a.script, &a.folder_id) == (&b.label, &b.script, &b.folder_id));
        for i in &mut self.identities {
            moved.update(&mut i.value.key_id);
        }
        moved.leave_out(&mut self.identities, &existing.identities, |a, b| a == b);
        // Parents come before their children in the list.
        self.groups.retain_mut(|g| {
            moved.update(&mut g.value.parent_id);
            moved.settings(&mut g.value.settings);
            let same = |b: &&Entry<Group>| (&b.value.label, &b.value.parent_id, &b.value.settings) == (&g.value.label, &g.value.parent_id, &g.value.settings);
            moved.keep(&g.id, existing.groups.iter().find(same).map(|b| &b.id))
        });
        for h in &mut self.hosts {
            moved.update(&mut h.value.group_id);
            moved.settings(&mut h.value.settings);
        }
        for r in &mut self.rules {
            moved.update([&mut r.value.host_id]);
        }
        let place = |r: &PortRule| (r.host_id.clone(), r.kind, r.bind_port, r.target_host.clone(), r.target_port);
        moved.leave_out(&mut self.rules, &existing.rules, |a, b| place(a) == place(b));
        moved.leave_out(&mut self.known_hosts, &existing.known_hosts, |a, b| a == b);

        if hosts > 0 {
            let mut used: HashSet<_> = self.hosts.iter().filter_map(|h| h.value.group_id.clone()).collect();
            for g in self.groups.iter().rev() {
                if used.contains(&g.id) {
                    used.extend(g.value.parent_id.clone());
                }
            }
            self.groups.retain(|g| used.contains(&g.id));
        }
        hosts
    }

    fn append(&mut self, mut other: Import) {
        // The same folders in both become one.
        let mut moved = Moved::default();
        other.groups.retain_mut(|g| {
            moved.update(&mut g.value.parent_id);
            let same = |b: &&Entry<Group>| b.value.label == g.value.label && b.value.parent_id == g.value.parent_id;
            moved.keep(&g.id, self.groups.iter().find(same).map(|b| &b.id))
        });
        other.hosts.iter_mut().for_each(|h| moved.update(&mut h.value.group_id));
        self.groups.extend(other.groups);
        self.hosts.extend(other.hosts);
        self.keys.extend(other.keys);
        self.identities.extend(other.identities);
        self.snippet_folders.extend(other.snippet_folders);
        self.snippets.extend(other.snippets);
        self.rules.extend(other.rules);
        self.known_hosts.extend(other.known_hosts);
        other.warnings.into_iter().for_each(|w| self.warn(w));
        self.locked |= other.locked;
    }
    /// Gives every entry a new id.
    fn renew(&mut self) {
        fn all<T>(moved: &mut Moved, list: &mut [Entry<T>]) {
            for e in list {
                let id = uuid::Uuid::new_v4().simple().to_string();
                moved.0.insert(std::mem::replace(&mut e.id, id.clone()), id);
            }
        }
        let mut moved = Moved::default();
        all(&mut moved, &mut self.groups);
        all(&mut moved, &mut self.hosts);
        all(&mut moved, &mut self.keys);
        all(&mut moved, &mut self.identities);
        all(&mut moved, &mut self.snippet_folders);
        all(&mut moved, &mut self.snippets);
        all(&mut moved, &mut self.rules);
        all(&mut moved, &mut self.known_hosts);
        for g in &mut self.groups {
            moved.update(&mut g.value.parent_id);
            moved.settings(&mut g.value.settings);
        }
        for h in &mut self.hosts {
            moved.update(&mut h.value.group_id);
            moved.settings(&mut h.value.settings);
        }
        self.identities.iter_mut().for_each(|i| moved.update(&mut i.value.key_id));
        self.snippets.iter_mut().for_each(|s| moved.update(s.value.folder_id.iter_mut().chain(&mut s.value.target_host_ids)));
        self.rules.iter_mut().for_each(|r| moved.update([&mut r.value.host_id]));
    }

    pub fn into_items(self) -> Vec<(Kind, String, Map<String, Value>)> {
        fn add<T: Serialize>(out: &mut Vec<(Kind, String, Map<String, Value>)>, kind: Kind, list: Vec<Entry<T>>) {
            for e in list {
                if let Ok(Value::Object(m)) = serde_json::to_value(&e.value) {
                    out.push((kind, e.id, m));
                }
            }
        }
        let mut out = vec![];
        add(&mut out, Kind::Group, self.groups);
        add(&mut out, Kind::Key, self.keys);
        add(&mut out, Kind::Identity, self.identities);
        add(&mut out, Kind::SnippetFolder, self.snippet_folders);
        add(&mut out, Kind::Snippet, self.snippets);
        add(&mut out, Kind::Host, self.hosts);
        add(&mut out, Kind::PortRule, self.rules);
        add(&mut out, Kind::KnownHost, self.known_hosts);
        out
    }
}

fn push<T>(list: &mut Vec<Entry<T>>, value: T) -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    list.push(Entry { id: id.clone(), value });
    id
}

/// Text of a file that may be UTF-8 or, as Windows programs like it, UTF-16.
pub fn decode(bytes: &[u8]) -> String {
    let utf16 = |f: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| f(*c)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => utf16(u16::from_le_bytes),
        [0xfe, 0xff, ..] => utf16(u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into(),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.into(),
            // Latin-1: every byte is the character of the same number.
            Err(_) => bytes.iter().map(|b| *b as char).collect(),
        },
    }
}

/// `user@host:port`, `ssh://…`, `[v6]:port`, or a bare IPv6 address.
fn parse_address(s: &str) -> (Option<String>, String, Option<u16>) {
    let s = s.trim();
    let s = s.strip_prefix("ssh://").map_or(s, |r| r.split('/').next().unwrap_or(r));
    let (user, rest) = match s.rsplit_once('@') {
        Some((u, r)) if !u.is_empty() => (Some(u.to_owned()), r),
        _ => (None, s),
    };
    if let Some((h, p)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        return (user, h.into(), p.strip_prefix(':').and_then(|p| p.parse().ok()));
    }
    match rest.split_once(':') {
        Some((h, p)) if !p.contains(':') => match p.parse() {
            Ok(p) => (user, h.into(), Some(p)),
            Err(_) => (user, rest.into(), None),
        },
        _ => (user, rest.into(), None),
    }
}
