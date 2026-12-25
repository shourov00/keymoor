//! Everything that reads what others wrote gets damaged input. Nothing may panic, because that would
//! end the app, and nothing may take forever.

use proptest::prelude::*;
use std::sync::OnceLock;
use term_core::{Highlighter, LineTracker, Painter, ShellTracker};
use vault_crypto::{JoinRequest, Keyring, RecipientKind, RecipientSecret, RecordContext, VaultKey};

fn damaged(good: Vec<u8>) -> impl Strategy<Value = Vec<u8>> {
    let edit = (any::<prop::sample::Index>(), 0..5u8, prop::collection::vec(any::<u8>(), 0..6), 1..40usize);
    prop::collection::vec(edit, 0..8).prop_map(move |edits| {
        let mut b = good.clone();
        for (at, what, new, n) in edits {
            if b.is_empty() {
                b = new;
                continue;
            }
            let i = at.index(b.len());
            let end = (i + n).min(b.len());
            match what {
                0 => drop(b.splice(i..i, new)),
                1 => drop(b.drain(i..end)),
                2 => {
                    let part = b[i..end].to_vec();
                    b.splice(i..i, part);
                }
                3 => b[i] = new.first().copied().unwrap_or(0xff),
                _ => b.truncate(i),
            }
        }
        b
    })
}
fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti me@here";
const CONFIG: &str = "Include other\nHost web-* !web-9\n  HostName %h.example.com\n  User \"some one\"\n  Port 2022\n  ProxyJump a@b:22,c\n  LocalForward [::1]:80 localhost:80\n  DynamicForward 1080\n  SetEnv A=1 B=\"2 3\"\nMatch host x exec \"false\"\n  IdentityFile ~/.ssh/id\nHost web-1\n  RemoteForward 9000 [::1]:9000\n";
const KNOWN: &str = "example.com,192.0.2.1 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti\n[h]:2022 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti\n|1|F1E1KeoE/eEWhi10WpGv4OdiO6Y=|3988QV0VE8wmZL7suNrYQLITLCg= ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti\n@revoked * ssh-rsa AAAA\n";
const PUTTY: &str = "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\My%20Host]\r\n\"HostName\"=\"me@example.com\"\r\n\"PortNumber\"=dword:000007e6\r\n\"Protocol\"=\"ssh\"\r\n\"PortForwardings\"=\"L80=localhost:80,D1080,R9=[::1]:9\"\r\n";
const MOBA: &str = "[Bookmarks]\r\nSubRep=\r\nImgNum=42\r\nweb=#109#0%example.com%22%me%%-1%-1%%%%%0%0%0%%%-1%0%0%0%%1080%%0%0%1#MobaFont%10%0\r\n[Bookmarks_1]\r\nSubRep=Lab\\One\r\nbox=#98#1%10.0.0.1%23%me\r\n";
const CRT: &str = "<?xml version=\"1.0\"?><VanDyke version=\"3.0\"><key name=\"Sessions\"><key name=\"a\"><string name=\"Hostname\">a.example.com</string><string name=\"Protocol Name\">SSH2</string><dword name=\"[SSH2] Port\">2022</dword></key></key></VanDyke>";
const CSV: &str = "Groups,Label,Tags,Hostname/IP,Protocol,Port,Username,Password\nLab/One,\"a \"\"b\"\"\",\"x,y\",example.com,ssh,22,me,\"p\nq\"\n";
const THEME: &str = "[colors.primary]\nbackground = '#101010'\nforeground = '#eeeeee'\n[colors.normal]\nblack = '#000000'\nred = '#ff0000'\n";
const SCREEN: &str = "\x1b]133;A\x07$ \x1b]133;B\x07ls -la ü\r\n\x1b]133;C\x07\x1b[31merror\x1b[0m 10.0.0.1 https://example.com/a?b=1 done\r\n\x1b]133;D;2\x07\x1b]7;file://host/usr/share\x1b\\\x1b]0;title\x07\x1b]9;note\x07\x1b[?1049h\x1b[10;5Hx\x1b[?1049lPassword: ";
const TERMIUS_LOG: &[u8] = include_bytes!("../../import-core/tests/termius-small.log");
const TERMIUS_TABLE: &[u8] = include_bytes!("../../import-core/tests/termius/000010.ldb");
const TERMIUS_MANIFEST: &[u8] = include_bytes!("../../import-core/tests/termius/MANIFEST-000001");

fn keyring() -> &'static (Vec<u8>, RecipientSecret) {
    static K: OnceLock<(Vec<u8>, RecipientSecret)> = OnceLock::new();
    K.get_or_init(|| {
        let s = RecipientSecret::generate();
        (Keyring::create("v", RecipientKind::Keychain, "x", &s).keyring().to_bytes(), s)
    })
}

fn samples() -> Vec<Vec<u8>> {
    fn walk(at: std::path::PathBuf, out: &mut Vec<Vec<u8>>) {
        for e in std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()) {
            if e.is_dir() { walk(e, out) } else { out.push(std::fs::read(e).unwrap()) }
        }
    }
    let mut out = vec![];
    walk(concat!(env!("CARGO_MANIFEST_DIR"), "/../import-core/tests/apps").into(), &mut out);
    out
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..Default::default() })]

    #[test]
    fn imported_files(which in 0..7usize, seed in prop::sample::select(vec![CONFIG, KNOWN, PUTTY, MOBA, CRT, CSV, THEME]).prop_flat_map(|s| damaged(s.into()))) {
        let t = import_core::decode(&seed);
        match which {
            1 => { import_core::known_hosts(&t, &["example.com".into(), "[h]:2022".into()]); }
            5 => { let _ = import_core::csv(&t); }
            // The second one makes a config include itself, which must end.
            0..6 => { let _ = import_core::read(&[("config".into(), t.into()), ("other".into(), b"Include config\n".to_vec())].into(), None, &[]); }
            _ => { term_core::import_theme("x", &t); }
        }
    }

    #[test]
    fn files_of_other_programs(seed in prop::sample::select(samples()).prop_flat_map(damaged)) {
        for password in [None, Some("x")] {
            if let Ok((_, i)) = import_core::read(&[("a/b.ini".to_owned(), seed.clone())].into(), password, &[]) {
                import_core::export(&i, import_core::ExportFormat::Everything, true);
            }
        }
    }

    #[test]
    fn termius(b in prop::sample::select(vec![TERMIUS_LOG, TERMIUS_TABLE]).prop_flat_map(|s| damaged(s.into())), table in any::<bool>()) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("CURRENT"), "MANIFEST-000001\n").unwrap();
        std::fs::write(d.path().join("MANIFEST-000001"), if table { TERMIUS_MANIFEST } else { &[] }).unwrap();
        for name in ["000008.ldb", "000009.log", "000010.ldb"] {
            std::fs::write(d.path().join(name), &b).unwrap();
        }
        // Base64 of 32 sevens.
        let _ = import_core::termius(d.path(), "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=");
    }

    #[test]
    fn keys(b in prop::sample::select(vec![PRIVATE, KEY]).prop_flat_map(|s| damaged(s.into()))) {
        let t = text(&b);
        let _ = net_ssh::keys::import(&t, None);
        net_ssh::keys::needs_passphrase(&t);
        let _ = net_ssh::keys::fingerprint_of_line(&t);
        let _ = net_ssh::keys::certificate_info(&t, None);
        // Whatever is accepted for a server ends up as one line between quotes.
        if let Ok(c) = net_ssh::keys::install_command(&t) { prop_assert!(!c.trim_end().contains('\n')); }
        let _ = net_ssh::keys::public_key_from_p256_point(&b, "x");
    }

    #[test]
    fn terminal_output(b in damaged(SCREEN.into()), cut in 1..64usize) {
        let (h, _) = Highlighter::new(&term_core::default_rules());
        let (mut shell, mut line, mut paint) = (ShellTracker::default(), LineTracker::new(), Painter::default());
        for part in b.chunks(cut) {
            shell.feed(part);
            line.output(part);
            line.typed(part);
            line.line();
            paint.paint(&h, part);
        }
        term_core::is_password_prompt(&text(&b));
    }

    #[test]
    fn records_from_a_server(b in damaged(seal()), k in damaged(keyring().0.clone())) {
        let _ = vault_crypto::open_record(|_| Some(key()), RecordContext { vault_id: "v", record_id: "r" }, &b);
        if let Ok(r) = Keyring::from_bytes(&k) {
            prop_assert!(r.open(&keyring().1).is_err() || r.to_bytes() == keyring().0);
        }
        let _ = JoinRequest::from_bytes(&k);
        let _ = vault_crypto::OpenedKeyring::from_local_bytes(&b);
    }
}
const PRIVATE: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\nQyNTUxOQAAACCzPq7zfqLffKoBDe/eo04kH2XxtSmk9D7RQyf1xUqrYgAAAJgAIAxdACAM\nXQAAAAtzc2gtZWQyNTUxOQAAACCzPq7zfqLffKoBDe/eo04kH2XxtSmk9D7RQyf1xUqrYg\nAAAEC2BsIi0QwW2uFscKTUUXNHLsYX4FxlaSDSblbAj7WR7bM+rvN+ot98qgEN796jTiQf\nZfG1KaT0PtFDJ/XFSqtiAAAAEHVzZXJAZXhhbXBsZS5jb20BAgMEBQ==\n-----END OPENSSH PRIVATE KEY-----\n";
fn key() -> &'static VaultKey {
    static K: OnceLock<VaultKey> = OnceLock::new();
    K.get_or_init(VaultKey::generate)
}
fn seal() -> Vec<u8> {
    vault_crypto::seal_record(key(), 1, RecordContext { vault_id: "v", record_id: "r" }, b"{\"label\":\"x\"}")
}
