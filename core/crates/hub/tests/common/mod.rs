#![allow(dead_code)]

use futures::{SinkExt, StreamExt};
use hub::{Config, Hub};
use reqwest::{Client, Response, StatusCode};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

pub struct World {
    pub dir: tempfile::TempDir,
    pub hub: Arc<Hub>,
    pub url: String,
    pub http: Client,
}
impl World {
    pub async fn new(change: impl FnOnce(&mut Config)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let web = dir.path().join("web");
        std::fs::create_dir(&web).unwrap();
        std::fs::write(web.join("index.html"), "<title>app</title>").unwrap();
        std::fs::create_dir(web.join("assets")).unwrap();
        std::fs::write(web.join("assets/a.js"), "1").unwrap();
        let mut config = Config { listen: String::new(), data: dir.path().join("data"), web, public_url: None, relay_to_itself: None, app: false };
        change(&mut config);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = listener.local_addr().unwrap();
        let hub = Hub::open(config, local).unwrap();
        tokio::spawn(hub::serve(hub.clone(), listener));
        // The proxies of the machine the tests run on are none of the hub's business.
        Self { dir, hub, url: format!("http://{local}"), http: Client::builder().no_proxy().build().unwrap() }
    }
    pub fn key(&self) -> String {
        self.hub.sign_in_address().split_once("#key=").unwrap().1.to_owned()
    }
    pub async fn post_key(&self, key: &str, origin: &str) -> Response {
        self.http.post(format!("{}/api/session", self.url)).header("origin", origin).json(&json!({ "key": key, "label": "Firefox" })).send().await.unwrap()
    }
    pub async fn sign_in(&self) -> String {
        let r = self.post_key(&self.key(), &self.url).await;
        assert_eq!(r.status(), 200);
        r.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_owned()
    }
    pub async fn get(&self, path: &str, cookie: &str) -> (StatusCode, Value) {
        let r = self.http.get(format!("{}{path}", self.url)).header("cookie", cookie).send().await.unwrap();
        (r.status(), r.json().await.unwrap_or_default())
    }
    pub async fn socket(&self, cookie: &str, origin: &str) -> Result<tokio_tungstenite::WebSocketStream<TcpStream>, u16> {
        self.socket_at("/api/relay", cookie, origin).await
    }
    pub async fn socket_at(&self, path: &str, cookie: &str, origin: &str) -> Result<tokio_tungstenite::WebSocketStream<TcpStream>, u16> {
        let mut r = format!("{}{path}", self.url.replace("http", "ws")).into_client_request().unwrap();
        r.headers_mut().insert("cookie", cookie.parse().unwrap());
        r.headers_mut().insert("origin", origin.parse().unwrap());
        let tcp = TcpStream::connect(self.url.trim_start_matches("http://")).await.unwrap();
        match tokio_tungstenite::client_async(r, tcp).await {
            Ok((s, _)) => Ok(s),
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) => Err(r.status().as_u16()),
            Err(e) => panic!("{e}"),
        }
    }
    pub async fn relay(&self, cookie: &str, host: &str, port: u16) -> (Value, tokio_tungstenite::WebSocketStream<TcpStream>) {
        let mut s = self.socket(cookie, &self.url).await.unwrap();
        s.send(Message::text(json!({ "host": host, "port": port }).to_string())).await.unwrap();
        let answer = s.next().await.unwrap().unwrap();
        (serde_json::from_str(answer.to_text().unwrap()).unwrap(), s)
    }
}
