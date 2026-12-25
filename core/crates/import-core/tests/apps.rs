//! Reads one small sample of what each program saves. The files were made by hand from what is known
//! about the formats; the password in all of them is `sample-pass`.

use import_core::{read, Files, Import};
use std::path::Path;
use vault_model::{Protocol, RuleKind};

fn walk(root: &Path, at: &Path, out: &mut Files) {
    for e in std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()) {
        if e.is_dir() {
            walk(root, &e, out);
        } else {
            out.insert(e.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&e).unwrap());
        }
    }
}
fn sample(name: &str) -> Files {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/apps").join(name);
    let mut out = Files::new();
    walk(&dir, &dir, &mut out);
    out
}
fn one(name: &str, app: &str, password: Option<&str>) -> Import {
    let (apps, i) = read(&sample(name), password, &[]).unwrap();
    assert_eq!(apps, [app]);
    i
}
/// `folder/label user@address:port password > hop`.
fn hosts(i: &Import) -> Vec<String> {
    let line = |h: &import_core::Entry<vault_model::Host>| {
        let (mut path, mut at) = (vec![h.value.label.clone()], h.value.group_id.clone());
        while let Some(g) = at.and_then(|id| i.groups.iter().find(|g| g.id == id)) {
            path.insert(0, g.value.label.clone());
            at = g.value.parent_id.clone();
        }
        let s = &h.value.settings;
        let telnet = s.protocol == Some(Protocol::Telnet);
        let (user, password, port) = if telnet { (&s.telnet_username, &s.telnet_password, s.telnet_port.unwrap_or(23)) } else { (&s.username, &s.password, s.port.unwrap_or(22)) };
        let mut out = format!("{} {}@{}:{port}", path.join("/"), user.as_deref().unwrap_or("-"), h.value.address);
        password.iter().for_each(|p| out += &format!(" {p}"));
        for j in s.jump_host_ids.iter().flatten() {
            out += &format!(" > {}", i.hosts.iter().find(|h| h.id == *j).expect("a hop that exists").value.label);
        }
        out
    };
    i.hosts.iter().map(line).collect()
}
const WEB: &str = "Production/web-1 deploy@web1.example.com:2222";
const SWITCH: &str = "old-switch -@192.0.2.20:23";

#[test]
fn tabby() {
    let i = one("tabby", "Tabby", None);
    assert!(i.locked);
    let i = one("tabby", "Tabby", Some("master"));
    assert!(!i.locked);
    let all = hosts(&i);
    assert!(all.contains(&format!("{WEB} > bastion")) && all.contains(&SWITCH.into()), "{all:?}");
    assert!(all.contains(&"bastion ops@192.0.2.10:22 sample-pass".into()), "{all:?}");
    assert_eq!((i.rules[0].value.kind, i.rules[0].value.bind_port, i.rules[0].value.target_port), (RuleKind::Local, 8080, 80));
}

#[test]
fn termix() {
    let i = one("termix", "Termix", None);
    assert!(hosts(&i).iter().any(|h| h.starts_with(WEB)), "{:?}", hosts(&i));
    assert_eq!(i.keys.len(), 1);
}

#[test]
fn mremoteng() {
    let i = one("mremoteng", "mRemoteNG", None);
    assert_eq!(hosts(&i), [format!("{WEB} sample-pass"), "Production/inherits ops@192.0.2.11:22 sample-pass".into(), SWITCH.into()]);
}

#[test]
fn winscp() {
    let i = one("winscp", "WinSCP", None);
    assert_eq!(hosts(&i), ["Production/web 1 deploy@web1.example.com:2222 sample-pass > 192.0.2.10", "192.0.2.10 ops@192.0.2.10:22", "keyhost ops@192.0.2.11:22"]);
    assert_eq!(i.hosts[0].value.settings.sftp_path.as_deref(), Some("/srv/www"));
    assert!(i.warnings.iter().any(|w| w.contains("id.ppk")) && i.warnings.iter().any(|w| w.contains("FTP")));
}

#[test]
fn filezilla() {
    let i = one("filezilla", "FileZilla", None);
    assert_eq!(hosts(&i), [format!("{WEB} sample-pass"), "keyhost ops@192.0.2.11:22".into()]);
    assert_eq!((i.hosts[0].value.settings.sftp_path.as_deref(), i.hosts[0].value.notes.as_str()), (Some("/srv/www"), "web server"));
}

#[test]
fn xshell() {
    let i = one("xshell", "Xshell", None);
    assert!(i.locked && hosts(&i).contains(&WEB.into()), "{:?}", hosts(&i));
}

#[test]
fn windterm() {
    assert_eq!(hosts(&one("windterm", "WindTerm", None)), ["Production/Web/web-1 deploy@web1.example.com:2222"]);
}

#[test]
fn electerm() {
    let i = one("electerm", "electerm", None);
    assert_eq!(hosts(&i), [format!("{WEB} sample-pass > 192.0.2.10"), "192.0.2.10 ops@192.0.2.10:22 sample-pass".into(), SWITCH.into()]);
    assert_eq!((i.rules.len(), i.hosts[0].value.settings.startup_command.as_deref()), (1, Some("uptime")));
}

#[test]
fn remmina() {
    let i = one("remmina", "Remmina", None);
    assert_eq!(hosts(&i), ["keyhost ops@192.0.2.11:22 > 192.0.2.10", "192.0.2.10 ops@192.0.2.10:22", "Production/Web/web-1 deploy@web1.example.com:2222 sample-pass"]);
}

#[test]
fn royal_ts() {
    let all = hosts(&one("royal-ts", "Royal TS", None));
    assert!(all.contains(&WEB.into()) && all.contains(&"Production/web-1 files deploy@web1.example.com:2222 sample-pass".into()), "{all:?}");
}

#[test]
fn asbru() {
    let i = one("asbru", "Ásbrú", None);
    assert_eq!(hosts(&i), [format!("{WEB} sample-pass > 192.0.2.10"), "192.0.2.10 ops@192.0.2.10:22".into()]);
    assert_eq!(i.rules.len(), 1);
}

#[test]
fn superputty() {
    assert_eq!(hosts(&one("superputty", "SuperPuTTY", None)), [WEB, SWITCH]);
}

#[test]
fn securecrt() {
    // The XML export names the same server, but without its password.
    let mut files = sample("securecrt");
    assert_eq!(hosts(&read(&files, None, &[]).unwrap().1), [format!("{WEB} sample-pass")]);
    files.retain(|n, _| n.ends_with(".xml"));
    assert_eq!(hosts(&read(&files, None, &[]).unwrap().1), [WEB]);
}

#[test]
fn putty_and_kitty() {
    let i = one("putty-kitty", "PuTTY", None);
    assert_eq!(hosts(&i), [WEB, "web 1 deploy@web1.example.com:2222"]);
    assert_eq!(i.rules.iter().map(|r| r.value.kind).collect::<Vec<_>>(), [RuleKind::Local, RuleKind::Dynamic]);
}

#[test]
fn others() {
    assert_eq!(hosts(&one("cyberduck", "Cyberduck", None)), ["web-1 deploy@web1.example.com:2222"]);
    assert_eq!(hosts(&one("iterm2", "iTerm2", None)), [WEB, "keyhost ops@192.0.2.11:22"]);
    assert_eq!(hosts(&one("windows-terminal", "Windows Terminal", None)), ["web-1 deploy@web1.example.com:2222"]);
    assert_eq!(hosts(&one("muon-snowflake", "Muon", None)), [format!("{WEB} > 192.0.2.10"), "192.0.2.10 ops@192.0.2.10:22".into()]);
    assert_eq!(hosts(&one("finalshell", "FinalShell", None)), [format!("{WEB} sample-pass")]);
}

#[test]
fn ansible() {
    let mut files = sample("ansible");
    files.retain(|n, _| n.ends_with(".ini"));
    let i = read(&files, None, &[]).unwrap().1;
    let all = hosts(&i);
    for n in 1..=3 {
        assert!(all.contains(&format!("web0{n}.example.com deploy@web0{n}.example.com:2222 > 192.0.2.10")), "{all:?}");
    }
    let web = i.hosts.iter().find(|h| h.value.label.starts_with("web01")).unwrap();
    assert_eq!(web.value.tags, ["prod", "web"]);
}

/// A folder with everything in it, as somebody would choose their whole backup.
#[test]
fn all_at_once() {
    let mut files = Files::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/apps"), &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/apps"), &mut files);
    let (apps, i) = read(&files, None, &[]).unwrap();
    assert!(apps.len() >= 18, "{apps:?}");
    let same = i.hosts.iter().filter(|h| h.value.address == "web1.example.com" && h.value.settings.port == Some(2222)).count();
    assert_eq!(same, 1, "{:?}", hosts(&i));
}

#[test]
fn keys_next_to_the_hosts() {
    let mut files = sample("filezilla");
    files.insert("ssh/id_ed25519".into(), b"-----BEGIN OPENSSH PRIVATE KEY-----\nNOT-A-REAL-KEY\n-----END OPENSSH PRIVATE KEY-----\n".to_vec());
    files.insert("ssh/spare".into(), b"-----BEGIN RSA PRIVATE KEY-----\nNOT-A-REAL-KEY-EITHER\n-----END RSA PRIVATE KEY-----\n".to_vec());
    let i = read(&files, None, &[]).unwrap().1;
    let host = i.hosts.iter().find(|h| h.value.label == "keyhost").unwrap();
    let key = i.keys.iter().find(|k| Some(&k.id) == host.value.settings.key_id.as_ref()).unwrap();
    assert_eq!(key.value.label, "id_ed25519");
    assert_eq!(i.keys.len(), 2);
}

#[test]
fn files_of_nobody() {
    for text in ["", "hello", "{}", "[]", "[1]", "<a/>", "<", "a: b\n", "PK\x03\x04broken", "[Bookmarks"] {
        let files = Files::from([("x".to_owned(), text.as_bytes().to_vec())]);
        assert!(read(&files, None, &[]).is_err(), "{text:?}");
    }
    assert!(read(&Files::new(), None, &[]).is_err());
}

fn text(name: &str, content: impl Into<Vec<u8>>) -> Files {
    Files::from([(name.to_string(), content.into())])
}

/// As regedit writes it: UTF-16 with a byte order mark.
#[test]
fn putty_registry_details() {
    let reg = "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Default%20Settings]\r\n\"HostName\"=\"\"\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\My%20web]\r\n\"HostName\"=\"root@web.example.com\"\r\n\"PortNumber\"=dword:000008ae\r\n\"Protocol\"=\"ssh\"\r\n\"PublicKeyFile\"=\"C:\\\\keys\\\\a.ppk\"\r\n\"PortForwardings\"=\"L8080=db:5432,4R9000=localhost:80,D1080=,Lbad=x\"\r\n\"ProxyMethod\"=dword:00000002\r\n\"ProxyHost\"=\"px\"\r\n\"ProxyPort\"=dword:00000438\r\n";
    let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain(reg.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let (_, i) = read(&text("putty.reg", bytes), None, &[]).unwrap();
    assert_eq!(hosts(&i), ["My web root@web.example.com:2222"]);
    assert_eq!((i.hosts[0].value.settings.proxy_kind, i.hosts[0].value.settings.proxy_port), (Some(vault_model::ProxyKind::Socks5), Some(1080)));
    let kinds: Vec<_> = i.rules.iter().map(|r| (r.value.kind, r.value.bind_port, r.value.target_port)).collect();
    assert_eq!(kinds, [(RuleKind::Local, 8080, 5432), (RuleKind::Remote, 9000, 80), (RuleKind::Dynamic, 1080, 0)]);
    assert!(i.warnings.iter().any(|w| w.contains("a.ppk")), "{:?}", i.warnings);
}

#[test]
fn mobaxterm() {
    let (apps, i) = read(&text("MobaXterm Sessions.mxtsessions", "[Bookmarks]\r\nSubRep=\r\nImgNum=42\r\ntop= #109#0%1.2.3.4%22%<default>%%-1%-1%#x\r\n[Bookmarks_1]\r\nSubRep=Work\\Web\r\nImgNum=41\r\nw=#109#0%w.example.com%2222%deploy%%-1%-1%%%%%0%0%0%_ProfileDir_\\k.ppk%#MobaFont%10\r\ndesk= #91#4%rdp%3389%x%\r\nold= #98#1%tel%23%%\r\n"), None, &[]).unwrap();
    assert_eq!(apps, ["MobaXterm"]);
    assert_eq!(hosts(&i), ["top -@1.2.3.4:22", "Work/Web/w deploy@w.example.com:2222", "Work/Web/old -@tel:23"]);
    assert!(i.warnings.iter().any(|w| w.contains("k.ppk")), "{:?}", i.warnings);
}
