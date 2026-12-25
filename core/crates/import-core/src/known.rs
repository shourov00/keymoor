use crate::{push, Import};
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, KeyInit, Mac};
use russh::keys::HashAlg;
use sha1::Sha1;
use vault_model::KnownHost;

/// Reads a `known_hosts` file. Hashed entries hide the host's name, so they are matched against
/// `addresses` (`host` or `[host]:port`) that the vault already has.
pub fn known_hosts(text: &str, addresses: &[String]) -> Import {
    let mut out = Import::default();
    let (mut hidden, mut special, mut broken) = (0, 0, 0);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if line.starts_with('@') {
            special += 1;
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(names), Some(_), Some(key)) = (words.next(), words.next(), words.next()) else {
            broken += 1;
            continue;
        };
        let Ok(key) = russh::keys::parse_public_key_base64(key) else {
            broken += 1;
            continue;
        };
        let found: Vec<String> = if names.starts_with("|1|") {
            let hit: Vec<_> = addresses.iter().filter(|a| hash_matches(names, a)).cloned().collect();
            hidden += hit.is_empty() as u32;
            hit
        } else {
            let plain = |n: &&str| !n.contains(['*', '?', '!']);
            special += names.split(',').filter(|n| !plain(n)).count();
            names.split(',').filter(plain).map(Into::into).collect()
        };
        for address in found {
            let entry = KnownHost {
                address,
                algorithm: key.algorithm().to_string(),
                public_key: key.to_openssh().unwrap_or_default(),
                fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            };
            if !out.known_hosts.iter().any(|k| k.value == entry) {
                push(&mut out.known_hosts, entry);
            }
        }
    }
    if hidden > 0 {
        out.warn(format!("{hidden} entries hide their host name and match no host in the vault."));
    }
    if special > 0 {
        out.warn(format!("{special} entries with wildcards, certificate authorities or revoked keys were skipped."));
    }
    if broken > 0 {
        out.warn(format!("{broken} lines could not be read."));
    }
    out
}

fn hash_matches(entry: &str, address: &str) -> bool {
    let mut parts = entry[3..].split('|').map(|p| STANDARD.decode(p));
    let (Some(Ok(salt)), Some(Ok(hash))) = (parts.next(), parts.next()) else { return false };
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(&salt) else { return false };
    mac.update(address.to_lowercase().as_bytes());
    mac.verify_slice(&hash).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    const K: &str = "AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti";

    #[test]
    fn reads_plain_and_hashed() {
        let mut mac = Hmac::<Sha1>::new_from_slice(&[7; 20]).unwrap();
        mac.update(b"[web.example.com]:2222");
        let hashed = format!("|1|{}|{}", STANDARD.encode([7; 20]), STANDARD.encode(mac.finalize().into_bytes()));
        let text = format!("# c\na.example.com,10.0.0.1 ssh-ed25519 {K} comment\n{hashed} ssh-ed25519 {K}\n@revoked x ssh-ed25519 {K}\n*.example.com ssh-ed25519 {K}\nbroken ssh-ed25519 AAAA\n");
        let i = known_hosts(&text, &["other".into(), "[web.example.com]:2222".into()]);
        let names: Vec<_> = i.known_hosts.iter().map(|k| k.value.address.as_str()).collect();
        assert_eq!(names, ["a.example.com", "10.0.0.1", "[web.example.com]:2222"]);
        assert!(i.known_hosts[0].value.fingerprint.starts_with("SHA256:"));
        assert_eq!(i.warnings.len(), 2);
        assert_eq!(known_hosts(&text, &[]).warnings.len(), 3);
    }

    #[test]
    fn agrees_with_ssh_keygen() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("known_hosts");
        std::fs::write(&f, format!("server.example.com ssh-ed25519 {K}\n[other]:2200 ssh-ed25519 {K}\n")).unwrap();
        match std::process::Command::new("ssh-keygen").arg("-H").arg("-f").arg(&f).output() {
            Ok(o) => assert!(o.status.success(), "{o:?}"),
            Err(_) => return eprintln!("skipped: ssh-keygen is not installed"),
        }
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with("|1|"));
        assert_eq!(known_hosts(&text, &["server.example.com".into(), "[other]:2200".into()]).known_hosts.len(), 2);
    }
}
