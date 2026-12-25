use crate::{decode, parse_address, push, Import, ImportError};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use vault_model::{EnvVar, Host, PortRule, Protocol, ProxyKind, RuleKind, SshKey};

/// Reads `config` with its includes and key files. Wildcard `Host` entries only supply settings,
/// and as in `ssh` the first value found wins.
pub fn ssh_config(folder: &Path, file: &str) -> Result<Import, ImportError> {
    read_config(&Folder { root: folder, given: None }, file)
}

pub fn ssh_config_files(files: &BTreeMap<PathBuf, Vec<u8>>) -> Result<Import, ImportError> {
    read_config(&Folder { root: Path::new(""), given: Some(files) }, "config")
}

struct Folder<'a> {
    root: &'a Path,
    given: Option<&'a BTreeMap<PathBuf, Vec<u8>>>,
}
impl Folder<'_> {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        match self.given {
            Some(all) => all.get(path).cloned().ok_or(std::io::ErrorKind::NotFound.into()),
            None => std::fs::read(path),
        }
    }
    fn has(&self, path: &Path) -> bool {
        self.given.map_or_else(|| path.is_file(), |all| all.contains_key(path))
    }
    fn names(&self, dir: &Path) -> BTreeSet<String> {
        match self.given {
            Some(all) => all.keys().filter_map(|p| Some(p.strip_prefix(dir).ok()?.iter().next()?.to_string_lossy().into_owned())).collect(),
            None => std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        }
    }
}

fn read_config(folder: &Folder, file: &str) -> Result<Import, ImportError> {
    let text = decode(&folder.read(&folder.root.join(file))?);
    let mut out = Import::default();
    let mut lines = vec![];
    flatten(folder, &text, 0, &mut lines, &mut out);

    let mut names: Vec<String> = vec![];
    for (key, args) in &lines {
        if key == "host" {
            for a in args.iter().filter(|a| !a.contains(['*', '?', '!']) && !a.is_empty()) {
                if !names.contains(a) {
                    names.push(a.clone());
                }
            }
        }
    }
    if names.is_empty() {
        out.warn("No named hosts were found in this file.");
    }
    let mut ids = HashMap::new();
    let mut keys = HashMap::new();
    let mut jumps = vec![];
    for name in &names {
        let c = Resolved::new(&lines, name, &mut out);
        let (host, jump) = c.host(folder, name, &mut keys, &mut out);
        let id = push(&mut out.hosts, host);
        c.rules(name, &id, &mut out);
        ids.insert(name.clone(), id.clone());
        jumps.extend(jump.map(|j| (id, name.clone(), j)));
    }
    for (id, name, jump) in jumps {
        let mut path = vec![];
        for hop in jump.split(',').map(str::trim).filter(|h| !h.is_empty()) {
            let (user, address, port) = parse_address(hop);
            // A rule for `Host *` also covers the jump host itself.
            if address == name {
                path.clear();
                break;
            }
            let exact = user.is_none() && port.is_none();
            let known = ids.get(if exact { address.as_str() } else { hop }).cloned();
            path.push(known.unwrap_or_else(|| {
                let c = Resolved::new(&lines, &address, &mut out);
                let (mut host, _) = c.host(folder, &address, &mut keys, &mut out);
                host.label = hop.into();
                host.settings.username = user.or(host.settings.username);
                host.settings.port = port.or(host.settings.port);
                let new = push(&mut out.hosts, host);
                ids.insert(hop.into(), new.clone());
                new
            }));
        }
        if let Some(h) = out.hosts.iter_mut().find(|h| h.id == id && !path.is_empty()) {
            h.value.settings.jump_host_ids = Some(path);
        }
    }
    Ok(out)
}

type Line = (String, Vec<String>);

fn flatten(folder: &Folder, text: &str, depth: u8, out: &mut Vec<Line>, log: &mut Import) {
    for line in text.lines() {
        let Some((key, args)) = split(line) else { continue };
        if key != "include" {
            out.push((key, args));
            continue;
        }
        if depth >= 16 {
            log.warn("Include lines are nested too deeply; some were skipped.");
            continue;
        }
        // Afterwards the entry that contained the Include line continues.
        let block = out.iter().rev().find(|(k, _)| k == "host" || k == "match").cloned();
        for a in args {
            let files = find(folder, &a);
            if files.is_empty() {
                log.warn(format!("“Include {a}” matched no file in the chosen folder."));
            }
            for f in files {
                match folder.read(&f) {
                    Ok(b) => flatten(folder, &decode(&b), depth + 1, out, log),
                    Err(_) => log.warn(format!("{} could not be read.", f.display())),
                }
                out.push(block.clone().unwrap_or(("host".into(), vec!["*".into()])));
            }
        }
    }
}

fn split(line: &str) -> Option<Line> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
    let key = line[..end].to_ascii_lowercase();
    let rest = line[end..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    // These take the rest of the line as it is.
    if matches!(key.as_str(), "proxycommand" | "remotecommand" | "localcommand") {
        return Some((key, vec![rest.into()]));
    }
    let (mut args, mut word, mut quote, mut open) = (vec![], String::new(), None, false);
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (_, '\\') if matches!(chars.peek(), Some('"' | '\'' | '\\')) => word.extend(chars.next()),
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => (quote, open) = (Some(c), true),
            (None, '#') if word.is_empty() && !open => break,
            (None, c) if c.is_whitespace() => {
                if open || !word.is_empty() {
                    args.push(std::mem::take(&mut word));
                }
                open = false;
            }
            (_, c) => word.push(c),
        }
    }
    if open || !word.is_empty() {
        args.push(word);
    }
    Some((key, args))
}

/// A path from the file, if it lies in the chosen folder: the app may not read elsewhere.
fn inside(folder: &Folder, p: &str) -> Option<PathBuf> {
    let p = p.strip_prefix("~/.ssh/").or(p.strip_prefix("%d/.ssh/")).or(p.strip_prefix("${HOME}/.ssh/")).unwrap_or(p);
    let p = Path::new(p);
    let p = p.strip_prefix(folder.root).unwrap_or(p);
    p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)).then(|| folder.root.join(p))
}

fn find(folder: &Folder, pattern: &str) -> Vec<PathBuf> {
    let Some(p) = inside(folder, pattern) else { return vec![] };
    let Ok(rel) = p.strip_prefix(folder.root) else { return vec![] };
    let mut found = vec![folder.root.to_path_buf()];
    for part in rel.iter() {
        let part = part.to_string_lossy();
        found = found
            .into_iter()
            .flat_map(|dir| {
                if !part.contains(['*', '?']) {
                    return vec![dir.join(&*part)];
                }
                let names = folder.names(&dir).into_iter();
                names.filter(|n| glob(&part, n) && (part.starts_with('.') || !n.starts_with('.'))).map(|n| dir.join(n)).collect()
            })
            .collect();
    }
    found.retain(|f| folder.has(f));
    found
}

fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < t.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, j));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

fn matches(patterns: &[String], name: &str) -> bool {
    let name = name.to_lowercase();
    let mut hit = false;
    for p in patterns.iter().flat_map(|p| p.split(',')) {
        let p = p.to_lowercase();
        match p.strip_prefix('!') {
            Some(p) if glob(p, &name) => return false,
            Some(_) => {}
            None => hit |= glob(&p, &name),
        }
    }
    hit
}

struct Resolved<'a> {
    first: HashMap<&'a str, &'a [String]>,
    all: Vec<(&'a str, &'a [String])>,
}

impl<'a> Resolved<'a> {
    fn new(lines: &'a [Line], name: &str, log: &mut Import) -> Self {
        let (mut first, mut all) = (HashMap::<&str, &[String]>::new(), vec![]);
        let mut active = true;
        for (key, args) in lines {
            match key.as_str() {
                "host" => active = matches(args, name),
                "match" => {
                    let host = first.get("hostname").and_then(|h| h.first()).map_or(name.to_owned(), |h| h.replace("%h", name));
                    let user = first.get("user").and_then(|h| h.first()).cloned().unwrap_or_default();
                    active = true;
                    let mut words = args.iter();
                    while let Some(w) = words.next() {
                        let ok = match w.to_lowercase().as_str() {
                            "all" => true,
                            "host" => words.next().is_some_and(|p| matches(std::slice::from_ref(p), &host)),
                            "originalhost" => words.next().is_some_and(|p| matches(std::slice::from_ref(p), name)),
                            "user" => words.next().is_some_and(|p| matches(std::slice::from_ref(p), &user)),
                            other => {
                                log.warn(format!("“Match {other}” depends on the computer it runs on and was skipped."));
                                words.next();
                                false
                            }
                        };
                        active &= ok;
                    }
                }
                _ if active && !args.is_empty() => {
                    first.entry(key).or_insert(args);
                    all.push((key.as_str(), args.as_slice()));
                }
                _ => {}
            }
        }
        Self { first, all }
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.first.get(key).and_then(|v| v.first()).map(String::as_str)
    }
    fn yes(&self, key: &str) -> Option<bool> {
        self.get(key).map(|v| v.eq_ignore_ascii_case("yes"))
    }
    fn every(&self, key: &'static str) -> impl Iterator<Item = &'a [String]> + '_ {
        self.all.iter().filter(move |(k, _)| *k == key).map(|(_, a)| *a)
    }

    fn host(&self, folder: &Folder, name: &str, keys: &mut HashMap<PathBuf, String>, log: &mut Import) -> (Host, Option<String>) {
        let mut h = Host { label: name.into(), ..Default::default() };
        h.address = self.get("hostname").map_or(name.into(), |a| a.replace("%h", name).replace("%n", name).replace("%%", "%"));
        let s = &mut h.settings;
        s.protocol = Some(Protocol::Ssh);
        s.port = self.get("port").and_then(|p| p.parse().ok());
        s.username = self.get("user").map(Into::into);
        s.agent_forwarding = self.get("forwardagent").map(|v| !v.eq_ignore_ascii_case("no"));
        s.compression = self.yes("compression");
        s.connect_timeout_secs = self.get("connecttimeout").and_then(|v| v.parse().ok());
        s.keepalive_secs = self.get("serveraliveinterval").and_then(|v| v.parse().ok());
        s.startup_command = self.get("remotecommand").filter(|c| *c != "none").map(Into::into);
        let old = |k: &str| {
            self.get(k).is_some_and(|v| {
                !v.starts_with('-') && ["ssh-rsa", "ssh-dss", "group1-sha1", "group14-sha1", "exchange-sha1", "-cbc", "hmac-md5"].iter().any(|o| v.split([',', '+', '^']).any(|a| a.ends_with(o)))
            })
        };
        if ["ciphers", "kexalgorithms", "hostkeyalgorithms", "macs", "pubkeyacceptedalgorithms", "pubkeyacceptedkeytypes"].into_iter().any(old) {
            s.legacy_algorithms = Some(true);
        }
        let env: Vec<_> = self
            .first
            .get("setenv")
            .into_iter()
            .flat_map(|a| a.iter())
            .filter_map(|e| e.split_once('='))
            .map(|(name, value)| EnvVar { name: name.into(), value: value.into() })
            .collect();
        s.env = (!env.is_empty()).then_some(env);

        let files: Vec<_> = self.every("identityfile").filter_map(|a| a.first()).filter(|f| *f != "none").collect();
        for f in &files {
            let path = f.replace("%h", &h.address).replace("%n", name).replace("%r", self.get("user").unwrap_or(""));
            let Some(p) = inside(folder, &path).filter(|p| folder.has(p)) else {
                log.warn(format!("{name}: key file {f} is not in the chosen folder. Add it under Keys."));
                continue;
            };
            if !keys.contains_key(&p) {
                let label = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                match read_key(folder, &p, label) {
                    Some(k) => drop(keys.insert(p.clone(), push(&mut log.keys, k))),
                    None => {
                        log.warn(format!("{name}: {f} is not a private key."));
                        continue;
                    }
                }
            }
            s.key_id = keys.get(&p).cloned();
            break;
        }
        if files.len() > 1 {
            log.warn(format!("{name}: several key files are listed; the first usable one was taken."));
        }
        for unsupported in ["pkcs11provider", "gssapiauthentication", "knownhostscommand"] {
            if self.get(unsupported).is_some_and(|v| !matches!(v, "no" | "none")) {
                log.warn(format!("{name}: “{unsupported}” is not supported."));
            }
        }

        let mut jump = self.get("proxyjump").filter(|j| !j.eq_ignore_ascii_case("none")).map(str::to_owned);
        if let Some(c) = self.get("proxycommand").filter(|c| !c.eq_ignore_ascii_case("none") && jump.is_none()) {
            match proxy_command(c) {
                Some(Proxy::Jump(j)) => jump = Some(j),
                Some(Proxy::Server(kind, host, port)) => {
                    (h.settings.proxy_kind, h.settings.proxy_host, h.settings.proxy_port) = (Some(kind), Some(host), Some(port));
                }
                None => log.warn(format!("{name}: ProxyCommand “{c}” cannot be used here. Set a jump host or proxy instead.")),
            }
        }
        (h, jump)
    }

    fn rules(&self, name: &str, id: &str, log: &mut Import) {
        for (key, kind) in [("localforward", RuleKind::Local), ("remoteforward", RuleKind::Remote), ("dynamicforward", RuleKind::Dynamic)] {
            for a in self.every(key) {
                let words: Vec<_> = a.iter().flat_map(|w| w.split_whitespace()).collect();
                let bind = words.first().map(|w| if w.parse::<u16>().is_ok() { (String::new(), w.parse().ok()) } else { let (_, h, p) = parse_address(w); (h, p) });
                let target = words.get(1).map(|w| parse_address(w));
                let (Some((address, Some(port))), true) = (bind, kind == RuleKind::Dynamic || matches!(target, Some((_, _, Some(_))))) else {
                    log.warn(format!("{name}: forward “{}” was not understood.", words.join(" ")));
                    continue;
                };
                let (_, target_host, target_port) = target.unwrap_or_default();
                let bind_address = if address == "*" { "0.0.0.0".into() } else if address.is_empty() || address == "localhost" { "127.0.0.1".into() } else { address };
                let rule = PortRule {
                    label: format!("{name} {port}"),
                    kind,
                    host_id: id.into(),
                    bind_address,
                    bind_port: port,
                    target_host,
                    target_port: target_port.unwrap_or(0),
                    // `ssh` opens these with every connection.
                    auto_start: true,
                };
                push(&mut log.rules, rule);
            }
        }
    }
}

fn read_key(folder: &Folder, path: &Path, label: String) -> Option<SshKey> {
    if folder.given.is_none() && path.metadata().ok()?.len() > 100_000 {
        return None;
    }
    let read = |p: &Path| String::from_utf8(folder.read(p).ok()?).ok();
    let text = read(path)?;
    if !text.contains("PRIVATE KEY-----") && !text.starts_with("PuTTY-User-Key-File-") {
        return None;
    }
    let beside = |ext: &str| read(Path::new(&format!("{}{ext}", path.display()))).map(|t| t.trim().to_owned());
    Some(SshKey { certificate: beside("-cert.pub"), ..key(label, text, beside(".pub"), None) })
}

pub(crate) fn key(label: String, private: String, public: Option<String>, passphrase: Option<String>) -> SshKey {
    let public = public
        .and_then(|p| russh::keys::PublicKey::from_openssh(p.trim()).ok())
        // The public half is readable even when the private half has a passphrase.
        .or_else(|| russh::keys::PrivateKey::from_openssh(&private).ok().map(|k| k.public_key().clone()))
        .or_else(|| russh::keys::decode_secret_key(&private, passphrase.as_deref()).ok().map(|k| k.public_key().clone()));
    SshKey {
        label,
        algorithm: public.as_ref().map(|p| p.algorithm().to_string()).unwrap_or_default(),
        public_key: public.and_then(|p| p.to_openssh().ok()).unwrap_or_default(),
        private_key: Some(private),
        passphrase,
        ..Default::default()
    }
}

enum Proxy {
    Jump(String),
    Server(ProxyKind, String, u16),
}

/// The two usual uses of ProxyCommand: `ssh -W %h:%p jump` and `nc -X 5 -x proxy:1080 %h %p`.
fn proxy_command(c: &str) -> Option<Proxy> {
    let words: Vec<&str> = c.trim_start_matches("exec ").split_whitespace().collect();
    let program = words.first()?.rsplit('/').next()?;
    let (mut target, mut user, mut port, mut kind, mut proxy) = (None, None, None, ProxyKind::Socks5, None);
    let mut it = words[1..].iter();
    match program {
        "ssh" => {
            let mut forwards = false;
            while let Some(w) = it.next() {
                match *w {
                    "-W" => {
                        forwards = true;
                        it.next();
                    }
                    "-l" => user = it.next(),
                    "-p" => port = it.next(),
                    "-q" | "-T" | "-a" | "-x" => {}
                    w if w.starts_with('-') => return None,
                    w if target.is_none() => target = Some(w),
                    "nc" | "netcat" => forwards = true,
                    "%h" | "%p" => {}
                    _ => return None,
                }
            }
            let mut t = target?.to_owned();
            if let Some(u) = user {
                t = format!("{u}@{t}");
            }
            if let Some(p) = port {
                t = format!("{t}:{p}");
            }
            forwards.then_some(Proxy::Jump(t))
        }
        "nc" | "ncat" | "netcat" | "connect" | "connect-proxy" => {
            while let Some(w) = it.next() {
                match *w {
                    "-X" => match *it.next()? {
                        "5" => {}
                        "connect" => kind = ProxyKind::Http,
                        _ => return None,
                    },
                    "--proxy-type" => match *it.next()? {
                        "socks5" => {}
                        "http" => kind = ProxyKind::Http,
                        _ => return None,
                    },
                    "-x" | "--proxy" | "-S" => proxy = it.next(),
                    "-H" => (proxy, kind) = (it.next(), ProxyKind::Http),
                    "-v" | "%h" | "%p" => {}
                    _ => return None,
                }
            }
            let (_, h, p) = parse_address(proxy?);
            Some(Proxy::Server(kind, h, p.unwrap_or(1080)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(files: &[(&str, &str)]) -> Import {
        let d = tempfile::tempdir().unwrap();
        for (n, t) in files {
            let p = d.path().join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        let read = ssh_config(d.path(), "config").unwrap();
        let given = ssh_config_files(&files.iter().map(|(n, t)| (n.into(), t.as_bytes().to_vec())).collect()).unwrap();
        let labels = |i: &Import| i.hosts.iter().map(|h| h.value.clone()).map(|h| (h.label, h.address, h.settings.port, h.settings.key_id.is_some())).collect::<Vec<_>>();
        assert_eq!((labels(&read), &read.warnings, read.keys.len()), (labels(&given), &given.warnings, given.keys.len()));
        read
    }
    fn host<'a>(i: &'a Import, n: &str) -> &'a Host {
        &i.hosts.iter().find(|h| h.value.label == n).unwrap_or_else(|| panic!("no {n}")).value
    }

    const KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\nQyNTUxOQAAACCzPq7zfqLffKoBDe/eo04kH2XxtSmk9D7RQyf1xUqrYgAAAJgAIAxdACAM\nXQAAAAtzc2gtZWQyNTUxOQAAACCzPq7zfqLffKoBDe/eo04kH2XxtSmk9D7RQyf1xUqrYg\nAAAEC2BsIi0QwW2uFscKTUUXNHLsYX4FxlaSDSblbAj7WR7bM+rvN+ot98qgEN796jTiQf\nZfG1KaT0PtFDJ/XFSqtiAAAAEHVzZXJAZXhhbXBsZS5jb20BAgMEBQ==\n-----END OPENSSH PRIVATE KEY-----\n";

    #[test]
    fn hosts_wildcards_and_first_value_wins() {
        let i = run(&[(
            "config",
            "# comment\nHost web db\n  HostName %h.example.com\n  Port=2222\n  User \"deploy\"  # who\nHost db\n  Port 9\n  Compression yes\nHost *.old !new.old\n User x\nHost *\n User nobody\n ServerAliveInterval 30\n KexAlgorithms +diffie-hellman-group1-sha1\n",
        )]);
        assert_eq!(i.hosts.len(), 2);
        let db = host(&i, "db");
        assert_eq!((db.address.as_str(), db.settings.port, db.settings.username.as_deref()), ("db.example.com", Some(2222), Some("deploy")));
        assert_eq!((db.settings.compression, db.settings.keepalive_secs, db.settings.legacy_algorithms), (Some(true), Some(30), Some(true)));
        assert_eq!(host(&i, "web").settings.compression, None);
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    }

    #[test]
    fn jumps_and_proxies() {
        let i = run(&[(
            "config",
            "Host bastion\n HostName b.example.com\nHost a\n ProxyJump bastion,admin@edge:2200\nHost b\n ProxyCommand ssh -q -W %h:%p bastion\nHost c\n ProxyCommand nc -X connect -x proxy:8080 %h %p\nHost d\n ProxyCommand /opt/tunnel %h\nHost *\n ProxyJump bastion\n",
        )]);
        let id = |n: &str| i.hosts.iter().find(|h| h.value.label == n).unwrap().id.clone();
        assert_eq!(host(&i, "a").settings.jump_host_ids, Some(vec![id("bastion"), id("admin@edge:2200")]));
        assert_eq!(host(&i, "bastion").settings.jump_host_ids, None);
        let edge = host(&i, "admin@edge:2200");
        assert_eq!((edge.address.as_str(), edge.settings.port, edge.settings.username.as_deref()), ("edge", Some(2200), Some("admin")));

        let i = run(&[("config", "Host b\n ProxyCommand ssh -q -W %h:%p me@jump\nHost c\n ProxyCommand nc -X connect -x proxy:8080 %h %p\nHost d\n ProxyCommand /opt/tunnel %h\n")]);
        assert_eq!(host(&i, "b").settings.jump_host_ids.as_ref().unwrap().len(), 1);
        assert_eq!(host(&i, "me@jump").settings.username.as_deref(), Some("me"));
        let c = &host(&i, "c").settings;
        assert_eq!((c.proxy_kind, c.proxy_host.as_deref(), c.proxy_port), (Some(ProxyKind::Http), Some("proxy"), Some(8080)));
        assert_eq!(i.warnings.len(), 1);
    }

    #[test]
    fn includes_keys_and_forwards() {
        let i = run(&[
            ("config", "Include conf.d/*.conf\nHost x\n Include one\n IdentityFile ~/.ssh/id_test\n LocalForward 8080 db:5432\n RemoteForward *:9000 localhost:3000\n DynamicForward 1080\n LocalForward [::1]:81 [fe80::1]:82\nHost y\n IdentityFile /etc/other\n IdentityFile ~/.ssh/id_test\n"),
            ("conf.d/a.conf", "Host inc\n User fromfile\n"),
            ("one", "User inner\n"),
            ("id_test", KEY),
        ]);
        assert_eq!(host(&i, "inc").settings.username.as_deref(), Some("fromfile"));
        assert_eq!(host(&i, "x").settings.username.as_deref(), Some("inner"));
        assert_eq!(i.keys.len(), 1);
        assert_eq!(i.keys[0].value.algorithm, "ssh-ed25519");
        assert!(i.keys[0].value.public_key.starts_with("ssh-ed25519 AAAA"));
        assert_eq!(host(&i, "x").settings.key_id.as_ref(), Some(&i.keys[0].id));
        assert_eq!(host(&i, "y").settings.key_id.as_ref(), Some(&i.keys[0].id));
        let r: Vec<_> = i.rules.iter().map(|r| (r.value.kind, r.value.bind_address.as_str(), r.value.bind_port, r.value.target_host.as_str(), r.value.target_port)).collect();
        assert_eq!(r, [
            (RuleKind::Local, "127.0.0.1", 8080, "db", 5432),
            (RuleKind::Local, "::1", 81, "fe80::1", 82),
            (RuleKind::Remote, "0.0.0.0", 9000, "localhost", 3000),
            (RuleKind::Dynamic, "127.0.0.1", 1080, "", 0),
        ]);
    }

    #[test]
    fn stays_in_the_folder() {
        let i = run(&[("config", "Include ../../etc/passwd /etc/passwd\nHost x\n IdentityFile ../secret\nMatch exec \"touch /tmp/x\"\n User evil\n")]);
        assert_eq!(host(&i, "x").settings, vault_model::Settings { protocol: Some(Protocol::Ssh), ..Default::default() });
        assert_eq!(i.warnings.len(), 4, "{:?}", i.warnings);
    }

    #[test]
    fn include_loops_end() {
        assert_eq!(run(&[("config", "Host x\n User a\nInclude config\n")]).hosts.len(), 1);
    }
}
