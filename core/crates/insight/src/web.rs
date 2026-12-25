use crate::time::Clock;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Count {
    pub name: String,
    pub count: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct WebBucket {
    pub at: f64,
    /// By the first digit of the status: below 400, 4xx and 5xx.
    pub fine: u64,
    pub client_errors: u64,
    pub server_errors: u64,
    pub bytes: u64,
    /// Seconds within which 95 of 100 requests were answered.
    pub slow: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct PageUse {
    pub path: String,
    pub count: u64,
    pub errors: u64,
    pub bytes: u64,
    /// Seconds.
    pub typical: Option<f64>,
    pub slow: Option<f64>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct WebReport {
    pub from: f64,
    pub to: f64,
    /// Seconds per bucket.
    pub step: f64,
    /// Older requests were left out because the log is too large.
    pub cut_off: bool,
    pub lines: u64,
    pub strange: u64,
    pub requests: u64,
    pub visitors: u64,
    pub bytes: u64,
    pub client_errors: u64,
    pub server_errors: u64,
    pub robots: u64,
    pub timed: bool,
    pub typical: Option<f64>,
    pub slow: Option<f64>,
    pub buckets: Vec<WebBucket>,
    pub pages: Vec<PageUse>,
    pub slowest: Vec<PageUse>,
    pub broken: Vec<PageUse>,
    pub missing: Vec<Count>,
    pub addresses: Vec<Count>,
    pub statuses: Vec<Count>,
    pub browsers: Vec<Count>,
    pub referrers: Vec<Count>,
    pub hosts: Vec<Count>,
}

#[derive(Debug, Default, PartialEq)]
struct Request {
    at: Option<f64>,
    host: Option<String>,
    address: String,
    path: String,
    status: u16,
    bytes: u64,
    referrer: String,
    agent: String,
    seconds: Option<f64>,
}

fn is_address(s: &str) -> bool {
    s.parse::<IpAddr>().is_ok()
}
fn is_inside(s: &str) -> bool {
    match s.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => a.is_private() || a.is_loopback() || a.is_link_local(),
        Ok(IpAddr::V6(a)) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}
fn parts(mut s: &str) -> Vec<(bool, String)> {
    let mut out = vec![];
    loop {
        s = s.trim_start();
        if s.is_empty() || out.len() > 40 {
            return out;
        }
        if let Some(r) = s.strip_prefix('"') {
            let mut text = String::new();
            let mut c = r.char_indices();
            let mut end = r.len();
            while let Some((i, x)) = c.next() {
                match x {
                    '"' => {
                        end = i + 1;
                        break;
                    }
                    '\\' => match c.next() {
                        Some((_, q @ ('"' | '\\'))) => text.push(q),
                        Some((_, q)) => text.extend(['\\', q]),
                        None => {}
                    },
                    x => text.push(x),
                }
            }
            out.push((true, text));
            s = &r[end..];
        } else {
            let end = s.find(' ').unwrap_or(s.len());
            out.push((false, s[..end].to_owned()));
            s = &s[end..];
        }
    }
}
fn seconds(word: &str) -> Option<f64> {
    let (key, v) = word.split_once(['=', ':']).unwrap_or(("", word));
    let v = v.trim_matches('"');
    let known = matches!(key, "" | "rt" | "request_time" | "time" | "duration" | "took" | "total" | "D");
    if !known {
        return None;
    }
    let (n, unit) = if let Some(n) = v.strip_suffix("ms") {
        (n, 1e-3)
    } else if let Some(n) = v.strip_suffix("us").or_else(|| v.strip_suffix("µs")) {
        (n, 1e-6)
    } else if let Some(n) = v.strip_suffix('s') {
        (n, 1.0)
    } else if v.contains('.') || !key.is_empty() {
        (v, if key == "D" { 1e-6 } else { 1.0 })
    } else {
        return None;
    };
    n.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0 && n.to_string().len() < 24).map(|n| n * unit)
}
fn path_of(uri: &str) -> String {
    let uri = uri.split(['?', '#']).next().unwrap_or_default();
    // Asked through a proxy: `http://host/path`.
    let uri = uri.split_once("://").map_or(uri, |(_, r)| r.find('/').map_or("/", |i| &r[i..]));
    uri.chars().take(200).collect()
}

fn common(line: &str, clock: &Clock) -> Option<Request> {
    let open = line.find('[')?;
    let (at, len) = clock.common(&line[open + 1..])?;
    let front: Vec<&str> = line[..open].split_whitespace().collect();
    let mut r = Request { at: Some(at), ..Default::default() };
    // `host:80 1.2.3.4 - -`, where the first is the site.
    let mut first = *front.first()?;
    if let Some(second) = front.get(1).filter(|s| !is_address(first) && is_address(s)) {
        r.host = Some(first.rsplit_once(':').filter(|h| h.1.bytes().all(|b| b.is_ascii_digit())).map_or(first, |h| h.0).to_owned());
        first = second;
    }
    r.address = first.to_owned();
    let rest = &line[open + 1 + len..];
    let all = parts(rest.strip_prefix(']')?);
    let [(true, asked), (false, status), (false, bytes), more @ ..] = &all[..] else { return None };
    r.status = status.parse().ok().filter(|s| (100..600).contains(s))?;
    r.bytes = bytes.parse().unwrap_or(0);
    let mut asked = asked.split(' ');
    let method = asked.next().unwrap_or_default();
    r.path = match asked.next() {
        Some(uri) if method.bytes().all(|b| b.is_ascii_uppercase()) => path_of(uri),
        _ => "(not a web request)".into(),
    };
    let mut quoted = more.iter().filter(|p| p.0).map(|p| p.1.as_str());
    r.referrer = quoted.next().unwrap_or("-").to_owned();
    r.agent = quoted.next().unwrap_or("-").to_owned();
    if is_inside(&r.address) {
        // Behind a proxy the real address is often written at the end.
        if let Some(a) = quoted.filter_map(|q| q.split(',').next()).map(str::trim).find(|q| is_address(q)) {
            r.address = a.to_owned();
        }
    }
    let last = more.iter().rposition(|p| p.0 && !p.1.contains('=')).map_or(0, |i| i + 1);
    let words: Vec<&str> = more[last..].iter().map(|p| p.1.as_str()).collect();
    r.seconds = words.iter().find_map(|w| seconds(w)).or_else(|| match words[..] {
        // Apache's %D: millionths.
        [w] => w.parse::<u64>().ok().map(|n| n as f64 / 1e6),
        _ => None,
    });
    Some(r)
}
fn json(line: &str, clock: &Clock) -> Option<Request> {
    let v: Value = serde_json::from_str(line).ok()?;
    let inner = v.get("request").filter(|r| r.is_object()).unwrap_or(&v);
    let find = |names: &[&str]| names.iter().find_map(|n| inner.get(n).or_else(|| v.get(n))).filter(|v| !v.is_null()).cloned();
    let text = |names: &[&str]| find(names).map(|v| v.as_str().map_or_else(|| v.to_string(), Into::into));
    let number = |names: &[&str]| find(names).and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
    let status = number(&["status", "status_code", "DownstreamStatus"]).map(|s| s as u16).filter(|s| (100..600).contains(s))?;
    let uri = text(&["uri", "request_uri", "path", "url", "RequestPath"]).or_else(|| text(&["request"])?.split(' ').nth(1).map(Into::into))?;
    let at = find(&["ts", "time", "timestamp", "@timestamp", "time_iso8601", "time_local", "msec", "StartUTC"]).and_then(|t| match t {
        Value::Number(n) => n.as_f64().map(|n| if n > 1e11 { n / 1000.0 } else { n }),
        Value::String(s) => clock.leading(&s).map(|t| t.0).or_else(|| s.parse().ok()),
        _ => None,
    });
    let header = |name: &str| inner.get("headers").and_then(|h| h.get(name)).map(|h| h.get(0).unwrap_or(h)).and_then(Value::as_str).map(Into::into);
    // Traefik writes billionths.
    let seconds = number(&["request_time", "duration", "elapsed", "response_time"]).or_else(|| Some(number(&["Duration"])? / 1e9));
    Some(Request {
        at,
        host: text(&["host", "http_host", "RequestHost"]),
        address: text(&["client_ip", "remote_ip", "remote_addr", "ClientHost", "ip"]).unwrap_or("-".into()),
        path: path_of(&uri),
        status,
        bytes: number(&["size", "body_bytes_sent", "bytes_sent", "bytes", "DownstreamContentSize"]).unwrap_or(0.0) as u64,
        referrer: text(&["http_referer", "referer", "referrer", "request_Referer"]).or_else(|| header("Referer")).unwrap_or("-".into()),
        agent: text(&["http_user_agent", "user_agent", "request_User-Agent"]).or_else(|| header("User-Agent")).unwrap_or("-".into()),
        seconds,
    })
}

/// A name for the program, and whether nobody sits in front of it.
fn agent(a: &str) -> (&'static str, bool) {
    const ROBOTS: [(&str, &str); 24] = [
        ("googlebot", "Googlebot"), ("bingbot", "Bingbot"), ("gptbot", "GPTBot"), ("claudebot", "ClaudeBot"), ("ahrefsbot", "AhrefsBot"), ("semrushbot", "SemrushBot"),
        ("yandex", "Yandex"), ("baiduspider", "Baidu"), ("applebot", "Applebot"), ("facebookexternalhit", "Facebook"), ("uptime", "Uptime checks"), ("pingdom", "Uptime checks"),
        ("curl/", "curl"), ("wget", "Wget"), ("python", "Python"), ("go-http-client", "Go"), ("okhttp", "OkHttp"), ("java/", "Java"), ("node", "Node.js"), ("axios", "Node.js"),
        ("headless", "Automated browser"), ("zgrab", "Scanners"), ("masscan", "Scanners"), ("nmap", "Scanners"),
    ];
    if a.is_empty() || a == "-" {
        return ("Not given", true);
    }
    let low = a.to_ascii_lowercase();
    if let Some((_, name)) = ROBOTS.iter().find(|r| low.contains(r.0)) {
        return (name, true);
    }
    if ["bot", "crawl", "spider", "slurp", "scan", "monitor", "http://", "https://"].iter().any(|r| low.contains(r)) {
        return ("Other robots", true);
    }
    // The order matters: most claim to be several.
    for (part, name) in [("edg", "Edge"), ("opr/", "Opera"), ("firefox", "Firefox"), ("fxios", "Firefox"), ("samsungbrowser", "Samsung Internet"), ("chrome", "Chrome"), ("crios", "Chrome"), ("safari", "Safari"), ("trident", "Internet Explorer"), ("msie", "Internet Explorer")] {
        if low.contains(part) {
            return (name, false);
        }
    }
    ("Others", false)
}

/// Enough of the values to know the middle and the slow end, however many there are.
#[derive(Default)]
struct Times {
    seen: u64,
    kept: Vec<f32>,
}
impl Times {
    fn add(&mut self, t: f64, limit: usize, chance: &mut u64) {
        self.seen += 1;
        if self.kept.len() < limit {
            self.kept.push(t as f32);
            return;
        }
        *chance ^= *chance << 13;
        *chance ^= *chance >> 7;
        *chance ^= *chance << 17;
        let at = (*chance % self.seen) as usize;
        if at < limit {
            self.kept[at] = t as f32;
        }
    }
    fn at(&mut self, share: f64) -> Option<f64> {
        self.kept.sort_by(f32::total_cmp);
        // As it was written, not as the nearest number with fewer digits.
        let v = *self.kept.get(((self.kept.len() as f64 * share).ceil() as usize).max(1) - 1)?;
        v.to_string().parse().ok()
    }
}
#[derive(Default)]
struct Page {
    count: u64,
    errors: u64,
    bytes: u64,
    times: Times,
}
#[derive(Default)]
struct Minute {
    fine: u64,
    client: u64,
    server: u64,
    bytes: u64,
    times: Times,
}

/// Different names that are kept; the rest is counted together.
const MOST: usize = 50_000;
const SHOWN: usize = 50;
pub(crate) const REST: &str = "(all others)";

pub struct WebReader {
    clock: Clock,
    since: Option<f64>,
    report: WebReport,
    minutes: HashMap<i64, Minute>,
    pages: HashMap<String, Page>,
    counts: [HashMap<String, u64>; 5],
    visitors: HashSet<String>,
    agents: HashMap<&'static str, u64>,
    times: Times,
    first: f64,
    last: f64,
    chance: u64,
}
impl WebReader {
    pub fn new(now: f64, utc_offset: i32, minutes: Option<u32>) -> Self {
        Self {
            clock: Clock { now, offset: utc_offset.into() },
            since: minutes.map(|m| now - f64::from(m) * 60.0),
            report: WebReport::default(),
            minutes: HashMap::new(),
            pages: HashMap::new(),
            counts: Default::default(),
            visitors: HashSet::new(),
            agents: HashMap::new(),
            times: Times::default(),
            first: f64::MAX,
            last: 0.0,
            chance: 0x9E37_79B9_7F4A_7C15,
        }
    }
    pub fn line(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        self.report.lines += 1;
        // Some write a prefix in front of the JSON.
        let read = match line.find('{').filter(|i| *i == 0 || (*i < 80 && line.ends_with('}') && !line[..*i].contains('['))) {
            Some(i) => json(&line[i..], &self.clock),
            None => common(line, &self.clock),
        };
        let Some(r) = read else {
            self.report.strange += 1;
            return;
        };
        let at = r.at.unwrap_or(self.last.max(self.since.unwrap_or(0.0)));
        if self.since.is_some_and(|s| at < s) {
            return;
        }
        self.first = self.first.min(at);
        self.last = self.last.max(at);
        let (client, server) = ((400..500).contains(&r.status), r.status >= 500);
        let t = &mut self.report;
        t.requests += 1;
        t.bytes += r.bytes;
        t.client_errors += u64::from(client);
        t.server_errors += u64::from(server);
        let (name, robot) = agent(&r.agent);
        t.robots += u64::from(robot);
        *self.agents.entry(name).or_default() += 1;

        let m = self.minutes.entry((at / 60.0) as i64).or_default();
        m.fine += u64::from(!client && !server);
        m.client += u64::from(client);
        m.server += u64::from(server);
        m.bytes += r.bytes;
        if let Some(s) = r.seconds {
            m.times.add(s, 200, &mut self.chance);
            self.times.add(s, 50_000, &mut self.chance);
        }
        if self.visitors.len() < 1_000_000 {
            self.visitors.insert(r.address.clone());
        }
        let known = self.pages.len() < MOST || self.pages.contains_key(&r.path);
        let p = self.pages.entry(if known { r.path.clone() } else { REST.into() }).or_default();
        p.count += 1;
        p.errors += u64::from(server);
        p.bytes += r.bytes;
        if let Some(s) = r.seconds {
            p.times.add(s, 256, &mut self.chance);
        }
        // Links from the site itself say nothing.
        let from = r.referrer.split_once("://").map(|(_, r)| r.split(['/', '?', ':']).next().unwrap_or(r)).filter(|h| r.host.as_deref() != Some(*h));
        let mut count = |i: usize, name: Option<&str>| {
            let Some(name) = name else { return };
            let all = &mut self.counts[i];
            let name = if all.len() < MOST || all.contains_key(name) { name } else { REST };
            match all.get_mut(name) {
                Some(n) => *n += 1,
                None => drop(all.insert(name.to_owned(), 1)),
            }
        };
        count(0, Some(&r.address));
        count(1, Some(&r.status.to_string()));
        count(2, from);
        count(3, r.host.as_deref());
        count(4, (r.status == 404).then_some(&r.path));
    }
    /// `size`: how much was read, before packing.
    pub fn finish(mut self, size: u64) -> WebReport {
        let mut t = self.report;
        t.cut_off = size >= crate::READ_LIMIT;
        let from = self.since.filter(|s| !t.cut_off || self.first <= *s + 60.0).unwrap_or(if self.first == f64::MAX { self.clock.now } else { self.first });
        t.from = from;
        t.to = if self.since.is_some() { self.clock.now } else { self.last.max(from) };
        t.step = bucket_size(t.to - t.from);
        let minutes = &mut self.minutes;
        let mut slow: HashMap<usize, Times> = HashMap::new();
        t.buckets = buckets(t.from, t.to, t.step, |at| WebBucket { at, fine: 0, client_errors: 0, server_errors: 0, bytes: 0, slow: None }, |all, index| {
            for (m, x) in minutes.drain() {
                let Some(i) = index(m as f64 * 60.0).filter(|i| *i < all.len()) else { continue };
                let b = &mut all[i];
                b.fine += x.fine;
                b.client_errors += x.client;
                b.server_errors += x.server;
                b.bytes += x.bytes;
                slow.entry(i).or_default().kept.extend(x.times.kept);
            }
            for (i, mut s) in slow {
                all[i].slow = s.at(0.95);
            }
        });
        t.visitors = self.visitors.len() as u64;
        t.timed = self.times.seen > 0;
        t.typical = self.times.at(0.5);
        t.slow = self.times.at(0.95);

        let mut pages: Vec<PageUse> = self
            .pages
            .into_iter()
            .map(|(path, mut p)| PageUse { path, count: p.count, errors: p.errors, bytes: p.bytes, typical: p.times.at(0.5), slow: p.times.at(0.95) })
            .collect();
        let mut best = |keep: &dyn Fn(&PageUse) -> bool, order: &dyn Fn(&PageUse) -> f64| -> Vec<PageUse> {
            pages.sort_by(|a, b| order(b).total_cmp(&order(a)).then_with(|| a.path.cmp(&b.path)));
            pages.iter().filter(|p| keep(p)).take(SHOWN).cloned().collect()
        };
        t.pages = best(&|_| true, &|p| p.count as f64);
        t.broken = best(&|p| p.errors > 0, &|p| p.errors as f64);
        // One slow answer is an accident; with little traffic it is all there is.
        let enough = (t.requests / 5000).clamp(1, 10);
        t.slowest = best(&|p| p.slow.is_some() && p.count >= enough && p.path != REST, &|p| p.slow.unwrap_or(0.0));

        let [addresses, statuses, referrers, hosts, missing] = self.counts;
        t.addresses = top(addresses, SHOWN);
        t.statuses = top(statuses, SHOWN);
        t.referrers = top(referrers, SHOWN);
        t.hosts = top(hosts, SHOWN);
        t.missing = top(missing, SHOWN);
        t.browsers = top(self.agents.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(), SHOWN);
        t
    }
}
pub(crate) fn top(all: HashMap<String, u64>, most: usize) -> Vec<Count> {
    let mut all: Vec<Count> = all.into_iter().map(|(name, count)| Count { name, count }).collect();
    all.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    all.truncate(most);
    all
}
/// Round steps, so that there are at most about 100 bars.
pub(crate) fn bucket_size(span: f64) -> f64 {
    [60.0, 300.0, 900.0, 3600.0, 3.0 * 3600.0, 6.0 * 3600.0, 86400.0].into_iter().find(|s| span / s <= 100.0).unwrap_or(7.0 * 86400.0)
}
pub(crate) fn buckets<T>(from: f64, to: f64, step: f64, new: impl Fn(f64) -> T, fill: impl FnOnce(&mut [T], &dyn Fn(f64) -> Option<usize>)) -> Vec<T> {
    let start = (from / step).floor() * step;
    let n = (((to - start) / step).floor() as usize + 1).min(5000);
    let mut all: Vec<T> = (0..n).map(|i| new(start + i as f64 * step)).collect();
    fill(&mut all, &|at| (at >= start).then(|| ((at - start) / step) as usize));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_767_326_400.0; // 2026-01-02 04:00 UTC
    fn read(lines: &[&str], minutes: Option<u32>) -> WebReport {
        let mut r = WebReader::new(NOW, 0, minutes);
        lines.iter().for_each(|l| r.line(l));
        r.finish(1)
    }
    #[test]
    fn a_common_log() {
        let r = read(
            &[
                r#"1.1.1.1 - - [02/Jan/2026:03:10:00 +0000] "GET /a?x=1 HTTP/1.1" 200 100 "https://search.example/q" "Mozilla/5.0 (Windows) Chrome/140 Safari/537""#,
                r#"1.1.1.1 - ann [02/Jan/2026:03:10:30 +0000] "GET /a HTTP/1.1" 304 0 "-" "Mozilla/5.0 (iPhone) Version/19 Safari/605""#,
                r#"2.2.2.2 - - [02/Jan/2026:03:20:00 +0000] "POST /b HTTP/2.0" 500 7 "-" "curl/8.1""#,
                r#"3.3.3.3 - - [02/Jan/2026:03:21:00 +0000] "GET /gone HTTP/2.0" 404 7 "-" "-""#,
                r#"3.3.3.3 - - [02/Jan/2026:03:22:00 +0000] "\x16\x03\x01" 400 0 "-" "-""#,
                r#"4.4.4.4 - - [02/Jan/2026:01:00:00 +0000] "GET /old HTTP/1.1" 200 1 "-" "x""#,
                "2026/01/02 03:00:00 [notice] 1#1: start",
            ],
            Some(60),
        );
        assert_eq!((r.lines, r.strange, r.requests, r.visitors, r.bytes), (7, 1, 5, 3, 114));
        assert_eq!((r.client_errors, r.server_errors, r.robots, r.timed), (2, 1, 3, false));
        assert_eq!((r.pages[0].path.as_str(), r.pages[0].count), ("/a", 2));
        assert_eq!(r.broken.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["/b"]);
        assert_eq!(r.missing, [Count { name: "/gone".into(), count: 1 }]);
        assert_eq!(r.referrers, [Count { name: "search.example".into(), count: 1 }]);
        assert!(r.pages.iter().any(|p| p.path == "(not a web request)"));
        assert_eq!((r.step, r.buckets.len(), r.buckets[10].fine, r.buckets[20].server_errors), (60.0, 61, 2, 1));
        assert!(r.slowest.is_empty() && r.slow.is_none());
    }
    #[test]
    fn times_and_other_forms() {
        let c = Clock { now: NOW, offset: 0 };
        let base = r#"1.1.1.1 - - [02/Jan/2026:03:10:00 +0000] "GET / HTTP/1.1" 200 5"#;
        let t = |more: &str| common(&format!("{base}{more}"), &c).unwrap().seconds;
        assert_eq!(t(""), None);
        assert_eq!(t(r#" "-" "ua""#), None);
        assert_eq!(t(r#" "-" "ua" 0.250"#), Some(0.25));
        assert_eq!(t(r#" "-" "ua" "-" rt=0.5 uct="0.001" urt="0.4""#), Some(0.5));
        assert_eq!(t(r#" "-" "ua" 250000"#), Some(0.25));
        assert_eq!(t(r#" "-" "ua" 512 0.75 [web] [] 10.0.0.1:80 5 0.7 200 abc"#), Some(0.75), "ingress");
        assert_eq!(t(r#" "-" "ua" 12 "web@docker" "http://10.0.0.1" 20ms"#), Some(0.02), "Traefik");
        let r = common(r#"shop.example:443 10.0.0.1 - - [02/Jan/2026:03:10:00 +0000] "GET http://x/y HTTP/1.1" 200 5 "-" "ua \"q\"" "9.9.9.9, 10.0.0.2""#, &c).unwrap();
        assert_eq!((r.host.as_deref(), r.address.as_str(), r.path.as_str(), r.agent.as_str()), (Some("shop.example"), "9.9.9.9", "/y", "ua \"q\""));
        let caddy = r#"{"level":"info","ts":1767323400.5,"request":{"remote_ip":"1.1.1.1","client_ip":"5.5.5.5","method":"GET","host":"a.example","uri":"/p?q","headers":{"User-Agent":["curl/8"]}},"duration":0.004,"size":12,"status":200}"#;
        let r = json(caddy, &c).unwrap();
        assert_eq!((r.at, r.address.as_str(), r.path.as_str(), r.seconds, r.bytes, r.agent.as_str()), (Some(1_767_323_400.5), "5.5.5.5", "/p", Some(0.004), 12, "curl/8"));
        let nginx = r#"{"time_local":"02/Jan/2026:03:10:00 +0000","remote_addr":"1.1.1.1","request":"GET /z HTTP/1.1","status":"503","request_time":"1.5"}"#;
        let r = json(nginx, &c).unwrap();
        assert_eq!((r.at, r.path.as_str(), r.status, r.seconds), (Some(1_767_323_400.0), "/z", 503, Some(1.5)));
        assert_eq!(json(r#"{"msg":"hello"}"#, &c), None);
    }
    #[test]
    fn slow_pages_and_long_logs() {
        let mut r = WebReader::new(NOW, 0, None);
        for i in 0..20_000 {
            let (path, time) = if i % 100 == 0 { ("/slow", 2.0) } else { ("/quick", 0.01) };
            let hour = i * 72 / 20_000;
            r.line(&format!(r#"10.1.{}.{} - - [{:02}/Dec/2025:{:02}:00:00 +0000] "GET {path} HTTP/1.1" 200 5 "-" "Firefox" {time:.3}"#, i % 7, i % 11, 20 + hour / 24, hour % 24));
        }
        r.line(r#"1.1.1.1 - - [22/Dec/2025:10:00:00 +0000] "GET /once HTTP/1.1" 200 5 "-" "Firefox" 9.0"#);
        let r = r.finish(crate::READ_LIMIT);
        assert!(r.timed && r.cut_off);
        assert_eq!((r.typical, r.slowest[0].path.as_str(), r.slowest[0].slow), (Some(0.01), "/slow", Some(2.0)), "one slow answer does not count");
        assert_eq!((r.step, r.buckets.len(), r.visitors), (3600.0, 72, 78));
        assert_eq!(r.buckets.iter().map(|b| b.fine).sum::<u64>(), 20_001);
    }
}
