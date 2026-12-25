//! Private access: a machine without an address of its own calls a server of the user with the `ssh`
//! it has, and holds one port open there that only the server itself reaches. The app connects
//! through the server to that port, so SSH stays encrypted from the app to the machine.

use crate::quote;

const DOOR: &str = include_str!("link/door.sh");
const RULES: &str = include_str!("link/rules.conf");
const SERVER: &str = include_str!("link/server.sh");
const CONNECTOR: &str = include_str!("link/connector.sh");
const CONNECTOR_PS: &str = include_str!("link/connector.ps1");

/// Through which server a machine is reached, and how the machine makes sure that it is that one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meeting {
    pub address: String,
    pub port: u16,
    pub keys: Vec<String>,
}
/// What a machine says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct MachineOffer {
    pub name: String,
    pub system: String,
    pub user: String,
    /// Where its own SSH service listens.
    pub sshd: u16,
    pub key: String,
    pub host_keys: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LinkedMachine {
    pub id: String,
    pub name: String,
    pub system: String,
    pub user: String,
    /// On the server.
    pub port: u16,
    pub added: f64,
    pub online: bool,
    /// Since when it is online.
    pub since: Option<f64>,
    pub seen: Option<f64>,
}
/// A machine that waits for the user's approval. It is not known who sent this.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct AskingMachine {
    pub id: String,
    /// The machine shows the same one.
    pub code: String,
    pub offer: MachineOffer,
}
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LinkedMachines {
    pub problem: Option<String>,
    pub ready: bool,
    /// The server runs an older version of what Keymoor put there.
    pub outdated: bool,
    pub machines: Vec<LinkedMachine>,
    pub asking: Vec<AskingMachine>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineKind {
    Unix,
    Windows,
}

fn server(ask: &str) -> String {
    format!("door={}\nrules={}\n{SERVER}{ask}", quote(DOOR), quote(RULES))
}
fn version(text: &str) -> &str {
    text.lines().find_map(|l| l.strip_prefix("# version ")).unwrap_or("")
}

pub fn look_for_machines() -> String {
    server("look")
}
/// Run as root, like all that follows for the server. Prints the server's keys.
pub fn open_link_server() -> String {
    server("open")
}
pub fn close_link_server() -> String {
    server("close")
}
pub fn invite_machine(id: &str, key: &str) -> String {
    server(&format!("invite {} {}", quote(id), quote(key)))
}
pub fn end_invitation(id: &str) -> String {
    server(&format!("uninvite {}", quote(id)))
}
/// Prints the port of the machine on the server.
pub fn add_machine(id: &str, m: &MachineOffer) -> String {
    server(&["add", id, &m.key, &m.name, &m.system, &m.user].map(quote).join(" "))
}
pub fn drop_machine(id: &str) -> String {
    server(&format!("drop {}", quote(id)))
}
pub fn is_link_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn words(text: &str, most: usize) -> String {
    let t: String = text.chars().filter(|c| !c.is_control()).take(most).collect();
    t.trim().to_owned()
}
/// `ssh-ed25519 AAAA…`, and nothing that could change the line of a file it is written to.
fn key(text: &str) -> Option<String> {
    let (kind, data) = text.trim().split_once(' ')?;
    let fine = |t: &str, more: &str| !t.is_empty() && t.len() < 2048 && t.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
    (fine(kind, "-@.") && fine(data, "+/=")).then(|| format!("{kind} {data}"))
}
pub fn link_keys(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| key(l.strip_prefix("hostkey ")?)).take(8).collect()
}
pub fn link_port(text: &str) -> Option<u16> {
    text.lines().find_map(|l| l.strip_prefix("port ")?.trim().parse().ok())
}
pub fn machine_offer(text: &str) -> Option<MachineOffer> {
    let find = |n: &str| text.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix(' '));
    let user = words(find("user").unwrap_or(""), 64);
    let o = MachineOffer {
        name: words(find("name")?, 64),
        system: words(find("system").unwrap_or(""), 64),
        // It becomes the name to log in with.
        user: if user.contains(char::is_whitespace) { String::new() } else { user },
        sshd: find("sshd")?.trim().parse().ok().filter(|p| *p > 0)?,
        key: key(find("key")?).filter(|k| k.starts_with("ssh-ed25519 "))?,
        host_keys: link_keys(text),
    };
    (!o.name.is_empty() && !o.host_keys.is_empty()).then_some(o)
}
fn code(key: &str) -> Option<String> {
    use base64::{prelude::BASE64_STANDARD as B64, prelude::BASE64_STANDARD_NO_PAD as BARE, Engine};
    use sha2::{Digest, Sha256};
    let print = BARE.encode(Sha256::digest(B64.decode(key.split(' ').nth(1)?).ok()?));
    Some(format!("{} {}", &print[..4], &print[4..8]))
}

pub fn linked_machines(text: &str) -> LinkedMachines {
    let mut all = LinkedMachines::default();
    let (mut now, mut system) = (0.0, "");
    let mut asking: Vec<(String, String)> = vec![];
    for line in text.lines() {
        // What strangers may have written is marked, so that it cannot pass for the rest.
        if let Some(l) = line.strip_prefix("> ") {
            if let Some((_, t)) = asking.last_mut() {
                *t += l;
                t.push('\n');
            }
            continue;
        }
        let Some((k, v)) = line.split_once(' ') else { continue };
        let number = |t: Option<&str>| t.and_then(|t| t.parse::<f64>().ok());
        match (k, all.machines.last_mut()) {
            ("system", None) => system = v,
            ("now", None) => now = v.parse().unwrap_or(0.0),
            ("version", None) => (all.ready, all.outdated) = (true, v != version(DOOR)),
            ("@machine", _) => all.machines.push(LinkedMachine { id: v.into(), ..Default::default() }),
            ("@asking", _) => asking.push((v.into(), String::new())),
            ("name", Some(m)) => m.name = words(v, 64),
            ("system", Some(m)) => m.system = words(v, 64),
            ("user", Some(m)) => m.user = words(v, 64),
            ("port", Some(m)) => m.port = v.parse().unwrap_or(0),
            ("added", Some(m)) => m.added = v.parse().unwrap_or(0.0),
            ("seen", Some(m)) => {
                let mut w = v.split(' ');
                m.seen = number(w.next());
                m.online = w.next() == Some("on") && m.seen.is_some_and(|s| now - s < 45.0);
                m.since = number(w.next()).filter(|_| m.online);
            }
            _ => {}
        }
    }
    all.machines.retain(|m| is_link_id(&m.id) && m.port > 0);
    all.asking = asking
        .into_iter()
        .filter(|(id, _)| is_link_id(id))
        .filter_map(|(id, t)| machine_offer(&t).and_then(|offer| Some(AskingMachine { id, code: code(&offer.key)?, offer })))
        .collect();
    all.problem = (system != "Linux").then(|| "private access needs a server with Linux".into());
    all
}

/// An address that may stand in a script as it is.
pub fn is_plain_address(a: &str) -> bool {
    !a.is_empty() && !a.starts_with('-') && a.chars().all(|c| c.is_ascii_alphanumeric() || ".:-_%".contains(c))
}
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}
fn connector(kind: MachineKind, rest: &str) -> String {
    match kind {
        MachineKind::Unix => format!(
            "run={}\nservice={}\njob={}\n{CONNECTOR}{rest}\n",
            quote(include_str!("link/run.sh")),
            quote(include_str!("link/unit.service")),
            quote(include_str!("link/job.plist")),
        ),
        MachineKind::Windows => format!("$run = {}\n{CONNECTOR_PS}{rest}\n", ps_quote(include_str!("link/run.ps1"))),
    }
}
/// Run as an administrator of the machine, like all that follows. Prints a [`MachineOffer`].
pub fn prepare_connector(kind: MachineKind, sshd: u16, user: &str) -> String {
    connector(kind, &match kind {
        MachineKind::Unix => format!("offer {sshd} {}", quote(user)),
        MachineKind::Windows => format!("get-offer {sshd} {}", ps_quote(user)),
    })
}
/// Ends when the machine is connected. If it does not get there, nothing stays behind.
pub fn start_connector(kind: MachineKind, to: &Meeting, port: u16, sshd: u16) -> String {
    let (address, keys, at) = (&to.address, to.keys.join("\n"), to.port);
    connector(kind, &match kind {
        MachineKind::Unix => format!("begin {} {at} {} {port} {sshd}", quote(address), quote(&keys)),
        MachineKind::Windows => format!("start-connector {} {at} {} {port} {sshd}", ps_quote(address), ps_quote(&keys)),
    })
}
pub fn remove_connector(kind: MachineKind) -> String {
    connector(kind, if kind == MachineKind::Unix { "end" } else { "end-connector" })
}
/// To paste into a terminal of the machine. `invite` is a private key that can only ask.
pub fn connector_by_hand(kind: MachineKind, to: &Meeting, invite: &str) -> String {
    let (address, keys, at) = (&to.address, to.keys.join("\n"), to.port);
    let invite = format!("{}\n", invite.trim());
    match kind {
        MachineKind::Unix => {
            let q = quote;
            let start = format!("server={}\nserver_port={at}\nserver_keys={}\ninvite={}\n", q(address), q(&keys), q(&invite));
            format!("sudo sh <<'KEYMOOR'\n{}KEYMOOR\n", connector(kind, &(start + include_str!("link/by-hand.sh"))))
        }
        MachineKind::Windows => {
            let q = ps_quote;
            let start = format!("$server = {}\n$server_port = {at}\n$server_keys = {}\n$invite = {}\n", q(address), q(&keys), q(&invite));
            format!("& {{\n{}}}\n", connector(kind, &(start + include_str!("link/by-hand.ps1"))).replace("\r\n", "\n"))
        }
    }
}
/// Reads a script from its input, because Windows does not take long commands.
pub fn windows_shell() -> String {
    use base64::{prelude::BASE64_STANDARD as B64, Engine};
    let start = "[Console]::InputEncoding = New-Object Text.UTF8Encoding $false; & ([ScriptBlock]::Create([Console]::In.ReadToEnd()))";
    let wide: Vec<u8> = start.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!("powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}", B64.encode(wide))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g";

    #[test]
    fn reads_the_list() {
        let text = format!(
            "system Linux\nnow 1000\nversion 1\n@machine 00000000000000aa\nname Home PC\nsystem Windows 11\nuser ann\nport 20001\nadded 5\nseen 980 on 700\n\
             @machine 00000000000000bb\nname NAS\nsystem Debian\nuser root\nport 20002\nadded 6\nseen 980 off\n@machine 00000000000000cc\nname Old\nport 20003\nadded 7\nseen 900 on 100\n\
             @asking 00000000000000dd\n> name Lap\u{7}top\n> user a b\n> sshd 22\n> key {KEY}\n> hostkey {KEY}\n> @machine 00000000000000ee\n> port 1\n\
             @asking 00000000000000ff\n> name bad\n> sshd 22\n> key ssh-ed25519 AAAA\" command=\"x\n> hostkey {KEY}\n"
        );
        let all = linked_machines(&text);
        assert!(all.ready && !all.outdated && all.problem.is_none());
        let short: Vec<_> = all.machines.iter().map(|m| (&*m.name, m.port, m.online, m.since, m.seen)).collect();
        assert_eq!(short, [("Home PC", 20001, true, Some(700.0), Some(980.0)), ("NAS", 20002, false, None, Some(980.0)), ("Old", 20003, false, None, Some(900.0))]);
        assert_eq!(all.asking.len(), 1, "strangers cannot add machines or keys with options");
        let a = &all.asking[0];
        assert_eq!((&*a.offer.name, &*a.offer.user, a.offer.sshd, a.code.len()), ("Laptop", "", 22, 9));
        assert!(!linked_machines("system Linux\nnow 1\n").ready);
        assert!(linked_machines("system Darwin\n").problem.is_some());
    }

    #[test]
    fn scripts_are_valid_shell() {
        let o = MachineOffer { name: "it's $(me)".into(), key: KEY.into(), ..Default::default() };
        let to = Meeting { address: "a.example".into(), port: 22, keys: vec![KEY.into()] };
        let unix = MachineKind::Unix;
        for s in [
            look_for_machines(), open_link_server(), close_link_server(), invite_machine("aa", KEY), end_invitation("aa"), add_machine("aa", &o), drop_machine("aa"),
            prepare_connector(unix, 22, "ann"), start_connector(unix, &to, 20000, 22), remove_connector(unix), connector_by_hand(unix, &to, "KEY"), DOOR.into(), include_str!("link/run.sh").into(),
        ] {
            let r = std::process::Command::new("/bin/sh").args(["-n", "-c", &s]).output().unwrap();
            assert!(r.status.success(), "{}\n{s}", String::from_utf8_lossy(&r.stderr));
        }
        assert_eq!(connector_by_hand(unix, &to, "KEY").lines().filter(|l| *l == "KEYMOOR").count(), 1);
    }

    #[test]
    fn addresses() {
        assert!(is_plain_address("host.example") && is_plain_address("2001:db8::1"));
        assert!(!is_plain_address("-oProxyCommand=x") && !is_plain_address("a'b") && !is_plain_address(""));
    }
}
