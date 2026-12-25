use crate::inventory::{port, socket, OpenPort};
use crate::quote;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[serde(default)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub shell: String,
    pub admin: bool,
    pub no_password: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[serde(default)]
pub struct AllowedKey {
    pub user: String,
    pub kind: String,
    pub bits: u32,
    pub fingerprint: String,
    pub comment: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[serde(default)]
pub struct WatchedFile {
    pub path: String,
    pub hash: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[serde(default)]
pub struct Blocked {
    pub address: String,
    pub by: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[serde(default)]
pub struct RiskyContainer {
    pub name: String,
    pub privileged: bool,
    pub host_network: bool,
    /// It can start any container, which makes it the administrator.
    pub socket: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[serde(default)]
pub struct SecurityFacts {
    /// Read by the administrator. Otherwise passwords, other people's keys and the firewall are
    /// missing.
    pub complete: bool,
    /// Where the one who looks is connected from.
    pub from: String,
    /// What the SSH server does in the end: `passwordauthentication` is `yes`.
    pub ssh: HashMap<String, String>,
    pub accounts: Vec<Account>,
    pub keys: Vec<AllowedKey>,
    pub files: Vec<WatchedFile>,
    /// `ufw`, `firewalld`, `nftables`, `iptables`, or nothing.
    pub firewall: String,
    pub guard: String,
    pub blocked: Vec<Blocked>,
    pub updates: Option<u32>,
    pub security_updates: Option<u32>,
    pub auto_updates: Option<bool>,
    pub needs_restart: bool,
    pub ports: Vec<OpenPort>,
    pub containers: Vec<RiskyContainer>,
    pub preload: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct SecurityLook {
    pub facts: SecurityFacts,
    pub findings: Vec<Finding>,
    pub wazuh: crate::WazuhAgent,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SecurityReport {
    /// Nothing when it only told about logins this time.
    pub facts: Option<SecurityFacts>,
    pub counted_updates: bool,
    pub logins: Vec<String>,
    /// Seconds east of UTC.
    pub zone: i32,
}

const HEAD: &str = "exec 2>/dev/null\nexport LC_ALL=C PATH=\"$PATH:/usr/local/sbin:/usr/sbin:/sbin\"\n";
pub(crate) const FACTS: &str = r##"t=$(sshd -T); [ -n "$t" ] || t=$(cat /etc/ssh/sshd_config.d/*.conf /etc/ssh/sshd_config)
echo "@security"
[ "$(id -u)" = 0 ] && echo "root yes"
echo "from ${SSH_CLIENT%% *}"
[ -e /var/run/reboot-required ] && echo "restart yes"
echo "@ssh"
printf '%s\n' "$t" | awk '{ k = tolower($1) } k ~ /^(port|permitrootlogin|passwordauthentication|kbdinteractiveauthentication|permitemptypasswords|authenticationmethods)$/ && !(k in seen) { seen[k]; print k, tolower($2) }'
echo "@accounts"; awk -F: '$3 == 0 || $7 !~ /(nologin|false|sync|shutdown|halt)$/ { print $1, $3, $7 }' /etc/passwd
echo "@admins"; for g in sudo wheel admin; do getent group $g; done | cut -d: -f4 | tr ',' '\n'
echo "@nopassword"; awk -F: '$2 == "" { print $1 }' /etc/shadow
echo "@keys"
awk -F: '$3 == 0 || $7 !~ /(nologin|false|sync|shutdown|halt)$/ { print $1 ":" $6 }' /etc/passwd | while IFS=: read -r u h; do
  for f in "$h/.ssh/authorized_keys" "$h/.ssh/authorized_keys2"; do
    [ -r "$f" ] && ssh-keygen -lf "$f" | while read -r bits print rest; do printf '%s\t%s\t%s\t%s\n' "$u" "$bits" "$print" "$rest"; done
  done
done
echo "@files"
for f in /etc/passwd /etc/shadow /etc/group /etc/sudoers /etc/sudoers.d/* /etc/ssh/sshd_config /etc/ssh/sshd_config.d/* /etc/crontab /etc/cron.d/* /var/spool/cron/crontabs/* /var/spool/cron/* /etc/hosts /root/.ssh/authorized_keys /home/*/.ssh/authorized_keys; do
  [ -f "$f" ] && [ -r "$f" ] && sha256sum "$f"
done
echo "@firewall"; fw=
if grep -qs '^ENABLED=yes' /etc/ufw/ufw.conf; then fw=ufw; echo ufw
elif systemctl is-active -q firewalld; then fw=firewalld; echo firewalld
elif iptables -S INPUT | awk '/^-P INPUT DROP/ || (/^-A/ && / -j (DROP|REJECT)/ && !/ -s /) { f = 1 } END { exit !f }'; then echo iptables
elif nft list ruleset | awk '/hook input/ { i = 1; if (/policy drop/) f = 1 } i && / (drop|reject)/ { f = 1 } /^\t}/ { i = 0 } END { exit !f }'; then echo nftables
fi
echo "@guard"
for g in fail2ban crowdsec sshguard; do systemctl is-active -q $g && echo $g; done
[ -d /run/systemd/system ] || { pgrep -x fail2ban-server >/dev/null && echo fail2ban; }
echo "@blocked"
command -v fail2ban-client >/dev/null && fail2ban-client status sshd | sed -n 's/.*Banned IP list:[[:space:]]*//p' | tr ' ' '\n' | sed -n 's/..*/& fail2ban/p'
[ "$fw" = ufw ] && ufw status | awk '$1 == "Anywhere" && /DENY/ { print $NF, "ufw" }'
[ "$fw" = firewalld ] && firewall-cmd --list-rich-rules | sed -n 's/.*source address="\([^"]*\)".* drop.*/\1 firewalld/p'
for t in iptables ip6tables; do $t -S INPUT | awk '$1 == "-A" && $3 == "-s" && $5 == "-j" && $6 == "DROP" { sub("/(32|128)$", "", $4); print $4, "iptables" }'; done
echo "@ports"; ss -Htulpn || netstat -tulpn || { echo "@sockets"; cat /proc/net/tcp /proc/net/tcp6; }
echo "@containers"
c=$(command -v docker) && $c ps -q | xargs -r $c inspect --format '{{.Name}}	{{.HostConfig.Privileged}}	{{.HostConfig.NetworkMode}}	{{range .Mounts}}{{.Source}} {{end}}'
echo "@preload"; cat /etc/ld.so.preload
"##;
// Counting takes seconds with many packages, so Ubuntu's cached greeting numbers are read first;
// with `quick` set nothing else is tried.
pub(crate) const UPDATES: &str = r##"echo "@updates"
if grep -qsE '^[0-9]+ (updates?|packages?) can be ' /var/lib/update-notifier/updates-available; then
  awk '/^[0-9]+ (updates?|packages?) can be / { a = $1 } /^[0-9]+ (of these )?updates? (is|are) .*security/ { s += $1 } END { print "all", a + 0; print "security", s + 0 }' /var/lib/update-notifier/updates-available
elif [ -n "$quick" ]; then :
elif [ -x /usr/lib/update-notifier/apt-check ]; then /usr/lib/update-notifier/apt-check 2>&1 | awk -F';' '{ print "all", $1; print "security", $2 }'
elif command -v apt-get >/dev/null; then apt-get -s -o Debug::NoLocking=true upgrade | awk '/^Inst / { a++; if (/[Ss]ecurity/) s++ } END { print "all", a + 0; print "security", s + 0 }'
elif command -v dnf >/dev/null; then echo "security $(dnf -C -q updateinfo list --updates --security | grep -c .)"
fi
if command -v apt-get >/dev/null; then grep -qs 'Unattended-Upgrade "1"' /etc/apt/apt.conf.d/* && echo "auto yes" || echo "auto no"
elif command -v dnf >/dev/null; then systemctl is-enabled -q dnf-automatic.timer || systemctl is-enabled -q dnf-automatic-install.timer || systemctl is-enabled -q dnf5-automatic.timer && echo "auto yes" || echo "auto no"
fi
"##;
/// What the SSH server wrote since the last time, for a script that keeps its place in the folder
/// `$d`. The first time it is the last two minutes.
pub(crate) const LOGINS: &str = r##"echo "@zone $(date +%z)"
echo "@logins"
j="journalctl -q --no-pager -o short-unix -t sshd -t sshd-session"
if command -v journalctl >/dev/null && $j -n 1 | grep -q .; then
  if [ -s "$d/cursor" ]; then $j --cursor-file="$d/cursor" || $j -S -65s; else $j -S -2min --cursor-file="$d/cursor" || $j -S -65s; fi
else for f in /var/log/auth.log /var/log/secure; do
  [ -r "$f" ] || continue
  n=$(wc -c < "$f"); o=$(cat "$d/offset"); [ -n "$o" ] || o=$n; [ "$o" -le "$n" ] || o=0
  tail -c "+$((o + 1))" "$f" | grep -a sshd; echo "$n" > "$d/offset"; break
done; fi | grep -aE 'Accepted |Failed |Invalid user |authenticating user |invalid user ' | tail -n 300
"##;

/// Run with `/bin/sh -c`, best as the administrator. Read its output with [`security_facts`].
pub fn take_security() -> String {
    format!("{HEAD}{FACTS}{UPDATES}{}echo \"@end\"\n", crate::wazuh::LOOK)
}
/// The same within a second: the updates that wait are left out where counting them takes long.
pub fn take_security_quick() -> String {
    format!("{HEAD}quick=1\n{FACTS}{UPDATES}{}echo \"@end\"\n", crate::wazuh::LOOK)
}
pub fn security_facts(text: &str) -> SecurityFacts {
    security_report(text).facts.unwrap_or_default()
}
pub fn security_report(text: &str) -> SecurityReport {
    let mut out = SecurityReport::default();
    let mut f = SecurityFacts::default();
    let (mut admins, mut open) = (BTreeSet::new(), BTreeSet::new());
    let mut section = "";
    for l in text.lines() {
        if let Some(s) = l.strip_prefix('@') {
            let (name, more) = s.split_once(' ').unwrap_or((s, ""));
            section = name;
            match name {
                "security" => out.facts = Some(SecurityFacts::default()),
                "updates" => out.counted_updates = true,
                "zone" => out.zone = zone(more),
                _ => {}
            }
            continue;
        }
        let w: Vec<&str> = l.split_whitespace().collect();
        let t: Vec<&str> = l.split('\t').collect();
        match (section, &w[..]) {
            ("logins", _) => out.logins.push(l.to_owned()),
            ("security", ["root", ..]) => f.complete = true,
            ("security", ["from", a]) => f.from = (*a).into(),
            ("security", ["restart", ..]) => f.needs_restart = true,
            ("ssh", [k, v, ..]) => drop(f.ssh.insert((*k).into(), (*v).into())),
            ("accounts", [name, uid, rest @ ..]) => {
                f.accounts.push(Account { name: (*name).into(), uid: uid.parse().unwrap_or(u32::MAX), shell: rest.first().copied().unwrap_or("/bin/sh").into(), admin: false, no_password: false })
            }
            ("admins", [name]) => drop(admins.insert((*name).to_owned())),
            ("nopassword", [name]) => drop(open.insert((*name).to_owned())),
            ("keys", _) if t.len() >= 4 => {
                let (comment, kind) = t[3].rsplit_once(" (").map_or((t[3], ""), |(c, k)| (c, k.trim_end_matches(')')));
                let comment = if comment == "no comment" { "" } else { comment };
                f.keys.push(AllowedKey { user: t[0].into(), kind: kind.into(), bits: t[1].parse().unwrap_or(0), fingerprint: t[2].into(), comment: comment.into() });
            }
            ("files", [hash, ..]) => {
                if let Some((_, path)) = l.split_once("  ").filter(|_| hash.len() == 64) {
                    f.files.push(WatchedFile { path: path.into(), hash: (*hash).into() });
                }
            }
            ("firewall", [name]) => f.firewall = (*name).into(),
            ("guard", [name]) if f.guard.is_empty() => f.guard = (*name).into(),
            ("blocked", [address, by]) if address.parse::<std::net::IpAddr>().is_ok() => f.blocked.push(Blocked { address: (*address).into(), by: (*by).into() }),
            ("updates", ["all", n]) => f.updates = n.parse().ok(),
            ("updates", ["security", n]) => f.security_updates = n.parse().ok(),
            ("updates", ["auto", on]) => f.auto_updates = Some(*on == "yes"),
            ("ports", _) => f.ports.extend(port(&w)),
            ("sockets", _) => f.ports.extend(socket(&w)),
            ("containers", _) if t.len() >= 3 => {
                let c = RiskyContainer {
                    name: t[0].trim_start_matches('/').into(),
                    privileged: t[1] == "true",
                    host_network: t[2] == "host",
                    socket: t.get(3).is_some_and(|m| m.split(' ').any(|p| p.ends_with("docker.sock"))),
                };
                if c.privileged || c.host_network || c.socket {
                    f.containers.push(c);
                }
            }
            ("preload", [_, ..]) if !l.trim_start().starts_with('#') => f.preload.push(l.trim().into()),
            _ => {}
        }
    }
    for a in &mut f.accounts {
        a.admin = admins.contains(&a.name);
        a.no_password = open.contains(&a.name);
    }
    f.files.sort_by(|a, b| a.path.cmp(&b.path));
    f.files.dedup_by(|b, a| a.path == b.path);
    f.blocked.sort_by(|a, b| a.address.cmp(&b.address));
    f.blocked.dedup();
    f.ports.sort_by(|a, b| (a.port, &a.protocol, !a.public).cmp(&(b.port, &b.protocol, !b.public)));
    f.ports.dedup_by(|b, a| a.port == b.port && a.protocol == b.protocol && a.public == b.public);
    if out.facts.is_some() {
        out.facts = Some(f);
    }
    out
}
fn zone(text: &str) -> i32 {
    let digits = text.get(1..).and_then(|d| d.parse::<i32>().ok()).unwrap_or(0);
    (digits / 100 * 3600 + digits % 100 * 60) * if text.starts_with('-') { -1 } else { 1 }
}

/// The worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Danger,
    Warning,
    Notice,
    Fine,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum Fix {
    KeysOnly,
    Guard,
    AutoUpdates,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Finding {
    /// Stays the same from look to look.
    pub id: String,
    pub level: Level,
    pub title: String,
    pub text: String,
    pub fix: Option<Fix>,
}

const INSIDE_ONLY: &[(u16, &str)] = &[
    (1433, "SQL Server"),
    (2375, "Docker"),
    (2379, "etcd"),
    (3306, "MySQL"),
    (5432, "PostgreSQL"),
    (5984, "CouchDB"),
    (6379, "Redis"),
    (9042, "Cassandra"),
    (9200, "Elasticsearch"),
    (11211, "Memcached"),
    (27017, "MongoDB"),
];

/// Everything that was looked at, the worst first.
pub fn audit(f: &SecurityFacts) -> Vec<Finding> {
    let mut out = vec![];
    let mut add = |id: &str, level, title: String, text: &str, fix| out.push(Finding { id: id.into(), level, title, text: text.into(), fix });
    let ssh = |name: &str| f.ssh.get(name).map(String::as_str);
    let passwords = ssh("passwordauthentication");
    match (passwords, ssh("permitrootlogin")) {
        (Some("yes"), Some("yes")) => add(
            "ssh_passwords",
            Level::Danger,
            "The administrator can log in with a password".into(),
            "Anyone on the internet may guess the password of root as often as they like. Allow keys only.",
            Some(Fix::KeysOnly),
        ),
        (Some("yes"), _) => add("ssh_passwords", Level::Warning, "Passwords are accepted over SSH".into(), "Passwords can be guessed, keys cannot. Allow keys only once everybody has a key.", Some(Fix::KeysOnly)),
        (Some("no"), _) => add("ssh_passwords", Level::Fine, "Only keys can log in over SSH".into(), "", None),
        _ => {}
    }
    if ssh("permitemptypasswords") == Some("yes") {
        add("ssh_empty", Level::Danger, "Accounts without a password may log in over SSH".into(), "Set PermitEmptyPasswords to no in the settings of the SSH server.", None);
    }
    for a in &f.accounts {
        if a.no_password {
            add(&format!("open_{}", a.name), Level::Danger, format!("{} has no password", a.name), "Whoever knows the name is in. Set a password or lock the account.", None);
        }
        if a.uid == 0 && a.name != "root" {
            add(&format!("root_{}", a.name), Level::Danger, format!("{} has all rights of root", a.name), "A second account with the number 0 is rarely wanted, and a common way to stay on a server unseen.", None);
        }
    }
    for k in f.keys.iter().filter(|k| k.kind == "DSA" || (k.kind == "RSA" && k.bits > 0 && k.bits < 2048)) {
        add(&format!("weak_{}", k.fingerprint), Level::Warning, format!("A weak key can log in as {}", k.user), &format!("{} with {} bits, {}. Replace it with a new one.", k.kind, k.bits, if k.comment.is_empty() { &k.fingerprint } else { &k.comment }), None);
    }
    if f.guard.is_empty() {
        let level = if passwords == Some("no") { Level::Notice } else { Level::Warning };
        add("guard", level, "Nothing blocks addresses that guess passwords".into(), "fail2ban reads the log of the SSH server and locks out an address after a few wrong tries.", Some(Fix::Guard));
    } else {
        add("guard", Level::Fine, format!("{} blocks addresses that guess passwords", f.guard), "", None);
    }
    if !f.firewall.is_empty() {
        add("firewall", Level::Fine, format!("A firewall is on ({})", f.firewall), "", None);
    } else if f.complete {
        add("firewall", Level::Warning, "No firewall is on on this server".into(), "Every program that listens can be reached from everywhere. A firewall at your provider is not seen from here.", None);
    }
    for p in f.ports.iter().filter(|p| p.public && p.protocol == "tcp") {
        if let Some((_, name)) = INSIDE_ONLY.iter().find(|i| i.0 == p.port) {
            let (level, text) = if f.firewall.is_empty() {
                (Level::Danger, "Databases are a common way in. Let it listen on 127.0.0.1 only.")
            } else {
                (Level::Warning, "It listens for every address. Unless the firewall closes this port, let it listen on 127.0.0.1 only.")
            };
            add(&format!("port_{}", p.port), level, format!("{name} is open to the internet (port {})", p.port), text, None);
        }
    }
    let auto = (f.auto_updates == Some(false)).then_some(Fix::AutoUpdates);
    match f.security_updates {
        Some(0) => add("updates", Level::Fine, "No security updates wait".into(), "", None),
        Some(n) => add("updates", Level::Warning, if n == 1 { "1 security update waits".into() } else { format!("{n} security updates wait") }, "They close holes that are known to everybody by now.", auto),
        None => {}
    }
    match f.auto_updates {
        Some(true) => add("auto_updates", Level::Fine, "Security updates install themselves".into(), "", None),
        Some(false) if f.security_updates == Some(0) => add("auto_updates", Level::Notice, "Security updates do not install themselves".into(), "Somebody has to remember them.", auto),
        _ => {}
    }
    if f.needs_restart {
        add("restart", Level::Notice, "Installed updates wait for a restart".into(), "The old programs keep running until the server restarts.", None);
    }
    for c in &f.containers {
        if c.privileged {
            add(&format!("privileged_{}", c.name), Level::Warning, format!("The container {} has all rights", c.name), "It runs privileged: whoever takes it over has the whole server.", None);
        } else if c.socket {
            add(&format!("socket_{}", c.name), Level::Notice, format!("The container {} can control Docker", c.name), "It was given Docker's socket, so it can start containers with all rights.", None);
        }
    }
    if !f.preload.is_empty() {
        add("preload", Level::Warning, "A library is loaded into every program".into(), &format!("/etc/ld.so.preload names {}. A few tools do that, and so do rootkits.", f.preload.join(", ")), None);
    }
    if !f.complete {
        add("complete", Level::Notice, "Some checks are missing".into(), "Accounts without a password, other people's keys and the firewall can only be read by the administrator.", None);
    }
    out.sort_by_key(|f| f.level);
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Change {
    pub level: Level,
    pub title: String,
    pub text: String,
}

pub fn changes(before: &SecurityFacts, after: &SecurityFacts) -> Vec<Change> {
    let mut out = vec![];
    // Somebody else looked: it would all be different.
    if before.complete != after.complete {
        return out;
    }
    let mut add = |level, title: String, text: String| out.push(Change { level, title, text });
    // Files that changed for a reason that is told anyway.
    let mut told = BTreeSet::new();

    let old: HashMap<&str, &Account> = before.accounts.iter().map(|a| (&*a.name, a)).collect();
    for a in &after.accounts {
        match old.get(&*a.name) {
            None => {
                told.extend(["passwd", "shadow", "group"]);
                let rights = if a.uid == 0 { "It has all rights of root." } else if a.admin { "It may use sudo." } else { "" };
                add(if a.uid == 0 { Level::Danger } else { Level::Warning }, format!("New user {}", a.name), format!("It logs in with {}. {rights}", a.shell).trim().into());
            }
            Some(o) => {
                if a.admin && !o.admin {
                    told.insert("group");
                    add(Level::Warning, format!("{} may use sudo now", a.name), "It was added to the administrators.".into());
                }
                if a.no_password && !o.no_password {
                    told.insert("shadow");
                    add(Level::Danger, format!("{} has no password any more", a.name), "Whoever knows the name is in.".into());
                }
            }
        }
    }
    for a in before.accounts.iter().filter(|a| !after.accounts.iter().any(|n| n.name == a.name)) {
        told.extend(["passwd", "shadow", "group"]);
        add(Level::Notice, format!("The user {} is gone", a.name), String::new());
    }

    let key = |k: &AllowedKey| (k.user.clone(), k.fingerprint.clone());
    let named = |k: &AllowedKey| [&*k.kind, &*k.fingerprint, &*k.comment].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
    let old: BTreeSet<_> = before.keys.iter().map(key).collect();
    let new: BTreeSet<_> = after.keys.iter().map(key).collect();
    for k in after.keys.iter().filter(|k| !old.contains(&key(k))) {
        told.insert("authorized_keys");
        add(Level::Warning, format!("New SSH key for {}", k.user), format!("{}. Whoever has it can log in as {}.", named(k), k.user));
    }
    for k in before.keys.iter().filter(|k| !new.contains(&key(k))) {
        told.insert("authorized_keys");
        add(Level::Notice, format!("An SSH key of {} was removed", k.user), named(k));
    }

    let ssh = |f: &'_ SecurityFacts, name: &str| f.ssh.get(name).cloned().unwrap_or_default();
    for (name, level, worse, better) in [
        ("passwordauthentication", Level::Warning, "Passwords are accepted over SSH again", "Only keys can log in over SSH now"),
        ("permitrootlogin", Level::Warning, "The administrator may log in with a password again", "The administrator cannot log in with a password any more"),
        ("permitemptypasswords", Level::Danger, "Accounts without a password may log in over SSH now", "Accounts without a password cannot log in over SSH any more"),
    ] {
        let (was, is) = (ssh(before, name), ssh(after, name));
        if was != is && !was.is_empty() && !is.is_empty() {
            told.insert("sshd_config");
            if is == "yes" {
                add(level, worse.into(), "The settings of the SSH server were changed.".into());
            } else if was == "yes" {
                add(Level::Fine, better.into(), String::new());
            }
        }
    }
    let (was, is) = (ssh(before, "port"), ssh(after, "port"));
    if was != is && !was.is_empty() && !is.is_empty() {
        told.insert("sshd_config");
        add(Level::Notice, format!("SSH listens on port {is} now"), format!("It was {was}."));
    }

    if after.complete {
        match (before.firewall.is_empty(), after.firewall.is_empty()) {
            (false, true) => add(Level::Warning, "The firewall is off".into(), format!("{} was on before.", before.firewall)),
            (true, false) => add(Level::Fine, format!("A firewall is on now ({})", after.firewall), String::new()),
            _ => {}
        }
    }
    match (before.guard.is_empty(), after.guard.is_empty()) {
        (false, true) => add(Level::Warning, format!("{} stopped", before.guard), "Nothing blocks addresses that guess passwords now.".into()),
        (true, false) => add(Level::Fine, format!("{} blocks addresses that guess passwords now", after.guard), String::new()),
        _ => {}
    }

    let open = |f: &'_ SecurityFacts| f.ports.iter().filter(|p| p.public && p.protocol == "tcp").map(|p| (p.port, p.program.clone())).collect::<BTreeMap<_, _>>();
    let was = open(before);
    for (port, program) in open(after).into_iter().filter(|p| !was.contains_key(&p.0)) {
        let who = if program.is_empty() { "A program".to_owned() } else { program };
        add(Level::Warning, format!("Port {port} is open now"), format!("{who} listens there for every address."));
    }
    for c in after.containers.iter().filter(|c| c.privileged && !before.containers.iter().any(|o| o.name == c.name && o.privileged)) {
        add(Level::Warning, format!("The container {} runs with all rights", c.name), "Whoever takes it over has the whole server.".into());
    }
    if before.preload.is_empty() && !after.preload.is_empty() {
        add(Level::Danger, "A library is loaded into every program now".into(), format!("/etc/ld.so.preload names {}. Rootkits do that, and a few tools.", after.preload.join(", ")));
    }

    let old: HashMap<&str, &str> = before.files.iter().map(|f| (&*f.path, &*f.hash)).collect();
    let explained = |path: &str| told.iter().any(|t| path.ends_with(t) || path.contains(&format!("/{t}.d/")) || path.ends_with(&format!("{t}2")));
    for f in &after.files {
        let path = &*f.path;
        let was = old.get(path);
        if was == Some(&&*f.hash) || path == "/etc/ld.so.preload" || explained(path) {
            continue;
        }
        let (level, title) = if was.is_none() {
            // The first look had no files at all if it could not read them.
            if before.files.is_empty() {
                continue;
            }
            (Level::Warning, if path.contains("cron") { format!("New scheduled jobs in {path}") } else { format!("{path} is new") })
        } else if path == "/etc/shadow" {
            (Level::Warning, "A password was changed".to_owned())
        } else if path.contains("sudoers") {
            (Level::Warning, "Who may use sudo was changed".to_owned())
        } else if path.contains("sshd_config") {
            (Level::Warning, "The settings of the SSH server were changed".to_owned())
        } else if path.contains("cron") {
            (Level::Warning, "Scheduled jobs were changed".to_owned())
        } else if path.ends_with("authorized_keys") {
            (Level::Warning, "The list of keys that may log in was edited".to_owned())
        } else {
            (Level::Notice, format!("{path} was changed"))
        };
        add(level, title, if was.is_none() { String::new() } else { format!("{path} is not the same as before.") });
    }
    for f in before.files.iter().filter(|f| !after.files.iter().any(|n| n.path == f.path) && !explained(&f.path)) {
        add(Level::Notice, format!("{} is gone", f.path), String::new());
    }
    out.sort_by_key(|c| c.level);
    out
}

const AS_ROOT: &str = "export LC_ALL=C DEBIAN_FRONTEND=noninteractive PATH=\"$PATH:/usr/local/sbin:/usr/sbin:/sbin\"\n\
    fail() { echo \"$1\" >&2; exit 4; }\n\
    [ \"$(id -u)\" = 0 ] || fail 'permission denied'\n";
const KEYS_PARTS: &str = r##"c=/etc/ssh/sshd_config; d=/etc/ssh/sshd_config.d; f=$d/00-keys-only.conf; mark='# Only keys may log in. Written by your SSH app.'
undo() { rm -f $f; if [ "$(head -n 1 $c)" = "$mark" ]; then sed -i '1,4d' $c; fi; }
again() { systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null || service ssh reload 2>/dev/null || service sshd reload 2>/dev/null || kill -HUP "$(cat /run/sshd.pid 2>/dev/null)" 2>/dev/null; }
"##;
/// The first value counts for the SSH server, so the new ones go in front of all others. People
/// who are logged in stay logged in.
const KEYS_ONLY: &str = r##"u=${SUDO_USER:-root}; h=$(getent passwd "$u" | cut -d: -f6)
grep -qsE '^[^#]*(ssh-|ecdsa-|sk-)' "$h/.ssh/authorized_keys" "$h/.ssh/authorized_keys2" || fail "$u has no key on this server yet. Install one first, or nobody could log in any more"
now() { sshd -T 2>/dev/null | awk -v k="$1" 'tolower($1) == k { print tolower($2); exit }'; }
m=$(now authenticationmethods); [ -z "$m" ] || [ "$m" = any ] || fail 'this server asks for more than a key or a password (AuthenticationMethods); change that by hand'
undo
root='#'; [ "$(now permitrootlogin)" = yes ] && root='PermitRootLogin prohibit-password'
text() { printf '%s\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n%s\n' "$mark" "$root"; }
good() { sshd -t 2>/dev/null && [ "$(now passwordauthentication)" = no ]; }
[ -d $d ] && grep -qiE '^[[:space:]]*include[[:space:]].*sshd_config\.d' $c && text > $f
if ! good; then rm -f $f; cp -p $c $c.before-keys-only && { text; cat $c.before-keys-only; } > $c; fi
good || { undo; fail 'the SSH server did not accept the change, so it was undone'; }
again || { undo; fail 'the SSH server could not be told about the change, so it was undone'; }
"##;
const GUARD: &str = r##"j=/etc/fail2ban/jail.d/sshd-guard.local
works() { fail2ban-client status sshd >/dev/null 2>&1; }
if ! command -v fail2ban-client >/dev/null; then
  if command -v apt-get >/dev/null; then apt-get install -y -q fail2ban >/dev/null 2>&1 || { apt-get update -q >/dev/null 2>&1; apt-get install -y -q fail2ban >/dev/null 2>&1; }; apt-get install -y -q python3-systemd >/dev/null 2>&1
  elif command -v dnf >/dev/null; then dnf install -y -q fail2ban >/dev/null 2>&1 || { dnf install -y -q epel-release >/dev/null 2>&1; dnf install -y -q fail2ban >/dev/null 2>&1; }
  elif command -v yum >/dev/null; then yum install -y -q epel-release fail2ban >/dev/null 2>&1
  elif command -v zypper >/dev/null; then zypper -n -q install fail2ban >/dev/null 2>&1
  elif command -v apk >/dev/null; then apk add -q fail2ban >/dev/null 2>&1
  elif command -v pacman >/dev/null; then pacman -S --noconfirm -q fail2ban >/dev/null 2>&1
  else fail 'this system installs programs in a way that is not known here; install fail2ban by hand'; fi
  command -v fail2ban-client >/dev/null || fail 'fail2ban could not be installed on this server'
fi
if ! works; then
  mkdir -p /etc/fail2ban/jail.d
  { echo '# Written by your SSH app.'; echo '[sshd]'; echo 'enabled = true'; echo 'bantime = 1h'
    [ -e /var/log/auth.log ] || [ -e /var/log/secure ] || { [ -d /run/systemd/system ] && echo 'backend = systemd'; }; } > $j
fi
if [ -d /run/systemd/system ]; then systemctl enable -q fail2ban 2>/dev/null; systemctl restart fail2ban
else service fail2ban restart >/dev/null 2>&1 || rc-service fail2ban restart >/dev/null 2>&1; fi
i=0; until works; do i=$((i + 1)); [ $i -le 15 ] || fail "fail2ban was installed but does not watch SSH: $(journalctl -u fail2ban -n 1 -o cat --no-pager 2>/dev/null)"; sleep 1; done
"##;
const AUTO_UPDATES: &str = r##"if command -v apt-get >/dev/null; then
  command -v unattended-upgrade >/dev/null || apt-get install -y -q unattended-upgrades >/dev/null 2>&1 || { apt-get update -q >/dev/null 2>&1; apt-get install -y -q unattended-upgrades >/dev/null 2>&1; } || fail 'unattended-upgrades could not be installed'
  printf 'APT::Periodic::Update-Package-Lists "1";\nAPT::Periodic::Unattended-Upgrade "1";\n' > /etc/apt/apt.conf.d/20auto-upgrades
elif command -v dnf >/dev/null; then
  dnf install -y -q dnf-automatic >/dev/null 2>&1; f=/etc/dnf/automatic.conf
  [ -e $f ] || fail 'dnf-automatic could not be installed'
  sed -i 's/^upgrade_type *=.*/upgrade_type = security/; s/^apply_updates *=.*/apply_updates = yes/' $f
  systemctl enable -q --now dnf-automatic.timer 2>/dev/null || systemctl enable -q --now dnf5-automatic.timer || fail 'the timer for updates could not be started'
else fail 'this is known for apt and dnf only'; fi
"##;

/// Run as the administrator.
pub fn fix(fix: Fix) -> String {
    match fix {
        Fix::KeysOnly => format!("{AS_ROOT}{KEYS_PARTS}{KEYS_ONLY}"),
        Fix::Guard => format!("{AS_ROOT}{GUARD}"),
        Fix::AutoUpdates => format!("{AS_ROOT}{AUTO_UPDATES}"),
    }
}
/// Passwords are accepted again, for when nobody could log in after [`Fix::KeysOnly`].
pub fn undo_keys_only() -> String {
    format!("{AS_ROOT}{KEYS_PARTS}undo; again; true\n")
}

fn address(text: &str) -> Option<(String, &'static str)> {
    let a: std::net::IpAddr = text.trim().parse().ok()?;
    Some((quote(&a.to_string()), if a.is_ipv4() { "ipv4" } else { "ipv6" }))
}
/// Nothing from this address reaches the server any more. Nothing if it is not an address. `own`
/// is where the one who asks is connected from, which is never blocked.
pub fn block(text: &str, own: &str) -> Option<String> {
    let (a, family) = address(text)?;
    Some(format!(
        "{AS_ROOT}a={a}; me={}\n\
         [ \"$a\" != \"$me\" ] || fail 'that is the address you are connected from'\n\
         if command -v ufw >/dev/null && grep -qs '^ENABLED=yes' /etc/ufw/ufw.conf; then\n\
         ufw prepend deny from \"$a\" >/dev/null 2>&1 || ufw insert 1 deny from \"$a\" >/dev/null 2>&1 || fail 'the firewall did not take the rule'\n\
         elif command -v firewall-cmd >/dev/null && [ \"$(firewall-cmd --state 2>/dev/null)\" = running ]; then\n\
         firewall-cmd -q --permanent --add-rich-rule=\"rule family={family} source address=$a drop\" && firewall-cmd -q --reload || fail 'the firewall did not take the rule'\n\
         else t={}; command -v $t >/dev/null || fail 'this server has neither a firewall nor iptables'\n\
         $t -C INPUT -s \"$a\" -j DROP 2>/dev/null || $t -I INPUT -s \"$a\" -j DROP || fail 'the rule could not be added'; fi",
        quote(own.trim()),
        if family == "ipv4" { "iptables" } else { "ip6tables" },
    ))
}
/// Takes back [`block`], and what fail2ban blocked by itself.
pub fn unblock(text: &str) -> Option<String> {
    let (a, family) = address(text)?;
    Some(format!(
        "{AS_ROOT}a={a}; t={}\n\
         command -v fail2ban-client >/dev/null && fail2ban-client set sshd unbanip \"$a\" >/dev/null 2>&1\n\
         command -v ufw >/dev/null && ufw delete deny from \"$a\" >/dev/null 2>&1\n\
         command -v firewall-cmd >/dev/null && firewall-cmd -q --permanent --remove-rich-rule=\"rule family={family} source address=$a drop\" 2>/dev/null && firewall-cmd -q --reload\n\
         while $t -D INPUT -s \"$a\" -j DROP 2>/dev/null; do :; done; true",
        if family == "ipv4" { "iptables" } else { "ip6tables" },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEN: &str = "@zone +0530\n@logins\n1767323045.5 web sshd[4]: Accepted publickey for ann from 1.2.3.4 port 5 ssh2\n\
        @security\nroot yes\nfrom 9.9.9.9\nrestart yes\n@ssh\nport 22\npermitrootlogin yes\npasswordauthentication yes\n\
        @accounts\nroot 0 /bin/bash\nann 1000 /bin/zsh\ntoor 0\n@admins\nann\n\n@nopassword\nann\n\
        @keys\nroot\t256\tSHA256:aaa\tmy laptop (ED25519)\nann\t1024\tSHA256:bbb\tno comment (RSA)\n\
        @files\n0000000000000000000000000000000000000000000000000000000000000001  /etc/passwd\n0000000000000000000000000000000000000000000000000000000000000002  /etc/cron.d/my job\nshort  /etc/x\n\
        @firewall\n@guard\n@blocked\n5.6.7.8 fail2ban\nnonsense ufw\n\
        @ports\ntcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=1,fd=3))\ntcp LISTEN 0 128 0.0.0.0:6379 0.0.0.0:* users:((\"redis-server\",pid=2,fd=3))\ntcp LISTEN 0 128 127.0.0.1:5432 0.0.0.0:*\n\
        @containers\n/web\tfalse\tbridge\t/data \n/agent\ttrue\thost\t/var/run/docker.sock \n@preload\n# none\n\
        @updates\nall 32\nsecurity 5\nauto no\n@end\n";

    #[test]
    fn reads_what_a_server_says() {
        let r = security_report(SEEN);
        assert_eq!((r.zone, r.logins.len(), r.counted_updates), (19800, 1, true));
        let f = r.facts.unwrap();
        assert!(f.complete && f.needs_restart && f.firewall.is_empty() && f.preload.is_empty());
        assert_eq!(f.accounts.iter().map(|a| (&*a.name, a.uid, &*a.shell, a.admin, a.no_password)).collect::<Vec<_>>(), [("root", 0, "/bin/bash", false, false), ("ann", 1000, "/bin/zsh", true, true), ("toor", 0, "/bin/sh", false, false)]);
        assert_eq!(f.keys[0], AllowedKey { user: "root".into(), kind: "ED25519".into(), bits: 256, fingerprint: "SHA256:aaa".into(), comment: "my laptop".into() });
        assert_eq!(f.keys[1].comment, "");
        assert_eq!(f.files.iter().map(|f| &*f.path).collect::<Vec<_>>(), ["/etc/cron.d/my job", "/etc/passwd"]);
        assert_eq!(f.blocked, [Blocked { address: "5.6.7.8".into(), by: "fail2ban".into() }]);
        assert_eq!((f.updates, f.security_updates, f.auto_updates), (Some(32), Some(5), Some(false)));
        assert_eq!(f.containers, [RiskyContainer { name: "agent".into(), privileged: true, host_network: true, socket: true }]);
        assert_eq!(f.from, "9.9.9.9");
        let only = security_report("@zone -0100\n@logins\n@end\n");
        assert_eq!((only.facts, only.zone, only.counted_updates), (None, -3600, false));
    }

    #[test]
    fn says_what_is_wrong() {
        let found = audit(&security_facts(SEEN));
        let ids: Vec<_> = found.iter().map(|f| (&*f.id, f.level)).collect();
        for id in ["ssh_passwords", "open_ann", "root_toor", "port_6379"] {
            assert!(ids.contains(&(id, Level::Danger)), "{id}: {ids:?}");
        }
        for id in ["weak_SHA256:bbb", "guard", "firewall", "updates", "privileged_agent"] {
            assert!(ids.contains(&(id, Level::Warning)), "{id}: {ids:?}");
        }
        assert!(found.windows(2).all(|w| w[0].level <= w[1].level));
        assert_eq!(found.iter().find(|f| f.id == "updates").unwrap().fix, Some(Fix::AutoUpdates));
        assert!(!ids.iter().any(|i| i.0 == "port_5432" || i.0 == "complete"));

        let good = security_facts("@security\nroot yes\n@ssh\npasswordauthentication no\npermitrootlogin prohibit-password\n@firewall\nufw\n@guard\nfail2ban\n@updates\nsecurity 0\nauto yes\n");
        assert!(audit(&good).iter().all(|f| f.level == Level::Fine), "{:?}", audit(&good));
        let some = audit(&security_facts("@security\n@firewall\n@guard\nfail2ban\n"));
        assert_eq!(some.iter().map(|f| &*f.id).collect::<Vec<_>>(), ["complete", "guard"]);
    }

    #[test]
    fn tells_what_changed() {
        let before = security_facts(SEEN);
        assert!(changes(&before, &before).is_empty());
        let after = security_facts(
            &SEEN
                .replace("toor 0\n", "bob 1001 /bin/bash\n")
                .replace("ann\n\n", "ann\nbob\n")
                .replace("root\t256\tSHA256:aaa\tmy laptop (ED25519)", "root\t256\tSHA256:ccc\t (ED25519)")
                .replace("passwordauthentication yes", "passwordauthentication no")
                .replace("0000000000000000000000000000000000000000000000000000000000000001  /etc/passwd", "0000000000000000000000000000000000000000000000000000000000000009  /etc/passwd\n0000000000000000000000000000000000000000000000000000000000000003  /etc/cron.d/new")
                .replace("0000000000000000000000000000000000000000000000000000000000000002", "0000000000000000000000000000000000000000000000000000000000000004")
                .replace("@firewall\n@guard\n", "@firewall\nufw\n@guard\nfail2ban\n")
                .replace("127.0.0.1:5432", "0.0.0.0:5432")
                .replace("# none", "/lib/evil.so"),
        );
        let all = changes(&before, &after);
        let titles: Vec<_> = all.iter().map(|c| &*c.title).collect();
        assert_eq!(
            titles,
            [
                "A library is loaded into every program now",
                "New user bob",
                "New SSH key for root",
                "Port 5432 is open now",
                "Scheduled jobs were changed",
                "New scheduled jobs in /etc/cron.d/new",
                "The user toor is gone",
                "An SSH key of root was removed",
                "Only keys can log in over SSH now",
                "A firewall is on now (ufw)",
                "fail2ban blocks addresses that guess passwords now",
            ]
        );
        assert_eq!(all[1].text, "It logs in with /bin/bash. It may use sudo.");
        assert_eq!(all[2].text, "ED25519 SHA256:ccc. Whoever has it can log in as root.");
        assert!(changes(&before, &SecurityFacts { complete: false, ..after }).is_empty());
    }

    #[test]
    fn scripts_are_valid_shell() {
        let all = [take_security(), take_security_quick(), fix(Fix::KeysOnly), fix(Fix::Guard), fix(Fix::AutoUpdates), undo_keys_only(), block("1.2.3.4", "it's").unwrap(), block("fe80::1", "").unwrap(), unblock(" 1.2.3.4\n").unwrap(), format!("d=/tmp\n{LOGINS}")];
        for s in all {
            let r = std::process::Command::new("/bin/sh").args(["-n", "-c", &s]).output().unwrap();
            assert!(r.status.success(), "{}\n{s}", String::from_utf8_lossy(&r.stderr));
        }
        assert!(block("1.2.3.4; rm -rf /", "").is_none() && unblock("").is_none());
    }
}
