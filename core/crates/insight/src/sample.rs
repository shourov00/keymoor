//! The script waits for a line before each answer, so it runs only while watched and ends with the connection.

use crate::Lines;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Run with `/bin/sh -c`. Answers `sample`, `sample full` (with disk space) and `name <pid>…`.
pub const SAMPLER: &str = r#"exec 2>/dev/null
export LC_ALL=C PATH="$PATH:/usr/sbin:/sbin"
if [ ! -r /proc/stat ]; then echo "@other $(uname -s)"; exit 0; fi
echo "@facts"
echo "host $(hostname || cat /proc/sys/kernel/hostname)"
echo "kernel $(uname -r)"
echo "machine $(uname -m)"
echo "user $(id -un)"
echo "zone $(date +%z)"
echo "tick $(getconf CLK_TCK || echo 100)"
echo "page $(getconf PAGESIZE || echo 4096)"
[ -r /etc/os-release ] && (. /etc/os-release; echo "system $PRETTY_NAME")
sed -n 's/^model name[^:]*: */processor /p' /proc/cpuinfo | head -n 1
echo "virtual $(systemd-detect-virt)"
echo "addresses $(hostname -I || ip -o addr show scope global | awk '{ sub("/.*", "", $4); printf "%s ", $4 }')"
[ -e /var/run/reboot-required ] && echo "restart yes"
echo "@end"
while read -r what rest; do
  case $what in
  sample)
    echo "@uptime"; cat /proc/uptime /proc/loadavg
    echo "@stat"; grep -E '^(cpu|procs_)' /proc/stat
    echo "@memory"; cat /proc/meminfo
    echo "@net"; cat /proc/net/dev
    echo "@snmp"; grep '^Tcp:' /proc/net/snmp
    echo "@disks"; cat /proc/diskstats
    echo "@processes"
    cat /proc/[0-9]*/stat | awk '{
      if (!match($0, /.*\) /)) next
      a = index($0, "("); name = substr($0, a + 1, RLENGTH - a - 2); split(substr($0, RLENGTH + 1), f, " ")
      n++; if (f[22] > 0) print int($0), f[1], f[12] + f[13], f[22], f[18], f[20], name
    } END { print "count", n }'
    if [ "$rest" = full ]; then
      echo "@space"; $(command -v timeout >/dev/null && echo timeout 5) df -kPT
      echo "@inodes"; $(command -v timeout >/dev/null && echo timeout 5) df -iP
      echo "@users"; who
    fi;;
  name)
    echo "@names"
    for p in $rest; do
      [ -r /proc/$p/cmdline ] && echo "$p $(stat -c %U /proc/$p) $(tr '\0\n' '  ' </proc/$p/cmdline | cut -c 1-400)"
    done;;
  esac
  echo "@end"
done"#;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct ServerFacts {
    pub host: String,
    pub system: String,
    pub kernel: String,
    pub machine: String,
    pub processor: String,
    /// `kvm`, `lxc`…; empty on real hardware.
    pub virtualization: String,
    pub addresses: Vec<String>,
    pub user: String,
    /// Seconds east of UTC.
    pub utc_offset: i32,
    pub needs_restart: bool,
}
/// Percent of all processors together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct CpuUse {
    pub used: f64,
    pub programs: f64,
    pub system: f64,
    pub waiting: f64,
    pub stolen: f64,
}
/// Bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct MemoryUse {
    pub total: u64,
    pub used: u64,
    /// Holds files that are given up when programs need the room.
    pub cached: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct InterfaceUse {
    pub name: String,
    /// Bytes per second.
    pub received: f64,
    pub sent: f64,
    pub total_received: u64,
    pub total_sent: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Volume {
    pub mount: String,
    pub device: String,
    pub kind: String,
    pub total: u64,
    pub used: u64,
    /// What ordinary users can still fill.
    pub available: u64,
    /// Percent of the possible number of files.
    pub files_used: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub command: String,
    pub user: String,
    /// Percent of one processor, as `top` shows it.
    pub cpu: f64,
    pub memory: u64,
    pub threads: u32,
    pub age: f64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Sample {
    pub uptime: f64,
    pub cpu: CpuUse,
    pub cores: Vec<f64>,
    /// Over 1, 5 and 15 minutes.
    pub load: Vec<f64>,
    pub memory: MemoryUse,
    /// Bytes per second to and from the outside.
    pub received: f64,
    pub sent: f64,
    pub interfaces: Vec<InterfaceUse>,
    /// Bytes per second.
    pub disk_read: f64,
    pub disk_written: f64,
    /// Percent of the time that the busiest disk was busy.
    pub disk_busy: f64,
    pub volumes: Vec<Volume>,
    pub processes: Vec<Process>,
    pub process_count: u32,
    pub connections: u32,
    pub logged_in: Vec<String>,
}

#[derive(Debug)]
pub enum Reading {
    Facts(ServerFacts),
    /// Not Linux; this is its name.
    Unsupported(String),
    Ask(String),
    Sample(Box<Sample>),
}

#[derive(Clone, Default)]
struct Counters {
    uptime: f64,
    cpus: Vec<[u64; 8]>,
    net: HashMap<String, (u64, u64)>,
    disks: HashMap<String, (u64, u64, u64)>,
    ticks: HashMap<(u32, u64), u64>,
}
struct Running {
    pid: u32,
    ticks: u64,
    pages: u64,
    threads: u32,
    started: u64,
    name: String,
}

#[derive(Default)]
pub struct Sampler {
    lines: Lines,
    section: String,
    block: HashMap<String, Vec<String>>,
    tick: f64,
    page: u64,
    before: Option<Counters>,
    /// By process id and start, because ids are used again.
    names: HashMap<(u32, u64), (String, String)>,
    held: Option<(Sample, Vec<(u32, u64)>)>,
    volumes: Vec<Volume>,
    logged_in: Vec<String>,
    rounds: u32,
}

const TOP: usize = 25;
const SPACE_EVERY: u32 = 10;

impl Sampler {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn request(&mut self) -> &'static str {
        self.rounds += 1;
        // The first two make one sample; the space belongs into it.
        if self.rounds == 2 || self.rounds.is_multiple_of(SPACE_EVERY) { "sample full\n" } else { "sample\n" }
    }

    pub fn feed(&mut self, data: &[u8]) -> Vec<Reading> {
        let mut lines = std::mem::take(&mut self.lines);
        let mut out = vec![];
        lines.feed(data, |l| match l.strip_prefix('@') {
            Some("end") => {
                self.section.clear();
                let block = std::mem::take(&mut self.block);
                out.extend(self.take(block));
            }
            Some(name) if name.starts_with("other ") => out.push(Reading::Unsupported(name[6..].trim().to_owned())),
            Some(name) => {
                self.section = name.to_owned();
                self.block.insert(name.to_owned(), vec![]);
            }
            None => {
                if let Some(s) = self.block.get_mut(&self.section) {
                    s.push(l.to_owned());
                }
            }
        });
        self.lines = lines;
        out
    }

    fn take(&mut self, b: HashMap<String, Vec<String>>) -> Option<Reading> {
        if let Some(f) = b.get("facts") {
            return Some(Reading::Facts(self.facts(f)));
        }
        if let Some(names) = b.get("names") {
            let (mut sample, wanted) = self.held.take()?;
            for l in names {
                let mut w = l.splitn(3, ' ');
                let (Some(pid), Some(user), Some(command)) = (w.next().and_then(|p| p.parse::<u32>().ok()), w.next(), w.next()) else { continue };
                if let Some(key) = wanted.iter().find(|k| k.0 == pid) {
                    self.names.insert(*key, (user.to_owned(), command.trim().to_owned()));
                }
            }
            for k in wanted {
                // Gone in the meantime, or hidden: not asked for again.
                self.names.entry(k).or_default();
            }
            self.name(&mut sample);
            return Some(Reading::Sample(Box::new(sample)));
        }
        b.contains_key("uptime").then(|| self.sample(&b)).flatten()
    }

    fn facts(&mut self, lines: &[String]) -> ServerFacts {
        let all: HashMap<&str, &str> = lines.iter().filter_map(|l| l.split_once(' ')).map(|(k, v)| (k, v.trim())).collect();
        let get = |k: &str| all.get(k).copied().unwrap_or_default().to_owned();
        self.tick = get("tick").parse().unwrap_or(100.0);
        self.page = get("page").parse().unwrap_or(4096);
        ServerFacts {
            host: get("host"),
            system: Some(get("system")).filter(|s| !s.is_empty()).unwrap_or("Linux".into()),
            kernel: get("kernel"),
            machine: get("machine"),
            processor: get("processor").split_whitespace().collect::<Vec<_>>().join(" "),
            virtualization: Some(get("virtual")).filter(|v| v != "none").unwrap_or_default(),
            addresses: get("addresses").split_whitespace().take(8).map(Into::into).collect(),
            user: get("user"),
            utc_offset: crate::time::offset(&get("zone")).map_or(0, |(o, _)| o as i32),
            needs_restart: get("restart") == "yes",
        }
    }

    fn sample(&mut self, b: &HashMap<String, Vec<String>>) -> Option<Reading> {
        let none = vec![];
        let get = |k: &str| b.get(k).unwrap_or(&none);
        let mut now = Counters::default();
        let mut s = Sample::default();

        let up = get("uptime");
        now.uptime = up.first()?.split(' ').next()?.parse().ok()?;
        s.uptime = now.uptime;
        s.load = up.get(1).map(|l| l.split(' ').take(3).filter_map(|n| n.parse().ok()).collect()).unwrap_or_default();

        for l in get("stat").iter().filter(|l| l.starts_with("cpu")) {
            let mut n = l.split_whitespace().skip(1).map(|n| n.parse().unwrap_or(0));
            now.cpus.push(std::array::from_fn(|_| n.next().unwrap_or(0)));
        }
        s.memory = memory(get("memory"));
        for l in get("net") {
            let Some((name, rest)) = l.split_once(':') else { continue };
            let n: Vec<u64> = rest.split_whitespace().map(|n| n.parse().unwrap_or(0)).collect();
            if n.len() >= 9 {
                now.net.insert(name.trim().to_owned(), (n[0], n[8]));
            }
        }
        for l in get("disks") {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w.len() >= 13 {
                let n = |i: usize| w[i].parse().unwrap_or(0u64);
                now.disks.insert(w[2].to_owned(), (n(5) * 512, n(9) * 512, n(12)));
            }
        }
        if let [head, values] = get("snmp").as_slice() {
            let at = head.split(' ').position(|h| h == "CurrEstab");
            s.connections = at.and_then(|i| values.split(' ').nth(i)?.parse().ok()).unwrap_or(0);
        }
        let mut running = vec![];
        for l in get("processes") {
            let mut w = l.splitn(7, ' ');
            let first = w.next().unwrap_or_default();
            if first == "count" {
                s.process_count = w.next().and_then(|n| n.parse().ok()).unwrap_or(0);
                continue;
            }
            let state = w.next();
            let mut n = || w.next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0) as u64;
            let (ticks, pages, threads, started) = (n(), n(), n(), n());
            if let (Ok(pid), Some(_), Some(name)) = (first.parse(), state, w.next()) {
                now.ticks.insert((pid, started), ticks);
                running.push(Running { pid, ticks, pages, threads: threads as u32, started, name: name.to_owned() });
            }
        }
        if b.contains_key("space") {
            self.volumes = volumes(get("space"), get("inodes"));
            self.logged_in = get("users").iter().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        }
        s.volumes = self.volumes.clone();
        s.logged_in = self.logged_in.clone();

        let before = self.before.replace(now.clone())?;
        let time = now.uptime - before.uptime;
        if time <= 0.0 {
            // Restarted in between.
            return None;
        }
        let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 / time;
        let mut cpus = now.cpus.iter().zip(&before.cpus).map(|(n, b)| cpu(n, b));
        s.cpu = cpus.next().unwrap_or_default();
        s.cores = cpus.map(|c| c.used).collect();

        for (name, (r, t)) in &now.net {
            let Some((r0, t0)) = before.net.get(name) else { continue };
            s.interfaces.push(InterfaceUse { name: name.clone(), received: rate(*r, *r0), sent: rate(*t, *t0), total_received: *r, total_sent: *t });
        }
        s.interfaces.sort_by(|a, b| (inside(&a.name), &a.name).cmp(&(inside(&b.name), &b.name)));
        for i in s.interfaces.iter().filter(|i| !inside(&i.name)) {
            s.received += i.received;
            s.sent += i.sent;
        }
        s.interfaces.retain(|i| !inside(&i.name) || i.total_received + i.total_sent > 0);

        for (name, (r, w, busy)) in now.disks.iter().filter(|(n, _)| whole_disk(n, &now.disks)) {
            let Some((r0, w0, busy0)) = before.disks.get(name) else { continue };
            s.disk_read += rate(*r, *r0);
            s.disk_written += rate(*w, *w0);
            s.disk_busy = s.disk_busy.max((rate(*busy, *busy0) / 10.0).min(100.0));
        }

        let share = |r: &Running| {
            // New ones are counted from their start.
            let old = before.ticks.get(&(r.pid, r.started)).copied().unwrap_or(0);
            let since = time.min(now.uptime - r.started as f64 / self.tick).max(0.01);
            r.ticks.saturating_sub(old) as f64 / self.tick / since * 100.0
        };
        let mut all: Vec<(f64, Running)> = running.into_iter().map(|r| (share(&r), r)).collect();
        let mut chosen = HashSet::new();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        chosen.extend(all.iter().take(TOP).filter(|p| p.0 > 0.0).map(|p| p.1.pid));
        all.sort_by_key(|p| std::cmp::Reverse(p.1.pages));
        chosen.extend(all.iter().take(TOP).map(|p| p.1.pid));
        all.retain(|p| chosen.contains(&p.1.pid));
        let keys: Vec<(u32, u64)> = all.iter().map(|p| (p.1.pid, p.1.started)).collect();
        s.processes = all
            .into_iter()
            .map(|(cpu, r)| Process {
                pid: r.pid,
                name: r.name,
                command: String::new(),
                user: String::new(),
                cpu,
                memory: r.pages * self.page,
                threads: r.threads,
                age: (now.uptime - r.started as f64 / self.tick).max(0.0),
            })
            .collect();

        self.names.retain(|k, _| now.ticks.contains_key(k));
        let wanted: Vec<_> = keys.into_iter().filter(|k| !self.names.contains_key(k)).collect();
        if wanted.is_empty() {
            self.name(&mut s);
            return Some(Reading::Sample(Box::new(s)));
        }
        let ask = wanted.iter().fold("name".to_owned(), |a, k| a + " " + &k.0.to_string()) + "\n";
        self.held = Some((s, wanted));
        Some(Reading::Ask(ask))
    }

    fn name(&self, s: &mut Sample) {
        for p in &mut s.processes {
            if let Some((_, (user, command))) = self.names.iter().find(|(k, _)| k.0 == p.pid) {
                p.user.clone_from(user);
                p.command = if command.is_empty() { format!("[{}]", p.name) } else { command.clone() };
            }
        }
    }
}

fn cpu(now: &[u64; 8], before: &[u64; 8]) -> CpuUse {
    // user nice system idle iowait irq softirq steal
    let d: [f64; 8] = std::array::from_fn(|i| now[i].saturating_sub(before[i]) as f64);
    let all = d.iter().sum::<f64>();
    if all <= 0.0 {
        return CpuUse::default();
    }
    let p = |n: f64| n / all * 100.0;
    CpuUse { used: p(all - d[3] - d[4]), programs: p(d[0] + d[1]), system: p(d[2] + d[5] + d[6]), waiting: p(d[4]), stolen: p(d[7]) }
}
fn memory(lines: &[String]) -> MemoryUse {
    let all: HashMap<&str, u64> = lines
        .iter()
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k, v.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0u64) * 1024))
        .collect();
    let get = |k: &str| all.get(k).copied().unwrap_or(0);
    let total = get("MemTotal");
    let cached = get("Buffers") + get("Cached") + get("SReclaimable");
    // Old kernels do not say what is available.
    let available = all.get("MemAvailable").copied().unwrap_or(get("MemFree") + cached);
    MemoryUse { total, used: total.saturating_sub(available), cached: cached.saturating_sub(get("Shmem")), swap_total: get("SwapTotal"), swap_used: get("SwapTotal").saturating_sub(get("SwapFree")) }
}
/// Traffic here never leaves the server, or is counted elsewhere already.
fn inside(name: &str) -> bool {
    name == "lo" || ["veth", "docker", "br-", "virbr", "vnet", "cni", "flannel", "cali", "ifb", "podman", "lxcbr", "lxdbr", "tap", "dummy"].iter().any(|p| name.starts_with(p))
}
fn whole_disk<T>(name: &str, all: &HashMap<String, T>) -> bool {
    if ["loop", "ram", "dm-", "md", "zram", "sr", "fd"].iter().any(|p| name.starts_with(p)) {
        return false;
    }
    // `sda1` belongs to `sda`, `nvme0n1p2` to `nvme0n1`.
    let disk = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let parent = disk.strip_suffix('p').filter(|d| d.ends_with(|c: char| c.is_ascii_digit())).unwrap_or(disk);
    disk == name || !all.contains_key(parent)
}
fn volumes(space: &[String], inodes: &[String]) -> Vec<Volume> {
    const PRETEND: [&str; 16] = [
        "tmpfs", "devtmpfs", "squashfs", "overlay", "efivarfs", "ramfs", "nsfs", "shm", "udev", "cgroup", "fuse.snapfuse", "fuse.lxcfs", "iso9660", "devfs", "autofs", "proc",
    ];
    let mut files: HashMap<String, f64> = HashMap::new();
    for l in inodes.iter().skip(1) {
        let w: Vec<&str> = l.split_whitespace().collect();
        if let (Some(p), true) = (w.get(4).and_then(|p| p.strip_suffix('%')?.parse().ok()), w.len() >= 6) {
            files.insert(w[5..].join(" "), p);
        }
    }
    let mut out: Vec<Volume> = vec![];
    for l in space.iter().skip(1) {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.len() < 7 {
            continue;
        }
        let n = |i: usize| w[i].parse::<u64>().unwrap_or(0) * 1024;
        let mount = w[6..].join(" ");
        if n(2) == 0 || (PRETEND.contains(&w[1]) && mount != "/") {
            continue;
        }
        let v = Volume { files_used: files.get(&mount).copied(), mount, device: w[0].into(), kind: w[1].into(), total: n(2), used: n(3), available: n(4) };
        // The same disk shown in several places.
        match out.iter_mut().find(|o| o.device == v.device && o.total == v.total && v.device.starts_with('/')) {
            Some(o) if v.mount.len() < o.mount.len() => *o = v,
            Some(_) => {}
            None => out.push(v),
        }
    }
    out.sort_by(|a, b| a.mount.cmp(&b.mount));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(up: &str, user: u32, idle: u32, rx: u32, sectors: u32, ticks: u32) -> String {
        format!(
            "@uptime\n{up} 100.0\n0.10 0.20 0.30 1/200 999\n@stat\ncpu  {user} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {user} 0 0 {idle} 0 0 0 0 0 0\n\
             @memory\nMemTotal: 1000 kB\nMemFree: 100 kB\nMemAvailable: 400 kB\nCached: 300 kB\nSwapTotal: 50 kB\nSwapFree: 40 kB\n\
             @net\nInter-| Receive\n face |bytes\n    lo: 999999 0 0 0 0 0 0 0 999999 0 0 0 0 0 0 0\n  eth0: {rx} 0 0 0 0 0 0 0 7 0 0 0 0 0 0 0\n\
             @snmp\nTcp: RtoMin CurrEstab InSegs\nTcp: 200 12 5\n\
             @disks\n 8 0 sda 1 0 {sectors} 0 1 0 0 0 0 500 0\n 8 1 sda1 1 0 {sectors} 0 1 0 0 0 0 500 0\n 253 0 dm-0 1 0 {sectors} 0 1 0 0 0 0 5 0\n\
             @processes\n10 S {ticks} 25 3 100 my (odd) name\n11 S 0 10 1 100 idle\ncount 80\n"
        )
    }
    #[test]
    fn two_rounds_make_a_sample() {
        let mut m = Sampler::new();
        let facts = "@facts\nhost web\nsystem Debian 13\ntick 100\npage 4096\nzone +0530\nvirtual none\naddresses 10.0.0.1 fd00::1 \n@end\n";
        let Reading::Facts(f) = m.feed(facts.as_bytes()).remove(0) else { panic!() };
        assert_eq!((f.host.as_str(), f.utc_offset, f.virtualization.as_str(), f.addresses.len()), ("web", 19800, "", 2));
        assert!(m.feed((round("1000.0", 100, 900, 1000, 0, 50) + "@end\n").as_bytes()).is_empty(), "one round has no rates");
        let space = "@space\nFilesystem Type 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 ext4 1000 600 300 67% /\n/dev/sda1 ext4 1000 600 300 67% /data/same disk\ntmpfs tmpfs 10 0 10 0% /run\n\
                     @inodes\nFilesystem Inodes IUsed IFree IUse% Mounted on\n/dev/sda1 100 50 50 50% /\n@users\nann pts/0  2026-01-01\n@end\n";
        let text = round("1002.0", 150, 1050, 3000, 8, 150) + space;
        let mut got: Vec<Reading> = text.as_bytes().chunks(13).flat_map(|c| m.feed(c)).collect();
        let Reading::Ask(ask) = got.remove(0) else { panic!() };
        assert!(got.is_empty());
        assert!(ask == "name 10 11\n", "{ask}");
        let mut got = m.feed(b"@names\n10 ann /bin/odd --flag x \n@end\n");
        let Reading::Sample(s) = got.remove(0) else { panic!() };
        assert_eq!((s.cpu.used, s.cores.clone(), s.load.clone()), (25.0, vec![25.0], vec![0.1, 0.2, 0.3]));
        assert_eq!((s.received, s.sent, s.disk_read, s.connections, s.process_count), (1000.0, 0.0, 2048.0, 12, 80));
        assert_eq!((s.memory.total, s.memory.used, s.memory.swap_used), (1000 * 1024, 600 * 1024, 10 * 1024));
        assert_eq!(s.volumes.iter().map(|v| (v.mount.as_str(), v.files_used)).collect::<Vec<_>>(), [("/", Some(50.0))]);
        let p = &s.processes[0];
        assert_eq!((p.pid, p.name.as_str(), p.command.as_str(), p.user.as_str(), p.cpu, p.memory), (10, "my (odd) name", "/bin/odd --flag x", "ann", 50.0, 25 * 4096));
        assert_eq!(s.processes[1].command, "[idle]");
        let again = m.feed((round("1004.0", 150, 1250, 3000, 8, 150) + "@end\n").as_bytes());
        assert!(matches!(&again[..], [Reading::Sample(s)] if s.volumes.len() == 1 && s.processes[0].user == "ann"));
        assert!(m.feed((round("5.0", 1, 1, 0, 0, 0) + "@end\n").as_bytes()).is_empty());
    }
    #[test]
    fn disks_and_their_parts() {
        let all: HashMap<String, ()> = ["sda", "sda1", "nvme0n1", "nvme0n1p1", "xvda1", "mmcblk0", "mmcblk0p2", "dm-0", "loop3"].iter().map(|s| (s.to_string(), ())).collect();
        let mut whole: Vec<&str> = all.keys().map(String::as_str).filter(|n| whole_disk(n, &all)).collect();
        whole.sort_unstable();
        assert_eq!(whole, ["mmcblk0", "nvme0n1", "sda", "xvda1"]);
    }
    #[test]
    fn other_systems_say_so() {
        assert!(matches!(&Sampler::new().feed(b"@other Darwin\n")[..], [Reading::Unsupported(s)] if s == "Darwin"));
    }
}
