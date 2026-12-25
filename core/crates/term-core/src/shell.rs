use base64::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "value")]
pub enum ShellEvent {
    Title(String),
    Directory(String),
    PromptStart,
    PromptEnd,
    CommandStart(Option<String>),
    CommandEnd(Option<i32>),
    /// OSC 9 and OSC 777.
    Notification { title: String, body: String },
    /// A program reports what it is doing (OSC 7501); coding agents use it to say they wait for
    /// an answer.
    Status { state: ProgramState, app: String, message: String, progress: Option<u8> },
    /// A program asks whether statuses are understood. The answer is the same sequence.
    StatusQuery,
    /// OSC 9;4: percentage, or `None` when finished.
    Progress(Option<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramState {
    Idle,
    Working,
    Blocked,
    Done,
    Error,
    Clear,
}

/// Finds the messages shells put in their output (OSC 0, 2, 7 and 133). The output itself passes
/// to the terminal unchanged.
#[derive(Default)]
pub struct ShellTracker {
    state: State,
    osc: Vec<u8>,
}
#[derive(Default, Clone, Copy, PartialEq)]
enum State {
    #[default]
    Text,
    Esc,
    Osc,
    OscEsc,
}

impl ShellTracker {
    pub fn feed(&mut self, data: &[u8]) -> Vec<ShellEvent> {
        let mut out = vec![];
        let mut i = 0;
        while i < data.len() {
            let b = data[i];
            i += 1;
            self.state = match self.state {
                State::Text => {
                    match data[i - 1..].iter().position(|b| *b == 0x1b) {
                        Some(n) => {
                            i += n;
                            State::Esc
                        }
                        None => return out,
                    }
                }
                State::Esc if b == b']' => {
                    self.osc.clear();
                    State::Osc
                }
                State::Esc if b == 0x1b => State::Esc,
                State::Esc => State::Text,
                State::Osc => match b {
                    7 => {
                        out.extend(self.finish());
                        State::Text
                    }
                    0x1b => State::OscEsc,
                    0x18 | 0x1a => State::Text,
                    _ => {
                        if self.osc.len() < 16 * 1024 {
                            self.osc.push(b);
                        }
                        State::Osc
                    }
                },
                State::OscEsc => {
                    if b == b'\\' {
                        out.extend(self.finish());
                    }
                    if b == b']' {
                        self.osc.clear();
                        State::Osc
                    } else {
                        State::Text
                    }
                }
            };
        }
        out
    }

    fn finish(&self) -> Option<ShellEvent> {
        let s = String::from_utf8_lossy(&self.osc);
        let (code, rest) = s.split_once(';')?;
        match code {
            "0" | "2" => Some(ShellEvent::Title(rest.to_owned())),
            "7" => {
                // file://host/path, percent-encoded
                let path = rest.strip_prefix("file://").map_or(rest, |r| r.find('/').map_or("", |i| &r[i..]));
                let path = percent_decode(path);
                path.starts_with('/').then_some(ShellEvent::Directory(path))
            }
            "133" => {
                let (kind, args) = rest.split_once(';').unwrap_or((rest, ""));
                Some(match kind {
                    "A" => ShellEvent::PromptStart,
                    "B" => ShellEvent::PromptEnd,
                    "C" => ShellEvent::CommandStart(
                        args.strip_prefix("cmdline=").map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()),
                    ),
                    "D" => ShellEvent::CommandEnd(args.split(';').next().and_then(|c| c.parse().ok())),
                    _ => return None,
                })
            }
            "9" => match rest.strip_prefix("4;") {
                Some(p) => {
                    let (state, percent) = p.split_once(';').unwrap_or((p, ""));
                    Some(ShellEvent::Progress((state != "0").then(|| percent.parse().unwrap_or(0)).map(|p: u8| p.min(100))))
                }
                // Other numbered forms belong to Windows terminals.
                None if rest.split_once(';').is_some_and(|(n, _)| n.parse::<u8>().is_ok()) => None,
                None => Some(ShellEvent::Notification { title: String::new(), body: clean(rest) }),
            },
            "777" => {
                let (title, body) = rest.strip_prefix("notify;")?.split_once(';')?;
                Some(ShellEvent::Notification { title: clean(title), body: clean(body) })
            }
            "7501" if rest == "?" => Some(ShellEvent::StatusQuery),
            "7501" => {
                let get = |k: &str| rest.split(':').filter_map(|p| p.split_once('=')).find(|(n, _)| *n == k).map(|(_, v)| v);
                let state = match get("state")? {
                    "idle" => ProgramState::Idle,
                    "working" => ProgramState::Working,
                    "blocked" => ProgramState::Blocked,
                    "done" => ProgramState::Done,
                    "error" => ProgramState::Error,
                    "clear" => ProgramState::Clear,
                    _ => return None,
                };
                let message = get("msg").and_then(|m| base64::prelude::BASE64_STANDARD.decode(m).ok());
                Some(ShellEvent::Status {
                    state,
                    app: clean(get("app").unwrap_or("")),
                    message: message.map(|m| clean(&String::from_utf8_lossy(&m))).unwrap_or_default(),
                    progress: get("progress").and_then(|p| p.parse().ok()).filter(|p| *p <= 100),
                })
            }
            _ => None,
        }
    }
}

/// Text from a server that will be shown outside the terminal.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(300).collect()
}

pub fn is_password_prompt(tail: &str) -> bool {
    let line = tail.rsplit(['\n', '\r']).next().unwrap_or("").trim_end();
    let l = line.to_lowercase();
    line.len() < 200 && l.ends_with(':') && (l.contains("password") || l.contains("passphrase") || l.contains("passcode"))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()) {
            Some(x) => {
                out.push(x);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Starts the login shell with directory and command marks on. Changes no user files: the setup lives in a
/// temporary folder the shell deletes as it starts. Unknown shells start as usual.
pub fn integrated_shell() -> String {
    format!("exec /bin/sh -c {}", quote(LAUNCH))
}
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

const LAUNCH: &str = concat!(
    r#"s="${SHELL:-/bin/sh}"
if [ ! -e "$HOME/.hushlogin" ]; then
  cat /run/motd.dynamic /etc/motd 2>/dev/null
fi
umask_was=$(umask); umask 077
d=$(mktemp -d 2>/dev/null) || exec "$s" -l
umask "$umask_was"
export TC_DIR="$d"
case "${s##*/}" in
bash)
cat >"$d/rc" <<'TC_EOF'
"#,
    include_str!("../data/integration.bash"),
    r#"TC_EOF
exec "$s" --rcfile "$d/rc" -i ;;
zsh)
cat >"$d/.zshenv" <<'TC_EOF'
"#,
    include_str!("../data/integration.zsh"),
    r#"TC_EOF
[ -n "${ZDOTDIR+x}" ] && export TC_ZDOTDIR="$ZDOTDIR"
ZDOTDIR="$d" exec "$s" -l -i ;;
fish)
cat >"$d/tc.fish" <<'TC_EOF'
"#,
    include_str!("../data/integration.fish"),
    r#"TC_EOF
exec "$s" -l -C "source '$d/tc.fish'" ;;
*)
rm -rf "$d"; unset TC_DIR; exec "$s" -l ;;
esac"#
);

/// Only text the server echoed counts as a command, so passwords never reach the command history.
#[derive(Default)]
pub struct LineTracker {
    line: Vec<char>,
    /// False once a key was pressed whose effect cannot be known (arrows, Tab, history search).
    known: bool,
    echo: String,
    echo_state: State,

}

impl LineTracker {
    pub fn new() -> Self {
        Self { known: true, ..Default::default() }
    }

    pub fn line(&self) -> Option<String> {
        (self.known && !self.line.is_empty() && self.was_echoed()).then(|| self.line.iter().collect())
    }

    pub fn typed(&mut self, data: &[u8]) -> Option<String> {
        let text = String::from_utf8_lossy(data);
        // A paste or an escape sequence arrives as one piece.
        if text.starts_with('\x1b') {
            self.known = false;
            return None;
        }
        let mut done = None;
        for c in text.chars() {
            match c {
                '\r' | '\n' => {
                    done = self.line().filter(|l| !l.trim().is_empty());
                    self.reset();
                }
                '\x03' | '\x04' | '\x15' => self.reset(),
                '\x7f' | '\x08' => {
                    self.line.pop();
                }
                '\x17' => {
                    while self.line.last().is_some_and(|c| c.is_whitespace()) {
                        self.line.pop();
                    }
                    while self.line.last().is_some_and(|c| !c.is_whitespace()) {
                        self.line.pop();
                    }
                }
                c if c.is_control() => self.known = false,
                c => self.line.push(c),
            }
        }
        done
    }

    pub fn set_line(&mut self, line: &str) {
        self.line = line.chars().collect();
    }

    pub fn output(&mut self, data: &[u8]) {
        if self.line.is_empty() {
            return;
        }
        for c in String::from_utf8_lossy(data).chars() {
            self.echo_state = match (self.echo_state, c) {
                (_, '\x1b') => State::Esc,
                (State::Esc, '[') => State::Osc,
                (State::Osc, '@'..='~') | (State::Esc, _) => State::Text,
                (State::Osc, _) => State::Osc,
                _ => {
                    if !c.is_control() {
                        self.echo.push(c);
                    }
                    State::Text
                }
            };
        }
        if self.echo.len() > 8192 {
            let cut = self.echo.ceil_char_boundary(self.echo.len() - 4096);
            self.echo.drain(..cut);
        }
    }

    fn was_echoed(&self) -> bool {
        // The last character can still be on its way.
        let sure = &self.line[..self.line.len().saturating_sub(1)];
        let mut echo = self.echo.chars();
        !self.echo.is_empty() && sure.iter().all(|c| echo.any(|e| e == *c))
    }

    fn reset(&mut self) {
        self.line.clear();
        self.echo.clear();
        self.echo_state = State::Text;
        self.known = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_and_notifications() {
        let mut t = ShellTracker::default();
        let e = t.feed(b"\x1b]7501;state=blocked:kind=permission:app=terraform:msg=QXBwbHk/\x1b\\\x1b]7501;state=working:progress=40\x07\x1b]7501;state=odd\x07\x1b]7501;?\x07");
        assert_eq!(e, [
            ShellEvent::Status { state: ProgramState::Blocked, app: "terraform".into(), message: "Apply?".into(), progress: None },
            ShellEvent::Status { state: ProgramState::Working, app: "".into(), message: "".into(), progress: Some(40) },
            ShellEvent::StatusQuery,
        ]);
        let e = t.feed(b"\x1b]9;done\x07\x1b]777;notify;Build;ok\x07\x1b]9;4;1;30\x07\x1b]9;4;0\x07\x1b]9;1;5\x07");
        assert_eq!(e, [
            ShellEvent::Notification { title: "".into(), body: "done".into() },
            ShellEvent::Notification { title: "Build".into(), body: "ok".into() },
            ShellEvent::Progress(Some(30)),
            ShellEvent::Progress(None),
        ]);
        assert!(is_password_prompt("x\r\n[sudo] password for me: ") && is_password_prompt("Enter passphrase for key 'a': "));
        assert!(!is_password_prompt("password: hunter2\r\n$ ") && !is_password_prompt("$ passwd"));
    }

    #[test]
    fn finds_messages_even_in_pieces() {
        let text = b"hi\x1b]0;my title\x07\x1b[31mred\x1b]7;file://box/home/j%C3%B6/a%20b\x1b\\\x1b]133;A\x07$ \x1b]133;B\x07\x1b]133;C;cmdline=ls; pwd\x07x\x1b]133;D;130\x07";
        let want = vec![
            ShellEvent::Title("my title".into()),
            ShellEvent::Directory("/home/jö/a b".into()),
            ShellEvent::PromptStart,
            ShellEvent::PromptEnd,
            ShellEvent::CommandStart(Some("ls; pwd".into())),
            ShellEvent::CommandEnd(Some(130)),
        ];
        assert_eq!(ShellTracker::default().feed(text), want);
        let mut t = ShellTracker::default();
        assert_eq!(text.iter().flat_map(|b| t.feed(&[*b])).collect::<Vec<_>>(), want);
    }

    #[test]
    fn typed_commands_but_not_passwords() {
        let mut t = LineTracker::new();
        let key = |t: &mut LineTracker, k: &str, echo: &str| {
            let r = t.typed(k.as_bytes());
            t.output(echo.as_bytes());
            r
        };
        for k in ["l", "s", " ", "x"] {
            assert_eq!(key(&mut t, k, k), None);
        }
        key(&mut t, "\x7f", "\x08\x1b[K");
        key(&mut t, "/", "/");
        assert_eq!(t.line().as_deref(), Some("ls /"));
        assert_eq!(key(&mut t, "\r", "\r\n").as_deref(), Some("ls /"));
        for k in "hunter2".chars() {
            key(&mut t, &k.to_string(), "");
        }
        assert_eq!(t.line(), None);
        assert_eq!(key(&mut t, "\r", "\r\n"), None);
        key(&mut t, "\x1b[A", "ls /");
        key(&mut t, "x", "x");
        assert_eq!(key(&mut t, "\r", "\r\n"), None);
        key(&mut t, "git status", "git status");
        assert_eq!(key(&mut t, "\r", "\r\n").as_deref(), Some("git status"));
    }
}
