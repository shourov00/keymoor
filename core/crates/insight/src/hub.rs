//! The hub listens to the server itself only; it is reached over SSH.

use crate::quote;

const START: &str = "export LC_ALL=C PATH=\"$PATH:/usr/sbin:/sbin\"\n\
    n=monitor-hub; b=/usr/local/bin/$n; u=/etc/systemd/system/$n.service; d=/var/lib/$n\n\
    fail() { echo \"$1\" >&2; exit 4; }\n\
    port() { sed -n 's/^Environment=HUB_LISTEN=127\\.0\\.0\\.1:\\([0-9]*\\)$/\\1/p' $u 2>/dev/null; }\n";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct HubOnServer {
    pub processor: String,
    pub problem: Option<String>,
    pub build: Option<String>,
    pub port: Option<u16>,
    pub running: bool,
}
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct HubAccess {
    pub port: u16,
    pub key: String,
}

fn fields(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|l| l.split_once(' ')).map(|(k, v)| (k, v.trim())).filter(|(_, v)| !v.is_empty())
}

pub fn find_hub() -> String {
    format!(
        "{START}echo \"system $(uname -s)\"; echo \"processor $(uname -m)\"\n\
         [ -d /run/systemd/system ] && echo 'systemd yes'\n\
         echo \"build $(sed -n 's/^X-Build=//p' $u 2>/dev/null)\"; echo \"port $(port)\"\n\
         systemctl is-active -q $n 2>/dev/null && echo 'running yes'; true"
    )
}
pub fn hub_on_server(text: &str) -> HubOnServer {
    let (mut h, mut system, mut systemd) = (HubOnServer::default(), "", false);
    for (k, v) in fields(text) {
        match k {
            "system" => system = v,
            "processor" => h.processor = if v == "arm64" { "aarch64".into() } else { v.into() },
            "systemd" => systemd = true,
            "build" => h.build = Some(v.into()),
            "port" => h.port = v.parse().ok(),
            "running" => h.running = true,
            _ => {}
        }
    }
    h.problem = if system != "Linux" {
        Some("the monitor needs a server with Linux".into())
    } else if !["x86_64", "aarch64"].contains(&&*h.processor) {
        Some(format!("the monitor does not run on this kind of processor ({})", h.processor))
    } else if !systemd {
        Some("the monitor needs systemd, which this server does not use".into())
    } else {
        None
    };
    h
}

pub const RECEIVE_HUB: &str = "umask 077; d=$(mktemp -d) || exit 1\n\
    if gunzip -c > \"$d/hub\"; then echo \"$d\"; else rm -rf \"$d\"; echo 'the program did not arrive on the server' >&2; exit 4; fi";

pub fn discard_hub(folder: &str) -> String {
    format!("rm -rf {}", quote(folder))
}

/// Run as root. Prints how to reach the hub. If a new version does not start, the old one comes back.
pub fn install_hub(folder: &str, build: &str) -> String {
    const SERVICE: &str = "\
        AmbientCapabilities=CAP_NET_RAW\nCapabilityBoundingSet=CAP_NET_RAW\nNoNewPrivileges=yes\nDynamicUser=yes\n\
        StateDirectory=monitor-hub\nStateDirectoryMode=0700\nProtectSystem=strict\nProtectHome=yes\nPrivateTmp=yes\n\
        PrivateDevices=yes\nProtectKernelTunables=yes\nProtectKernelModules=yes\nProtectControlGroups=yes\n\
        RestrictSUIDSGID=yes\nLockPersonality=yes\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n";
    let build: String = build.chars().filter(char::is_ascii_alphanumeric).collect();
    format!(
        "{START}[ -d /run/systemd/system ] || fail 'the monitor needs systemd, which this server does not use'\n\
         busy() {{ cat /proc/net/tcp /proc/net/tcp6 2>/dev/null | grep -qiE \"^ *[0-9]+: [0-9A-F]+:$(printf %04X \"$1\") [0-9A-F]+:0000 0A\"; }}\n\
         p=$(port)\n\
         if [ -z \"$p\" ]; then p=8484; while busy $p; do p=$((p+1)); [ $p -lt 8500 ] || fail 'the server has no free port between 8484 and 8499'; done; fi\n\
         rm -f $b.old $u.old\n\
         mkdir -p /usr/local/bin && cp {folder}/hub $b.new && chmod 755 $b.new || {{ rm -f $b.new; fail 'the program could not be saved on the server'; }}\n\
         [ -e $b ] && [ -e $u ] && cp -p $u $u.old && mv -f $b $b.old\n\
         mv -f $b.new $b\n\
         {{ printf '[Unit]\\nDescription=Watches websites, ports and servers\\nWants=network-online.target\\nAfter=network-online.target\\nX-Build=%s\\n\\n' {build}\n\
         printf '[Service]\\nExecStart=%s\\nEnvironment=HUB_LISTEN=127.0.0.1:%s\\nEnvironment=HUB_DATA=%s\\n' $b $p $d\n\
         printf 'Environment=HUB_WEB=/nonexistent\\nEnvironment=HUB_RELAY_TO_ITSELF=0\\nEnvironment=HUB_SHOW_KEY=0\\n'\n\
         printf %s {service}; }} > $u || fail 'the service could not be saved on the server'\n\
         begin() {{ systemctl daemon-reload; systemctl enable -q $n; systemctl restart $n; }}\n\
         begin; i=0\n\
         until systemctl is-active -q $n && [ -s $d/access-key ] && busy $p; do\n\
         i=$((i+1)); if [ $i -gt 30 ]; then\n\
         why=$(journalctl _SYSTEMD_UNIT=$n.service -n 1 -o cat --no-pager 2>/dev/null); [ -n \"$why\" ] || why=$(systemctl show -p Result --value $n)\n\
         case $why in *'builder error'*) why='the package ca-certificates is missing on the server' ;; esac\n\
         if [ -e $b.old ]; then mv -f $b.old $b; mv -f $u.old $u; begin; fail \"the new version did not start, so the old one is back: $why\"; fi\n\
         systemctl disable -q --now $n; rm -f $u $b; systemctl daemon-reload; fail \"the monitor did not start: $why\"; fi\n\
         sleep 1; done\n\
         rm -f $b.old $u.old\n\
         echo \"port $p\"; echo \"key $(cat $d/access-key)\"",
        folder = quote(folder),
        service = quote(SERVICE),
    )
}
pub fn find_hub_key() -> String {
    format!("{START}[ -e $u ] || fail 'there is no monitor on this server'\n[ -r $d/access-key ] || fail 'permission denied'\necho \"port $(port)\"; echo \"key $(cat $d/access-key)\"")
}
pub fn hub_access(text: &str) -> Option<HubAccess> {
    let find = |name| fields(text).find(|(k, _)| *k == name).map(|(_, v)| v);
    Some(HubAccess { port: find("port")?.parse().ok()?, key: find("key")?.into() })
}
/// Run as root. Everything it knew is gone too.
pub fn remove_hub() -> String {
    format!(
        "{START}[ -e $u ] && systemctl disable -q --now $n\n\
         rm -f $u $u.old $b $b.old $b.new && rm -rf $d /var/lib/private/$n || fail 'the monitor could not be removed completely'\n\
         systemctl daemon-reload; systemctl reset-failed $n 2>/dev/null; true"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_server_says() {
        let new = hub_on_server("system Linux\nprocessor x86_64\nsystemd yes\nbuild \nport \n");
        assert_eq!(new, HubOnServer { processor: "x86_64".into(), ..HubOnServer::default() });
        let old = hub_on_server("system Linux\nprocessor arm64\nsystemd yes\nbuild ab12\nport 8485\nrunning yes\n");
        assert_eq!((&*old.processor, old.build.as_deref(), old.port, old.running, old.problem), ("aarch64", Some("ab12"), Some(8485), true, None));
        for bad in ["system Darwin\nprocessor arm64\n", "system Linux\nprocessor riscv64\nsystemd yes\n", "system Linux\nprocessor x86_64\n", ""] {
            assert!(hub_on_server(bad).problem.is_some(), "{bad}");
        }
        let a = hub_access("port 8484\nkey abc-_1\n").unwrap();
        assert_eq!((a.port, &*a.key), (8484, "abc-_1"));
        assert!(hub_access("port 8484\nkey \n").is_none());
    }

    #[test]
    fn scripts_are_valid_shell() {
        for s in [find_hub(), RECEIVE_HUB.into(), install_hub("/tmp/it's here", "ab;12"), find_hub_key(), remove_hub(), discard_hub("/tmp/a b")] {
            let r = std::process::Command::new("/bin/sh").args(["-n", "-c", &s]).output().unwrap();
            assert!(r.status.success(), "{}\n{s}", String::from_utf8_lossy(&r.stderr));
        }
    }
}
