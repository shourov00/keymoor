use super::{command, owned, port, protocol, secrets, text, yaml_of, New, Reader};
use crate::ImportError;
use serde_json::Value;
use vault_model::ProxyKind;

/// Numbers and texts alike: Perl does not tell them apart.
fn any(v: &Value, key: &str) -> Option<String> {
    owned(v, key).or_else(|| v.get(key)?.as_i64().map(|n| n.to_string()))
}

pub(crate) fn asbru(r: &mut Reader, all: &str) -> Result<(), ImportError> {
    let v = yaml_of(all).ok_or(ImportError::Format)?;
    let entries = v["environments"].as_object().ok_or(ImportError::Format)?;
    for (id, e) in entries {
        if id.starts_with("__PAC") || any(e, "_is_group").is_some_and(|g| g == "1") {
            continue;
        }
        let kind = text(e, "method").unwrap_or("SSH").to_uppercase();
        let kind = ["SFTP", "SSH", "TELNET", "MOSH"].into_iter().find(|k| kind.contains(k)).unwrap_or(&kind).to_owned();
        let (Some(p), Some(address)) = (protocol(&kind), any(e, "ip")) else {
            r.skip(&kind);
            continue;
        };
        let (mut path, mut at) = (vec![], text(e, "parent"));
        while let Some(g) = at.filter(|p| !p.starts_with("__PAC") && path.len() < 32).and_then(|p| entries.get(p)) {
            path.insert(0, text(g, "name").unwrap_or_default());
            at = text(g, "parent");
        }
        let secret = |r: &mut Reader, k: &str| any(e, k).and_then(|t| if t.starts_with("53616c7465645f5f") { r.open(secrets::asbru(&t)) } else { Some(t) });
        let with_key = text(e, "auth type") == Some("publickey");
        let phrase = secret(r, "passphrase").filter(|_| with_key);
        let new = New {
            label: any(e, "name").unwrap_or_default(),
            address,
            protocol: p,
            port: port(e, "port"),
            user: any(e, if with_key { "passphrase user" } else { "user" }).or(any(e, "user")),
            password: secret(r, "pass").filter(|_| !with_key),
            key: any(e, "public key").filter(|_| with_key).and_then(|k| r.key_file(&k, phrase.as_deref())),
            group: r.group(&path),
            notes: any(e, "description").unwrap_or_default(),
            ..Default::default()
        };
        let id = r.add(new);
        let mut args = command::parse(&command::words(text(e, "options").unwrap_or_default()));
        (args.user, args.port) = (None, None);
        args.command.clear();
        r.apply(&id, &args);
        match any(e, "use proxy").as_deref() {
            Some("1") => {
                let s = r.settings(&id);
                (s.proxy_kind, s.proxy_host, s.proxy_port) = (Some(ProxyKind::Socks5), any(e, "proxy ip"), port(e, "proxy port"));
                (s.proxy_username, s.proxy_password) = (any(e, "proxy user"), any(e, "proxy pass"));
            }
            Some("3") => if let Some(address) = any(e, "jump ip") {
                let key = any(e, "jump key").and_then(|k| r.key_file(&k, None));
                let password = secret(r, "jump pass");
                let hop = r.hop(New { address, port: port(e, "jump port"), user: any(e, "jump user"), password, key, ..Default::default() });
                r.settings(&id).jump_host_ids = Some(vec![hop]);
            }
            _ => {}
        }
    }
    Ok(())
}
