//! `ssh` command lines, which is all that terminals know about a server.

use super::{last, New, Reader};
use crate::{parse_address, push};
use vault_model::{PortRule, RuleKind};

pub(crate) fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quote, mut open) = (vec![], String::new(), None, false);
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => (quote, open) = (Some(c), true),
            (None, c) if c.is_whitespace() => {
                if open || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                open = false;
            }
            // Backslashes stay: on Windows they are part of paths.
            (_, c) => word.push(c),
        }
    }
    if open || !word.is_empty() {
        out.push(word);
    }
    out
}

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Args {
    pub target: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub password: Option<String>,
    pub key: Option<String>,
    pub jump: Option<String>,
    pub forwards: Vec<(RuleKind, String)>,
    pub agent: bool,
    pub compression: bool,
    pub command: Vec<String>,
}
/// What follows `ssh`, or PuTTY's own words for the same.
pub(crate) fn parse(args: &[String]) -> Args {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(w) = it.next() {
        if a.target.is_some() && !w.starts_with('-') {
            a.command = std::iter::once(w).chain(it).cloned().collect();
            break;
        }
        if w == "-pw" {
            a.password = it.next().cloned();
            continue;
        }
        let Some(flags) = w.strip_prefix('-').filter(|f| !f.is_empty()) else {
            a.target = Some(w.clone());
            continue;
        };
        for (i, c) in flags.char_indices() {
            match c {
                'A' => a.agent = true,
                'C' => a.compression = true,
                'B' | 'b' | 'c' | 'D' | 'E' | 'e' | 'F' | 'I' | 'i' | 'J' | 'L' | 'l' | 'm' | 'O' | 'o' | 'P' | 'p' | 'Q' | 'R' | 'S' | 'W' | 'w' => {
                    let rest = &flags[i + 1..];
                    let value = if rest.is_empty() { it.next().cloned().unwrap_or_default() } else { rest.into() };
                    a.option(c, value);
                    break;
                }
                _ => {}
            }
        }
    }
    a
}
impl Args {
    fn option(&mut self, flag: char, value: String) {
        match flag {
            'p' | 'P' => self.port = value.parse().ok(),
            'l' => self.user = Some(value),
            'i' => self.key = Some(value),
            'J' => self.jump = Some(value).filter(|j| j != "none"),
            'L' => self.forwards.push((RuleKind::Local, value)),
            'R' => self.forwards.push((RuleKind::Remote, value)),
            'D' => self.forwards.push((RuleKind::Dynamic, value)),
            'o' => {
                let Some((k, v)) = value.split_once(['=', ' ']) else { return };
                let flag = match k.trim().to_lowercase().as_str() {
                    "port" => 'p',
                    "user" => 'l',
                    "identityfile" => 'i',
                    "proxyjump" => 'J',
                    "forwardagent" => return self.agent = v.trim() == "yes",
                    "compression" => return self.compression = v.trim() == "yes",
                    _ => return,
                };
                self.option(flag, v.trim().into());
            }
            _ => {}
        }
    }
}

/// `[bind:]port:host:hostport`, or `[bind:]port`.
fn forward(kind: RuleKind, text: &str) -> Option<PortRule> {
    let mut parts = vec![];
    let mut rest = text;
    while !rest.is_empty() {
        let part = if let Some(r) = rest.strip_prefix('[') {
            let (inside, after) = r.split_once(']')?;
            rest = after.strip_prefix(':').unwrap_or(after);
            inside
        } else {
            let (one, after) = rest.split_once(':').unwrap_or((rest, ""));
            rest = after;
            one
        };
        parts.push(part);
    }
    let (target_port, target_host) = match kind {
        RuleKind::Dynamic => (0, ""),
        _ if parts.len() >= 3 => (parts.pop()?.parse().ok()?, parts.pop()?),
        _ => return None,
    };
    let bind_port = parts.pop()?.parse().ok()?;
    let bind = match parts.pop() {
        None | Some("" | "localhost") => "127.0.0.1",
        Some("*") => "0.0.0.0",
        Some(b) => b,
    };
    Some(PortRule { kind, bind_port, bind_address: bind.into(), target_host: target_host.into(), target_port, auto_start: true, ..Default::default() })
}

impl Reader<'_> {
    pub fn rule(&mut self, host: &str, mut rule: PortRule) {
        let name = self.out.hosts.iter().find(|h| h.id == host).map(|h| h.value.label.clone()).unwrap_or_default();
        if rule.label.is_empty() {
            rule.label = format!("{name} {}", rule.bind_port);
        }
        if rule.bind_address.is_empty() || rule.bind_address == "localhost" {
            rule.bind_address = "127.0.0.1".into();
        }
        rule.host_id = host.into();
        push(&mut self.out.rules, rule);
    }
    /// `user@host:port,…`, as after `ssh -J`.
    pub fn jump(&mut self, host: &str, path: &str) {
        let mut ids = vec![];
        for hop in path.split(',').map(str::trim).filter(|h| !h.is_empty()) {
            let (user, address, port) = parse_address(hop);
            // It may be the name of another entry.
            let named = self.out.hosts.iter().find(|h| h.id != host && h.value.label == address && user.is_none()).map(|h| h.id.clone());
            ids.push(named.unwrap_or_else(|| self.hop(New { address, user, port, ..Default::default() })));
        }
        if !ids.is_empty() {
            self.settings(host).jump_host_ids = Some(ids);
        }
    }
    pub fn apply(&mut self, host: &str, a: &Args) {
        let key = a.key.as_ref().and_then(|k| self.key_file(k, None));
        let s = self.settings(host);
        if let Some(u) = &a.user {
            s.username = Some(u.clone());
        }
        if a.port.is_some() {
            s.port = a.port;
        }
        if a.password.is_some() {
            s.password.clone_from(&a.password);
        }
        if key.is_some() {
            s.key_id = key;
        }
        (s.agent_forwarding, s.compression) = (a.agent.then_some(true).or(s.agent_forwarding), a.compression.then_some(true).or(s.compression));
        if !a.command.is_empty() {
            s.startup_command = Some(a.command.join(" "));
        }
        if let Some(j) = &a.jump {
            self.jump(host, j);
        }
        for (kind, text) in &a.forwards {
            match forward(*kind, text) {
                Some(rule) => self.rule(host, rule),
                None => self.warn(format!("The forward “{text}” was not understood.")),
            }
        }
    }
    /// Adds the server that a command line connects to. Nothing for any other command.
    pub fn command(&mut self, label: &str, line: &str, group: Option<String>) -> bool {
        let words = words(line);
        let is = |names: &[&str]| words.iter().position(|w| names.contains(&last(w).to_lowercase().trim_end_matches(".exe")));
        let Some(at) = is(&["ssh", "autossh"]) else { return false };
        let a = parse(&words[at + 1..]);
        let Some((user, address, port)) = a.target.as_deref().map(parse_address) else { return false };
        let id = self.add(New { label: label.into(), address, user, port, group, ..Default::default() });
        self.apply(&id, &a);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines() {
        let a = parse(&words(r#"-p 2222 -i "C:\my keys\id.ppk" -AC -L8080:[::1]:80 -o ProxyJump=ops@j:22 -D *:1080 me@[2001:db8::1] tmux a -t "x y""#));
        assert_eq!((a.port, a.key.as_deref(), a.agent, a.compression), (Some(2222), Some(r"C:\my keys\id.ppk"), true, true));
        assert_eq!((a.jump.as_deref(), a.target.as_deref()), (Some("ops@j:22"), Some("me@[2001:db8::1]")));
        assert_eq!(a.command, ["tmux", "a", "-t", "x y"]);
        let f = forward(a.forwards[0].0, &a.forwards[0].1).unwrap();
        assert_eq!((f.bind_address.as_str(), f.bind_port, f.target_host.as_str(), f.target_port), ("127.0.0.1", 8080, "::1", 80));
        let f = forward(a.forwards[1].0, &a.forwards[1].1).unwrap();
        assert_eq!((f.bind_address.as_str(), f.bind_port), ("0.0.0.0", 1080));
        for bad in ["", "80", "a:b:c", "1:h", "[::1", "99999:h:1"] {
            assert!(forward(RuleKind::Local, bad).is_none(), "{bad}");
        }
    }
}
