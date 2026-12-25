use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionKind {
    History,
    Snippet,
    Command,
    Option,
    Folder,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Suggestion {
    pub kind: SuggestionKind,
    pub title: String,
    pub detail: String,
    /// Characters to erase before the cursor, then the text to type.
    pub erase: u32,
    pub insert: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryItem {
    pub command: String,
    pub uses: u32,
    /// Seconds since 1970.
    pub last_used: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetItem {
    pub label: String,
    pub script: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathQuery {
    pub folder: String,
    pub prefix: String,
    pub folders_only: bool,
    /// Characters of the unfinished name as typed, including escapes.
    pub typed: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathEntry {
    pub name: String,
    pub is_folder: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completion {
    pub suggestions: Vec<Suggestion>,
    pub path: Option<PathQuery>,
}

const LIMIT: usize = 12;

struct Command {
    detail: &'static str,
    subs: Vec<(&'static str, &'static str)>,
}
fn commands() -> &'static BTreeMap<&'static str, Command> {
    static ALL: OnceLock<BTreeMap<&'static str, Command>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = BTreeMap::new();
        let mut current = "";
        for l in include_str!("../data/commands.txt").lines().filter(|l| !l.starts_with('#')) {
            let Some((name, detail)) = l.rsplit_once(": ") else { continue };
            match name.strip_prefix("  ") {
                Some(sub) => all.get_mut(current).map(|c: &mut Command| c.subs.push((sub, detail))),
                None => {
                    current = name;
                    all.insert(name, Command { detail, subs: vec![] });
                    None
                }
            };
        }
        all
    })
}

pub fn complete(line: &str, history: &[HistoryItem], snippets: &[SnippetItem], folder: Option<&str>, home: Option<&str>) -> Completion {
    let start = line.trim_start();
    if start.is_empty() {
        return Completion::default();
    }
    let mut out = vec![];
    let whole = start.chars().count() as u32;

    // Whole earlier commands. Frequent ones first, and among those the recent ones.
    let mut past: Vec<_> = history.iter().filter(|h| h.command.starts_with(start) && h.command.trim_end() != start.trim_end()).collect();
    past.sort_by_key(|h| std::cmp::Reverse((h.uses.min(20) as i64 * 3 * 86_400 + h.last_used, h.uses)));
    out.extend(past.iter().take(5).map(|h| suggestion(SuggestionKind::History, &h.command, "", whole, &h.command)));

    let lower = start.to_lowercase();
    let named = snippets.iter().filter(|s| lower.chars().count() >= 2 && s.label.to_lowercase().contains(&lower));
    out.extend(named.take(3).map(|s| suggestion(SuggestionKind::Snippet, &s.label, s.script.lines().next().unwrap_or(""), whole, &s.script)));

    // Only the last command of a pipeline or list matters from here on.
    let segment = last_segment(start);
    let segment = strip_wrappers(segment);
    let word_count = segment.split_whitespace().count();
    if word_count <= 1 && !segment.ends_with(char::is_whitespace) && !segment.contains('/') {
        if !segment.is_empty() {
            let typed = segment.chars().count() as u32;
            let found = commands().iter().filter(|(n, _)| n.starts_with(segment) && **n != segment);
            out.extend(found.map(|(n, c)| suggestion(SuggestionKind::Command, n, c.detail, typed, &format!("{n} "))));
        }
        return finish(out, None);
    }
    let (name, rest) = segment.split_once(char::is_whitespace).unwrap_or((segment, ""));
    let rest = rest.trim_start();
    if let Some(c) = commands().get(name) {
        let typed = rest.chars().count() as u32;
        let found = c.subs.iter().filter(|(s, _)| s.starts_with(rest) && *s != rest);
        out.extend(found.map(|(s, d)| {
            let kind = if s.starts_with('-') { SuggestionKind::Option } else { SuggestionKind::Command };
            suggestion(kind, s, d, typed, &format!("{s} "))
        }));
    }
    finish(out, path_query(segment, name, folder, home))
}

fn suggestion(kind: SuggestionKind, title: &str, detail: &str, erase: u32, insert: &str) -> Suggestion {
    Suggestion { kind, title: title.into(), detail: detail.into(), erase, insert: insert.into() }
}
fn finish(mut s: Vec<Suggestion>, path: Option<PathQuery>) -> Completion {
    let mut seen = HashSet::new();
    s.retain(|s| seen.insert(s.insert.trim_end().to_owned()));
    s.truncate(LIMIT);
    Completion { suggestions: s, path }
}

fn last_segment(s: &str) -> &str {
    let (mut quote, mut escaped, mut from) = (None, false, 0);
    for (i, c) in s.char_indices() {
        match (escaped, quote, c) {
            (true, ..) => escaped = false,
            (_, q, '\\') if q != Some('\'') => escaped = true,
            (_, Some(q), c) if q == c => quote = None,
            (_, None, '\'' | '"') => quote = Some(c),
            (_, None, '|' | ';' | '&' | '(' | '`') => from = i + 1,
            _ => {}
        }
    }
    s[from..].trim_start()
}
fn strip_wrappers(mut s: &str) -> &str {
    while let Some(rest) = ["sudo ", "nohup ", "time ", "exec ", "watch "].iter().find_map(|w| s.strip_prefix(w)) {
        s = rest.trim_start();
    }
    s
}

fn path_query(segment: &str, command: &str, folder: Option<&str>, home: Option<&str>) -> Option<PathQuery> {
    // Commands whose arguments are rarely files.
    if matches!(command, "systemctl" | "kubectl" | "apt" | "dnf" | "brew" | "ping" | "kill" | "journalctl" | "ssh") {
        return None;
    }
    // The last word, honouring backslash escapes. Inside quotes the shell's own completion is better.
    if segment.contains(['\'', '"']) {
        return None;
    }
    let mut begin = 0;
    let mut escaped = false;
    for (i, c) in segment.char_indices() {
        if !escaped && c.is_whitespace() {
            begin = i + c.len_utf8();
        }
        escaped = !escaped && c == '\\';
    }
    let word = &segment[begin..];
    if word.starts_with('-') || word.contains(['$', '*', '?', '`']) {
        return None;
    }
    let (dir, name) = match word.rfind('/') {
        Some(i) => word.split_at(i + 1),
        None => ("", word),
    };
    let dir_text = unescape(dir);
    let base = match dir_text.as_str() {
        d if d.starts_with('/') => d.to_owned(),
        d if d.starts_with("~/") => format!("{}/{}", home?.trim_end_matches('/'), &d[2..]),
        d if d.starts_with('~') => return None,
        d => format!("{}/{d}", folder?.trim_end_matches('/')),
    };
    let base = if base.len() > 1 { base.trim_end_matches('/').to_owned() } else { base };
    Some(PathQuery {
        folder: if base.is_empty() { "/".into() } else { base },
        prefix: unescape(name),
        folders_only: matches!(command, "cd" | "rmdir" | "pushd"),
        typed: name.chars().count() as u32,
    })
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        out.push(if c == '\\' { it.next().unwrap_or('\\') } else { c });
    }
    out
}
fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if !(c.is_alphanumeric() || "/._-+,:@%=~^".contains(c)) || (out.is_empty() && c == '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub fn complete_paths(query: &PathQuery, entries: &[PathEntry]) -> Vec<Suggestion> {
    let mut found: Vec<_> = entries
        .iter()
        .filter(|e| e.name.starts_with(&query.prefix) && e.name != query.prefix)
        .filter(|e| !query.folders_only || e.is_folder)
        .filter(|e| !e.name.starts_with('.') || query.prefix.starts_with('.'))
        // A control character in a file name must never be typed into a shell.
        .filter(|e| !e.name.contains(|c: char| c.is_control() || ('\u{f780}'..='\u{f7ff}').contains(&c)))
        .collect();
    found.sort_by_key(|e| (!e.is_folder, e.name.to_lowercase()));
    let one = |e: &&PathEntry| {
        let (kind, end) = if e.is_folder { (SuggestionKind::Folder, "/") } else { (SuggestionKind::File, " ") };
        suggestion(kind, &e.name, "", query.typed, &format!("{}{end}", escape(&e.name)))
    };
    found.iter().take(LIMIT).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(line: &str) -> Vec<String> {
        complete(line, &[], &[], None, None).suggestions.into_iter().map(|s| s.title).collect()
    }
    fn query(line: &str) -> Option<(String, String, bool)> {
        complete(line, &[], &[], Some("/srv"), Some("/home/j")).path.map(|p| (p.folder, p.prefix, p.folders_only))
    }

    #[test]
    fn commands_and_options() {
        assert_eq!(titles("systemc"), ["systemctl"]);
        assert_eq!(titles("ls -l; sudo git st"), ["stash", "stash pop", "status"]);
        assert_eq!(titles("docker compose l"), ["compose logs -f"]);
        assert_eq!(titles("cat x | gre"), ["grep"]);
        assert!(titles("").is_empty() && titles("echo 'a | gi").is_empty());
        let s = &complete("sudo git sta", &[], &[], None, None).suggestions[0];
        assert_eq!((s.erase, s.insert.as_str()), (3, "stash "));
    }

    #[test]
    fn history_and_snippets() {
        let h = |c: &str, uses, last_used| HistoryItem { command: c.into(), uses, last_used };
        let hist = [h("git push", 1, 1_000_000), h("git pull", 9, 900_000), h("git", 50, 1)];
        let snip = [SnippetItem { label: "Git cleanup".into(), script: "git gc\ngit prune".into() }];
        let c = complete("git", &hist, &snip, None, None);
        let got: Vec<_> = c.suggestions.iter().map(|s| (s.kind, s.title.as_str(), s.erase)).collect();
        assert_eq!(got[..3], [
            (SuggestionKind::History, "git pull", 3),
            (SuggestionKind::History, "git push", 3),
            (SuggestionKind::Snippet, "Git cleanup", 3),
        ]);
    }

    #[test]
    fn paths() {
        let q = |a: &str, b: &str, c| Some((a.into(), b.into(), c));
        assert_eq!(query("cat no"), q("/srv", "no", false));
        assert_eq!(query("cd /etc/ng"), q("/etc", "ng", true));
        assert_eq!(query("cat /et"), q("/", "et", false));
        assert_eq!(query("vim ~/.ssh/c"), q("/home/j/.ssh", "c", false));
        assert_eq!(query("cat my\\ files/a\\ b"), q("/srv/my files", "a b", false));
        assert_eq!(query("cd "), q("/srv", "", true));
        for none in ["ls -", "cat \"a", "cat $HOME/x", "systemctl status ng", "cat ~bob/x"] {
            assert_eq!(query(none), None, "{none}");
        }
        let e = |n: &str, d| PathEntry { name: n.into(), is_folder: d };
        let query = complete("cat a\\ b", &[], &[], Some("/"), None).path.unwrap();
        let all = [e("a b.txt", false), e("a b$(rm)", false), e("a bin", true), e("a b\nrm", false), e("other", false)];
        let got: Vec<_> = complete_paths(&query, &all).into_iter().map(|s| (s.erase, s.insert)).collect();
        assert_eq!(got, [(4, "a\\ bin/".into()), (4, "a\\ b\\$\\(rm\\) ".into()), (4, "a\\ b.txt ".into())]);
    }
}
