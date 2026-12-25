use super::{command, protocol, secrets, xml_of, New, Reader};
use crate::ImportError;
use roxmltree::Node;
use vault_model::Protocol;

type Read = Result<(), ImportError>;

fn child<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.children().find(|c| c.has_tag_name(name))?.text().map(str::trim).filter(|t| !t.is_empty())
}
fn attribute<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attribute(name).filter(|v| !v.trim().is_empty())
}

/// What a container of mRemoteNG passes on.
#[derive(Clone, Default)]
struct Given {
    user: Option<String>,
    password: Option<String>,
    port: Option<u16>,
    protocol: String,
}
pub(crate) fn mremoteng(r: &mut Reader, text: &str) -> Read {
    let doc = xml_of(text).ok_or(ImportError::Format)?;
    let root = doc.root_element();
    let rounds = root.attribute("KdfIterations").and_then(|n| n.parse().ok()).unwrap_or(1000).min(1_000_000);
    let new = root.attribute("ConfVersion").and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.6) >= 2.6;
    let own = r.password.unwrap_or("mR3m").to_owned();
    let open = |t: &str, p: &str| if new { secrets::mremoteng(t, p, rounds) } else { secrets::mremoteng_old(t, p) };
    let fits = |p: &str| root.attribute("Protected").is_none_or(|t| open(t, p).is_some_and(|t| t.starts_with("ThisIs")));
    // The password was meant for something else if the file has none.
    let master = [own, "mR3m".into()].into_iter().find(|p| fits(p));
    if master.is_none() {
        r.out.locked = true;
    }
    let read = |t: &str| open(t, master.as_deref()?);
    if root.attribute("FullFileEncryption").is_some_and(|f| f.eq_ignore_ascii_case("true")) {
        let Some(inside) = root.text().and_then(|t| read(t.trim())) else { return if master.is_none() { Ok(()) } else { Err(ImportError::Format) } };
        let inside = format!("<Connections>{inside}</Connections>");
        nodes(r, xml_of(&inside).ok_or(ImportError::Format)?.root_element(), &[], &Given::default(), &read);
    } else {
        nodes(r, root, &[], &Given::default(), &read);
    }
    let hosts = r.out.hosts.iter().map(|h| (h.value.label.clone(), h.id.clone())).collect::<Vec<_>>();
    for n in doc.descendants() {
        let (Some(name), Some(via)) = (n.attribute("Name"), attribute(n, "SSHTunnelConnectionName")) else { continue };
        let id = |name: &str| hosts.iter().find(|(l, _)| l == name).map(|(_, id)| id.clone());
        if let (Some(id), Some(via)) = (id(name), id(via)) {
            r.settings(&id).jump_host_ids = Some(vec![via]).filter(|v| v[0] != id);
        }
    }
    Ok(())
}
fn nodes(r: &mut Reader, parent: Node, path: &[&str], given: &Given, read: &dyn Fn(&str) -> Option<String>) {
    for n in parent.children().filter(|n| n.has_tag_name("Node")) {
        let name = n.attribute("Name").unwrap_or_default();
        let inherits = |what: &str| n.attribute(what).is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let mine = Given {
            user: if inherits("InheritUsername") { given.user.clone() } else { attribute(n, "Username").map(Into::into) },
            password: if inherits("InheritPassword") { given.password.clone() } else { attribute(n, "Password").and_then(|p| r.open(read(p))) },
            port: if inherits("InheritPort") { given.port } else { attribute(n, "Port").and_then(|p| p.parse().ok()) },
            protocol: if inherits("InheritProtocol") { given.protocol.clone() } else { n.attribute("Protocol").unwrap_or("SSH2").into() },
        };
        if n.attribute("Type").is_some_and(|t| t.eq_ignore_ascii_case("container")) {
            nodes(r, n, &[path, &[name]].concat(), &mine, read);
            continue;
        }
        let (Some(p), Some(address)) = (protocol(&mine.protocol), attribute(n, "Hostname")) else {
            r.skip(&mine.protocol);
            continue;
        };
        let group = r.group(path);
        let notes = n.attribute("Descr").unwrap_or_default().into();
        let id = r.add(New { label: name.into(), address: address.into(), protocol: p, port: mine.port, user: mine.user, password: mine.password, group, notes, ..Default::default() });
        r.settings(&id).startup_command = attribute(n, "OpeningCommand").map(Into::into);
    }
}

pub(crate) fn filezilla(r: &mut Reader, text: &str) -> Read {
    fn folder(r: &mut Reader, f: Node, path: &[&str]) {
        for n in f.children().filter(Node::is_element) {
            if n.has_tag_name("Folder") {
                // Its name stands after what is in it.
                let name: String = n.children().filter(Node::is_text).filter_map(|t| t.text()).collect();
                folder(r, n, &[path, &[name.trim()]].concat());
            }
            let (true, Some(address)) = (n.has_tag_name("Server"), child(n, "Host")) else { continue };
            // 1 is SFTP, 26 is SSH; the rest are FTP and cloud storage.
            if !matches!(child(n, "Protocol"), Some("1" | "26")) {
                r.skip("FTP");
                continue;
            }
            let pass = n.children().find(|c| c.has_tag_name("Pass"));
            let password = pass.and_then(|p| p.text().map(|t| (t.trim(), p.attribute("encoding")))).filter(|(t, _)| !t.is_empty()).and_then(|(t, how)| {
                r.open(match how {
                    Some("base64") => base64::Engine::decode(&base64::engine::general_purpose::STANDARD, t).ok().and_then(|b| String::from_utf8(b).ok()),
                    None => Some(t.into()),
                    // With a master password.
                    Some(_) => None,
                })
            });
            let key = child(n, "Keyfile").and_then(|k| r.key_file(k, None));
            let group = r.group(path);
            let new = New {
                label: child(n, "Name").unwrap_or_default().into(),
                address: address.into(),
                port: child(n, "Port").and_then(|p| p.parse().ok()),
                user: child(n, "User").map(Into::into),
                password,
                key,
                group,
                notes: child(n, "Comments").unwrap_or_default().into(),
                ..Default::default()
            };
            let id = r.add(new);
            r.settings(&id).sftp_path = child(n, "RemoteDir").and_then(filezilla_path);
        }
    }
    let doc = xml_of(text).ok_or(ImportError::Format)?;
    let servers = doc.descendants().find(|n| n.has_tag_name("Servers")).ok_or(ImportError::Format)?;
    folder(r, servers, &[]);
    Ok(())
}
/// `1 0 4 home 4 user` is `/home/user`: each part follows its length.
fn filezilla_path(text: &str) -> Option<String> {
    let rest = text.strip_prefix("1 ")?;
    let (_, mut rest) = rest.split_once(' ')?;
    let mut path = String::new();
    while let Some((long, after)) = rest.split_once(' ') {
        let long: usize = long.parse().ok()?;
        let end = after.char_indices().nth(long).map_or(after.len(), |(i, _)| i);
        path = format!("{path}/{}", &after[..end]);
        rest = after[end..].trim_start_matches(' ');
    }
    Some(path).filter(|p| !p.is_empty())
}

pub(crate) fn superputty(r: &mut Reader, text: &str) -> Read {
    let doc = xml_of(text).ok_or(ImportError::Format)?;
    for n in doc.descendants().filter(|n| n.has_tag_name("SessionData")) {
        let kind = n.attribute("Proto").unwrap_or("SSH");
        let (Some(p), Some(address)) = (protocol(kind), attribute(n, "Host")) else {
            r.skip(kind);
            continue;
        };
        let mut path: Vec<_> = n.attribute("SessionId").unwrap_or_default().split('/').collect();
        let last = path.pop().unwrap_or_default();
        let new = New {
            label: attribute(n, "SessionName").unwrap_or(last).into(),
            address: address.into(),
            protocol: p,
            port: attribute(n, "Port").and_then(|p| p.parse().ok()),
            user: attribute(n, "Username").map(Into::into),
            group: r.group(&path),
            notes: n.attribute("Note").unwrap_or_default().into(),
            ..Default::default()
        };
        let id = r.add(new);
        let mut args = command::parse(&command::words(n.attribute("ExtraArgs").unwrap_or_default()));
        args.command.clear();
        if p == Protocol::Ssh {
            r.apply(&id, &args);
        }
        r.settings(&id).sftp_path = attribute(n, "RemotePath").map(Into::into);
    }
    Ok(())
}

/// SecureCRT's XML export (Tools › Export Settings).
pub(crate) fn securecrt(r: &mut Reader, text: &str) -> Read {
    fn folder(r: &mut Reader, f: Node, path: &[&str]) {
        for n in f.children().filter(|n| n.has_tag_name("key")) {
            let name = n.attribute("name").unwrap_or_default();
            let get = |k: &str| n.children().find(|c| c.attribute("name") == Some(k)).and_then(|c| c.text()).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
            if get("Hostname").is_some() {
                super::files::securecrt_session(r, name, path, get, 10);
            } else {
                folder(r, n, &[path, &[name]].concat());
            }
        }
    }
    let doc = xml_of(text).ok_or(ImportError::Format)?;
    let root = doc.descendants().find(|n| n.has_tag_name("key") && n.attribute("name") == Some("Sessions")).ok_or(ImportError::Format)?;
    folder(r, root, &[]);
    Ok(())
}

pub(crate) fn cyberduck(r: &mut Reader, text: &str) -> Read {
    let doc = xml_of(text).ok_or(ImportError::Format)?;
    let dict = doc.root_element().first_element_child().ok_or(ImportError::Format)?;
    let value = |d: Node<'_, '_>, key: &str| d.children().find(|c| c.has_tag_name("key") && c.text() == Some(key)).and_then(|k| k.next_sibling_element()).map(|n| n.id());
    let node = |key: &str| value(dict, key).and_then(|id| doc.get_node(id));
    let get = |key: &str| node(key).and_then(|n| n.text()).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    let kind = get("Protocol").unwrap_or_default();
    let (Some(p), Some(address)) = (protocol(&kind).filter(|_| !kind.is_empty()), get("Hostname")) else {
        r.skip(&kind);
        return Ok(());
    };
    let path = node("Private Key File Dictionary").and_then(|d| value(d, "Path")).and_then(|id| doc.get_node(id)).and_then(|n| n.text()).map(Into::into);
    let key = path.or(get("Private Key File")).and_then(|k| r.key_file(&k, None));
    let tags = node("Labels").map(|l| l.children().filter_map(|c| c.text()).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect()).unwrap_or_default();
    let id = r.add(New {
        label: get("Nickname").unwrap_or_default(),
        address,
        protocol: p,
        port: get("Port").and_then(|p| p.parse().ok()),
        user: get("Username"),
        key,
        tags,
        notes: get("Comment").unwrap_or_default(),
        ..Default::default()
    });
    r.settings(&id).sftp_path = get("Path");
    r.warn("Cyberduck keeps passwords in the system's keychain, so they are not in its bookmarks.");
    Ok(())
}

/// A document of Royal TS: a flat list in which every entry names its parent.
pub(crate) fn royal(r: &mut Reader, text: &str) -> Read {
    let doc = xml_of(text).ok_or(ImportError::Format)?;
    let all: Vec<_> = doc.root_element().children().filter(Node::is_element).collect();
    let find = |id: Option<&str>| id.and_then(|id| all.iter().copied().find(|n| child(*n, "ID") == Some(id)));
    for n in &all {
        let kind = n.tag_name().name();
        if !kind.ends_with("Connection") {
            continue;
        }
        let (mut path, mut at, mut deleted) = (vec![], find(child(*n, "ParentID")), false);
        while let Some(f) = at.filter(|_| path.len() < 32) {
            deleted |= f.has_tag_name("RoyalTrash");
            if f.has_tag_name("RoyalFolder") {
                path.insert(0, child(f, "Name").unwrap_or_default());
            }
            at = find(child(f, "ParentID"));
        }
        if deleted {
            continue;
        }
        let sort = child(*n, "ConnectionType").map_or(kind, |t| t.split(';').next().unwrap_or(t));
        let known = ["RoyalSSHConnection", "RoyalFileTransferConnection"].contains(&kind);
        let (Some(p), Some(address), true) = (protocol(sort), child(*n, "URI"), known) else {
            r.skip(kind.trim_start_matches("Royal").trim_end_matches("Connection"));
            continue;
        };
        let login = find(child(*n, "CredentialId"));
        let user = child(*n, "CredentialUsername").or_else(|| child(login?, "UserName").or(child(login?, "Username")));
        if child(*n, "CredentialPassword").is_some() || login.is_some_and(|l| child(l, "Password").is_some()) {
            r.open(None);
        }
        let key = child(*n, "CredentialKeyFile").and_then(|k| r.key_file(k, None));
        let group = r.group(&path);
        r.add(New {
            label: child(*n, "Name").unwrap_or_default().into(),
            address: address.into(),
            protocol: p,
            port: child(*n, "Port").and_then(|p| p.parse().ok()),
            user: user.map(Into::into),
            key,
            group,
            notes: child(*n, "Description").unwrap_or_default().into(),
            ..Default::default()
        });
    }
    if child(doc.root_element(), "RoyalSSHConnection").is_none() && r.out.hosts.is_empty() {
        r.warn("No server was found. An encrypted document cannot be read: save it without a password first.");
    }
    Ok(())
}
