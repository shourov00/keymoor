#![allow(dead_code)]

use axum::{routing::get, Json, Router};
use base64::{prelude::BASE64_URL_SAFE_NO_PAD as B64, Engine};
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::process::Command;

pub struct Cloud {
    pub url: String,
    key: EncodingKey,
    rt: tokio::runtime::Runtime,
    pub database: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

fn openssl(args: &[&str]) -> Vec<u8> {
    let o = Command::new("openssl").args(args).output().expect("openssl is installed");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}
pub fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s))
}

impl Cloud {
    pub fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pem = dir.path().join("k.pem");
        let pem = pem.to_str().unwrap();
        openssl(&["genrsa", "-traditional", "-out", pem, "2048"]);
        let modulus = String::from_utf8(openssl(&["rsa", "-in", pem, "-noout", "-modulus"])).unwrap();
        let n = B64.encode(hex::decode(modulus.trim().trim_start_matches("Modulus=")).unwrap());
        let jwks = json!({ "keys": [{ "kty": "RSA", "kid": "k1", "use": "sig", "alg": "RS256", "n": n, "e": "AQAB" }] });
        let key = EncodingKey::from_rsa_pem(&std::fs::read(pem).unwrap()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let database = dir.path().join("server.db");
        let url = rt.block_on(async {
            let provider = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", provider.local_addr().unwrap());
            let keys = move || {
                let k = jwks.clone();
                async move { Json(k) }
            };
            tokio::spawn(async move { axum::serve(provider, Router::new().route("/auth/keys", get(keys))).await.unwrap() });
            let app = server::App::new(server::Config {
                database: database.to_str().unwrap().into(),
                apple_audiences: vec!["com.example.app".into()],
                google_audiences: vec!["google-client".into()],
                apple_url: base.clone(),
                google_keys_url: format!("{base}/auth/keys"),
                apple_key: None,
                trust_proxy: false,
                quota: 4 << 20,
                links: server::Links { app_name: "A <b>".into(), scheme: "testapp".into(), app_ids: vec!["TEAM.app".into()] },
            })
            .unwrap();
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", l.local_addr().unwrap());
            tokio::spawn(server::serve(app, l));
            url
        });
        Self { url, key, rt, database, _dir: dir }
    }
    pub fn sign(&self, claims: &Value) -> String {
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some("k1".into());
        encode(&h, claims, &self.key).unwrap()
    }
    pub fn token(&self, provider: &str, who: &str, nonce: &str) -> String {
        let (iss, aud) = if provider == "apple" { ("https://appleid.apple.com", "com.example.app") } else { ("https://accounts.google.com", "google-client") };
        self.sign(&json!({ "iss": iss, "aud": aud, "sub": who, "nonce": sha(nonce), "exp": now() + 600, "iat": now() }))
    }
    pub fn http(&self, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> (u16, Value) {
        self.rt.block_on(async {
            let mut r = reqwest::Client::new().request(method.parse().unwrap(), format!("{}{path}", self.url));
            if let Some(t) = token {
                r = r.bearer_auth(t);
            }
            if let Some(b) = body {
                r = r.json(&b);
            }
            let r = r.send().await.unwrap();
            let status = r.status().as_u16();
            let text = r.text().await.unwrap();
            (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
        })
    }
    pub fn session(&self, who: &str) -> String {
        let nonce = "0123456789abcdef-nonce";
        let body = json!({ "id_token": self.token("google", who, nonce), "nonce": nonce, "device": "test" });
        self.http("POST", "/v1/auth/google", None, Some(body)).1["token"].as_str().unwrap().into()
    }
    pub fn wait<T>(&self, f: impl std::future::Future<Output = T>) -> T {
        self.rt.block_on(f)
    }
}
