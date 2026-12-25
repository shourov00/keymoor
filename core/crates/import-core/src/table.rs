use crate::{parse_address, push, Import, ImportError};
use vault_model::{Host, Protocol};

/// The first line names the columns; separator, column order and common column names are detected.
pub fn csv(text: &str) -> Result<Import, ImportError> {
    let head = text.lines().next().unwrap_or("");
    let separator = (*b",;\t").into_iter().max_by_key(|s| head.bytes().filter(|b| b == s).count()).unwrap_or(b',');
    let mut reader = csv::ReaderBuilder::new().delimiter(separator).flexible(true).trim(csv::Trim::All).from_reader(text.as_bytes());
    let headers: Vec<String> = reader.headers().map_err(|_| ImportError::Format)?.iter().map(|h| h.to_lowercase().replace(['_', '-', ' '], "")).collect();
    let column = |names: &[&str]| headers.iter().position(|h| names.contains(&h.as_str()));
    let address = column(&["hostname/ip", "hostname", "host", "address", "ip", "ipaddress", "server"]).ok_or(ImportError::Format)?;
    let label = column(&["label", "name", "alias", "title"]);
    let group = column(&["groups", "group", "folder", "path"]);
    let tags = column(&["tags", "tag"]);
    let protocol = column(&["protocol", "type"]);
    let port = column(&["port"]);
    let username = column(&["username", "user", "login"]);
    let password = column(&["password", "pass"]);
    let notes = column(&["notes", "note", "comment", "description"]);

    let mut out = Import::default();
    for (n, row) in reader.records().enumerate() {
        let line = n + 2;
        let Ok(row) = row else {
            out.warn(format!("Line {line} could not be read."));
            continue;
        };
        let get = |c: Option<usize>| c.and_then(|c| row.get(c)).filter(|v| !v.is_empty());
        let Some(a) = get(Some(address)) else {
            if row.iter().any(|v| !v.is_empty()) {
                out.warn(format!("Line {line} has no address."));
            }
            continue;
        };
        let protocol = match get(protocol).map(str::to_lowercase).as_deref() {
            None | Some("ssh" | "ssh2" | "sftp") => Protocol::Ssh,
            Some("telnet") => Protocol::Telnet,
            Some("mosh") => Protocol::Mosh,
            Some(p) => {
                out.warn(format!("Line {line}: “{p}” is not supported."));
                continue;
            }
        };
        let (user, address, in_address) = parse_address(a);
        let number = match get(port).map(str::parse::<u16>) {
            Some(Err(_)) => {
                out.warn(format!("Line {line}: the port is not a number."));
                None
            }
            p => p.and_then(|p| p.ok()).or(in_address).filter(|p| *p > 0),
        };
        let path: Vec<_> = get(group).unwrap_or("").split(['/', '\\']).collect();
        let mut h = Host {
            label: get(label).unwrap_or(&address).into(),
            group_id: out.group(&path),
            tags: get(tags).unwrap_or("").split([',', ';', '|']).map(str::trim).filter(|t| !t.is_empty()).map(Into::into).collect(),
            notes: get(notes).unwrap_or("").into(),
            address,
            ..Default::default()
        };
        let s = &mut h.settings;
        s.protocol = Some(protocol);
        let (user, password) = (get(username).map(Into::into).or(user), get(password).map(Into::into));
        if protocol == Protocol::Telnet {
            (s.telnet_port, s.telnet_username, s.telnet_password) = (number, user, password);
        } else {
            (s.port, s.username, s.password) = (number, user, password);
        }
        push(&mut out.hosts, h);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tables() {
        let i = csv("Groups;Label;Tags;Hostname/IP;Protocol;Port;Username;Password\nWork/Web;one;a,b;1.1.1.1;ssh;2222;me;\"p;\"\"w\"\n;;;you@[::1]:23;telnet;;;\nWork;x;;;ssh;;;\nWork;y;;h;rdp;;;\n;z;;h;;abc;;\n").unwrap();
        assert_eq!(i.hosts.len(), 3);
        let h = &i.hosts[0].value;
        assert_eq!((h.settings.password.as_deref(), h.settings.port, h.tags.len()), (Some("p;\"w"), Some(2222), 2));
        assert_eq!(i.groups.len(), 2);
        let t = &i.hosts[1].value;
        assert_eq!((t.label.as_str(), t.settings.telnet_port, t.settings.telnet_username.as_deref()), ("::1", Some(23), Some("you")));
        assert_eq!(i.warnings.len(), 3, "{:?}", i.warnings);
        assert!(csv("a,b\n1,2").is_err());
    }
}
