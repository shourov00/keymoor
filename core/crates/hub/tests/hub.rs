mod common;

use common::World;
use futures::{SinkExt, StreamExt};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

async fn echo() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut b = [0; 1000];
                while let Ok(n @ 1..) = s.read(&mut b).await {
                    s.write_all(&b[..n]).await.unwrap();
                    if &b[..n] == b"bye" {
                        return;
                    }
                }
            });
        }
    });
    port
}

#[tokio::test]
async fn a_browser_hands_an_account_to_the_app() {
    let w = World::new(|_| {}).await;
    let (app, other) = (w.sign_in().await, w.sign_in().await);
    let post = |path: &str, cookie: &str, origin: &str, body: Value| w.http.post(format!("{}{path}", w.url)).header("cookie", cookie).header("origin", origin).json(&body).send();
    assert_eq!(w.get("/api/handoff", &app).await.0, 404);
    assert_eq!(post("/api/handoff", "", &w.url, json!({})).await.unwrap().status(), 401);
    let old: Value = post("/api/handoff", &app, &w.url, json!({})).await.unwrap().json().await.unwrap();
    let new: Value = post("/api/handoff", &app, &w.url, json!({})).await.unwrap().json().await.unwrap();
    assert_eq!(w.get("/api/handoff", &app).await.0, 204);
    let answer = |secret: &Value| json!({ "secret": secret, "answer": { "account": { "uid": "u" } } });
    // The browser has no session. An old, a wrong or a strange page's answer does not count.
    assert_eq!(post("/api/handoff/answer", "", &w.url, answer(&old["secret"])).await.unwrap().status(), 403);
    assert_eq!(post("/api/handoff/answer", "", &w.url, answer(&json!("x"))).await.unwrap().status(), 403);
    assert_eq!(post("/api/handoff/answer", "", "https://elsewhere.example", answer(&new["secret"])).await.unwrap().status(), 403);
    assert_eq!(post("/api/handoff/answer", "", &w.url, answer(&new["secret"])).await.unwrap().status(), 204);
    assert_eq!(post("/api/handoff/answer", "", &w.url, answer(&new["secret"])).await.unwrap().status(), 403);
    assert_eq!(w.get("/api/handoff", &other).await.0, 404);
    let (status, got) = w.get("/api/handoff", &app).await;
    assert_eq!((status.as_u16(), &got["account"]["uid"]), (200, &json!("u")));
    assert_eq!(w.get("/api/handoff", &app).await.0, 404);
}

#[tokio::test]
async fn signing_in_and_out() {
    let w = World::new(|_| {}).await;
    assert_eq!(w.get("/api/session", "").await.0, 401);
    assert_eq!(w.get("/api/session", "hub=nonsense").await.0, 401);
    assert_eq!(w.post_key("wrong", &w.url).await.status(), 403);
    assert_eq!(w.post_key(&w.key(), "https://elsewhere.example").await.status(), 403);

    let r = w.post_key(&w.key(), &w.url).await;
    let c = r.headers()["set-cookie"].to_str().unwrap();
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict") && !c.contains("Secure"), "{c}");
    let (one, two) = (w.sign_in().await, w.sign_in().await);
    let (status, list) = w.get("/api/sessions", &one).await;
    assert_eq!((status.as_u16(), list.as_array().unwrap().len()), (200, 3));
    let mine: Vec<_> = list.as_array().unwrap().iter().filter(|s| s["this"] == true).collect();
    assert_eq!((mine.len(), &mine[0]["label"]), (1, &json!("Firefox")));

    let out = |origin: Option<&str>| {
        let r = w.http.delete(format!("{}/api/session", w.url)).header("cookie", &two);
        origin.map_or(r.try_clone().unwrap(), |o| r.header("origin", o)).send()
    };
    assert_eq!(out(None).await.unwrap().status(), 403);
    assert_eq!(out(Some("https://elsewhere.example")).await.unwrap().status(), 403);
    assert_eq!(w.get("/api/session", &two).await.0, 200);
    assert_eq!(out(Some(&w.url)).await.unwrap().status(), 204);
    assert_eq!(w.get("/api/session", &two).await.0, 401);
    assert_eq!(w.get("/api/session", &one).await.0, 200);
}

#[tokio::test]
async fn guessing_is_slowed_but_never_locks_the_owner_out() {
    let w = World::new(|_| {}).await;
    for _ in 0..10 {
        assert_eq!(w.post_key("guess", &w.url).await.status(), 403);
    }
    assert_eq!(w.post_key("guess", &w.url).await.status(), 429);
    w.sign_in().await;
}

#[tokio::test]
async fn the_key_stays_the_same_and_private() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new(|_| {}).await;
    let file = w.dir.path().join("data/access-key");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_to_string(file).unwrap(), w.key());
    let cookie = w.sign_in().await;
    let db = rusqlite::Connection::open(w.dir.path().join("data/hub.db")).unwrap();
    let token: Vec<u8> = db.query_row("SELECT token FROM sessions", [], |r| r.get(0)).unwrap();
    assert!(token.len() == 32 && !cookie.as_bytes().windows(8).any(|p| token.windows(8).any(|t| t == p)));
}

#[tokio::test]
async fn the_relay_carries_bytes() {
    let w = World::new(|_| {}).await;
    let (cookie, port) = (w.sign_in().await, echo().await);
    let (answer, mut s) = w.relay(&cookie, "localhost", port).await;
    assert_eq!(answer, json!({}));
    let data: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
    let (mut send, mut recv) = s.split();
    let expected = data.clone();
    tokio::spawn(async move { for c in data.chunks(7000) { send.send(Message::binary(c.to_vec())).await.unwrap() } });
    let mut got = vec![];
    while got.len() < expected.len() {
        got.extend(recv.next().await.unwrap().unwrap().into_data());
    }
    assert_eq!(got, expected);

    let (_, mut b) = w.relay(&cookie, "127.0.0.1", port).await;
    b.send(Message::binary(b"bye".to_vec())).await.unwrap();
    assert_eq!(&b.next().await.unwrap().unwrap().into_data()[..], b"bye");
    assert!(b.next().await.unwrap().unwrap().is_close());
    s = w.relay(&cookie, "no-such-name.invalid", 22).await.1;
    drop(s);
    assert_eq!(w.relay(&cookie, "no-such-name.invalid", 22).await.0["error"], "dns");
    assert_eq!(w.relay(&cookie, "169.254.169.254", 80).await.0["error"], "blocked");
    let unused = { TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port() };
    assert_eq!(w.relay(&cookie, "127.0.0.1", unused).await.0["error"], "connect");
}

#[tokio::test]
async fn the_relay_is_for_signed_in_browsers_on_its_own_page() {
    let w = World::new(|_| {}).await;
    let (cookie, port) = (w.sign_in().await, echo().await);
    let mut s = w.socket("", &w.url).await.unwrap();
    let Message::Close(Some(why)) = s.next().await.unwrap().unwrap() else { panic!() };
    assert_eq!(u16::from(why.code), 4401);
    assert_eq!(w.socket(&cookie, "https://elsewhere.example").await.unwrap_err(), 403);

    let (_, mut open) = w.relay(&cookie, "127.0.0.1", port).await;
    let other = w.sign_in().await;
    let list = w.get("/api/sessions", &other).await.1;
    let id = list.as_array().unwrap().iter().find(|s| s["this"] == false).unwrap()["id"].as_str().unwrap().to_owned();
    let r = w.http.delete(format!("{}/api/sessions/{id}", w.url)).header("cookie", &other).header("origin", &w.url).send().await.unwrap();
    assert_eq!(r.status(), 204);
    let end = tokio::time::timeout(Duration::from_secs(5), open.next()).await.expect("the socket closes");
    assert!(!matches!(end, Some(Ok(Message::Binary(_)))));
}

#[tokio::test]
async fn a_public_hub_keeps_its_own_machine_out_of_reach() {
    let w = World::new(|c| c.public_url = Some("https://hub.example".into())).await;
    let port = echo().await;
    let r = w.post_key(&w.key(), &w.url).await;
    let c = r.headers()["set-cookie"].to_str().unwrap().to_owned();
    assert!(c.contains("Secure"));
    for host in ["127.0.0.1", "localhost", "[::1]", "::ffff:127.0.0.1"] {
        assert_eq!(w.relay(c.split(';').next().unwrap(), host, port).await.0["error"], "blocked", "{host}");
    }
    let w = World::new(|c| (c.public_url, c.relay_to_itself) = (Some("https://hub.example".into()), Some(true))).await;
    let c = w.sign_in().await;
    assert_eq!(w.relay(&c, "127.0.0.1", port).await.0, json!({}));
}

#[tokio::test]
async fn pages() {
    let w = World::new(|_| {}).await;
    let get = async |p: &str| w.http.get(format!("{}{p}", w.url)).send().await.unwrap();
    let r = get("/").await;
    assert!(r.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
    assert!(r.text().await.unwrap().contains("app"));
    assert!(get("/hosts/12").await.text().await.unwrap().contains("app"));
    assert_eq!(get("/hosts/12").await.headers()["cache-control"], "no-cache");
    assert_eq!(get("/assets/old.js").await.status(), 404);
    assert!(get("/assets/a.js").await.headers()["cache-control"].to_str().unwrap().contains("immutable"));
    assert_eq!(get("/api/nothing").await.status(), 404);
    assert_eq!(get("/../data/access-key").await.text().await.unwrap(), "<title>app</title>");
}

#[tokio::test]
async fn it_remembers_the_firebase_project() {
    let w = World::new(|_| {}).await;
    let c = w.sign_in().await;
    assert_eq!(w.get("/api/firebase", "").await.0, 401);
    assert_eq!(w.get("/api/firebase", &c).await, (StatusCode::OK, Value::Null));
    let put = |origin: String, body: Value| w.http.put(format!("{}/api/firebase", w.url)).header("cookie", &c).header("origin", origin).json(&body).send();
    let project = json!({ "project_id": "p", "api_key": "k", "auth_domain": "dropped" });
    assert_eq!(put("https://elsewhere.example".into(), project.clone()).await.unwrap().status(), 403);
    assert_eq!(put(w.url.clone(), json!({ "project_id": "p" })).await.unwrap().status(), 400);
    assert_eq!(put(w.url.clone(), project).await.unwrap().status(), 204);
    assert_eq!(w.get("/api/firebase", &c).await.1, json!({ "project_id": "p", "api_key": "k" }));
}
