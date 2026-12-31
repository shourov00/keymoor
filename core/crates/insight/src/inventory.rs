use crate::quote;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Service {
    pub name: String,
    pub description: String,
    pub state: String,
    pub detail: String,
    pub enabled: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: String,
    pub project: String,
    /// Percent of one processor, while running.
    pub cpu: Option<f64>,
    /// As the container program writes it: `50MiB / 2GiB`.
    pub memory: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct OpenPort {
    pub protocol: String,
    pub address: String,
    pub port: u16,
    /// Empty when hidden from this user.
    pub program: String,
    /// Reachable from other machines, as far as the server itself is concerned.
    pub public: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Inventory {
    pub services: Vec<Service>,
    /// False without systemd.
    pub has_services: bool,
    pub containers: Vec<Container>,
    pub has_containers: bool,
    /// Why there is nothing about containers, if they are there.
    pub containers_closed: bool,
    pub ports: Vec<OpenPort>,
}

pub const TAKE_INVENTORY: &str = r#"exec 2>/dev/null
export LC_ALL=C PATH="$PATH:/usr/sbin:/sbin"
if command -v systemctl >/dev/null && [ -d /run/systemd/system ]; then
  echo "@enabled"; systemctl list-unit-files --type=service --no-legend --no-pager
  echo "@services"; systemctl list-units --type=service --all --no-legend --no-pager --plain
fi
echo "@ports"; ss -Htulpn || netstat -tulpn || { echo "@sockets"; cat /proc/net/tcp /proc/net/tcp6; }
c=$(command -v docker) || c=$(command -v podman)
if [ -n "$c" ]; then
  echo "@containers"
  p='{{.Label "com.docker.compose.project"}}'; case $c in *podman*) p=;; esac
  if $c ps -a --format "{{.ID}}	{{.Names}}	{{.Image}}	{{.State}}	{{.Status}}	{{.Ports}}	$p"; then
    echo "@use"; $c stats --no-stream --format "{{.Name}}	{{.CPUPerc}}	{{.MemUsage}}"
  else echo "@closed"; fi
fi"#;

pub fn inventory(text: &str) -> Inventory {
    let mut out = Inventory::default();
    let mut section = "";
    let mut enabled = std::collections::HashMap::new();
    for l in text.lines() {
        if let Some(s) = l.strip_prefix('@') {
            section = s;
            match s {
                "services" => out.has_services = true,
                "containers" => out.has_containers = true,
                "closed" => out.containers_closed = true,
                _ => {}
            }
            continue;
        }
        let w: Vec<&str> = l.split_whitespace().collect();
        let t: Vec<&str> = l.split('\t').collect();
        match section {
            "enabled" if w.len() >= 2 => {
                let on = match w[1] {
                    "enabled" | "enabled-runtime" => Some(true),
                    "disabled" => Some(false),
                    _ => None,
                };
                enabled.insert(w[0].to_owned(), on);
            }
            // UNIT LOAD ACTIVE SUB DESCRIPTION. Old versions put a dot in front of failed ones.
            "services" => {
                let w = if w.first().is_some_and(|f| !f.contains('.')) { &w[1..] } else { &w[..] };
                if w.len() < 4 || w[1] == "not-found" {
                    continue;
                }
                let on = enabled.get(w[0]).copied().flatten();
                out.services.push(Service { name: w[0].into(), description: w[4..].join(" "), state: w[2].into(), detail: w[3].into(), enabled: on });
            }
            "ports" => out.ports.extend(port(&w)),
            "sockets" => out.ports.extend(socket(&w)),
            "containers" if t.len() >= 6 => out.containers.push(Container {
                id: t[0].into(),
                name: t[1].into(),
                image: t[2].into(),
                state: t[3].to_lowercase(),
                status: t[4].into(),
                ports: t[5].into(),
                project: t.get(6).copied().unwrap_or_default().into(),
                cpu: None,
                memory: String::new(),
            }),
            "use" if t.len() >= 3 => {
                if let Some(c) = out.containers.iter_mut().find(|c| c.name == t[0]) {
                    c.cpu = t[1].trim_end_matches('%').parse().ok();
                    c.memory = t[2].into();
                }
            }
            _ => {}
        }
    }
    let rank = |s: &Service| match (s.state.as_str(), s.detail.as_str()) {
        ("failed", _) => 0,
        ("activating" | "deactivating" | "reloading", _) => 1,
        (_, "running") => 2,
        ("active", _) => 3,
        _ => 4,
    };
    out.services.sort_by(|a, b| (rank(a), &a.name).cmp(&(rank(b), &b.name)));
    out.containers.sort_by(|a, b| (a.state != "running", &a.project, &a.name).cmp(&(b.state != "running", &b.project, &b.name)));
    // Mostly the same twice, for IPv4 and IPv6.
    out.ports.sort_by(|a, b| (a.port, &a.protocol, !a.public, &a.address).cmp(&(b.port, &b.protocol, !b.public, &b.address)));
    out.ports.dedup_by(|b, a| a.port == b.port && a.protocol == b.protocol && a.program == b.program && a.public == b.public);
    out
}
pub(crate) fn port(w: &[&str]) -> Option<OpenPort> {
    let protocol = w.first()?.trim_end_matches('6').to_owned();
    if !matches!(protocol.as_str(), "tcp" | "udp") {
        return None;
    }
    // ss: `tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:(("sshd",pid=1,fd=3))`
    // netstat: `tcp 0 0 0.0.0.0:22 0.0.0.0:* LISTEN 1/sshd`
    let ss = w.get(1)?.parse::<u32>().is_err();
    let (address, port) = w.get(if ss { 4 } else { 3 })?.rsplit_once(':')?;
    let program = if ss {
        w.get(6).and_then(|u| u.split('"').nth(1)).unwrap_or_default()
    } else {
        w.last().and_then(|p| p.split_once('/')).map(|p| p.1.trim_end_matches(':')).unwrap_or_default()
    };
    // `127.0.0.53%lo`, `[::1]`
    let bare = address.trim_matches(['[', ']']).split('%').next().unwrap_or_default();
    let public = !(bare.starts_with("127.") || bare == "::1" || bare.starts_with("::ffff:127."));
    Some(OpenPort { protocol, address: address.to_owned(), port: port.parse().ok()?, program: program.to_owned(), public })
}

/// A line of `/proc/net/tcp`, for servers without the usual tools.
pub(crate) fn socket(w: &[&str]) -> Option<OpenPort> {
    let (address, port) = w.get(1)?.split_once(':').filter(|_| w.get(3) == Some(&"0A"))?;
    // Each group of four bytes is written backwards.
    let bytes: Vec<u8> = (0..address.len() / 8)
        .flat_map(|g| (0..4).rev().map(move |b| g * 8 + b * 2))
        .map(|i| u8::from_str_radix(address.get(i..i + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    let ip: std::net::IpAddr = match bytes.len() {
        4 => <[u8; 4]>::try_from(bytes).ok()?.into(),
        16 => <[u8; 16]>::try_from(bytes).ok()?.into(),
        _ => return None,
    };
    let port = u16::from_str_radix(port, 16).ok()?;
    Some(OpenPort { protocol: "tcp".into(), address: ip.to_string(), port, program: String::new(), public: !ip.to_canonical().is_loopback() })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum PowerAction {
    Start,
    Stop,
    Restart,
}
impl PowerAction {
    fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }
}
/// One container with what it uses now, for watching them all like a dashboard.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct ContainerUse {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    /// `healthy`, `unhealthy` or `starting`, if it has a health check.
    pub health: Option<String>,
    pub ports: String,
    /// Compose project and service; empty without Compose.
    pub project: String,
    pub service: String,
    /// Unix seconds.
    pub created: Option<f64>,
    /// Percent of one processor, while running.
    pub cpu: Option<f64>,
    /// Bytes.
    pub memory: Option<u64>,
    pub memory_limit: Option<u64>,
    /// Bytes since it started.
    pub received: Option<u64>,
    pub sent: Option<u64>,
    pub read: Option<u64>,
    pub written: Option<u64>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct ContainerHost {
    /// `docker` or `podman`; empty when neither is there.
    pub engine: String,
    pub version: String,
    pub cpus: u32,
    pub memory: u64,
    pub containers: Vec<ContainerUse>,
    /// This user may not ask the engine.
    pub closed: bool,
}

pub const TAKE_CONTAINERS: &str = r#"exec 2>/dev/null
export LC_ALL=C PATH="$PATH:/usr/sbin:/sbin"
c=$(command -v docker) || c=$(command -v podman) || exit 0
echo "@engine ${c##*/}"
case $c in
  *podman*) p='	'; echo "@version $($c version --format '{{.Client.Version}}')"; echo "@size $($c info --format '{{.Host.CPUs}} {{.Host.MemTotal}}')" ;;
  *) p='{{.Label "com.docker.compose.project"}}	{{.Label "com.docker.compose.service"}}'; echo "@version $($c version --format '{{.Server.Version}}')"; echo "@size $($c info --format '{{.NCPU}} {{.MemTotal}}')" ;;
esac
echo "@list"
$c ps -a --format "{{.ID}}	{{.Names}}	{{.Image}}	{{.State}}	{{.Status}}	{{.Ports}}	{{.CreatedAt}}	$p" || { echo "@closed"; exit 0; }
echo "@use"; $c stats --no-stream --format "{{.Name}}	{{.CPUPerc}}	{{.MemUsage}}	{{.NetIO}}	{{.BlockIO}}""#;

/// `1.5GiB`, `12.3kB`, `0B`: as the engine writes sizes.
fn size(s: &str) -> Option<u64> {
    let s = s.trim();
    let at = s.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let n: f64 = s[..at].parse().ok()?;
    let unit = match s[at..].trim() {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024f64.powi(4),
        _ => return None,
    };
    Some((n * unit).round() as u64)
}
fn pair(s: &str) -> (Option<u64>, Option<u64>) {
    s.split_once(" / ").map_or((None, None), |(a, b)| (size(a), size(b)))
}

pub fn container_host(text: &str) -> ContainerHost {
    let clock = crate::time::Clock { now: 0.0, offset: 0 };
    let mut out = ContainerHost::default();
    let mut section = "";
    for l in text.lines() {
        if let Some(s) = l.strip_prefix('@') {
            let (name, rest) = s.split_once(' ').unwrap_or((s, ""));
            match name {
                "engine" => out.engine = rest.into(),
                "version" => out.version = rest.trim().into(),
                "size" => {
                    let mut w = rest.split_whitespace();
                    out.cpus = w.next().and_then(|n| n.parse().ok()).unwrap_or(0);
                    out.memory = w.next().and_then(|n| n.parse().ok()).unwrap_or(0);
                }
                "closed" => out.closed = true,
                _ => {}
            }
            section = name;
            continue;
        }
        let t: Vec<&str> = l.split('\t').collect();
        match section {
            "list" if t.len() >= 7 => {
                let status = t[4].to_owned();
                let health = ["unhealthy", "healthy", "health: starting"].iter().find(|h| status.contains(&format!("({h})"))).map(|h| h.trim_start_matches("health: ").to_owned());
                out.containers.push(ContainerUse {
                    id: t[0].into(),
                    name: t[1].into(),
                    image: t[2].into(),
                    state: t[3].to_lowercase(),
                    status,
                    health,
                    ports: t[5].into(),
                    created: clock.iso(t[6]).map(|c| c.0),
                    project: t.get(7).copied().unwrap_or_default().into(),
                    service: t.get(8).copied().unwrap_or_default().into(),
                    ..Default::default()
                });
            }
            "use" if t.len() >= 5 => {
                if let Some(c) = out.containers.iter_mut().find(|c| c.name == t[0]) {
                    c.cpu = t[1].trim_end_matches('%').parse().ok();
                    (c.memory, c.memory_limit) = pair(t[2]);
                    (c.received, c.sent) = pair(t[3]);
                    (c.read, c.written) = pair(t[4]);
                }
            }
            _ => {}
        }
    }
    out.containers.sort_by(|a, b| (&a.project, &a.name).cmp(&(&b.project, &b.name)));
    out
}

pub fn change_service(name: &str, action: PowerAction) -> String {
    format!("systemctl --no-ask-password {} -- {}", action.word(), quote(name))
}
pub fn change_container(id: &str, action: PowerAction) -> String {
    format!("$(command -v docker || command -v podman) {} -- {}", action.word(), quote(id))
}
pub fn end_process(pid: u32, force: bool) -> String {
    format!("kill -{} {pid}", if force { "KILL" } else { "TERM" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_all_parts() {
        let i = inventory(
            "@enabled\nnginx.service enabled enabled\nx.service static -\n@services\nx.service loaded active running X thing\n● bad.service loaded failed failed Bad\nnginx.service loaded inactive dead Web server\ngone.service not-found inactive dead gone\n\
             @ports\ntcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=1,fd=3))\ntcp LISTEN 0 128 [::]:22 [::]:* users:((\"sshd\",pid=1,fd=4))\nudp UNCONN 0 0 127.0.0.53%lo:53 0.0.0.0:*\ntcp 0 0 127.0.0.1:5432 0.0.0.0:* LISTEN 77/postgres\n\
             @containers\nabc\tdb\tpostgres:18\texited\tExited (0) 2 days ago\t\tshop\ndef\tweb\tnginx\trunning\tUp 3 days\t0.0.0.0:80->80/tcp\tshop\n@use\nweb\t1.50%\t50MiB / 2GiB\n",
        );
        assert_eq!(i.services.iter().map(|s| (s.name.as_str(), s.enabled)).collect::<Vec<_>>(), [("bad.service", None), ("x.service", None), ("nginx.service", Some(true))]);
        assert_eq!(i.ports.iter().map(|p| (p.port, p.program.as_str(), p.public)).collect::<Vec<_>>(), [(22, "sshd", true), (53, "", false), (5432, "postgres", false)]);
        assert_eq!((i.containers[0].name.as_str(), i.containers[0].cpu, i.containers[0].memory.as_str()), ("web", Some(1.5), "50MiB / 2GiB"));
        assert!(i.has_services && i.has_containers && !i.containers_closed);
        let raw = inventory("@ports\n@sockets\n  sl  local_address rem_address   st\n   0: 0100007F:1F90 00000000:0000 0A 0\n   1: 00000000:0016 00000000:0000 0A 0\n   2: 0100007F:1F91 0100007F:0016 01 0\n   0: 00000000000000000000000001000000:0050 0:0 0A 0\n");
        assert_eq!(raw.ports.iter().map(|p| (p.address.as_str(), p.port, p.public)).collect::<Vec<_>>(), [("0.0.0.0", 22, true), ("::1", 80, false), ("127.0.0.1", 8080, false)]);
        assert!(!inventory("@containers\n@closed\n").has_services);
    }
    #[test]
    fn reads_containers_and_their_use() {
        let h = container_host(
            "@engine docker\n@version 29.5.3\n@size 2 1987654321\n@list\n\
             abc\tweb\tnginx\trunning\tUp 3 hours (healthy)\t0.0.0.0:80->80/tcp\t2026-12-31 10:00:00 +0000 UTC\tshop\tweb\n\
             def\tdb\tpostgres:18\texited\tExited (0) 2 days ago\t\t2026-12-29 10:00:00 +0100 CET\tshop\tdb\n\
             @use\nweb\t1.50%\t50MiB / 1.851GiB\t1.2kB / 3.4MB\t0B / 8.19kB\n",
        );
        assert_eq!((h.engine.as_str(), h.version.as_str(), h.cpus, h.memory, h.closed), ("docker", "29.5.3", 2, 1_987_654_321, false));
        let web = &h.containers[1];
        assert_eq!((web.name.as_str(), web.health.as_deref(), web.service.as_str(), web.created), ("web", Some("healthy"), "web", Some(1_798_711_200.0)));
        assert_eq!((web.cpu, web.memory, web.received, web.sent, web.read, web.written), (Some(1.5), Some(52_428_800), Some(1200), Some(3_400_000), Some(0), Some(8190)));
        assert_eq!((h.containers[0].name.as_str(), h.containers[0].cpu, h.containers[0].created), ("db", None, Some(1_798_534_800.0)));
        assert_eq!(container_host("").engine, "");
        assert!(container_host("@engine podman\n@list\n@closed\n").closed);
    }
    #[test]
    fn names_cannot_become_commands() {
        assert_eq!(change_service("a; rm -rf '/'", PowerAction::Stop), r"systemctl --no-ask-password stop -- 'a; rm -rf '\''/'\'''");
    }
}
