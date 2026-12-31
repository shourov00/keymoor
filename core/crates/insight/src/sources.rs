use crate::quote;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LogSource {
    Journal,
    Kernel,
    Service { name: String },
    File { path: String },
    Container { name: String },
    /// Several at once, as one log.
    Containers { names: Vec<String> },
}
impl LogSource {
    /// Its lines say which container and stream they come from: read them with [`crate::LineReader::read_tagged`].
    pub fn is_tagged(&self) -> bool {
        matches!(self, Self::Container { .. } | Self::Containers { .. })
    }
    fn containers(&self) -> Option<Vec<&str>> {
        match self {
            Self::Container { name } => Some(vec![name]),
            Self::Containers { names } => Some(names.iter().map(String::as_str).collect()),
            _ => None,
        }
    }
}
/// Puts `name<tab>stream<tab>` in front of each line; 1 is the standard output, 2 the errors.
const TAG: &str = "tag() { while IFS= read -r l; do printf '%s\\t%s\\t%s\\n' \"$1\" \"$2\" \"$l\"; done; }\n";
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LogPlace {
    pub source: LogSource,
    pub size: Option<u64>,
    /// Unix seconds.
    pub modified: Option<f64>,
    pub readable: bool,
    pub web: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LogPlaces {
    pub places: Vec<LogPlace>,
    pub incomplete: bool,
}

const ENGINE: &str = "$(command -v docker || command -v podman)";

pub const FIND_LOGS: &str = r#"exec 2>/dev/null
export LC_ALL=C PATH="$PATH:/usr/sbin:/sbin"
if command -v journalctl >/dev/null; then
  if [ "$(id -u)" = 0 ] || id -Gn | grep -qwE 'adm|systemd-journal'; then echo "journal yes"; else echo "journal no"; fi
  systemctl list-units --type=service --all --no-legend --no-pager --plain | while read -r u l a s d; do [ "$l" = loaded ] && echo "service $u"; done
fi
[ "$(id -u)" = 0 ] || for d in /var/log/*/; do [ -d "$d" ] && [ ! -r "$d" ] && echo "closed $d"; done
[ "$(id -u)" = 0 ] || case "$(id -Gn)" in *docker*) ;; *) [ -S /var/run/docker.sock ] && echo "closed docker" ;; esac
c=$(command -v docker || command -v podman) && $c ps -a --format '{{.Names}}' | sed 's/^/container /'
set --
for d in /var/log "$HOME/.pm2/logs" "$HOME/logs" /var/www/*/logs /srv/*/logs /opt/*/logs; do [ -d "$d" ] && set -- "$@" "$d"; done
find "$@" -maxdepth 4 -type f -size +0 -exec stat -c '%s %Y %n' {} + | grep -vE '(\.gz|\.xz|\.bz2|\.zst|\.old|\.[0-9]+|-[0-9]{8}|\.journal~?|/[bw]tmp|/lastlog|/faillog|/tallylog|/sa/sa[0-9]+|\.db)$' | head -n 400 |
while read -r s m f; do r=no; [ -r "$f" ] && r=yes; echo "file $r $s $m $f"; done"#;

pub fn log_places(text: &str) -> LogPlaces {
    let mut out = LogPlaces::default();
    let mut journal = None;
    let place = |source, readable| LogPlace { source, size: None, modified: None, readable, web: false };
    for l in text.lines() {
        let Some((kind, rest)) = l.split_once(' ') else { continue };
        match kind {
            "journal" => {
                let all = rest == "yes";
                journal = Some(all);
                out.incomplete |= !all;
                out.places.push(place(LogSource::Journal, all));
                out.places.push(place(LogSource::Kernel, all));
            }
            "service" => out.places.push(place(LogSource::Service { name: rest.to_owned() }, journal == Some(true))),
            "container" => out.places.push(place(LogSource::Container { name: rest.to_owned() }, true)),
            "closed" => out.incomplete = true,
            "file" => {
                let mut w = rest.splitn(4, ' ');
                let (Some(readable), Some(size), Some(modified), Some(path)) = (w.next(), w.next(), w.next(), w.next()) else { continue };
                let readable = readable == "yes";
                out.incomplete |= !readable;
                let name = path.to_ascii_lowercase();
                let web = name.contains("access") && !name.ends_with(".err");
                out.places.push(LogPlace { source: LogSource::File { path: path.to_owned() }, size: size.parse().ok(), modified: modified.parse().ok(), readable, web });
            }
            _ => {}
        }
    }
    out
}

/// Prints a file together with the older parts that were set aside, oldest first. `$m` limits it
/// to parts written in the last so many minutes.
const WHOLE_FILE: &str = r#"whole() {
  f=$1; m=$2; set -- "$f"
  for r in "$f".[0-9]* "$f"-[0-9]*; do [ -f "$r" ] && [ -n "$(find "$r" -mmin "-$m")" ] && set -- "$@" "$r"; done
  ls -tr -- "$@" | while IFS= read -r r; do
    case $r in *.gz) gzip -dc < "$r";; *.xz) xz -dc < "$r";; *.bz2) bzip2 -dc < "$r";; *.zst) zstd -dc < "$r";; *) cat < "$r";; esac
  done
}
"#;
const TEN_YEARS: u32 = 5_256_000;

fn journal(source: &LogSource) -> Option<String> {
    let of = match source {
        LogSource::Journal => String::new(),
        LogSource::Kernel => " -k".into(),
        LogSource::Service { name } => format!(" -u {}", quote(name)),
        _ => return None,
    };
    Some(format!(
        "f=; journalctl --help | grep -q -- --output-fields && f=--output-fields=MESSAGE,PRIORITY,SYSLOG_IDENTIFIER,_COMM,_PID\n\
         j() {{ journalctl -q --no-pager -o json $f{of} \"$@\"; }}\n"
    ))
}

/// The last lines, and then whatever is added, until its input ends.
pub fn follow_log(source: &LogSource, lines: u32) -> String {
    if let Some(names) = source.containers() {
        return follow_containers(&names, lines);
    }
    let (before, command) = match source {
        LogSource::File { path } => (String::new(), format!("tail -n {lines} -F {}", path_argument(path))),
        s => (journal(s).unwrap_or_default(), format!("j -n {lines} -f")),
    };
    // Programs that wait for new lines do not notice that nobody listens any more, but the input
    // ends with the channel.
    format!(
        "export LC_ALL=C\n{before}exec 3<&0\n{command} </dev/null 3<&- &\np=$!\n(cat <&3; kill $p) >/dev/null 2>&1 &\nw=$!\nexec 3<&-\n\
         wait $p\nr=$?\nkill $w 2>/dev/null\nexit $r"
    )
}
/// Two readers per container, one for each stream. They all stop when the input ends: the shell
/// has no job control, so they share its process group, which sshd gives every command of its own.
fn follow_containers(names: &[&str], lines: u32) -> String {
    // A command put in the background reads nothing, so the input waits on another number.
    let mut s = format!("export LC_ALL=C\n{TAG}exec 3<&0\nc={ENGINE} || {{ echo 'neither docker nor podman is on this server' >&2; exit 1; }}\n");
    for n in names {
        let n = quote(n);
        s += &format!("\"$c\" logs -t --tail {lines} -f {n} 2>/dev/null </dev/null 3<&- | tag {n} 1 3<&- &\np=\"$p $!\"\n\"$c\" logs -t --tail {lines} -f {n} 2>&1 >/dev/null </dev/null 3<&- | tag {n} 2 3<&- &\np=\"$p $!\"\n");
    }
    s + "(cat <&3 >/dev/null; kill 0) >/dev/null 2>&1 &\nw=$!\nexec 3<&-\nwait $p\nkill $w 2>/dev/null\nexit 0"
}
/// A path from the user may start with `~`.
fn path_argument(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
        None if path.starts_with('-') => quote(&format!("./{path}")),
        None => quote(path),
    }
}

/// The last lines that contain a text, older parts of a file included.
pub fn search_log(source: &LogSource, text: &str, lines: u32) -> String {
    let find = |t: &str| format!("grep -aiF -e {} | tail -n {lines}", quote(t));
    if let Some(names) = source.containers() {
        let each: String = names.iter().map(|n| format!("{ENGINE} logs -t {0} 2>&1 | {1} | tag {0} 0\n", quote(n), find(text))).collect();
        return format!("export LC_ALL=C\n{TAG}{each}");
    }
    let body = match source {
        LogSource::File { path } => format!("{WHOLE_FILE}whole {} {TEN_YEARS} | {}", path_argument(path), find(text)),
        // The journal is searched as JSON, where some characters are written differently.
        s => {
            let json = serde_json::to_string(text).unwrap_or_default();
            format!("{}j | {}", journal(s).unwrap_or_default(), find(json.trim_matches('"')))
        }
    };
    format!("export LC_ALL=C\n{body}")
}

/// How much of a log is looked at, before packing.
pub const READ_LIMIT: u64 = 96 << 20;
/// Everything from the last so many minutes, packed, for [`crate::WebReader`].
pub fn read_log(source: &LogSource, minutes: Option<u32>) -> String {
    let m = minutes.unwrap_or(TEN_YEARS);
    let since = minutes.map(|m| format!(" --since {m}m")).unwrap_or_default();
    let body = match source {
        LogSource::File { path } => format!("{WHOLE_FILE}whole {} {m}", path_argument(path)),
        s if s.is_tagged() => s.containers().unwrap_or_default().iter().map(|n| format!("{ENGINE} logs{since} {} 2>&1", quote(n))).collect::<Vec<_>>().join("\n"),
        // Only the messages: what counts is what the web server wrote.
        s => {
            let of = journal(s).unwrap_or_default().replace("-o json $f", "-o cat");
            format!("{of}j{}", minutes.map(|m| format!(" -S -{m}min")).unwrap_or_default())
        }
    };
    packed(&body)
}
fn packed(body: &str) -> String {
    format!("export LC_ALL=C\npack() {{ if command -v gzip >/dev/null; then gzip -1c; else cat; fi; }}\n{{ {body}\n}} | tail -c {READ_LIMIT} | pack")
}
pub fn read_logins(minutes: u32) -> String {
    packed(&format!(
        "{WHOLE_FILE}if command -v journalctl >/dev/null && journalctl -q --no-pager -n 1 -t sshd -t sshd-session 2>/dev/null | grep -q .; then\n\
         journalctl -q --no-pager -o short-unix -t sshd -t sshd-session -S -{minutes}min\n\
         else for f in /var/log/auth.log /var/log/secure /var/log/messages; do\n\
         [ -e \"$f\" ] && {{ whole \"$f\" {minutes} | grep -a 'sshd'; [ -r \"$f\" ] || echo \"cannot read $f\" >&2; break; }}\ndone; fi"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_places() {
        let p = log_places("journal no\nservice nginx.service\nclosed /var/log/private/\ncontainer web 1\nfile yes 120 1700000000 /var/log/nginx/my access.log\nfile no 5 1700000000 /var/log/secret\nnonsense\n");
        assert!(p.incomplete);
        assert_eq!(p.places.len(), 6);
        assert!(!p.places[2].readable, "a service is read from the journal");
        assert_eq!(p.places[4], LogPlace { source: LogSource::File { path: "/var/log/nginx/my access.log".into() }, size: Some(120), modified: Some(1.7e9), readable: true, web: true });
        assert!(!p.places[5].readable && !p.places[5].web);
    }

    #[test]
    fn container_scripts_are_valid_shell() {
        let both = LogSource::Containers { names: vec!["web".into(), "it's".into()] };
        for s in [follow_log(&both, 10), follow_log(&LogSource::Container { name: "db".into() }, 5), search_log(&both, "x", 9), read_log(&both, Some(5))] {
            let r = std::process::Command::new("/bin/sh").args(["-n", "-c", &s]).output().unwrap();
            assert!(r.status.success(), "{}\n{s}", String::from_utf8_lossy(&r.stderr));
        }
    }

    #[test]
    fn follows_containers_with_their_streams() {
        let bin = std::env::temp_dir().join(format!("insight-docker-{}", std::process::id()));
        std::fs::create_dir_all(&bin).unwrap();
        let docker = bin.join("docker");
        std::fs::write(&docker, "#!/bin/sh\necho \"2026-01-02T03:04:05Z out of $6\"\necho \"2026-01-02T03:04:06Z err of $6\" >&2\n").unwrap();
        std::fs::set_permissions(&docker, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let script = follow_log(&LogSource::Containers { names: vec!["a".into(), "b".into()] }, 10);
        use std::os::unix::process::CommandExt;
        // As sshd does, so that ending it ends nothing else.
        let mut child = std::process::Command::new("/bin/sh").args(["-c", &script]).env("PATH", path).process_group(0).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let open = child.stdin.take();
        let out = child.wait_with_output().unwrap();
        drop(open);
        std::fs::remove_dir_all(&bin).unwrap();
        let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(Into::into).collect();
        lines.sort();
        assert_eq!(lines, ["a\t1\t2026-01-02T03:04:05Z out of a", "a\t2\t2026-01-02T03:04:06Z err of a", "b\t1\t2026-01-02T03:04:05Z out of b", "b\t2\t2026-01-02T03:04:06Z err of b"]);
    }
}
