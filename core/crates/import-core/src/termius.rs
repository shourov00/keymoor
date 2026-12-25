use crate::{chromium, known_hosts, Files, push, ssh_config::key, Entry, Import, ImportError};
use base64::{engine::general_purpose::STANDARD, Engine};
use poly1305::{universal_hash::KeyInit, Poly1305};
use salsa20::cipher::{KeyIvInit, StreamCipher};
use salsa20::XSalsa20;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use vault_model::{EnvVar, Group, Host, Identity, KeyStorage, PortRule, Protocol, ProxyKind, RuleKind, Settings, Snippet, SnippetFolder};

type Record = Map<String, Value>;

const NEW_ID: &str = "new_id";
const STORES: &[&str] = &[
    "aws_configs", "azure_configs", "digital_ocean_configs", "groups", "hardware_keys", "host_chains", "host_snippets", "hosts", "keys", "known_hosts",
    "multi_keys", "pf_rules", "port_knockings", "proxies", "snippets", "snippets_packages", "ssh_certificates", "ssh_config_identities",
    "ssh_config_identities_shared", "ssh_configs", "ssh_identities", "tag_hosts", "tags", "telnet_config_identities", "telnet_config_identities_shared",
    "telnet_configs", "workspace_templates",
];
/// Systems the app has a picture for. Others stay empty, so that they are found out when connecting.
const SYSTEMS: &[&str] = &[
    "ubuntu", "debian", "raspbian", "alpine", "arch", "manjaro", "fedora", "centos", "rhel", "rocky", "almalinux", "opensuse", "gentoo", "kali",
    "freebsd", "openbsd", "netbsd", "macos",
];

/// Reads the database of Termius for the desktop. It has no export, so this follows the format of
/// version 10. `local_key` is what Termius keeps in the system's keychain, as base64.
pub fn termius(folder: &Path, local_key: &str) -> Result<Import, ImportError> {
    termius_files(&chromium::database_files(folder)?, local_key)
}
pub fn termius_files(files: &Files, local_key: &str) -> Result<Import, ImportError> {
    let local_key: [u8; 32] = STANDARD.decode(local_key.trim()).ok().and_then(|k| k.try_into().ok()).ok_or(ImportError::Key)?;
    let found = chromium::read(files, "local_id")?;
    if !found.stores.contains_key("hosts") && found.damaged == 0 {
        return Err(ImportError::Format);
    }
    let (db, locked) = Db::open(found.stores, &local_key)?;
    let mut out = db.import();
    if found.damaged > 0 {
        out.warn(format!("{} parts of Termius's data could not be read.", found.damaged));
    }
    if !locked.is_empty() {
        let list: Vec<_> = locked.iter().map(|(store, n)| format!("{n} in {}", store.replace('_', " "))).collect();
        out.warn(format!("Termius's key does not open some fields, so they stay empty or are left out: {}.", list.join(", ")));
    }
    Ok(out)
}

/// `04 01`, a nonce of 24 bytes, then NaCl's secretbox.
fn decrypt(key: &[u8; 32], sealed: &[u8]) -> Option<String> {
    let (nonce, sealed) = sealed.strip_prefix(&[4, 1])?.split_first_chunk::<24>()?;
    let (tag, body) = sealed.split_first_chunk::<16>()?;
    let mut stream = XSalsa20::new(key.into(), nonce.into());
    let mut mac_key = [0; 32];
    stream.apply_keystream(&mut mac_key);
    if Poly1305::new(&mac_key.into()).compute_unpadded(body).as_slice() != tag {
        return None;
    }
    let mut plain = body.to_vec();
    stream.apply_keystream(&mut plain);
    String::from_utf8(plain).ok()
}

fn text(r: &Record, field: &str) -> Option<String> {
    r.get(field)?.as_str().filter(|s| !s.is_empty()).map(Into::into)
}
fn flag(r: &Record, field: &str) -> bool {
    r.get(field).and_then(Value::as_bool).unwrap_or(false)
}
fn port(r: &Record, field: &str) -> Option<u16> {
    let v = r.get(field)?;
    v.as_u64().and_then(|n| n.try_into().ok()).or_else(|| v.as_str()?.trim().parse().ok()).filter(|p| *p > 0)
}
fn new_id(r: &Record) -> String {
    text(r, NEW_ID).unwrap_or_default()
}

struct Db {
    stores: HashMap<String, Vec<Record>>,
    index: HashMap<(String, &'static str, String), usize>,
}

impl Db {
    /// Also returns how many fields of which store the key does not open.
    fn open(mut stores: HashMap<String, Vec<Record>>, key: &[u8; 32]) -> Result<(Self, BTreeMap<String, usize>), ImportError> {
        // The history can hold entries that were sealed with an earlier key.
        stores.retain(|name, _| STORES.contains(&name.as_str()));
        let (mut opened, mut locked) = (0, BTreeMap::new());
        let mut index = HashMap::new();
        for (store, list) in &mut stores {
            // Deleted here, but not yet at Termius's server.
            list.retain(|r| !matches!(r.get("status").and_then(Value::as_str), Some("DELETE_FAILED" | "DELETED")));
            list.sort_by_key(|r| r.get("local_id").and_then(Value::as_i64));
            for (i, r) in list.iter_mut().enumerate() {
                for v in r.values_mut() {
                    let Some(sealed) = v.as_str().and_then(|s| STANDARD.decode(s).ok()).filter(|b| b.len() >= 42 && b.starts_with(&[4, 1])) else { continue };
                    let plain = decrypt(key, &sealed);
                    if plain.is_some() { opened += 1 } else { *locked.entry(store.clone()).or_default() += 1 }
                    *v = plain.into();
                }
                for name in ["id", "local_id"] {
                    if let Some(id) = r.get(name).filter(|v| !v.is_null()) {
                        index.insert((store.clone(), name, id.to_string()), i);
                    }
                }
                r.insert(NEW_ID.into(), uuid::Uuid::new_v4().simple().to_string().into());
            }
        }
        if opened == 0 && !locked.is_empty() { Err(ImportError::Key) } else { Ok((Self { stores, index }, locked)) }
    }

    fn all(&self, store: &str) -> &[Record] {
        self.stores.get(store).map_or(&[], Vec::as_slice)
    }

    /// Termius refers to records as `{id, local_id}`, as the server's id, or as `host_set/<local id>`.
    fn find(&self, store: &str, reference: Option<&Value>) -> Option<&Record> {
        let by = |name, id: String| self.index.get(&(store.to_owned(), name, id)).map(|i| &self.stores[store][*i]);
        match reference? {
            Value::Null => None,
            Value::Object(o) => o.get("id").and_then(|i| by("id", i.to_string())).or_else(|| by("local_id", o.get("local_id")?.to_string())),
            Value::String(s) if s.contains("_set/") => by("local_id", s.split_once("_set/")?.1.into()),
            id => by("id", id.to_string()),
        }
    }
    fn id(&self, store: &str, reference: Option<&Value>) -> Option<String> {
        self.find(store, reference).map(new_id)
    }
    fn referring<'a>(&'a self, store: &str, field: &'a str, target_store: &'a str, target: &Record) -> impl Iterator<Item = &'a Record> {
        let target = new_id(target);
        self.all(store).iter().filter(move |r| self.id(target_store, r.get(field)).is_some_and(|i| i == target))
    }

    fn import(&self) -> Import {
        let mut out = Import::default();
        self.keys(&mut out);
        self.identities(&mut out);
        self.snippets(&mut out);
        self.groups(&mut out);
        self.hosts(&mut out);
        self.rules(&mut out);
        let line = |r: &Record| Some(format!("{} {} {}", text(r, "marker").unwrap_or_default(), text(r, "hostnames")?, text(r, "key")?));
        let known = known_hosts(&self.all("known_hosts").iter().filter_map(line).collect::<Vec<_>>().join("\n"), &[]);
        out.known_hosts = known.known_hosts;
        out.warnings.extend(known.warnings);
        self.explain_rest(&mut out);
        out
    }

    fn keys(&self, out: &mut Import) {
        let mut without = 0;
        for r in self.all("keys") {
            let Some(private) = text(r, "private_key") else {
                without += 1;
                continue;
            };
            let mut value = key(text(r, "label").unwrap_or_else(|| "Key".into()), private, text(r, "public_key"), text(r, "passphrase"));
            value.certificate = self.referring("ssh_certificates", "ssh_key", "keys", r).last().and_then(|c| text(c, "certificate"));
            if value.algorithm.starts_with("sk-") {
                value.storage = KeyStorage::SecurityKey;
            }
            out.keys.push(Entry { id: new_id(r), value });
        }
        if without > 0 {
            out.warn(format!("{without} keys have no private half in Termius and were left out."));
        }
    }

    fn identities(&self, out: &mut Import) {
        for r in self.all("ssh_identities").iter().filter(|r| flag(r, "is_visible")) {
            let username = text(r, "username").unwrap_or_default();
            let value = Identity {
                label: text(r, "label").unwrap_or_else(|| username.clone()),
                username,
                password: text(r, "password"),
                key_id: self.key_of(r),
            };
            out.identities.push(Entry { id: new_id(r), value });
        }
    }
    fn key_of(&self, identity: &Record) -> Option<String> {
        self.find("keys", identity.get("ssh_key")).filter(|k| text(k, "private_key").is_some()).map(new_id)
    }

    fn snippets(&self, out: &mut Import) {
        // Without a script, which an old key can have locked, there is nothing to take over.
        let used: Vec<_> = self.all("snippets").iter().filter(|r| text(r, "script").is_some()).collect();
        for r in self.all("snippets_packages") {
            if text(r, "label").is_none() && !used.iter().any(|s| self.id("snippets_packages", s.get("package")) == Some(new_id(r))) {
                continue;
            }
            let value = SnippetFolder { label: text(r, "label").unwrap_or_else(|| "Folder".into()), ..Default::default() };
            out.snippet_folders.push(Entry { id: new_id(r), value });
        }
        for r in used {
            let script = text(r, "script").unwrap_or_default();
            let value = Snippet {
                label: text(r, "label").or_else(|| script.lines().next().map(Into::into)).unwrap_or_else(|| "Snippet".into()),
                folder_id: self.id("snippets_packages", r.get("package")),
                target_host_ids: self.referring("host_snippets", "snippet", "snippets", r).filter_map(|l| self.id("hosts", l.get("host"))).collect(),
                script,
                ..Default::default()
            };
            out.snippets.push(Entry { id: new_id(r), value });
        }
    }

    fn groups(&self, out: &mut Import) {
        for r in self.all("groups") {
            let value = Group {
                label: text(r, "label").unwrap_or_else(|| "Group".into()),
                parent_id: self.id("groups", r.get("parent_group")),
                settings: self.settings(r),
                ..Default::default()
            };
            out.groups.push(Entry { id: new_id(r), value });
        }
        parents_first(&mut out.groups);
    }

    fn hosts(&self, out: &mut Import) {
        for r in self.all("hosts") {
            let address = text(r, "address").unwrap_or_default();
            let mut settings = self.settings(r);
            if self.find("ssh_configs", r.get("ssh_config")).is_none() && self.find("telnet_configs", r.get("telnet_config")).is_some() {
                settings.protocol = Some(Protocol::Telnet);
            }
            let value = Host {
                label: text(r, "label").unwrap_or_else(|| address.clone()),
                address,
                group_id: self.id("groups", r.get("group")),
                tags: self.referring("tag_hosts", "host", "hosts", r).filter_map(|t| text(self.find("tags", t.get("tag"))?, "label")).collect(),
                icon: text(r, "os_name").map(|s| s.to_lowercase()).filter(|s| SYSTEMS.contains(&s.as_str())),
                settings,
                ..Default::default()
            };
            out.hosts.push(Entry { id: new_id(r), value });
        }
    }

    fn settings(&self, owner: &Record) -> Settings {
        let mut s = Settings::default();
        if let Some(c) = self.find("ssh_configs", owner.get("ssh_config")) {
            s.port = port(c, "port");
            s.protocol = flag(c, "use_mosh").then_some(Protocol::Mosh);
            s.mosh_command = text(c, "mosh_server_command");
            s.agent_forwarding = c.get("agent_forwarding").and_then(Value::as_bool);
            s.charset = text(c, "charset");
            s.env = env(c);
            s.startup_snippet_id = self.id("snippets", c.get("startup_snippet"));
            if let Some(i) = self.login("ssh", owner, c) {
                if flag(i, "is_visible") {
                    s.identity_id = Some(new_id(i));
                } else {
                    (s.username, s.password, s.key_id) = (text(i, "username"), text(i, "password"), self.key_of(i));
                }
            }
            let chain = self.referring("host_chains", "ssh_config", "ssh_configs", c).last();
            let jumps: Vec<_> = chain.and_then(|h| h.get("hosts_chain")?.as_array()).into_iter().flatten().filter_map(|h| self.id("hosts", Some(h))).collect();
            s.jump_host_ids = Some(jumps).filter(|j| !j.is_empty());
            if let Some(p) = self.find("proxies", c.get("proxycommand")) {
                let http = text(p, "type").is_none_or(|t| t == "http");
                s.proxy_kind = Some(if http { ProxyKind::Http } else { ProxyKind::Socks5 });
                s.proxy_host = text(p, "hostname");
                s.proxy_port = port(p, "port").or(Some(if http { 3128 } else { 1080 }));
                if let Some(i) = self.find("ssh_identities", p.get("identity")) {
                    (s.proxy_username, s.proxy_password) = (text(i, "username"), text(i, "password"));
                }
            }
        }
        if let Some(c) = self.find("telnet_configs", owner.get("telnet_config")) {
            s.telnet_port = port(c, "port");
            s.charset = s.charset.or_else(|| text(c, "charset"));
            s.startup_snippet_id = s.startup_snippet_id.or_else(|| self.id("snippets", c.get("startup_snippet")));
            if let Some(i) = self.login("telnet", owner, c) {
                (s.telnet_username, s.telnet_password) = (text(i, "username"), text(i, "password"));
            }
        }
        s
    }

    /// Teams can share a login or let everyone use their own, which are kept in different places.
    fn login(&self, protocol: &str, owner: &Record, config: &Record) -> Option<&Record> {
        let shares = flag(owner, "is_shared") && text(owner, "credentials_mode").as_deref() == Some("credentials_sharing");
        let links = format!("{protocol}_config_identities{}", if shares { "_shared" } else { "" });
        let (field, configs) = (format!("{protocol}_config"), format!("{protocol}_configs"));
        let link = self.referring(&links, &field, &configs, config).last().and_then(|l| l.get("identity")).cloned();
        self.find("ssh_identities", link.as_ref()).or_else(|| self.find("ssh_identities", config.get("identity")))
    }

    fn rules(&self, out: &mut Import) {
        let mut broken = 0;
        for r in self.all("pf_rules") {
            let kind = match text(r, "pf_type").unwrap_or_default().split(' ').next() {
                Some("Dynamic") => RuleKind::Dynamic,
                Some("Remote") => RuleKind::Remote,
                _ => RuleKind::Local,
            };
            let target = text(r, "hostname").zip(port(r, "remote_port")).filter(|_| kind != RuleKind::Dynamic);
            let (Some(host_id), Some(bind_port), true) = (self.id("hosts", r.get("host")), port(r, "local_port"), kind == RuleKind::Dynamic || target.is_some()) else {
                broken += 1;
                continue;
            };
            let name = target.as_ref().map_or_else(|| bind_port.to_string(), |(h, p)| format!("{bind_port} → {h}:{p}"));
            let (target_host, target_port) = target.unwrap_or_default();
            let rule = PortRule {
                label: text(r, "label").unwrap_or(name),
                kind,
                host_id,
                bind_address: text(r, "bound_address").unwrap_or_else(|| "127.0.0.1".into()),
                bind_port,
                target_host,
                target_port,
                auto_start: false,
            };
            push(&mut out.rules, rule);
        }
        if broken > 0 {
            out.warn(format!("{broken} port forwardings are incomplete and were left out."));
        }
    }

    fn explain_rest(&self, out: &mut Import) {
        let count = |store: &str| self.all(store).len();
        let outside = |i: &&Record| text(i, "sshid_mode").is_some() || i.get("hardware_key").is_some_and(|k| !k.is_null());
        for (n, what) in [
            (count("hardware_keys"), "keys made with Touch ID or a security chip cannot leave Termius. Make new ones under Keys."),
            (self.all("ssh_identities").iter().filter(outside).count(), "logins use SSH.id or such a key. Choose another key for them."),
            (count("multi_keys"), "“multikey” logins were left out."),
            (count("aws_configs") + count("azure_configs") + count("digital_ocean_configs"), "cloud connections were left out. Add them under Cloud Accounts."),
            (count("port_knockings"), "port knocking sequences were left out."),
            (count("workspace_templates"), "saved workspaces were left out."),
            (
                self.all("ssh_configs").iter().filter(|c| text(c, "color_scheme").is_some()).count(),
                "hosts or groups have their own colours in Termius. Choose a theme for them here.",
            ),
        ] {
            if n > 0 {
                out.warn(format!("{n} {what}"));
            }
        }
    }
}

fn env(config: &Record) -> Option<Vec<EnvVar>> {
    let stored = config.get("env_variables")?;
    let parsed: Option<Value> = stored.as_str().and_then(|s| serde_json::from_str(s).ok());
    let list: Vec<_> = match parsed.as_ref().unwrap_or(stored) {
        Value::Object(m) => m.iter().map(|(k, v)| EnvVar { name: k.clone(), value: v.as_str().unwrap_or_default().into() }).collect(),
        Value::Array(a) => {
            let one = |m: &Record| Some(EnvVar { name: text(m, "name")?, value: text(m, "value").unwrap_or_default() });
            a.iter().filter_map(|v| one(v.as_object()?)).collect()
        }
        _ => vec![],
    };
    Some(list).filter(|l| !l.is_empty())
}

/// Also takes the parent from groups that would otherwise contain themselves.
fn parents_first(groups: &mut Vec<Entry<Group>>) {
    let mut rest = std::mem::take(groups);
    let mut done = HashSet::new();
    while !rest.is_empty() {
        let (ready, waiting): (Vec<_>, Vec<_>) = rest.into_iter().partition(|g| g.value.parent_id.as_ref().is_none_or(|p| done.contains(p)));
        rest = waiting;
        if ready.is_empty() {
            rest[0].value.parent_id = None;
        }
        done.extend(ready.iter().map(|g| g.id.clone()));
        groups.extend(ready);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made by Termius's own library with a key of 32 sevens.
    #[test]
    fn opens_what_termius_seals() {
        for (sealed, plain) in [
            ("0401b5cf84fa4986f6588d093f4e9aa81e61cb4be6af760ffcd44cd87b636a6b4bd623164a7fbe9590eb", ""),
            ("0401f21c3b945781ab32f72ad6f8177b59eceec0ece93d3a9e5f45b612e80854508e44702a8743b04fb207", "a"),
            ("0401386058dea6f8f84f30075e2dfeab3fcf5c2a19bce2dbf512e6491bedd9bc2430fbf691359166f355c72c04af13a5bc1e16dabc5e6b", "hello termius"),
        ] {
            let bytes: Vec<u8> = (0..sealed.len()).step_by(2).map(|i| u8::from_str_radix(&sealed[i..i + 2], 16).unwrap()).collect();
            assert_eq!(decrypt(&[7; 32], &bytes).as_deref(), Some(plain));
            assert_eq!(decrypt(&[8; 32], &bytes), None);
        }
    }

    #[test]
    fn only_counts_locked_fields_that_matter() {
        let bytes: Vec<u8> = (0..86).step_by(2).map(|i| u8::from_str_radix(&"0401f21c3b945781ab32f72ad6f8177b59eceec0ece93d3a9e5f45b612e80854508e44702a8743b04fb207"[i..i + 2], 16).unwrap()).collect();
        let mut other = bytes.clone();
        other[42] ^= 1;
        let record = |label: &[u8]| Record::from_iter([("label".to_owned(), Value::from(STANDARD.encode(label)))]);
        let stores = |list: &[(&str, &[u8])]| {
            let mut out: HashMap<String, Vec<Record>> = HashMap::new();
            for (store, label) in list {
                out.entry((*store).into()).or_default().push(record(label));
            }
            out
        };
        let locked = |list: &[(&str, &[u8])]| Db::open(stores(list), &[7; 32]).map(|(_, l)| l.into_iter().collect::<Vec<_>>());
        assert_eq!(locked(&[("hosts", &bytes), ("activities", &other), ("history_commands", &other)]).unwrap(), []);
        assert_eq!(locked(&[("hosts", &bytes), ("tags", &other), ("tags", &other)]).unwrap(), [("tags".to_owned(), 2)]);
        assert!(matches!(locked(&[("hosts", &other), ("activities", &bytes)]), Err(ImportError::Key)));
    }

    #[test]
    fn leaves_out_snippets_without_a_script() {
        let record = |fields: Value| fields.as_object().unwrap().clone();
        let stores = HashMap::from([
            ("snippets_packages".to_owned(), vec![record(serde_json::json!({ "local_id": 1, "label": null })), record(serde_json::json!({ "local_id": 2, "label": "Mine" }))]),
            ("snippets".to_owned(), vec![
                record(serde_json::json!({ "local_id": 1, "label": null, "script": null, "package": { "local_id": 1 } })),
                record(serde_json::json!({ "local_id": 2, "script": "uptime", "package": { "local_id": 2 } })),
            ]),
        ]);
        let i = Db::open(stores, &[7; 32]).unwrap().0.import();
        assert_eq!(i.snippets.iter().map(|s| s.value.label.as_str()).collect::<Vec<_>>(), ["uptime"]);
        assert_eq!(i.snippet_folders.iter().map(|f| f.value.label.as_str()).collect::<Vec<_>>(), ["Mine"]);
    }

    #[test]
    fn groups_come_after_their_parents() {
        let g = |id: &str, parent: Option<&str>| Entry { id: id.into(), value: Group { parent_id: parent.map(Into::into), ..Default::default() } };
        let mut list = vec![g("c", Some("b")), g("b", Some("a")), g("a", None), g("x", Some("y")), g("y", Some("x"))];
        parents_first(&mut list);
        let ids: Vec<_> = list.iter().map(|g| (g.id.as_str(), g.value.parent_id.as_deref())).collect();
        assert_eq!(ids, [("a", None), ("b", Some("a")), ("c", Some("b")), ("x", None), ("y", Some("x"))]);
    }
}
