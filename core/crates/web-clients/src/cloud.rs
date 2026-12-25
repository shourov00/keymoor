use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
use web_time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, thiserror::Error)]
pub enum CloudError {
    #[error("the credentials were not accepted")]
    Credentials,
    #[error("these credentials may not list servers: {0}")]
    Forbidden(String),
    #[error("the service answered with an error ({0}): {1}")]
    Service(u16, String),
    #[error("the service could not be reached: {0}")]
    Unavailable(String),
    #[error("the answer could not be understood")]
    Answer,
}
type Result<T> = std::result::Result<T, CloudError>;

impl From<reqwest::Error> for CloudError {
    fn from(e: reqwest::Error) -> Self {
        // Without the address, which can contain account details.
        Self::Unavailable(e.without_url().to_string())
    }
}

#[derive(Clone)]
pub enum Provider {
    Aws { access_key: String, secret_key: String, session_token: Option<String>, regions: Vec<String> },
    DigitalOcean { token: String },
    Azure { tenant: String, client: String, secret: String, subscription: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct CloudHost {
    pub external_id: String,
    pub name: String,
    pub public_address: Option<String>,
    pub private_address: Option<String>,
    pub os: Option<String>,
    pub tags: Vec<String>,
    pub running: bool,
}
impl CloudHost {
    pub fn address(&self, private: bool) -> Option<&str> {
        let (a, b) = if private { (&self.private_address, &self.public_address) } else { (&self.public_address, &self.private_address) };
        a.as_deref().or(b.as_deref())
    }
}

pub struct CloudClient {
    http: reqwest::Client,
    base: Option<String>,
    through: Option<String>,
}
impl Default for CloudClient {
    fn default() -> Self {
        Self::new()
    }
}

impl CloudClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder();
        // Redirects are not followed: requests carry credentials.
        #[cfg(not(target_arch = "wasm32"))]
        let http = http.timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none());
        Self { http: http.build().expect("TLS is available"), base: None, through: None }
    }
    /// For a page, which the services do not answer: `address` passes on what follows it.
    pub fn through(address: &str) -> Self {
        Self { through: Some(address.trim_end_matches('/').into()), ..Self::new() }
    }
    #[doc(hidden)]
    pub fn with_base(base: &str) -> Self {
        Self { base: Some(base.into()), ..Self::new() }
    }
    fn url(&self, real: &str) -> String {
        match (&self.base, &self.through) {
            (Some(b), _) => b.clone(),
            (_, Some(t)) => format!("{t}/{}", real.trim_start_matches("https://")),
            _ => real.into(),
        }
    }

    pub async fn list(&self, p: &Provider) -> Result<Vec<CloudHost>> {
        let work = self.list_all(p);
        // In a browser everything runs on one thread.
        #[cfg(target_arch = "wasm32")]
        let work = send_wrapper::SendWrapper::new(work);
        work.await
    }
    async fn list_all(&self, p: &Provider) -> Result<Vec<CloudHost>> {
        let mut all = match p {
            Provider::Aws { access_key, secret_key, session_token, regions } => {
                let mut all = vec![];
                for r in regions {
                    all.extend(self.aws(access_key, secret_key, session_token.as_deref(), r.trim()).await?);
                }
                all
            }
            Provider::DigitalOcean { token } => self.digital_ocean(token).await?,
            Provider::Azure { tenant, client, secret, subscription } => self.azure(tenant, client, secret, subscription).await?,
        };
        all.sort_by_key(|h| (h.name.to_lowercase(), h.external_id.clone()));
        Ok(all)
    }

    async fn aws(&self, key: &str, secret: &str, token: Option<&str>, region: &str) -> Result<Vec<CloudHost>> {
        if region.is_empty() || !region.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(CloudError::Service(0, format!("unknown region “{region}”")));
        }
        let domain = if region.starts_with("cn-") { "amazonaws.com.cn" } else { "amazonaws.com" };
        let host = format!("ec2.{region}.{domain}");
        let mut next: Option<String> = None;
        let mut all = vec![];
        loop {
            let mut form = vec![("Action", "DescribeInstances"), ("MaxResults", "1000"), ("Version", "2016-11-15")];
            form.extend(next.as_deref().map(|n| ("NextToken", n)));
            let body: String = form.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&");
            let kind = "application/x-www-form-urlencoded; charset=utf-8";
            let mut headers = vec![("content-type".into(), kind.into()), ("host".into(), host.clone())];
            headers.extend(token.map(|t| ("x-amz-security-token".to_owned(), t.to_owned())));
            let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            let auth = sign_v4(&Signing { key, secret, region, service: "ec2", time }, "POST", "/", &mut headers, &body);
            let mut r = self.http.post(self.url(&format!("https://{host}/"))).header("authorization", auth);
            for (k, v) in headers.iter().filter(|(k, _)| k != "host") {
                r = r.header(k, v);
            }
            let text = check(r.body(body).send().await?).await?.text().await?;
            let (found, more) = parse_ec2(&text, region)?;
            all.extend(found);
            match more {
                Some(n) => next = Some(n),
                None => return Ok(all),
            }
        }
    }

    async fn digital_ocean(&self, token: &str) -> Result<Vec<CloudHost>> {
        let mut all = vec![];
        for page in 1..=50 {
            let url = format!("{}/v2/droplets?per_page=200&page={page}", self.url("https://api.digitalocean.com"));
            let v: Value = check(self.http.get(url).bearer_auth(token).send().await?).await?.json().await?;
            for d in v["droplets"].as_array().ok_or(CloudError::Answer)? {
                let address = |kind: &str| {
                    let mut all = d["networks"]["v4"].as_array().into_iter().flatten();
                    all.find(|n| n["type"] == kind).and_then(|n| text(&n["ip_address"]))
                };
                all.push(CloudHost {
                    external_id: format!("do:{}", d["id"]),
                    name: text(&d["name"]).unwrap_or_default(),
                    public_address: address("public"),
                    private_address: address("private"),
                    os: text(&d["image"]["distribution"]),
                    tags: d["tags"].as_array().into_iter().flatten().filter_map(text).collect(),
                    running: d["status"] == "active",
                });
            }
            if v["links"]["pages"]["next"].is_null() {
                break;
            }
        }
        Ok(all)
    }

    async fn azure(&self, tenant: &str, client: &str, secret: &str, subscription: &str) -> Result<Vec<CloudHost>> {
        let login = format!("{}/{}/oauth2/v2.0/token", self.url("https://login.microsoftonline.com"), encode(tenant));
        let form = [
            ("grant_type", "client_credentials"),
            ("client_id", client),
            ("client_secret", secret),
            ("scope", "https://management.azure.com/.default"),
        ];
        let v: Value = match check(self.http.post(login).form(&form).send().await?).await {
            Err(CloudError::Service(400, _)) => return Err(CloudError::Credentials),
            r => r?.json().await?,
        };
        let token = text(&v["access_token"]).ok_or(CloudError::Answer)?;
        let list = |what: &'static str, version: &'static str| {
            let token = &token;
            async move {
                const REAL: &str = "https://management.azure.com";
                let base = self.url(REAL);
                let mut url = format!("{base}/subscriptions/{}/providers/{what}?api-version={version}", encode(subscription));
                let mut all: Vec<Value> = vec![];
                loop {
                    let v: Value = check(self.http.get(&url).bearer_auth(token).send().await?).await?.json().await?;
                    all.extend(v["value"].as_array().ok_or(CloudError::Answer)?.iter().cloned());
                    match text(&v["nextLink"]) {
                        // The token must only ever go to the service it is for.
                        Some(n) if n.starts_with(&format!("{base}/")) => url = n,
                        Some(n) if n.starts_with(&format!("{REAL}/")) => url = self.url(&n),
                        _ => return Ok::<_, CloudError>(all),
                    }
                }
            }
        };
        let vms = list("Microsoft.Compute/virtualMachines", "2024-07-01").await?;
        let nics = list("Microsoft.Network/networkInterfaces", "2024-05-01").await?;
        let ips = list("Microsoft.Network/publicIPAddresses", "2024-05-01").await?;
        // Azure repeats identifiers with different capitals.
        let id = |v: &Value| v["id"].as_str().map(str::to_lowercase);
        let ips: HashMap<_, _> = ips.iter().filter_map(|i| Some((id(i)?, text(&i["properties"]["ipAddress"])?))).collect();
        let nics: HashMap<_, _> = nics.iter().filter_map(|n| Some((id(n)?, n))).collect();
        Ok(vms
            .iter()
            .filter_map(|vm| {
                let id = id(vm)?;
                let p = &vm["properties"];
                let interfaces = p["networkProfile"]["networkInterfaces"].as_array().into_iter().flatten();
                let configs: Vec<&Value> = interfaces
                    .filter_map(|n| nics.get(&n["id"].as_str()?.to_lowercase()))
                    .flat_map(|n| n["properties"]["ipConfigurations"].as_array().into_iter().flatten())
                    .map(|c| &c["properties"])
                    .collect();
                Some(CloudHost {
                    external_id: format!("azure:{id}"),
                    name: text(&vm["name"])?,
                    public_address: configs.iter().find_map(|c| ips.get(&c["publicIPAddress"]["id"].as_str()?.to_lowercase()).cloned()),
                    private_address: configs.iter().find_map(|c| text(&c["privateIPAddress"])),
                    os: text(&p["storageProfile"]["osDisk"]["osType"]),
                    tags: vm["tags"].as_object().into_iter().flatten().map(|(k, v)| tag(k, v.as_str().unwrap_or(""))).collect(),
                    // The list does not say; treating it as running shows it.
                    running: true,
                })
            })
            .collect())
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(Into::into)
}
fn tag(k: &str, v: &str) -> String {
    if v.is_empty() { k.into() } else { format!("{k}:{v}") }
}

async fn check(r: reqwest::Response) -> Result<reqwest::Response> {
    let status = r.status();
    if status.is_success() {
        return Ok(r);
    }
    let body: String = r.text().await.unwrap_or_default().chars().take(4000).collect();
    let json: Value = serde_json::from_str(&body).unwrap_or_default();
    let xml = |tag: &str| body.split_once(&format!("<{tag}>")).and_then(|(_, r)| r.split_once('<')).map(|(m, _)| m.to_owned());
    let message = [&json["error"]["message"], &json["message"], &json["error_description"]].into_iter().find_map(text);
    let message = message.or_else(|| xml("Message")).unwrap_or_default();
    Err(match (status.as_u16(), xml("Code").as_deref()) {
        (401, _) | (_, Some("AuthFailure" | "InvalidClientTokenId" | "SignatureDoesNotMatch")) => CloudError::Credentials,
        (403, _) => CloudError::Forbidden(message),
        (s, _) => CloudError::Service(s, message),
    })
}

fn parse_ec2(xml: &str, region: &str) -> Result<(Vec<CloudHost>, Option<String>)> {
    let doc = roxmltree::Document::parse(xml).map_err(|_| CloudError::Answer)?;
    type Node<'a> = roxmltree::Node<'a, 'a>;
    fn child<'a>(n: Node<'a>, name: &str) -> Option<Node<'a>> {
        n.children().find(|c| c.tag_name().name() == name)
    }
    fn value(n: Node, name: &str) -> Option<String> {
        child(n, name).and_then(|c| c.text()).filter(|t| !t.is_empty()).map(Into::into)
    }
    fn items<'a>(n: Node<'a>, name: &str) -> Vec<Node<'a>> {
        child(n, name).into_iter().flat_map(|s| s.children()).filter(|c| c.tag_name().name() == "item").collect()
    }
    let root = doc.root_element();
    let mut all = vec![];
    for i in items(root, "reservationSet").into_iter().flat_map(|r| items(r, "instancesSet")) {
        let state = child(i, "instanceState").and_then(|s| value(s, "name")).unwrap_or_default();
        if matches!(state.as_str(), "terminated" | "shutting-down") {
            continue;
        }
        let id = value(i, "instanceId").ok_or(CloudError::Answer)?;
        let tags: Vec<_> = items(i, "tagSet").into_iter().filter_map(|t| Some((value(t, "key")?, value(t, "value").unwrap_or_default()))).collect();
        all.push(CloudHost {
            external_id: format!("aws:{region}:{id}"),
            name: tags.iter().find(|(k, v)| k == "Name" && !v.is_empty()).map_or(id, |(_, v)| v.clone()),
            public_address: value(i, "ipAddress"),
            private_address: value(i, "privateIpAddress"),
            os: value(i, "platformDetails"),
            tags: tags.iter().filter(|(k, _)| k != "Name" && !k.starts_with("aws:")).map(|(k, v)| tag(k, v)).collect(),
            running: state == "running",
        });
    }
    Ok((all, value(root, "nextToken")))
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

struct Signing<'a> {
    key: &'a str,
    secret: &'a str,
    region: &'a str,
    service: &'a str,
    time: u64,
}

/// Adds `x-amz-date` to the headers and returns the `authorization` header. Header names must be
/// in lower case.
fn sign_v4(s: &Signing, method: &str, path: &str, headers: &mut Vec<(String, String)>, body: &str) -> String {
    let stamp = timestamp(s.time);
    let day = &stamp[..8];
    headers.push(("x-amz-date".into(), stamp.clone()));
    headers.sort();
    let names = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let list: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let hash = |b: &str| hex::encode(Sha256::digest(b));
    let canonical = format!("{method}\n{path}\n\n{list}\n{names}\n{}", hash(body));
    let scope = format!("{day}/{}/{}/aws4_request", s.region, s.service);
    let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hash(&canonical));
    let mac = |key: &[u8], data: &str| {
        let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any length");
        m.update(data.as_bytes());
        m.finalize().into_bytes().to_vec()
    };
    let mut key = format!("AWS4{}", s.secret).into_bytes();
    for part in [day, s.region, s.service, "aws4_request"] {
        key = mac(&key, part);
    }
    format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={}", s.key, hex::encode(mac(&key, &to_sign)))
}

fn timestamp(secs: u64) -> String {
    // Days to calendar date, after Howard Hinnant's `civil_from_days`.
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    let t = secs % 86_400;
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", t / 3600, t / 60 % 60, t % 60)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExistingHost {
    pub id: String,
    pub external_id: String,
    pub address: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostChange {
    Add(CloudHost),
    /// Only the address follows the provider; everything the user edited stays.
    Move { id: String, address: String },
    /// No longer listed by the provider. The app asks before deleting.
    Gone { id: String },
}

pub fn plan_import(existing: &[ExistingHost], found: &[CloudHost], private: bool) -> Vec<HostChange> {
    let known: HashMap<_, _> = existing.iter().map(|e| (e.external_id.as_str(), e)).collect();
    let listed: std::collections::HashSet<_> = found.iter().map(|f| f.external_id.as_str()).collect();
    let mut out = vec![];
    for f in found {
        // A stopped server has no public address; keep what is there.
        let Some(address) = f.address(private) else { continue };
        match known.get(f.external_id.as_str()) {
            None => out.push(HostChange::Add(f.clone())),
            Some(e) if e.address != address && f.running => {
                out.push(HostChange::Move { id: e.id.clone(), address: address.into() });
            }
            _ => {}
        }
    }
    out.extend(existing.iter().filter(|e| !listed.contains(e.external_id.as_str())).map(|e| HostChange::Gone { id: e.id.clone() }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn signature_matches_the_published_example() {
        // "get-vanilla" from the AWS signature test suite.
        let s = Signing { key: "AKIDEXAMPLE", secret: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", region: "us-east-1", service: "service", time: 1_440_938_160 };
        let mut h = vec![("host".into(), "example.amazonaws.com".into())];
        let a = sign_v4(&s, "GET", "/", &mut h, "");
        assert_eq!(h[1].1, "20150830T123600Z");
        assert!(a.ends_with("Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"), "{a}");
        assert_eq!(timestamp(951_782_399), "20000228T235959Z");
        assert_eq!(timestamp(951_782_400), "20000229T000000Z");
    }

    type Log = Arc<Mutex<Vec<String>>>;
    async fn server(rules: Vec<(&'static str, u16, String)>) -> (CloudClient, Log) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let log = Log::default();
        let (seen, b) = (log.clone(), base.clone());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut req = String::new();
                let mut buf = [0; 8192];
                loop {
                    let n = s.read(&mut buf).await.unwrap();
                    req += &String::from_utf8_lossy(&buf[..n]);
                    let Some((head, body)) = req.split_once("\r\n\r\n") else { continue };
                    let len = head.to_lowercase().split_once("content-length: ").map_or(0, |(_, r)| r.lines().next().unwrap().parse().unwrap());
                    if body.len() >= len {
                        break;
                    }
                }
                let (_, status, body) = rules.iter().find(|(k, ..)| req.contains(k)).unwrap_or_else(|| panic!("no answer for {req}"));
                let body = body.replace("{base}", &b);
                seen.lock().unwrap().push(req);
                let r = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                s.write_all(r.as_bytes()).await.unwrap();
            }
        });
        (CloudClient::with_base(&base), log)
    }

    #[tokio::test]
    async fn aws() {
        let one = |id: &str, state: &str, extra: &str| {
            format!("<item><instancesSet><item><instanceId>{id}</instanceId><instanceState><code>1</code><name>{state}</name></instanceState>{extra}</item></instancesSet></item>")
        };
        let page = |items: &str, next: &str| format!("<?xml version=\"1.0\"?><DescribeInstancesResponse xmlns=\"http://ec2.amazonaws.com/doc/2016-11-15/\"><reservationSet>{items}</reservationSet>{next}</DescribeInstancesResponse>");
        let web = "<ipAddress>1.2.3.4</ipAddress><privateIpAddress>10.0.0.4</privateIpAddress><tagSet><item><key>Name</key><value>web &amp; api</value></item><item><key>env</key><value>prod</value></item></tagSet>";
        let (c, log) = server(vec![
            ("NextToken=a%2Fb%3D", 200, page(&one("i-2", "stopped", "<privateIpAddress>10.0.0.5</privateIpAddress>"), "")),
            ("DescribeInstances", 200, page(&(one("i-1", "running", web) + &one("i-9", "terminated", "")), "<nextToken>a/b=</nextToken>")),
        ])
        .await;
        let p = Provider::Aws { access_key: "AK".into(), secret_key: "S".into(), session_token: None, regions: vec!["eu-west-1".into()] };
        let all = c.list(&p).await.unwrap();
        assert_eq!(all.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["i-2", "web & api"]);
        assert_eq!((all[1].external_id.as_str(), all[1].address(false), all[1].address(true)), ("aws:eu-west-1:i-1", Some("1.2.3.4"), Some("10.0.0.4")));
        assert_eq!(all[1].tags, ["env:prod"]);
        assert!(!log.lock().unwrap().iter().any(|r| r.contains("\r\nS\r\n")));

        let (c, _) = server(vec![("Describe", 401, "<Response><Errors><Error><Code>AuthFailure</Code><Message>no</Message></Error></Errors></Response>".into())]).await;
        assert!(matches!(c.list(&p).await, Err(CloudError::Credentials)));
    }

    #[tokio::test]
    async fn digital_ocean() {
        let d = |id: u32| format!(r#"{{"id":{id},"name":"d{id}","status":"active","tags":["web"],"image":{{"distribution":"Ubuntu"}},"networks":{{"v4":[{{"ip_address":"10.1.1.1","type":"private"}},{{"ip_address":"5.6.7.{id}","type":"public"}}]}}}}"#);
        let (c, log) = server(vec![
            ("&page=2 ", 200, format!(r#"{{"droplets":[{}],"links":{{}}}}"#, d(2))),
            ("&page=1 ", 200, format!(r#"{{"droplets":[{}],"links":{{"pages":{{"next":"x"}}}}}}"#, d(1))),
        ])
        .await;
        let all = c.list(&Provider::DigitalOcean { token: "tok".into() }).await.unwrap();
        assert_eq!((all.len(), all[1].public_address.as_deref(), all[0].os.as_deref()), (2, Some("5.6.7.2"), Some("Ubuntu")));
        assert!(log.lock().unwrap()[0].contains("authorization: Bearer tok"));
    }

    #[tokio::test]
    async fn azure() {
        let (c, _) = server(vec![
            ("oauth2", 200, r#"{"access_token":"T"}"#.into()),
            ("virtualMachines", 200, r#"{"value":[{"id":"/Sub/VM1","name":"vm1","tags":{"env":"x"},"properties":{"storageProfile":{"osDisk":{"osType":"Linux"}},"networkProfile":{"networkInterfaces":[{"id":"/sub/NIC1"}]}}}]}"#.into()),
            ("page2", 200, r#"{"value":[{"id":"/sub/nic1","properties":{"ipConfigurations":[{"properties":{"privateIPAddress":"10.0.0.9","publicIPAddress":{"id":"/SUB/ip1"}}}]}}]}"#.into()),
            ("networkInterfaces", 200, r#"{"value":[],"nextLink":"{base}/page2"}"#.into()),
            ("publicIPAddresses", 200, r#"{"value":[{"id":"/sub/IP1","properties":{"ipAddress":"9.9.9.9"}}],"nextLink":"https://evil.example/"}"#.into()),
        ])
        .await;
        let p = Provider::Azure { tenant: "t".into(), client: "c".into(), secret: "s".into(), subscription: "sub".into() };
        let all = c.list(&p).await.unwrap();
        assert_eq!((all[0].address(false), all[0].address(true), all[0].os.as_deref()), (Some("9.9.9.9"), Some("10.0.0.9"), Some("Linux")));
    }

    #[test]
    fn import_plan_keeps_edits() {
        let h = |id: &str, ip: Option<&str>, running| CloudHost { external_id: id.into(), public_address: ip.map(Into::into), running, ..Default::default() };
        let e = |id: &str, address: &str| ExistingHost { id: format!("host-{id}"), external_id: id.into(), address: address.into() };
        let plan = plan_import(
            &[e("same", "1.1.1.1"), e("moved", "1.1.1.2"), e("stopped", "1.1.1.3"), e("gone", "1.1.1.4")],
            &[h("same", Some("1.1.1.1"), true), h("moved", Some("2.2.2.2"), true), h("stopped", None, false), h("new", Some("3.3.3.3"), true)],
            false,
        );
        assert_eq!(plan, [
            HostChange::Move { id: "host-moved".into(), address: "2.2.2.2".into() },
            HostChange::Add(h("new", Some("3.3.3.3"), true)),
            HostChange::Gone { id: "host-gone".into() },
        ]);
    }
}
