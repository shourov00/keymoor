use regex::Regex;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct HighlightRule {
    pub name: String,
    pub pattern: String,
    /// `#RRGGBB`, or an ANSI colour number of the current theme such as `1`.
    pub color: String,
    pub ignore_case: bool,
    pub enabled: bool,
}

/// Columns are counted in characters.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ffi", uniffi(name = "HighlightSpan"))]
pub struct Span {
    pub start: u32,
    pub length: u32,
    pub color: String,
}

/// Colours words in terminal lines. Rules earlier in the list win where they overlap.
#[derive(Default)]
pub struct Highlighter {
    rules: Vec<(Regex, String)>,
}

impl Highlighter {
    /// Rules with an invalid pattern are left out and named in the second value.
    pub fn new(rules: &[HighlightRule]) -> (Self, Vec<String>) {
        let (mut ok, mut bad) = (vec![], vec![]);
        for r in rules.iter().filter(|r| r.enabled && !r.pattern.is_empty()) {
            // The `regex` crate runs in linear time, so no pattern can freeze the terminal.
            match regex::RegexBuilder::new(&r.pattern).case_insensitive(r.ignore_case).size_limit(1 << 20).build() {
                Ok(x) => ok.push((x, r.color.clone())),
                Err(_) => bad.push(r.name.clone()),
            }
        }
        (Self { rules: ok }, bad)
    }

    pub fn line(&self, text: &str) -> Vec<Span> {
        let mut taken: Vec<(usize, usize, &str)> = vec![];
        for (re, color) in &self.rules {
            for m in re.find_iter(text).filter(|m| !m.is_empty()) {
                if taken.iter().all(|(a, b, _)| m.end() <= *a || m.start() >= *b) {
                    taken.push((m.start(), m.end(), color));
                }
            }
        }
        taken.sort_unstable();
        let (mut at, mut column) = (0, 0u32);
        let mut out = vec![];
        for (a, b, color) in taken {
            column += text[at..a].chars().count() as u32;
            let length = text[a..b].chars().count() as u32;
            out.push(Span { start: column, length, color: color.to_owned() });
            column += length;
            at = b;
        }
        out
    }
}

/// Puts the colours into the output on its way to the screen. Only whole lines of plain text are
/// touched: what a program coloured or positioned itself stays as it is.
pub struct Painter {
    state: State,
    params: Vec<u8>,
    alternate: bool,
    styled: bool,
    line_empty: bool,
    window: (web_time::Instant, usize),
}
#[derive(Clone, Copy, PartialEq)]
enum State {
    Text,
    Escape,
    Csi,
    String,
    StringEscape,
}
/// Nobody reads faster than this, so floods pass through uncoloured.
const PAINTED_PER_SECOND: usize = 2 << 20;

impl Default for Painter {
    fn default() -> Self {
        Self { state: State::Text, params: vec![], alternate: false, styled: false, line_empty: true, window: (web_time::Instant::now(), 0) }
    }
}
impl Painter {
    /// Returns `None` if nothing changes.
    pub fn paint(&mut self, h: &Highlighter, data: &[u8]) -> Option<Vec<u8>> {
        let now = web_time::Instant::now();
        if now.duration_since(self.window.0).as_secs() >= 1 {
            self.window = (now, 0);
        }
        self.window.1 += data.len();
        let active = !h.rules.is_empty() && self.window.1 < PAINTED_PER_SECOND;
        let mut out = vec![];
        let mut copied = 0;
        let mut start = (self.state == State::Text && self.line_empty && !self.styled).then_some(0);
        for (i, &b) in data.iter().enumerate() {
            match self.state {
                State::Text => match b {
                    b'\n' => {
                        if let Some(s) = start.filter(|_| active && !self.alternate) {
                            let line = data[s..i].strip_suffix(b"\r").unwrap_or(&data[s..i]);
                            if let Some(text) = std::str::from_utf8(line).ok().filter(|t| !t.is_empty() && t.len() < 4000) {
                                let spans = h.line(text);
                                if !spans.is_empty() {
                                    out.extend_from_slice(&data[copied..s]);
                                    colour(&mut out, text, &spans);
                                    copied = s + line.len();
                                }
                            }
                        }
                        self.line_empty = true;
                        start = (!self.styled).then_some(i + 1);
                    }
                    0x1b => self.state = State::Escape,
                    b'\r' if data.get(i + 1).is_none_or(|n| *n == b'\n') => {}
                    b'\t' => self.line_empty = false,
                    0..0x20 | 0x7f => (start, self.line_empty) = (None, false),
                    _ => self.line_empty = false,
                },
                State::Escape => {
                    self.params.clear();
                    self.state = match b {
                        b'[' => State::Csi,
                        b']' | b'P' | b'_' | b'^' | b'X' => State::String,
                        _ => State::Text,
                    };
                    if self.state == State::Text {
                        (start, self.line_empty) = (None, false);
                    }
                }
                State::Csi => {
                    if !(0x40..0x7f).contains(&b) {
                        if self.params.len() < 64 {
                            self.params.push(b);
                        }
                        continue;
                    }
                    self.state = State::Text;
                    match b {
                        b'm' => {
                            self.styled = !matches!(&*self.params, b"" | b"0" | b"00");
                            // A colour in the middle of a line belongs to the program.
                            start = (self.line_empty && !self.styled).then_some(i + 1);
                        }
                        b'h' | b'l' if self.params.starts_with(b"?") => {
                            if self.params[1..].split(|b| *b == b';').any(|p| matches!(p, b"47" | b"1047" | b"1049")) {
                                self.alternate = b == b'h';
                            }
                            start = self.line_empty.then_some(i + 1).filter(|_| !self.styled);
                        }
                        _ => (start, self.line_empty) = (None, false),
                    }
                }
                State::String | State::StringEscape => {
                    let done = b == 0x07 || (self.state == State::StringEscape && b == b'\\');
                    self.state = if done { State::Text } else if b == 0x1b { State::StringEscape } else { State::String };
                    if done {
                        start = (self.line_empty && !self.styled).then_some(i + 1);
                    }
                }
            }
            if self.state != State::Text {
                start = None;
            }
        }
        if copied == 0 && out.is_empty() {
            return None;
        }
        out.extend_from_slice(&data[copied..]);
        Some(out)
    }
}
fn colour(out: &mut Vec<u8>, text: &str, spans: &[Span]) {
    let at = |column: u32| text.char_indices().nth(column as usize).map_or(text.len(), |(i, _)| i);
    let mut done = 0;
    for s in spans {
        let (a, b) = (at(s.start), at(s.start + s.length));
        out.extend_from_slice(&text.as_bytes()[done..a]);
        done = b;
        let hex = s.color.strip_prefix('#').filter(|c| c.len() == 6).and_then(|c| u32::from_str_radix(c, 16).ok());
        let code = match (hex, s.color.parse::<u8>()) {
            (Some(c), _) => format!("38;2;{};{};{}", c >> 16, c >> 8 & 255, c & 255),
            (_, Ok(n @ 0..8)) => format!("{}", 30 + n),
            (_, Ok(n @ 8..16)) => format!("{}", 82 + n),
            _ => "39".into(),
        };
        out.extend_from_slice(format!("\x1b[{code}m{}\x1b[39m", &text[a..b]).as_bytes());
    }
    out.extend_from_slice(&text.as_bytes()[done..]);
}

pub fn default_rules() -> Vec<HighlightRule> {
    let rule = |name: &str, pattern: &str, color: &str| HighlightRule {
        name: name.into(),
        pattern: pattern.into(),
        color: color.into(),
        ignore_case: true,
        enabled: true,
    };
    vec![
        rule("Links", r#"\bhttps?://[^\s<>"')\]]+"#, "4"),
        rule("Errors", r"\b(error|errors|failed|failure|fatal|critical|denied|refused|panic|exception|segfault)\b", "1"),
        rule("Warnings", r"\b(warn|warning|warnings|deprecated|timeout|timed out|retrying)\b", "3"),
        rule("Success", r"\b(ok|success|successful|succeeded|passed|done|active|running|enabled|listening)\b", "2"),
        rule("IP addresses", r"\b(?:25[0-5]|2[0-4]\d|1?\d?\d)(?:\.(?:25[0-5]|2[0-4]\d|1?\d?\d)){3}(?::\d{1,5}|/\d{1,2})?\b", "5"),
        rule("MAC addresses", r"\b[0-9a-f]{2}(?::[0-9a-f]{2}){5}\b", "6"),
        rule("Dates and times", r"\b\d{4}-\d{2}-\d{2}(?:[T ]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?Z?)?\b", "6"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_rules_and_columns() {
        let (h, bad) = Highlighter::new(&default_rules());
        assert!(bad.is_empty());
        let s = |start, length, color: &str| Span { start, length, color: color.into() };
        assert_eq!(h.line("é Error: 10.0.0.1:22 refused"), [s(2, 5, "1"), s(9, 11, "5"), s(21, 7, "1")]);
        assert_eq!(h.line("see https://x.io/error now"), [s(4, 18, "4")]);
        assert!(h.line("999.1.1.1 terrors").is_empty());
        let broken = HighlightRule { name: "x".into(), pattern: "(".into(), color: "1".into(), ignore_case: false, enabled: true };
        assert_eq!(Highlighter::new(&[broken]).1, ["x"]);
    }

    #[test]
    fn painter_only_touches_plain_lines() {
        let (h, _) = Highlighter::new(&default_rules());
        let mut p = Painter::default();
        let mut paint = |s: &str| p.paint(&h, s.as_bytes()).map(|v| String::from_utf8(v).unwrap());
        assert_eq!(paint("$ er"), None);
        assert_eq!(paint("ror\r\nan error\r\nfine\r\n").unwrap(), "ror\r\nan \x1b[31merror\x1b[39m\r\nfine\r\n");
        assert_eq!(paint("error at the start\r\n").unwrap(), "\x1b[31merror\x1b[39m at the start\r\n");
        // Marks of the shell do not matter, colours of a program do.
        assert_eq!(paint("\x1b]133;C\x07error\r\n").unwrap(), "\x1b]133;C\x07\x1b[31merror\x1b[39m\r\n");
        assert_eq!(paint("\x1b[1;32merror\x1b[0m\r\n"), None);
        assert_eq!(paint("some \x1b[1merror\x1b[0m error\r\n"), None);
        assert_eq!(paint("\x1b[35merror\r\nerror\r\n\x1b[0m"), None);
        assert_eq!(paint("\r\n\x1b[?1049herror\r\nerror\r\n"), None);
        assert_eq!(paint("\x1b[?1049l\r\nerror\r\n").unwrap(), "\x1b[?1049l\r\n\x1b[31merror\x1b[39m\r\n");
        assert_eq!(paint("\x1b[3"), None);
        assert_eq!(paint("1m\r\nerror\r\n"), None);
        assert_eq!(paint("\x1b[m\r\nerr"), None);
        assert_eq!(paint("or\r\nerror\r\n").unwrap(), "or\r\n\x1b[31merror\x1b[39m\r\n");
    }
}
