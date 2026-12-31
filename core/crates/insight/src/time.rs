//! Results are unix seconds.

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
fn year_of(unix: f64) -> i64 {
    let mut y = 1970 + (unix / 31_556_952.0) as i64;
    while days(y + 1, 1, 1) as f64 * 86400.0 <= unix {
        y += 1;
    }
    while days(y, 1, 1) as f64 * 86400.0 > unix {
        y -= 1;
    }
    y
}
fn month(s: &str) -> Option<i64> {
    MONTHS.iter().position(|m| s.get(..3).is_some_and(|s| s.eq_ignore_ascii_case(m))).map(|i| i as i64 + 1)
}
fn number(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}
fn make(y: i64, m: i64, d: i64, clock: f64) -> Option<f64> {
    ((1970..2200).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days(y, m, d) as f64 * 86400.0 + clock)
}
/// `10:20:30`, perhaps with a fraction after a dot or comma. Returns the seconds and the length.
fn clock(s: &str) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    if b.len() < 8 || b[2] != b':' || b[5] != b':' {
        return None;
    }
    let (h, m, sec) = (number(s.get(0..2)?)?, number(s.get(3..5)?)?, number(s.get(6..8)?)?);
    if h > 23 || m > 59 || sec > 60 {
        return None;
    }
    let mut at = (h * 3600 + m * 60 + sec) as f64;
    let mut end = 8;
    if b.len() > 9 && matches!(b[8], b'.' | b',') && b[9].is_ascii_digit() {
        end = 9 + b[9..].iter().take_while(|c| c.is_ascii_digit()).count();
        at += format!("0.{}", &s[9..end]).parse::<f64>().unwrap_or(0.0);
    }
    Some((at, end))
}
/// `Z`, `+0200` or `+02:00`. Returns seconds east of UTC and the length.
pub fn offset(s: &str) -> Option<(i64, usize)> {
    let b = s.as_bytes();
    if b.first().is_some_and(|c| matches!(c, b'Z' | b'z')) {
        return Some((0, 1));
    }
    // PostgreSQL writes `2026-01-02 03:04:05.000 UTC`.
    if (s.starts_with("UTC") || s.starts_with("GMT")) && !b.get(3).is_some_and(u8::is_ascii_alphanumeric) {
        return Some((0, 3));
    }
    let sign = match b.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let h = number(s.get(1..3)?)?;
    let (m, len) = match s.get(3..6).filter(|m| m.starts_with(':')).and_then(|m| number(&m[1..])) {
        Some(m) => (m, 6),
        None => (number(s.get(3..5)?)?, 5),
    };
    (h <= 14 && m <= 59).then_some((sign * (h * 3600 + m * 60), len))
}

#[derive(Clone, Copy)]
pub struct Clock {
    pub now: f64,
    /// Seconds east of UTC on the server.
    pub offset: i64,
}
impl Clock {
    /// The time a line starts with and the bytes it takes; None if it starts with something else.
    pub fn leading(&self, line: &str) -> Option<(f64, usize)> {
        let open = usize::from(line.starts_with('['));
        let s = &line[open..];
        let (at, mut end) = self.iso(s).or_else(|| self.syslog(s)).or_else(|| self.common(s)).or_else(|| Self::unix(s))?;
        end += open;
        if open == 1 {
            // `[2026-01-02 03:04:05] message`; anything else in the bracket stays.
            if !line[end..].starts_with(']') {
                return None;
            }
            end += 1;
        }
        let rest = &line[end..];
        Some((at, line.len() - rest.trim_start_matches([' ', '\t']).len()))
    }
    pub fn iso(&self, s: &str) -> Option<(f64, usize)> {
        let b = s.as_bytes();
        if b.len() < 19 || !matches!(b[4], b'-' | b'/') || b[7] != b[4] || !matches!(b[10], b'T' | b' ' | b't') {
            return None;
        }
        let (at, len) = clock(s.get(11..)?)?;
        let mut end = 11 + len;
        let rest = &s[end..];
        let zone = offset(rest).or_else(|| offset(rest.strip_prefix(' ')?).map(|(o, l)| (o, l + 1)));
        let east = zone.map_or(self.offset, |(o, l)| {
            end += l;
            o
        });
        let day = make(number(s.get(0..4)?)?, number(s.get(5..7)?)?, number(s.get(8..10)?)?, at)?;
        Some((day - east as f64, end))
    }
    /// `Jan  2 03:04:05`: neither a year nor a time zone.
    fn syslog(&self, s: &str) -> Option<(f64, usize)> {
        let m = month(s.get(..4)?.strip_suffix(' ')?)?;
        let d = number(s.get(4..6)?.trim_start())?;
        let (at, len) = clock(s.get(6..)?.strip_prefix(' ')?)?;
        let year = year_of(self.now);
        let mut t = make(year, m, d, at)? - self.offset as f64;
        // Tomorrow's date is last year's.
        if t > self.now + 86400.0 {
            t = make(year - 1, m, d, at)? - self.offset as f64;
        }
        Some((t, 7 + len))
    }
    pub fn common(&self, s: &str) -> Option<(f64, usize)> {
        let b = s.as_bytes();
        if b.len() >= 20 && b[2] == b'/' && b[6] == b'/' {
            let (at, len) = clock(s.get(12..)?)?;
            let mut end = 12 + len;
            let east = s[end..].strip_prefix(' ').and_then(offset).map_or(self.offset, |(o, l)| {
                end += 1 + l;
                o
            });
            return Some((make(number(&s[7..11])?, month(s.get(3..6)?)?, number(&s[0..2])?, at)? - east as f64, end));
        }
        if b.len() >= 24 && b[3] == b' ' && b[7] == b' ' && b[10] == b' ' {
            let (at, len) = clock(s.get(11..)?)?;
            let end = 11 + len + 5;
            let day = make(number(s.get(end - 4..end)?)?, month(s.get(4..7)?)?, number(s.get(8..10)?.trim_start())?, at)?;
            return Some((day - self.offset as f64, end));
        }
        None
    }
    fn unix(s: &str) -> Option<(f64, usize)> {
        let word = s.split([' ', ']']).next()?;
        (word.len() > 11 && word.as_bytes()[10] == b'.' && number(&word[..10]).is_some()).then(|| Some((word.parse().ok()?, word.len())))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        let c = Clock { now: 1_798_000_000.0, offset: 7200 }; // 2026-12-23, in a zone two hours east
        fn cut<'a>(c: &Clock, s: &'a str) -> Option<(f64, &'a str)> {
            c.leading(s).map(|(t, n)| (t, &s[n..]))
        }
        let t = |s| cut(&c, s);
        assert_eq!(t("2026-01-02T03:04:05Z hello"), Some((1_767_323_045.0, "hello")));
        assert_eq!(t("2026-01-02T03:04:05.5+01:00 hello"), Some((1_767_319_445.5, "hello")));
        assert_eq!(t("2026/01/02 03:04:05 [error] x"), Some((1_767_315_845.0, "[error] x")));
        assert_eq!(t("[2026-01-02 03:04:05,250] x"), Some((1_767_315_845.25, "x")));
        assert_eq!(t("Jan  2 03:04:05 web sshd[1]: x"), Some((1_767_315_845.0, "web sshd[1]: x")));
        assert_eq!(t("Dec 31 23:59:59 x").unwrap().0, 1_767_225_599.0 - 7200.0, "last year");
        assert_eq!(t("[Fri Jan 02 03:04:05.000001 2026] [core:error] x").map(|t| t.0.round()), Some(1_767_315_845.0));
        assert_eq!(t("[02/Jan/2026:03:04:05 +0000] x"), Some((1_767_323_045.0, "x")));
        assert_eq!(t("1767323045.250000 web sshd[1]: x"), Some((1_767_323_045.25, "web sshd[1]: x")));
        for none in ["", "hello", "2026", "12345678901234567890", "[error] x", "May I help", "Füü 12 03:04:05", "2026-13-41T03:04:05Z"] {
            assert_eq!(t(none), None, "{none}");
        }
    }
}
