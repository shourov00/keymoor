use crate::time::Clock;
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warning,
    Info,
    Debug,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum LogStream {
    Out,
    Err,
}
/// One part of a line written as JSON or as `key=value` pairs.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LogField {
    /// Nested objects are joined with dots: `request.headers.Accept`.
    pub key: String,
    pub value: String,
    /// The value was text, not a number, a truth value or nothing.
    pub text: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct LogLine {
    /// Unix seconds, if the line says so.
    pub at: Option<f64>,
    pub level: LogLevel,
    pub program: Option<String>,
    pub text: String,
    /// Empty unless the line is JSON or `key=value` pairs.
    pub fields: Vec<LogField>,
    pub container: Option<String>,
    pub stream: Option<LogStream>,
}
const MOST_FIELDS: usize = 200;

pub struct LineReader {
    clock: Clock,
}
impl LineReader {
    pub fn new(now: f64, utc_offset: i32) -> Self {
        Self { clock: Clock { now, offset: utc_offset.into() } }
    }
    /// A line of [`crate::follow_log`] for containers: the container and the stream come first.
    pub fn read_tagged(&self, line: &str) -> LogLine {
        let mut parts = line.splitn(3, '\t');
        let (Some(name), Some(stream), Some(rest)) = (parts.next(), parts.next(), parts.next()) else { return self.read(line) };
        let mut l = self.parse(rest, true);
        l.container = Some(name.to_owned());
        l.stream = match stream {
            "1" => Some(LogStream::Out),
            "2" => Some(LogStream::Err),
            _ => None,
        };
        l
    }
    pub fn read(&self, line: &str) -> LogLine {
        self.parse(line, false)
    }
    /// What a container writes has no `program: ` in front, however much it looks so.
    fn parse(&self, line: &str, container: bool) -> LogLine {
        let plain = |at, level, program, text: &str, fields| LogLine { at, level, program, text: text.to_owned(), fields, container: None, stream: None };
        if line.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                if v.get("__REALTIME_TIMESTAMP").is_some() {
                    return self.journal(&v);
                }
                let (at, level) = self.json(&v);
                return plain(at, level, None, line, flatten(&v));
            }
        }
        let clean = without_colors(line);
        let line = clean.as_deref().unwrap_or(line);
        let (mut at, mut rest) = match self.clock.leading(line) {
            Some((t, n)) => (Some(t), &line[n..]),
            None => (None, line),
        };
        // Containers: the time was put in front of a line that may have its own, or be JSON.
        if at.is_some() && rest.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<Value>(rest) {
                return plain(at, self.json(&v).1, None, rest, flatten(&v));
            }
        }
        if let Some((_, n)) = at.and_then(|_| self.clock.leading(rest)) {
            rest = &rest[n..];
        }
        let access = access(rest);
        if at.is_none() {
            at = access.and_then(|(open, _)| self.clock.common(&rest[open + 1..])).map(|t| t.0);
        }
        if let Some((_, status)) = access {
            let level = if status >= 500 { LogLevel::Error } else if status >= 400 { LogLevel::Warning } else { LogLevel::Info };
            return plain(at, level, None, rest, vec![]);
        }
        let (program, text) = if at.is_some() && !container { syslog(rest) } else { (None, rest) };
        let fields = logfmt(text);
        let level = fields.iter().find(|f| matches!(f.key.as_str(), "level" | "lvl" | "severity")).map_or_else(|| level_of(text), |f| level_of(&f.value));
        plain(at, level, program, text, fields)
    }

    fn journal(&self, v: &Value) -> LogLine {
        let get = |k: &str| v.get(k).and_then(Value::as_str);
        let text = match &v["MESSAGE"] {
            Value::String(s) => s.clone(),
            // Not text: given as a list of bytes.
            Value::Array(a) => String::from_utf8_lossy(&a.iter().map(|b| b.as_u64().unwrap_or(63) as u8).collect::<Vec<_>>()).into_owned(),
            _ => String::new(),
        };
        let text = without_colors(&text).unwrap_or(text);
        let level = match get("PRIORITY").and_then(|p| p.parse::<u8>().ok()) {
            Some(0..=3) => LogLevel::Error,
            Some(4) => LogLevel::Warning,
            Some(7) => LogLevel::Debug,
            // Most services write everything with the same priority.
            _ => level_of(&text),
        };
        LogLine {
            at: get("__REALTIME_TIMESTAMP").and_then(|t| t.parse::<f64>().ok()).map(|t| t / 1e6),
            level,
            program: get("SYSLOG_IDENTIFIER").or_else(|| get("_COMM")).map(Into::into),
            fields: logfmt(&text),
            text,
            container: None,
            stream: None,
        }
    }
    fn json(&self, v: &Value) -> (Option<f64>, LogLevel) {
        let at = ["time", "ts", "timestamp", "@timestamp", "t", "date"].iter().find_map(|k| v.get(k)).and_then(|t| match t {
            Value::Number(n) => n.as_f64().map(|n| if n > 1e11 { n / 1000.0 } else { n }).filter(|n| *n > 1e8),
            Value::String(s) => self.clock.leading(s).map(|t| t.0),
            _ => None,
        });
        let level = match ["level", "severity", "lvl", "log.level", "levelname"].iter().find_map(|k| v.get(k)) {
            Some(Value::String(s)) => level_of(s),
            // As pino writes it.
            Some(Value::Number(n)) => match n.as_u64().unwrap_or(30) {
                50.. => LogLevel::Error,
                40.. => LogLevel::Warning,
                0..=20 => LogLevel::Debug,
                _ => LogLevel::Info,
            },
            _ => match v.get("status").and_then(Value::as_u64) {
                Some(500..=599) => LogLevel::Error,
                Some(400..=499) => LogLevel::Warning,
                _ => LogLevel::Info,
            },
        };
        (at, level)
    }
}

/// Every value of a JSON object, nested ones with their path. Lists of plain values stay as JSON.
fn flatten(v: &Value) -> Vec<LogField> {
    fn walk(v: &Value, key: &str, out: &mut Vec<LogField>) {
        if out.len() >= MOST_FIELDS {
            return;
        }
        let field = |value: String, text| LogField { key: key.to_owned(), value, text };
        match v {
            Value::Object(o) if !o.is_empty() => {
                for (k, v) in o {
                    walk(v, &if key.is_empty() { k.clone() } else { format!("{key}.{k}") }, out);
                }
            }
            Value::String(s) => out.push(field(s.clone(), true)),
            Value::Array(_) | Value::Object(_) => out.push(field(v.to_string(), false)),
            other => out.push(field(other.to_string(), false)),
        }
    }
    let mut out = vec![];
    if v.is_object() {
        walk(v, "", &mut out);
    }
    // The parser sorts keys by name; the ones people look for first come first again.
    const FIRST: [&str; 12] = ["level", "severity", "lvl", "time", "ts", "timestamp", "@timestamp", "logger", "caller", "msg", "message", "error"];
    out.sort_by_key(|f| FIRST.iter().position(|k| *k == f.key).unwrap_or(FIRST.len()));
    out
}
/// `level=info msg="it works" took=3ms`. Nothing unless the whole line is made of such pairs.
fn logfmt(s: &str) -> Vec<LogField> {
    let mut out = vec![];
    let mut rest = s.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { return vec![] };
        let key = &rest[..eq];
        if key.is_empty() || key.len() > 64 || !key.chars().all(|c| c.is_ascii_alphanumeric() || "_.-@/".contains(c)) {
            return vec![];
        }
        let after = &rest[eq + 1..];
        let (value, text, used) = if let Some(quoted) = after.strip_prefix('"') {
            let mut value = String::new();
            let mut chars = quoted.char_indices();
            let mut end = None;
            while let Some((i, c)) = chars.next() {
                match c {
                    '\\' => value.extend(chars.next().map(|(_, c)| c)),
                    '"' => {
                        end = Some(i);
                        break;
                    }
                    c => value.push(c),
                }
            }
            let Some(end) = end else { return vec![] };
            (value, true, end + 2)
        } else {
            let end = after.find(' ').unwrap_or(after.len());
            (after[..end].to_owned(), false, end)
        };
        out.push(LogField { key: key.to_owned(), value, text });
        if out.len() > MOST_FIELDS {
            return vec![];
        }
        rest = after[used..].trim_start();
    }
    if out.len() < 2 {
        return vec![];
    }
    out
}

/// `web sshd[123]: message` without the host name, which is the same everywhere.
fn syslog(s: &str) -> (Option<String>, &str) {
    let whole = (None, s);
    let Some((_host, rest)) = s.split_once(' ') else { return whole };
    let Some((who, text)) = rest.split_once(": ").or_else(|| rest.strip_suffix(':').map(|w| (w, ""))) else { return whole };
    let name = who.split('[').next().unwrap_or_default();
    let fine = !name.is_empty() && name.len() <= 48 && !who.contains(' ') && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_./()@".contains(c));
    if fine { (Some(name.to_owned()), text) } else { whole }
}
fn access(s: &str) -> Option<(usize, u16)> {
    let open = s.find('[').filter(|i| *i < 200)?;
    let close = open + s[open..].find("] \"")?;
    let after = &s[close + 3..];
    let mut end = 0;
    let mut escaped = false;
    for (i, c) in after.char_indices() {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => {
                end = i;
                break;
            }
            _ => escaped = false,
        }
    }
    let status = after.get(end + 1..)?.trim_start().get(..3)?.parse().ok()?;
    (100..600).contains(&status).then_some((open, status))
}
fn level_of(text: &str) -> LogLevel {
    let head = text.char_indices().nth(240).map_or(text, |(i, _)| &text[..i]);
    let mut level = LogLevel::Info;
    for w in head.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| (3..=10).contains(&w.len())) {
        let is = |all: &[&str]| all.iter().any(|a| a.eq_ignore_ascii_case(w));
        if is(&["error", "err", "fatal", "crit", "critical", "alert", "emerg", "emergency", "panic", "exception", "traceback", "segfault"]) {
            return LogLevel::Error;
        }
        if is(&["warn", "warning", "failed", "failure", "denied", "refused", "invalid", "timeout"]) {
            level = LogLevel::Warning;
        }
        if level == LogLevel::Info && is(&["debug", "trace"]) {
            level = LogLevel::Debug;
        }
    }
    level
}
fn without_colors(s: &str) -> Option<String> {
    if !s.contains(|c: char| c.is_control() && c != '\t') {
        return None;
    }
    let mut out = String::with_capacity(s.len());
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        if x == '\u{1b}' {
            if c.next_if_eq(&'[').is_some() {
                while c.next().is_some_and(|x| !('@'..='~').contains(&x)) {}
            }
        } else if x == '\t' || !x.is_control() {
            out.push(x);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lines_of_all_kinds() {
        let r = LineReader::new(1_798_000_000.0, 0);
        let t = |line: &str| {
            let l = r.read(line);
            (l.at.map(|a| a as i64), l.level, l.program.unwrap_or_default(), l.text)
        };
        use LogLevel::*;
        let at = Some(1_767_323_045);
        let row = |at, level, who: &str, text: &str| (at, level, who.to_owned(), text.to_owned());
        assert_eq!(t("Jan  2 03:04:05 web sshd[12]: Failed password for root"), row(at, Warning, "sshd", "Failed password for root"));
        assert_eq!(t("2026-01-02T03:04:05+00:00 web kernel: all fine"), row(at, Info, "kernel", "all fine"));
        assert_eq!(t("2026/01/02 03:04:05 [error] 7#7: *1 open() failed"), row(at, Error, "", "[error] 7#7: *1 open() failed"));
        let access = "1.2.3.4 - - [02/Jan/2026:03:04:05 +0000] \"GET /a\\\"b HTTP/1.1\" 502 10 \"-\" \"Mozilla error\"";
        assert_eq!(t(access), row(at, Error, "", access));
        assert_eq!(t(&access.replace(" 502 ", " 200 ")).1, Info, "only the status counts");
        assert_eq!(t("\u{1b}[31mERROR\u{1b}[0m broke"), row(None, Error, "", "ERROR broke"));
        assert_eq!(t("{\"level\":40,\"time\":1767323045000,\"msg\":\"x\"}").0, at);
        assert_eq!(t("{\"level\":40,\"time\":1767323045000,\"msg\":\"x\"}").1, Warning);
        assert_eq!(t("2026-01-02T03:04:05.123456789Z 2026-01-02 03:04:04.9 DEBUG started"), row(at, Debug, "", "DEBUG started"));
        assert_eq!(t("2026-01-02T03:04:05Z {\"severity\":\"ERROR\"}"), row(at, Error, "", "{\"severity\":\"ERROR\"}"));
        let journal = r#"{"__REALTIME_TIMESTAMP":"1767323045000000","PRIORITY":"3","SYSLOG_IDENTIFIER":"app","MESSAGE":"hi"}"#;
        assert_eq!(t(journal), row(at, Error, "app", "hi"));
        assert_eq!(t(r#"{"__REALTIME_TIMESTAMP":"1767323045000000","PRIORITY":"6","_COMM":"app","MESSAGE":[104,105,255]}"#), row(at, Info, "app", "hi\u{fffd}"));
        assert_eq!(t("just text"), row(None, Info, "", "just text"));
        assert_eq!(t(""), row(None, Info, "", ""));
        assert_eq!(t("{broken"), row(None, Info, "", "{broken"));
    }

    #[test]
    fn splits_json_and_pairs_into_fields() {
        let r = LineReader::new(1_798_000_000.0, 0);
        fn pairs(l: &LogLine) -> Vec<(&str, &str, bool)> {
            l.fields.iter().map(|f| (f.key.as_str(), f.value.as_str(), f.text)).collect()
        }
        let l = r.read(r#"{"level":"warn","msg":"aborting","request":{"headers":{"Accept":["text/event-stream"]},"port":443},"ok":true}"#);
        assert_eq!(l.level, LogLevel::Warning);
        assert_eq!(pairs(&l), [("level", "warn", true), ("msg", "aborting", true), ("ok", "true", false), ("request.headers.Accept", "[\"text/event-stream\"]", false), ("request.port", "443", false)]);
        let l = r.read(r#"level=error msg="it \"broke\" here" took=3ms"#);
        assert_eq!((l.level, pairs(&l)), (LogLevel::Error, vec![("level", "error", false), ("msg", "it \"broke\" here", true), ("took", "3ms", false)]));
        assert!(r.read("a=1 and then words").fields.is_empty(), "only lines made of pairs");
        assert!(r.read("x=1").fields.is_empty());
        assert!(r.read(r#"a="open"#).fields.is_empty());
        let l = r.read_tagged("web\t2\t2026-01-02T03:04:05Z {\"level\":\"error\",\"m\":1}");
        assert_eq!((l.container.as_deref(), l.stream, l.level, l.at.map(|a| a as i64)), (Some("web"), Some(LogStream::Err), LogLevel::Error, Some(1_767_323_045)));
        assert_eq!(r.read_tagged("no tabs here").container, None);
        let l = r.read_tagged("db\t1\t2026-01-02T03:04:05.1Z 2026-01-02 03:04:05.100 UTC [61] LOG:  checkpoint complete");
        assert_eq!(l.text, "[61] LOG:  checkpoint complete");
    }
}
