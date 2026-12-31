mod common;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{any, get};
use axum::Router;
use common::World;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

type Got = Arc<Mutex<Vec<(HeaderMap, Vec<u8>)>>>;

struct Site {
    url: String,
    status: Arc<AtomicU16>,
    got: Got,
}
impl Site {
    async fn new() -> Self {
        let status = Arc::new(AtomicU16::new(200));
        let got = Got::default();
        let keep = |State(got): State<Got>, h: HeaderMap, b: axum::body::Bytes| async move {
            got.lock().unwrap().push((h, b.to_vec()));
            StatusCode::CREATED
        };
        let s = status.clone();
        let app = Router::new()
            .route("/", get(move || async move { (StatusCode::from_u16(s.load(Ordering::Relaxed)).unwrap(), "Welcome to the shop") }))
            .route("/hook", any(keep))
            .route("/gone", any(|| async { StatusCode::GONE }))
            .with_state(got.clone());
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        Self { url, status, got }
    }
    fn messages(&self) -> Vec<Value> {
        self.got.lock().unwrap().iter().filter_map(|(_, b)| serde_json::from_slice(b).ok()).collect()
    }
}
struct Seat {
    w: World,
    cookie: String,
}
impl Seat {
    async fn new() -> Self {
        let w = World::new(|_| {}).await;
        let cookie = w.sign_in().await;
        Self { w, cookie }
    }
    async fn ask(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let r = self.w.http.request(method.parse().unwrap(), format!("{}/api{path}", self.w.url)).header("cookie", &self.cookie).header("origin", &self.w.url).json(&body);
        let r = r.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or_default())
    }
    async fn add(&self, m: Value) -> (i64, String) {
        let (s, v) = self.ask("POST", "/monitors", m).await;
        assert_eq!(s, 200, "{v}");
        (v["id"].as_i64().unwrap(), v["token"].as_str().unwrap_or_default().to_owned())
    }
    async fn monitor(&self, id: i64) -> Value {
        let (_, v) = self.ask("GET", "/monitors", json!(null)).await;
        v["monitors"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone()
    }
    async fn until(&self, id: i64, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..400 {
            let m = self.monitor(id).await;
            if ok(&m) {
                return m;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("waited too long for {what}: {}", self.monitor(id).await);
    }
    async fn check(&self, id: i64) {
        assert_eq!(self.ask("POST", &format!("/monitors/{id}/check"), json!(null)).await.0, 204);
    }
}
async fn wait(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..400 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("waited too long for {what}");
}

#[tokio::test]
async fn a_website_goes_down_and_comes_back() {
    let (s, site) = (Seat::new().await, Site::new().await);
    let (_, c) = s.ask("POST", "/channels", json!({ "name": "Hook", "kind": "webhook", "url": format!("{}/hook", site.url) })).await;
    let (id, _) = s.add(json!({ "name": "Shop", "kind": "web", "url": site.url, "every": 3600, "tries": 2, "contains": "Welcome" })).await;
    let m = s.until(id, "the first check", |m| m["state"] == "up").await;
    assert!(m["beats"][0][2].as_f64().unwrap() > 0.0);
    assert_eq!(m["day"], 100.0);

    // Once is not enough to wake anybody.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    site.status.store(503, Ordering::Relaxed);
    s.check(id).await;
    s.until(id, "doubt", |m| m["state"] == "unsure").await;
    assert!(site.messages().is_empty());
    tokio::time::sleep(Duration::from_millis(1100)).await;
    s.check(id).await;
    let m = s.until(id, "down", |m| m["state"] == "down").await;
    assert_eq!(m["reason"], "it answered 503 (Service Unavailable)");
    wait("the bad news", || site.messages().len() == 1).await;
    assert_eq!(site.messages()[0]["title"], "Shop is down");
    assert_eq!(site.messages()[0]["tone"], "down");

    let config = hub::Config { listen: String::new(), data: s.w.dir.path().join("data"), web: s.w.dir.path().join("web"), public_url: None, relay_to_itself: None, app: false };
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let again = hub::Hub::open(config, l.local_addr().unwrap()).unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(hub::serve(again, l));
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let v: Value = s.w.http.get(format!("{url}/api/monitors")).header("cookie", &s.cookie).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["monitors"][0]["state"], "down");
    assert_eq!(site.messages().len(), 1);

    site.status.store(200, Ordering::Relaxed);
    s.check(id).await;
    s.until(id, "up again", |m| m["state"] == "up").await;
    wait("the good news", || site.messages().len() == 2).await;
    assert_eq!(site.messages()[1]["title"], "Shop is back");
    let (_, h) = s.ask("GET", &format!("/monitors/{id}/history?hours=24"), json!(null)).await;
    assert_eq!(h["incidents"].as_array().unwrap().len(), 1);
    assert!(h["incidents"][0]["ended"].is_i64());
    assert!(h["uptime"]["week"].as_f64().unwrap() < 100.0);
    assert!(!h["points"].as_array().unwrap().is_empty() && h["days"].as_array().unwrap().len() == 1);
    let (_, long) = s.ask("GET", &format!("/monitors/{id}/history?hours=2160"), json!(null)).await;
    assert!(long["points"][0]["ms"].as_f64().unwrap() > 0.0);

    let quiet = json!({ "name": "Shop", "kind": "web", "url": site.url, "every": 3600, "tries": 1, "lacks": "Welcome", "quiet_until": 9_999_999_999i64 });
    assert_eq!(s.ask("PUT", &format!("/monitors/{id}"), quiet).await.0, 204);
    let m = s.until(id, "the unwanted word", |m| m["state"] == "down").await;
    assert_eq!(m["reason"], "the page contains “Welcome”");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(site.messages().len(), 2);
    assert_eq!(s.ask("DELETE", &format!("/monitors/{id}"), json!(null)).await.0, 204);
    assert_eq!(s.ask("DELETE", &format!("/channels/{}", c["id"]), json!(null)).await.0, 204);
    assert_eq!(s.ask("GET", "/monitors", json!(null)).await.1["monitors"], json!([]));
}

#[tokio::test]
async fn ports_names_and_what_is_wrong() {
    let s = Seat::new().await;
    let open = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = open.local_addr().unwrap().port();
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let base = json!({ "name": "x", "every": 3600, "tries": 1, "timeout": 3 });
    let with = |more: Value| {
        let mut b = base.clone();
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b
    };
    let (a, _) = s.add(with(json!({ "kind": "port", "host": "127.0.0.1", "port": port }))).await;
    let (b, _) = s.add(with(json!({ "kind": "port", "host": "127.0.0.1", "port": closed }))).await;
    let (c, _) = s.add(with(json!({ "kind": "web", "url": format!("http://127.0.0.1:{closed}/") }))).await;
    s.until(a, "the open port", |m| m["state"] == "up").await;
    assert_eq!(s.until(b, "the closed port", |m| m["state"] == "down").await["reason"], "the port is closed");
    assert_eq!(s.until(c, "the closed site", |m| m["state"] == "down").await["reason"], "it refuses connections");

    let dns = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let server = dns.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let mut b = [0; 512];
        while let Ok((_, from)) = dns.recv_from(&mut b).await {
            let end = 12 + b[12..].iter().position(|x| *x == 0).unwrap() + 5;
            let mut a = b[..end].to_vec();
            a[2..12].copy_from_slice(&[0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]);
            a.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, 7]);
            dns.send_to(&a, from).await.unwrap();
        }
    });
    let (d, _) = s.add(with(json!({ "kind": "dns", "host": "shop.example", "record": "A", "server": server, "expect": "192.0.2.7" }))).await;
    let (e, _) = s.add(with(json!({ "kind": "dns", "host": "shop.example", "record": "A", "server": server, "expect": "192.0.2.8" }))).await;
    s.until(d, "the right address", |m| m["state"] == "up").await;
    assert_eq!(s.until(e, "the wrong address", |m| m["state"] == "down").await["reason"], "it points to 192.0.2.7 instead");

    let (p, _) = s.add(with(json!({ "kind": "ping", "host": "127.0.0.1" }))).await;
    let m = s.until(p, "a ping", |m| m["state"] != "waiting").await;
    // Not every machine lets ordinary users ping.
    assert!(m["state"] == "up" || m["reason"].as_str().unwrap().contains("may not send pings"), "{m}");

    for wrong in [json!({ "kind": "web", "url": "ftp://x" }), json!({ "kind": "port", "host": "", "port": 1 }), json!({ "kind": "web", "url": "https://a", "name": " " })] {
        assert_eq!(s.ask("POST", "/monitors", with(wrong)).await.0, 400);
    }
}

#[tokio::test]
async fn jobs_call_and_are_missed() {
    let (s, site) = (Seat::new().await, Site::new().await);
    s.ask("POST", "/channels", json!({ "name": "Hook", "kind": "webhook", "url": format!("{}/hook", site.url) })).await;
    let (id, token) = s.add(json!({ "name": "Backup", "kind": "heartbeat", "every": 5, "grace": 0 })).await;
    assert_eq!(s.monitor(id).await["state"], "waiting");
    let call = || s.w.http.get(format!("{}/api/beat/{token}", s.w.url)).send();
    assert_eq!(call().await.unwrap().status(), 200);
    assert_eq!(s.w.http.get(format!("{}/api/beat/wrong", s.w.url)).send().await.unwrap().status(), 404);
    s.until(id, "the first call", |m| m["state"] == "up").await;
    for _ in 0..2 {
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    let m = s.until(id, "the missing call", |m| m["state"] == "down").await;
    assert!(m["reason"].as_str().unwrap().starts_with("it did not call for"));
    call().await.unwrap();
    s.until(id, "life", |m| m["state"] == "up").await;
    wait("both messages", || site.messages().len() == 2).await;
}

#[tokio::test]
async fn a_server_sends_its_numbers() {
    let (s, site) = (Seat::new().await, Site::new().await);
    s.ask("POST", "/channels", json!({ "name": "Hook", "kind": "webhook", "url": format!("{}/hook", site.url) })).await;
    let (id, token) = s.add(json!({ "name": "db-1", "kind": "server", "every": 60, "limits": { "cpu": 90, "memory": 90, "disk": 90, "minutes": 1 } })).await;
    let url = format!("{}/api/agent/{token}", s.w.url);
    let block = |up: u32, busy: u32, used: u32| {
        format!(
            "@facts\nhost db-1\nkernel 6.1\nsystem Debian 13\n@end\n@uptime\n{up}.0 1.0\n0.5 0.4 0.3 1/100 1\n@stat\ncpu {busy} 0 0 {} 0 0 0 0 0 0\n@memory\nMemTotal: 1000 kB\nMemAvailable: 600 kB\n@net\n  eth0: {up} 0 0 0 0 0 0 0 {up} 0 0 0 0 0 0 0\n@disks\n@space\nFilesystem Type 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 ext4 1000 {used} {} {used}% /\n@end\n",
            up * 100 - busy, 1000 - used
        )
    };
    for text in [block(100, 0, 500), block(160, 600, 950)] {
        assert_eq!(s.w.http.post(&url).body(text).send().await.unwrap().status(), 200);
        tokio::time::sleep(Duration::from_millis(1050)).await;
    }
    let m = s.monitor(id).await;
    assert_eq!((&m["state"], &m["facts"]["system"]), (&json!("up"), &json!("Debian 13")));
    assert_eq!(m["sample"]["cpu"]["used"].as_f64().unwrap().round(), 10.0);
    assert_eq!(m["troubles"][0]["kind"], "disk");
    wait("the warning", || site.messages().len() == 1).await;
    assert_eq!(site.messages()[0]["title"], "db-1: disk is nearly full");
    assert_eq!(s.w.http.post(&url).body(block(220, 700, 500)).send().await.unwrap().status(), 200);
    wait("the end of it", || site.messages().len() == 2).await;
    assert_eq!(site.messages()[1]["title"], "db-1: disk is fine again");
    let (_, h) = s.ask("GET", &format!("/monitors/{id}/history"), json!(null)).await;
    assert_eq!(h["numbers"][0]["disk"], 95.0);

    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let tab = home.path().join("tab");
    std::fs::write(&tab, "5 4 * * * something else\n").unwrap();
    std::fs::write(bin.join("crontab"), format!("#!/bin/sh\nif [ \"$1\" = -l ]; then cat {0}; else cat > {0}.new; mv {0}.new {0}; fi\n", tab.display())).unwrap();
    std::fs::write(bin.join("docker"), "#!/bin/sh\nprintf 'web\\trunning\\tUp 1 minute\\n'\n").unwrap();
    for f in ["crontab", "docker"] {
        std::fs::set_permissions(bin.join(f), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let sh = |script: String| {
        let mut c = tokio::process::Command::new("/bin/sh");
        c.arg("-c").arg(script).env("HOME", home.path()).env("PATH", &path).env("NO_PROXY", "127.0.0.1").env("no_proxy", "127.0.0.1");
        async move { c.output().await.unwrap() }
    };
    let (real, token) = s.add(json!({ "name": "real", "kind": "server", "every": 60, "containers": true })).await;
    let url = format!("{}/api/agent/{token}", s.w.url);
    for _ in 0..2 {
        let o = sh(insight::install_agent(&url, true)).await;
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        tokio::time::sleep(Duration::from_millis(1100)).await;
    }
    let m = s.monitor(real).await;
    assert!(m["sample"]["memory"]["total"].as_u64().unwrap() > 0 && !m["sample"]["volumes"].as_array().unwrap().is_empty(), "{m}");
    assert_eq!(m["sample"]["processes"], json!([]));
    assert_eq!(m["container_report"]["list"][0]["name"], "web", "the second round has the containers the hub asked for");
    let lines = std::fs::read_to_string(&tab).unwrap();
    assert_eq!(lines.lines().count(), 2, "{lines}");
    let o = sh(insight::install_agent(&url.replace(&token, "wrong"), false)).await;
    assert_eq!(o.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&o.stderr).contains("cannot reach"));
    assert!(sh(insight::remove_agent()).await.status.success());
    assert_eq!(std::fs::read_to_string(&tab).unwrap(), "5 4 * * * something else\n");
    assert!(!home.path().join(".config/hub-agent").exists());
}

#[tokio::test]
async fn containers_that_stop_are_told() {
    let (s, site) = (Seat::new().await, Site::new().await);
    s.ask("POST", "/channels", json!({ "name": "Hook", "kind": "webhook", "url": format!("{}/hook", site.url) })).await;
    let (id, token) = s.add(json!({ "name": "app-1", "kind": "server", "every": 60, "containers": true })).await;
    let url = format!("{}/api/agent/{token}", s.w.url);
    let send = |list: &str| s.w.http.post(&url).body(format!("@uptime\n1.0 1.0\n@end\n@containers\n{list}@end\n")).send();
    let r = send("web\trunning\tUp 1 minute\ndb\trunning\tUp 1 minute\nonce\texited\tExited (0) 1 day ago\n").await.unwrap();
    assert_eq!(r.text().await.unwrap(), "ok containers\n");
    let m = s.monitor(id).await;
    assert_eq!(m["container_report"]["list"].as_array().unwrap().len(), 3, "{m}");
    assert_eq!(m["troubles"], json!([]), "one that never ran is not missed");

    send("web\trunning\tUp 2 minutes (unhealthy)\ndb\texited\tExited (137) 5 seconds ago\nonce\texited\tExited (0) 1 day ago\n").await.unwrap();
    wait("two warnings", || site.messages().len() == 2).await;
    let mut titles: Vec<_> = site.messages().iter().map(|m| m["title"].as_str().unwrap().to_owned()).collect();
    titles.sort();
    assert_eq!(titles, ["app-1: db stopped", "app-1: web is unhealthy"]);
    assert_eq!(s.monitor(id).await["troubles"].as_array().unwrap().len(), 2);

    send("web\trunning\tUp 3 minutes (healthy)\n").await.unwrap();
    wait("one is back", || site.messages().len() == 3).await;
    assert_eq!(site.messages()[2]["title"], "app-1: web is healthy again");
    assert_eq!(s.monitor(id).await["troubles"], json!([]), "a removed one is not missed");

    send("closed\n").await.unwrap();
    wait("the warning", || site.messages().len() == 4).await;
    assert_eq!(site.messages()[3]["title"], "app-1: containers cannot be read");

    let mut m = s.monitor(id).await;
    m["containers"] = json!(false);
    assert_eq!(s.ask("PUT", &format!("/monitors/{id}"), m).await.0, 204);
    let r = send("").await.unwrap();
    assert_eq!(r.text().await.unwrap(), "ok\n");
    let m = s.monitor(id).await;
    assert_eq!((&m["troubles"], &m["container_report"]), (&json!([]), &json!(null)));
}

#[tokio::test]
async fn a_server_tells_how_it_is_locked() {
    let (s, site) = (Seat::new().await, Site::new().await);
    s.ask("POST", "/channels", json!({ "name": "Hook", "kind": "webhook", "url": format!("{}/hook", site.url) })).await;
    let (id, token) = s.add(json!({ "name": "db-1", "kind": "server", "every": 60, "security": true })).await;
    let (quiet, quiet_token) = s.add(json!({ "name": "db-2", "kind": "server", "every": 60 })).await;
    let send = |token: &str, text: String| s.w.http.post(format!("{}/api/agent/{token}/security", s.w.url)).body(text).send();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let facts = |keys: &str, updates: &str| {
        format!(
            "@security\nroot yes\n@ssh\npasswordauthentication yes\npermitrootlogin yes\n@accounts\nroot 0 /bin/bash\n@keys\n{keys}@files\n\
             0000000000000000000000000000000000000000000000000000000000000001  /root/.ssh/authorized_keys\n@firewall\nufw\n@guard\nfail2ban\n{updates}@end\n"
        )
    };
    let key = "root\t256\tSHA256:aaa\tlaptop (ED25519)\n";
    let login = |at: u64, how: &str, from: &str| format!("{at}.5 db sshd[{at}]: Accepted {how} for root from {from} port 5 ssh2\n");
    let first = format!("@zone +0000\n@logins\n{}{}", login(now - 30, "publickey", "1.1.1.1"), facts(key, "@updates\nall 3\nsecurity 2\nauto no\n"));
    assert_eq!(send(&token, first).await.unwrap().status(), 200);
    assert_eq!(send(&quiet_token, facts(key, "")).await.unwrap().status(), 200);
    assert_eq!(send("wrong", facts(key, "")).await.unwrap().status(), 404);
    wait("the first word", || site.messages().len() == 2).await;
    let titles = || site.messages().iter().map(|m| m["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert!(titles().contains(&"db-1: its security is watched now".to_owned()) && titles().contains(&"db-1: security updates wait".to_owned()), "{:?}", titles());
    let told = site.messages().into_iter().find(|m| m["title"] == "db-1: its security is watched now").unwrap();
    assert_eq!(told["text"], "To look at: The administrator can log in with a password; 2 security updates wait.");

    // The same again changes nothing. A new key and a new address do; updates were not counted and stay as they were.
    assert_eq!(send(&token, format!("@logins\n{}", login(now - 20, "publickey", "1.1.1.1"))).await.unwrap().status(), 200);
    let more = format!("{key}root\t256\tSHA256:bbb\t (ED25519)\n");
    let second = format!("@logins\n{}{}", login(now - 10, "publickey", "2.2.2.2"), facts(&more, "").replace("0001  /root", "0002  /root"));
    assert_eq!(send(&token, second).await.unwrap().status(), 200);
    wait("the changes", || site.messages().len() == 3).await;
    assert_eq!(site.messages()[2]["title"], "db-1: 2 things changed");
    assert_eq!(site.messages()[2]["text"], "\u{2022} root logged in from a new address\n\u{2022} New SSH key for root");

    let guesses: String = (0..6).map(|i| format!("{}.0 db sshd[{i}]: Failed password for root from 3.3.3.3 port 9 ssh2\n", now - 9)).collect();
    assert_eq!(send(&token, format!("@logins\n{guesses}{}", login(now - 5, "password", "3.3.3.3"))).await.unwrap().status(), 200);
    wait("the alarm", || site.messages().len() == 4).await;
    assert_eq!(site.messages()[3]["title"], "db-1: root logged in after 6 wrong tries");
    assert_eq!(site.messages()[3]["tone"], "down");

    let (_, v) = s.ask("GET", &format!("/monitors/{id}/security"), json!(null)).await;
    assert_eq!((&v["facts"]["security_updates"], &v["failed_day"], v["facts"]["keys"].as_array().unwrap().len()), (&json!(2), &json!(6), 2));
    assert_eq!(v["findings"][0]["id"], "ssh_passwords");
    assert_eq!(v["findings"][0]["fix"], "keys_only");
    let events: Vec<_> = v["events"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap()).collect();
    assert_eq!(events, ["root logged in after 6 wrong tries", "New SSH key for root", "root logged in from a new address", "Watching began"]);
    assert_eq!(v["logins"].as_array().unwrap().len(), 3);
    assert_eq!(s.monitor(id).await["troubles"][0]["kind"], "updates");
    let (_, v) = s.ask("GET", &format!("/monitors/{quiet}/security"), json!(null)).await;
    assert_eq!((&v["facts"], v["events"].as_array().unwrap().len()), (&json!(null), 0));
}

#[tokio::test]
async fn ways_to_be_told() {
    let (s, site) = (Seat::new().await, Site::new().await);
    let hook = format!("{}/hook", site.url);
    // The keys of a browser, from RFC 8291.
    let browser = |url: &str| {
        json!({ "name": "This Mac", "kind": "push", "endpoint": url, "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg" })
    };
    let (_, a) = s.ask("POST", "/channels", browser(&hook)).await;
    assert_eq!(s.ask("POST", &format!("/channels/{}/test", a["id"]), json!(null)).await.0, 204);
    {
        let got = site.got.lock().unwrap();
        assert_eq!(got[0].0["content-encoding"], "aes128gcm");
        assert!(got[0].0["authorization"].to_str().unwrap().starts_with("vapid t="));
        assert!(!String::from_utf8_lossy(&got[0].1).contains("works"));
    }
    s.ask("POST", "/channels", browser(&hook)).await;
    let (_, all) = s.ask("GET", "/channels", json!(null)).await;
    assert_eq!(all["channels"].as_array().unwrap().len(), 1);
    assert!(all["push_key"].as_str().unwrap().len() > 80 && all["channels"][0]["device"].is_string() && !all.to_string().contains(&hook));
    let (_, gone) = s.ask("POST", "/channels", browser(&format!("{}/gone", site.url))).await;
    assert_eq!(s.ask("POST", &format!("/channels/{}/test", gone["id"]), json!(null)).await.0, 400);
    assert_eq!(s.ask("GET", "/channels", json!(null)).await.1["channels"].as_array().unwrap().len(), 1);

    let (_, d) = s.ask("POST", "/channels", json!({ "name": "Discord", "kind": "discord", "url": hook })).await;
    let id = d["id"].as_i64().unwrap();
    let (_, all) = s.ask("GET", "/channels", json!(null)).await;
    let mut shown = all["channels"][1].clone();
    assert_eq!(shown["url"], "••••••••");
    shown["name"] = "Team".into();
    assert_eq!(s.ask("PUT", &format!("/channels/{id}"), shown).await.0, 204);
    assert_eq!(s.ask("POST", &format!("/channels/{id}/test"), json!(null)).await.0, 204);
    assert!(site.messages().last().unwrap()["content"].as_str().unwrap().contains("It works"));
    let (_, n) = s.ask("POST", "/channels", json!({ "name": "Phone", "kind": "ntfy", "url": format!("{hook}/topic") })).await;
    s.ask("POST", &format!("/channels/{}/test", n["id"]), json!(null)).await;
    assert_eq!(site.messages().last().unwrap()["topic"], "topic");

    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let letter = tokio::spawn(async move {
        let (c, _) = l.accept().await.unwrap();
        let (r, mut w) = c.into_split();
        let mut lines = BufReader::new(r).lines();
        let (mut all, mut body) = (String::new(), false);
        w.write_all(b"220 test\r\n").await.unwrap();
        while let Ok(Some(l)) = lines.next_line().await {
            all += &l;
            all.push('\n');
            let answer: &[u8] = match l.as_str() {
                "." => { body = false; b"250 taken\r\n" }
                _ if body => continue,
                "DATA" => { body = true; b"354 go on\r\n" }
                "QUIT" => break,
                _ => b"250 ok\r\n",
            };
            w.write_all(answer).await.unwrap();
        }
        all
    });
    let mail = json!({ "name": "Mail", "kind": "email", "host": "127.0.0.1", "port": port, "security": "none", "from": "Hub <hub@example.com>", "to": "a@example.com, b@example.com" });
    let (_, m) = s.ask("POST", "/channels", mail).await;
    let (code, v) = s.ask("POST", &format!("/channels/{}/test", m["id"]), json!(null)).await;
    assert_eq!(code, 204, "{v}");
    let letter = letter.await.unwrap();
    assert!(letter.contains("Subject: It works") && letter.contains("RCPT TO:<b@example.com>"), "{letter}");
    assert_eq!(s.ask("POST", "/channels", json!({ "name": "x", "kind": "email", "host": "h", "port": 25, "security": "none", "from": "nobody", "to": "" })).await.0, 400);
}

#[tokio::test]
async fn strangers_see_only_the_status_page() {
    let (s, site) = (Seat::new().await, Site::new().await);
    let page = || async { s.w.http.get(format!("{}/status", s.w.url)).send().await.unwrap() };
    assert_eq!(page().await.status(), 404);
    let (id, _) = s.add(json!({ "name": "Shop <b>", "kind": "web", "url": site.url, "every": 3600 })).await;
    s.add(json!({ "name": "Secret", "kind": "web", "url": site.url, "every": 3600 })).await;
    s.until(id, "a check", |m| m["state"] == "up").await;
    assert_eq!(s.ask("PUT", "/status", json!({ "on": true, "title": "Our servers", "monitors": [id] })).await.0, 200);
    let r = page().await;
    assert_eq!(r.status(), 200);
    let text = r.text().await.unwrap();
    assert!(text.contains("Shop &lt;b&gt;") && text.contains("Everything works") && !text.contains("Secret") && !text.contains(&site.url));
    for path in ["/api/monitors", "/api/channels", "/api/status", "/api/monitors/1/history"] {
        assert_eq!(s.w.http.get(format!("{}{path}", s.w.url)).send().await.unwrap().status(), 401, "{path}");
    }
}
