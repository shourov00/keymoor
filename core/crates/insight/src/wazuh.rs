//! The Wazuh agent only collects; findings are judged on a Wazuh server the user runs elsewhere.

use crate::quote;
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct WazuhAgent {
    pub installed: bool,
    /// False when only an administrator may read the rest.
    pub known: bool,
    /// This machine is the Wazuh server itself.
    pub server: bool,
    pub version: String,
    pub manager: String,
    pub running: bool,
    pub status: String,
    /// When the Wazuh server last answered, in the time of this server.
    pub heard: String,
}

pub(crate) const LOOK: &str = r##"echo "@wazuh"
c=/var/ossec/bin/wazuh-control
echo "root=$(id -u)"
[ -d /var/ossec ] && echo "folder=1"
if [ -x $c ]; then echo "control=1"
$c info | sed -n 's/^WAZUH_VERSION="\(.*\)"/version=\1/p; s/^WAZUH_TYPE="\(.*\)"/type=\1/p'
sed -n 's/.*<address>\(.*\)<\/address>.*/manager=\1/p' /var/ossec/etc/ossec.conf | head -n 1
sed -n "s/^status='\(.*\)'/status=\1/p; s/^last_ack='\(.*\)'/heard=\1/p" /var/ossec/var/run/wazuh-agentd.state
$c status | grep -q 'agentd is running' && echo "running=1"
fi
"##;

pub fn wazuh_agent(text: &str) -> WazuhAgent {
    let mut a = WazuhAgent::default();
    let (mut root, mut folder, mut inside) = (false, false, false);
    for l in text.lines() {
        if let Some(s) = l.strip_prefix('@') {
            inside = s == "wazuh";
            continue;
        }
        let Some((k, v)) = l.split_once('=').filter(|_| inside) else { continue };
        match k {
            "root" => root = v == "0",
            "folder" => folder = true,
            "control" => (a.installed, a.known) = (true, true),
            "version" => a.version = v.trim_start_matches('v').to_owned(),
            "type" => a.server = v == "server",
            "manager" => a.manager = v.to_owned(),
            "status" => a.status = v.to_owned(),
            "heard" => a.heard = v.to_owned(),
            "running" => a.running = true,
            _ => {}
        }
    }
    // Its folder is closed to everybody else, so an ordinary user sees only that it is there.
    if !a.installed && folder && !root {
        a.installed = true;
    }
    a
}

const HEAD: &str = "export LC_ALL=C PATH=\"$PATH:/usr/local/sbin:/usr/sbin:/sbin\" DEBIAN_FRONTEND=noninteractive\n\
    [ \"$(id -u)\" = 0 ] || { echo 'this needs the administrator' >&2; exit 4; }\n\
    c=/var/ossec/bin/wazuh-control\n\
    if [ -x $c ] && $c info 2>/dev/null | grep -q 'WAZUH_TYPE=\"server\"'; then echo 'this machine is a Wazuh server itself, which needs no agent' >&2; exit 4; fi\n";

const INSTALL: &str = r##"key=https://packages.wazuh.com/key/GPG-KEY-WAZUH
away() { echo 'the server could not get the agent from packages.wazuh.com' >&2; exit 4; }
if [ ! -x $c ]; then
if command -v apt-get >/dev/null; then
apt-get update -qq >/dev/null 2>&1; apt-get install -y -qq curl gnupg ca-certificates >/dev/null 2>&1
curl -fsS "$key" | gpg --dearmor --yes -o /usr/share/keyrings/wazuh.gpg && chmod 644 /usr/share/keyrings/wazuh.gpg || away
echo "deb [signed-by=/usr/share/keyrings/wazuh.gpg] https://packages.wazuh.com/4.x/apt/ stable main" > /etc/apt/sources.list.d/wazuh.list
apt-get update -qq >/dev/null 2>&1
apt-get install -y -qq "wazuh-agent${version:+=$version-*}" >/dev/null || away
# A newer agent than the Wazuh server is turned away, so it stays as it is until somebody updates both.
apt-mark hold wazuh-agent >/dev/null
elif command -v dnf >/dev/null || command -v yum >/dev/null; then
pm=$(command -v dnf || command -v yum)
rpm --import "$key" || away
printf '[wazuh]\ngpgcheck=1\ngpgkey=%s\nenabled=1\nname=Wazuh\nbaseurl=https://packages.wazuh.com/4.x/yum/\nprotect=1\n' "$key" > /etc/yum.repos.d/wazuh.repo
$pm install -y -q "wazuh-agent${version:+-$version}" >/dev/null || away
sed -i 's/^enabled=1/enabled=0/' /etc/yum.repos.d/wazuh.repo
else echo 'this app puts the Wazuh agent on systems with apt, dnf or yum only' >&2; exit 4; fi
fi
f=/var/ossec/etc/ossec.conf
[ -w $f ] || { echo 'the agent was installed, but its settings are missing' >&2; exit 1; }
old=$(sed -n 's/.*<address>\(.*\)<\/address>.*/\1/p' $f | head -n 1)
if [ "$old" != "$manager" ]; then
sed -i "s|<address>.*</address>|<address>$manager</address>|" $f
# The old key belongs to the other Wazuh server.
[ "$old" = MANAGER_IP ] || : > /var/ossec/etc/client.keys
fi
[ -z "$name" ] || grep -q '<agent_name>' $f || sed -i "s|</client>|  <enrollment><agent_name>$name</agent_name></enrollment>\n  </client>|" $f
if [ -n "$password" ]; then printf '%s\n' "$password" > /var/ossec/etc/authd.pass; chmod 640 /var/ossec/etc/authd.pass; chown root:wazuh /var/ossec/etc/authd.pass; fi
if [ -d /run/systemd/system ]; then systemctl daemon-reload; systemctl enable -q wazuh-agent; systemctl restart wazuh-agent; else $c restart >/dev/null; fi || { echo 'the agent is installed but did not start' >&2; exit 1; }
"##;

const REMOVE: &str = r##"if [ -d /run/systemd/system ]; then systemctl disable -q --now wazuh-agent; else [ -x $c ] && $c stop >/dev/null; fi
if command -v apt-get >/dev/null; then apt-mark unhold wazuh-agent >/dev/null 2>&1; apt-get remove --purge -y -qq wazuh-agent >/dev/null || exit 1
elif command -v dnf >/dev/null || command -v yum >/dev/null; then $(command -v dnf || command -v yum) remove -y -q wazuh-agent >/dev/null || exit 1; fi
rm -f /etc/apt/sources.list.d/wazuh.list /usr/share/keyrings/wazuh.gpg /etc/yum.repos.d/wazuh.repo
[ -d /run/systemd/system ] && systemctl daemon-reload
true
"##;

/// A name or address as Wazuh takes it; nothing a shell or `sed` reads as more than text.
fn plain(s: &str, more: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
}

/// Run as administrator. Installs the agent, or repoints an existing one, at `manager`.
/// None: something is not a name, address or version.
pub fn wazuh_install(manager: &str, name: &str, password: &str, version: &str) -> Option<String> {
    let name: String = name.trim().chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect();
    let (manager, version) = (manager.trim(), version.trim().trim_start_matches('v'));
    if !plain(manager, ".:-_") || (!version.is_empty() && !plain(version, ".")) || password.contains('\n') {
        return None;
    }
    // Wazuh takes no name shorter than two letters.
    let name = if name.len() < 2 || name.starts_with('-') { String::new() } else { name };
    Some(format!("{HEAD}manager={} name={} password={} version={}\n{INSTALL}", quote(manager), quote(&name), quote(password), quote(version)))
}
pub fn wazuh_remove() -> String {
    format!("{HEAD}{REMOVE}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_agent() {
        let a = wazuh_agent("@security\nroot=0\n@wazuh\nroot=0\nfolder=1\ncontrol=1\nversion=v4.9.2\ntype=agent\nmanager=10.0.0.5\nstatus=connected\nheard=2026-12-25 05:10:11\nrunning=1\n@end\n");
        assert_eq!(a, WazuhAgent { installed: true, known: true, server: false, version: "4.9.2".into(), manager: "10.0.0.5".into(), running: true, status: "connected".into(), heard: "2026-12-25 05:10:11".into() });
        assert_eq!(wazuh_agent("@wazuh\nroot=1000\nfolder=1\n@end\n"), WazuhAgent { installed: true, ..Default::default() });
        assert_eq!(wazuh_agent("@wazuh\nroot=0\nfolder=1\n@end\n"), WazuhAgent::default());
        assert_eq!(wazuh_agent("@wazuh\nroot=1000\n@end\n"), WazuhAgent::default());
    }
    #[test]
    fn takes_only_names_and_addresses() {
        assert!(wazuh_install("wazuh.example.com", "web 1", "", "").unwrap().contains("name='web-1'"));
        assert!(wazuh_install("2001:db8::5", "", "it's", "4.9.2").unwrap().contains(r"password='it'\''s' version='4.9.2'"));
        for bad in ["", "a b", "$(reboot)", "a|b", "-x", "a/b"] {
            assert!(wazuh_install(bad, "", "", "").is_none(), "{bad}");
        }
        assert!(wazuh_install("10.0.0.5", "", "", "4.9;x").is_none());
    }
    #[test]
    fn scripts_are_valid_shell() {
        let scripts = [LOOK.to_owned(), wazuh_install("10.0.0.5", "web", "secret", "4.9.2").unwrap(), wazuh_remove()];
        for s in scripts {
            let out = std::process::Command::new("sh").arg("-n").arg("-c").arg(&s).output().unwrap();
            assert!(out.status.success(), "{}\n{s}", String::from_utf8_lossy(&out.stderr));
        }
    }
}
