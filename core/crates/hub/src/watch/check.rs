use super::{Dns, Web};
use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Certificate {
    /// Unix seconds.
    pub until: i64,
    pub issuer: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub problem: Option<String>,
    pub ms: Option<f64>,
    pub certificate: Option<Certificate>,
}
impl Outcome {
    pub fn down(why: impl Into<String>) -> Self {
        Self { problem: Some(why.into()), ..Self::default() }
    }
}
fn ms(since: Instant) -> Option<f64> {
    Some((since.elapsed().as_secs_f64() * 10_000.0).round() / 10.0)
}
fn late(limit: Duration) -> String {
    format!("no answer within {} s", limit.as_secs())
}

/// `200-299, 301`
fn expected(list: &str, status: u16) -> bool {
    let list = if list.trim().is_empty() { "200-299" } else { list };
    list.split(',').any(|p| {
        let (a, b) = p.split_once('-').unwrap_or((p, p));
        matches!((a.trim().parse::<u16>(), b.trim().parse::<u16>()), (Ok(a), Ok(b)) if (a..=b).contains(&status))
    })
}
fn in_words(e: &reqwest::Error, limit: Duration) -> String {
    if e.is_timeout() {
        return late(limit);
    }
    let mut all = vec![];
    let mut at: Option<&dyn std::error::Error> = Some(e);
    while let Some(e) = at {
        all.push(e.to_string());
        at = e.source();
    }
    let text = all.join(": ").to_lowercase();
    let has = |w: &str| text.contains(w);
    if has("dns error") || has("failed to lookup") {
        "its name was not found".into()
    } else if has("refused") {
        "it refuses connections".into()
    } else if has("expired") {
        "its certificate has expired".into()
    } else if has("certificate") || has("unknownissuer") {
        format!("its certificate is not valid: {}", all.last().map(String::as_str).unwrap_or_default())
    } else if e.is_redirect() {
        "it redirects in circles".into()
    } else if has("reset") || has("closed before") || has("incomplete") {
        "it broke off the connection".into()
    } else if has("unreachable") {
        "it cannot be reached".into()
    } else {
        all.pop().unwrap_or_default()
    }
}
#[cfg(not(target_os = "android"))]
pub fn client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
}
/// Android only shows its list of certificates to Java, so Mozilla's list comes along.
#[cfg(target_os = "android")]
pub fn client() -> reqwest::ClientBuilder {
    let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().filter_map(|c| reqwest::Certificate::from_der(c).ok());
    reqwest::Client::builder().tls_certs_only(roots)
}
pub fn web_client(w: &Web, limit: Duration) -> Result<reqwest::Client, String> {
    let follow = if w.follow { reqwest::redirect::Policy::limited(10) } else { reqwest::redirect::Policy::none() };
    client()
        .timeout(limit)
        .redirect(follow)
        .tls_info(true)
        .tls_danger_accept_invalid_certs(w.ignore_certificate)
        // Each check opens a connection of its own, as a visitor would.
        .pool_max_idle_per_host(0)
        .user_agent("Mozilla/5.0 (compatible; hub-monitor)")
        .build()
        .map_err(|e| e.to_string())
}
const READ: usize = 4 << 20;
pub async fn web(client: &reqwest::Client, w: &Web, limit: Duration) -> Outcome {
    let method = w.method.parse().unwrap_or(reqwest::Method::GET);
    let mut r = client.request(method, &w.url);
    for (k, v) in &w.headers {
        r = r.header(k, v);
    }
    if !w.body.is_empty() {
        r = r.body(w.body.clone());
    }
    let start = Instant::now();
    let mut answer = match r.send().await {
        Ok(a) => a,
        Err(e) => return Outcome::down(in_words(&e, limit)),
    };
    let certificate = answer.extensions().get::<reqwest::tls::TlsInfo>().and_then(|t| certificate(t.peer_certificate()?));
    let status = answer.status();
    let mut text = vec![];
    let mut problem = None;
    if !expected(&w.expect, status.as_u16()) {
        problem = Some(format!("it answered {}{}", status.as_u16(), status.canonical_reason().map(|r| format!(" ({r})")).unwrap_or_default()));
    } else if !w.contains.is_empty() || !w.lacks.is_empty() {
        while text.len() < READ {
            match answer.chunk().await {
                Ok(Some(c)) => text.extend_from_slice(&c),
                Ok(None) => break,
                Err(e) => {
                    problem = Some(in_words(&e, limit));
                    break;
                }
            }
        }
        let text = String::from_utf8_lossy(&text);
        if problem.is_none() && !w.contains.is_empty() && !text.contains(&w.contains) {
            problem = Some(format!("the page does not contain “{}”", w.contains));
        } else if problem.is_none() && !w.lacks.is_empty() && text.contains(&w.lacks) {
            problem = Some(format!("the page contains “{}”", w.lacks));
        }
    }
    Outcome { problem, ms: ms(start), certificate }
}
fn certificate(der: &[u8]) -> Option<Certificate> {
    let (_, c) = x509_parser::parse_x509_certificate(der).ok()?;
    let issuer = c.issuer().iter_organization().chain(c.issuer().iter_common_name()).next().and_then(|n| n.as_str().ok()).unwrap_or_default();
    Some(Certificate { until: c.validity().not_after.timestamp(), issuer: issuer.to_owned() })
}

async fn find(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let all: Vec<_> = tokio::net::lookup_host((host.trim_matches(['[', ']']), port)).await.map_err(|_| "its name was not found".to_owned())?.collect();
    if all.is_empty() { Err("its name was not found".into()) } else { Ok(all) }
}
pub async fn port(host: &str, port: u16, limit: Duration) -> Outcome {
    let start = Instant::now();
    let work = async {
        let mut why = String::new();
        for a in find(host, port).await? {
            match tokio::net::TcpStream::connect(a).await {
                Ok(_) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => why = "the port is closed".into(),
                Err(e) => why = e.to_string(),
            }
        }
        Err(why)
    };
    match tokio::time::timeout(limit, work).await {
        Ok(Ok(())) => Outcome { ms: ms(start), ..Outcome::default() },
        Ok(Err(why)) => Outcome::down(why),
        Err(_) => Outcome::down(late(limit)),
    }
}

fn checksum(b: &[u8]) -> u16 {
    let mut s: u32 = b.chunks(2).map(|c| u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))).sum();
    while s >> 16 != 0 {
        s = (s & 0xffff) + (s >> 16);
    }
    !(s as u16)
}
/// Echo requests need a socket that not every system gives to everybody.
async fn echo(to: IpAddr, token: [u8; 16]) -> Result<(), String> {
    let (domain, protocol, ask) = if to.is_ipv4() { (Domain::IPV4, Protocol::ICMPV4, 8) } else { (Domain::IPV6, Protocol::ICMPV6, 128) };
    let socket = Socket::new(domain, Type::DGRAM, Some(protocol))
        .or_else(|_| Socket::new(domain, Type::RAW, Some(protocol)))
        .map_err(|_| "the hub may not send pings on its machine; check a port instead".to_owned())?;
    let bad = |e: std::io::Error| if e.kind() == std::io::ErrorKind::HostUnreachable || e.kind() == std::io::ErrorKind::NetworkUnreachable { "it cannot be reached".into() } else { e.to_string() };
    socket.set_nonblocking(true).map_err(bad)?;
    let socket = tokio::net::UdpSocket::from_std(socket.into()).map_err(bad)?;
    socket.connect((to, 0)).await.map_err(bad)?;
    let mut packet = vec![ask, 0, 0, 0, token[0], token[1], 0, 1];
    packet.extend_from_slice(&token);
    let sum = checksum(&packet).to_be_bytes();
    packet[2..4].copy_from_slice(&sum);
    socket.send(&packet).await.map_err(bad)?;
    let mut b = [0; 1500];
    loop {
        let n = socket.recv(&mut b).await.map_err(bad)?;
        // Some sockets put the address header in front. The answer is type 0 or 129.
        let at = if to.is_ipv4() && b[0] >> 4 == 4 { usize::from(b[0] & 15) * 4 } else { 0 };
        if n >= at + 24 && (b[at] == 0 || b[at] == 129) && b[at + 8..at + 24] == token {
            return Ok(());
        }
    }
}
pub async fn ping(host: &str, limit: Duration) -> Outcome {
    let mut token = [0; 16];
    let _ = getrandom::fill(&mut token);
    let mut start = Instant::now();
    let work = async {
        let to = find(host, 0).await?[0].ip();
        start = Instant::now();
        echo(to, token).await
    };
    match tokio::time::timeout(limit, work).await {
        Ok(Ok(())) => Outcome { ms: ms(start), ..Outcome::default() },
        Ok(Err(why)) => Outcome::down(why),
        Err(_) => Outcome::down(late(limit)),
    }
}

pub async fn dns(d: &Dns, limit: Duration) -> Outcome {
    use hickory_resolver::config::{NameServerConfig, ResolverConfig};
    use hickory_resolver::net::runtime::TokioRuntimeProvider;
    use hickory_resolver::TokioResolver;
    let work = async {
        let kind = d.record.parse().map_err(|_| "this kind of record is not known".to_owned())?;
        let builder = if d.server.trim().is_empty() {
            // Android tells only Java which servers it asks.
            if cfg!(target_os = "android") {
                return Err("on Android, name the DNS server to ask".into());
            }
            TokioResolver::builder_tokio().map_err(|e| e.to_string())?
        } else {
            let (ip, port) = match d.server.trim().parse::<SocketAddr>() {
                Ok(a) => (a.ip(), a.port()),
                Err(_) => (find(d.server.trim(), 53).await?[0].ip(), 53),
            };
            let mut server = NameServerConfig::udp_and_tcp(ip);
            for c in &mut server.connections {
                c.port = port;
            }
            TokioResolver::builder_with_config(ResolverConfig::from_name_servers(vec![server]), TokioRuntimeProvider::default())
        };
        let resolver = builder.build().map_err(|e| e.to_string())?;
        let start = Instant::now();
        let name = format!("{}.", d.host.trim().trim_end_matches('.'));
        let found = resolver.lookup(name, kind).await.map_err(|e| if e.is_no_records_found() || e.is_nx_domain() { format!("there is no {} record", d.record) } else { e.to_string() })?;
        let took = ms(start);
        let values: Vec<String> = found.answers().iter().filter(|r| r.record_type() == kind).map(|r| r.data.to_string()).collect();
        let same = |v: &str| v.trim_matches('"').trim_end_matches('.').eq_ignore_ascii_case(d.expect.trim().trim_end_matches('.'));
        if values.is_empty() {
            return Err(format!("there is no {} record", d.record));
        }
        // The value of a mail server has its rank in front.
        if !d.expect.trim().is_empty() && !values.iter().any(|v| same(v) || v.split_once(' ').is_some_and(|(_, v)| same(v))) {
            return Err(format!("it points to {} instead", values.join(", ")));
        }
        Ok(took)
    };
    match tokio::time::timeout(limit, work).await {
        Ok(Ok(ms)) => Outcome { ms, ..Outcome::default() },
        Ok(Err(why)) => Outcome::down(why),
        Err(_) => Outcome::down(late(limit)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses() {
        assert!(expected("", 204) && !expected("", 301));
        assert!(expected("200-299, 401", 401) && !expected("401", 200) && !expected("x-y", 200));
    }
    #[test]
    fn sums() {
        // From RFC 1071.
        assert_eq!(checksum(&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]), !0xddf2);
    }
}
