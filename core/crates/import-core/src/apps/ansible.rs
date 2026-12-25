use super::{command, last, yaml_of, New, Reader};
use crate::ImportError;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

type Vars = BTreeMap<String, String>;
#[derive(Default)]
struct Group {
    hosts: Vec<(String, Vars)>,
    children: Vec<String>,
    vars: Vars,
}
/// Large enough for any real inventory, small enough for `web[1:999999999]`.
const MOST: usize = 5000;

pub(super) fn is_one(name: &str, text: &str) -> bool {
    let words = ["ansible_host=", "ansible_user=", "ansible_port=", "ansible_connection=", ":children]", ":vars]"];
    let yaml = || last(name).ends_with(".yml") || last(name).ends_with(".yaml") || text.contains("ansible_");
    words.iter().any(|w| text.contains(w)) || (yaml() && text.lines().any(|l| l.trim() == "hosts:") && yaml_of(text).is_some_and(|v| v.is_object()))
}

/// `web[01:03]` and `db-[a:c]`, with an optional step.
fn expand(name: &str, out: &mut Vec<String>) {
    let parts = name.split_once('[').and_then(|(a, r)| r.split_once(']').map(|(m, z)| (a, m, z)));
    let Some((before, range, after)) = parts.filter(|p| p.1.contains(':')) else { return out.push(name.into()) };
    let mut it = range.split(':');
    let (from, to, step) = (it.next().unwrap_or_default(), it.next().unwrap_or_default(), it.next().and_then(|s| s.parse().ok()).unwrap_or(1usize).max(1));
    let all: Vec<String> = match (from.parse::<usize>(), to.parse::<usize>()) {
        (Ok(a), Ok(b)) => (a..=b).step_by(step).take(MOST).map(|n| format!("{n:0w$}", w = from.len())).collect(),
        _ => match (from.as_bytes(), to.as_bytes()) {
            ([a], [b]) => (*a..=*b).step_by(step).map(|c| (c as char).to_string()).collect(),
            _ => return out.push(name.into()),
        },
    };
    for one in all {
        if out.len() < MOST {
            expand(&format!("{before}{one}{after}"), out);
        }
    }
}

fn without_comment(line: &str) -> &str {
    let (mut quote, mut before) = (None, ' ');
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '#' && before.is_whitespace() => return &line[..i],
            None if matches!(c, '"' | '\'') => quote = Some(c),
            _ => {}
        }
        before = c;
    }
    line
}

fn ini(text: &str) -> BTreeMap<String, Group> {
    let mut all: BTreeMap<String, Group> = BTreeMap::new();
    let (mut at, mut part) = ("ungrouped".to_owned(), "hosts".to_owned());
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#', ';'])) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')).filter(|_| !line.contains(' ')) {
            let (name, what) = name.split_once(':').unwrap_or((name, "hosts"));
            (at, part) = (name.into(), what.into());
            all.entry(at.clone()).or_default();
            continue;
        }
        let group = all.entry(at.clone()).or_default();
        match part.as_str() {
            "children" => group.children.push(line.into()),
            "vars" => group.vars.extend(line.split_once('=').map(|(k, v)| (k.trim().to_owned(), v.trim().trim_matches(['"', '\'']).to_owned()))),
            _ => {
                let words = command::words(without_comment(line));
                let Some((name, vars)) = words.split_first() else { continue };
                let mut vars: Vars = vars.iter().filter_map(|w| w.split_once('=')).map(|(k, v)| (k.into(), v.into())).collect();
                let mut names = vec![];
                // A port may follow the name; a range has colons of its own.
                let name = match name.rsplit_once(':') {
                    Some((n, p)) if !p.contains(']') && !n.contains("::") && p.parse::<u16>().is_ok() => {
                        vars.entry("ansible_port".into()).or_insert(p.into());
                        n
                    }
                    _ => name,
                };
                expand(name, &mut names);
                group.hosts.extend(names.into_iter().map(|n| (n, vars.clone())));
            }
        }
    }
    all
}

fn yaml(v: &Value) -> BTreeMap<String, Group> {
    fn vars(v: &Value) -> Vars {
        let plain = |v: &Value| v.as_str().map(Into::into).or_else(|| v.as_i64().map(|n| n.to_string()));
        v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), plain(v)?))).collect()
    }
    fn group(name: &str, v: &Value, all: &mut BTreeMap<String, Group>, depth: u8) {
        let g = all.entry(name.into()).or_default();
        g.vars.extend(vars(&v["vars"]));
        for (h, v) in v["hosts"].as_object().into_iter().flatten() {
            let mut names = vec![];
            expand(h, &mut names);
            g.hosts.extend(names.into_iter().map(|n| (n, vars(v))));
        }
        for (c, v) in v["children"].as_object().into_iter().flatten() {
            all.entry(name.into()).or_default().children.push(c.clone());
            if depth < 32 {
                group(c, v, all, depth + 1);
            }
        }
    }
    let mut all = BTreeMap::new();
    for (name, v) in v.as_object().into_iter().flatten() {
        group(name, v, &mut all, 0);
    }
    all
}

pub(crate) fn ansible(r: &mut Reader, text: &str) -> Result<(), ImportError> {
    let as_yaml = yaml_of(text).filter(|v| v.as_object().is_some_and(|o| o.values().any(|g| g.get("hosts").or(g.get("children")).is_some())));
    let all = as_yaml.map_or_else(|| ini(text), |v| yaml(&v));
    // How far each group is from the top: what is nearer to the host counts more.
    let mut depth: HashMap<&str, usize> = all.keys().map(|k| (k.as_str(), usize::from(k != "all"))).collect();
    for _ in 0..all.len().min(32) {
        for (name, g) in &all {
            let mine = depth[name.as_str()];
            for c in &g.children {
                if let Some(d) = depth.get_mut(c.as_str()) {
                    *d = (*d).max(mine + 1).min(64);
                }
            }
        }
    }
    let mut hosts: Vec<(&str, Vars, Vec<&str>)> = vec![];
    for (name, g) in &all {
        for (h, vars) in &g.hosts {
            match hosts.iter_mut().find(|(n, ..)| n == h) {
                Some((_, v, groups)) => {
                    v.extend(vars.clone());
                    groups.push(name);
                }
                None => hosts.push((h, vars.clone(), vec![name])),
            }
        }
    }
    for (name, own, direct) in hosts {
        let mut groups = direct.clone();
        let mut i = 0;
        while i < groups.len() {
            let above: Vec<&str> = all.iter().filter(|(_, g)| g.children.iter().any(|c| c == groups[i])).map(|(n, _)| n.as_str()).collect();
            above.into_iter().for_each(|a| if !groups.contains(&a) { groups.push(a) });
            i += 1;
        }
        if all.contains_key("all") && !groups.contains(&"all") {
            groups.push("all");
        }
        groups.sort_by_key(|g| (depth[g], *g));
        let mut vars = Vars::new();
        groups.iter().for_each(|g| vars.extend(all[*g].vars.clone()));
        vars.extend(own);
        // Templates and values from a vault only mean something to Ansible.
        let get = |k: &str| vars.get(k).filter(|v| !v.contains("{{") && !v.starts_with("$ANSIBLE_VAULT") && !v.is_empty()).cloned();
        if get("ansible_connection").is_some_and(|c| !["ssh", "smart", "paramiko", "paramiko_ssh"].contains(&c.as_str())) {
            r.skip(&get("ansible_connection").unwrap_or_default());
            continue;
        }
        let tags = groups.iter().filter(|g| !["all", "ungrouped"].contains(g)).map(|g| (*g).to_owned()).collect();
        let new = New {
            label: name.into(),
            address: get("ansible_host").or(get("ansible_ssh_host")).unwrap_or(name.into()),
            port: get("ansible_port").or(get("ansible_ssh_port")).and_then(|p| p.parse().ok()),
            user: get("ansible_user").or(get("ansible_ssh_user")),
            password: get("ansible_password").or(get("ansible_ssh_pass")),
            key: get("ansible_ssh_private_key_file").and_then(|k| r.key_file(&k, None)),
            tags,
            ..Default::default()
        };
        let id = r.add(new);
        for args in [get("ansible_ssh_common_args"), get("ansible_ssh_extra_args")].into_iter().flatten() {
            r.apply(&id, &command::parse(&command::words(&args)));
        }
    }
    Ok(())
}
