#![allow(dead_code)]

use axum::extract::{Form, State};
use axum::http::StatusCode;
use axum::{routing::post, Json, Router};
use base64::{prelude::BASE64_URL_SAFE_NO_PAD as B64, Engine};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PROJECT: &str = "demo-moor";
const RULES: &str = include_str!("../../../../../services/firebase/firestore.rules");
const EVERYONE: &str = include_str!("../../../../../services/firebase/everyone.rules");

pub struct Google {
    emulator: Child,
    pub endpoints: core_ffi::Endpoints,
    pub database: String,
    /// Refresh tokens that no longer work, and accounts that were deleted.
    pub ended: Arc<Mutex<Vec<String>>>,
    rt: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
}

/// Each sign-in gets a time of its own.
fn next_time() -> i64 {
    static N: AtomicI64 = AtomicI64::new(0);
    super::support::now() as i64 - 5000 + N.fetch_add(1, Ordering::Relaxed)
}
fn token(uid: &str, time: i64) -> String {
    let now = super::support::now();
    let claims = json!({
        "iss": format!("https://securetoken.google.com/{PROJECT}"), "aud": PROJECT, "sub": uid, "user_id": uid,
        "auth_time": time, "iat": now, "exp": now + 3600, "firebase": { "identities": {}, "sign_in_provider": "google.com" },
    });
    format!("{}.{}.", B64.encode(r#"{"alg":"none","typ":"JWT"}"#), B64.encode(claims.to_string()))
}
type Ended = State<Arc<Mutex<Vec<String>>>>;
/// The "ID token" of Google is just the account's name here.
async fn sign_in(Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    let who = body["postBody"].as_str().unwrap().split('&').find_map(|p| p.strip_prefix("id_token=")).unwrap().to_owned();
    if who == "stranger" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": { "code": 400, "message": "INVALID_IDP_RESPONSE : no" } })));
    }
    let time = next_time();
    (StatusCode::OK, Json(json!({ "localId": who, "email": format!("{who}@example.com"), "idToken": token(&who, time), "refreshToken": format!("refresh-{who}-{time}"), "expiresIn": "3600" })))
}
async fn delete(State(ended): Ended, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    let claims: Value = serde_json::from_slice(&B64.decode(body["idToken"].as_str().unwrap().split('.').nth(1).unwrap()).unwrap()).unwrap();
    ended.lock().unwrap().push(claims["sub"].as_str().unwrap().into());
    (StatusCode::OK, Json(json!({})))
}
async fn refresh(State(ended): Ended, Form(f): Form<HashMap<String, String>>) -> (StatusCode, Json<Value>) {
    let t = &f["refresh_token"];
    if ended.lock().unwrap().contains(t) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": { "code": 400, "message": "TOKEN_EXPIRED" } })));
    }
    let (who, time) = t.strip_prefix("refresh-").and_then(|t| t.split_once('-')).unwrap();
    if ended.lock().unwrap().iter().any(|e| e == who) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": { "code": 400, "message": "USER_NOT_FOUND" } })));
    }
    (StatusCode::OK, Json(json!({ "id_token": token(who, time.parse().unwrap()), "user_id": who, "refresh_token": t, "expires_in": "3600" })))
}

fn jar() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("FIRESTORE_EMULATOR_JAR") {
        return Some(p.into());
    }
    let dir = std::path::PathBuf::from(std::env::var_os("HOME")?).join(".cache/firebase/emulators");
    let mut all: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".jar")).collect();
    all.sort();
    all.pop()
}

impl Google {
    /// `owner` is the account the rules allow. Nothing if the emulator is not installed.
    pub fn start(owner: &str) -> Option<Self> {
        Self::with_rules(&RULES.replace("YOUR-ACCOUNT-ID", owner))
    }
    pub fn start_for_everyone() -> Option<Self> {
        Self::with_rules(EVERYONE)
    }
    fn with_rules(text: &str) -> Option<Self> {
        let Some(jar) = jar() else {
            assert!(std::env::var_os("CI").is_none(), "the Firestore emulator is missing");
            eprintln!("skipped: no Firestore emulator (see FIRESTORE_EMULATOR_JAR)");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        let rules = dir.path().join("firestore.rules");
        std::fs::write(&rules, text).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut java = Command::new("java");
        java.arg("-jar").arg(jar).args(["--host", "127.0.0.1", "--port", &port.to_string(), "--rules"]).arg(&rules);
        let emulator = java.current_dir(dir.path()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("java is installed");
        for i in 0.. {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            assert!(i < 300, "the emulator does not start");
            std::thread::sleep(Duration::from_millis(100));
        }
        let ended = Arc::new(Mutex::new(vec![]));
        let rt = tokio::runtime::Runtime::new().unwrap();
        let app = Router::new().route("/v1/accounts:signInWithIdp", post(sign_in)).route("/v1/token", post(refresh)).route("/v1/accounts:delete", post(delete)).with_state(ended.clone());
        let sign_in = rt.block_on(async {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", l.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
            url
        });
        let database = format!("http://127.0.0.1:{port}");
        let endpoints = core_ffi::Endpoints { firestore: database.clone(), identity: sign_in.clone(), token: sign_in };
        Some(Self { emulator, endpoints, database, ended, rt, _dir: dir })
    }
    pub fn wait<T>(&self, f: impl Future<Output = T>) -> T {
        self.rt.block_on(f)
    }
    /// Talks to the database directly: as an account that signed in at time 1000, as nobody, or past the rules.
    pub fn call(&self, who: Option<&str>, path: &str, body: Value) -> (u16, Value) {
        self.wait(async {
            let r = reqwest::Client::new().post(format!("{}/v1/{path}", self.database)).json(&body);
            let r = match who {
                Some("owner") => r.bearer_auth("owner"),
                Some(w) => r.bearer_auth(token(w, 1000)),
                None => r,
            };
            let r = r.send().await.unwrap();
            (r.status().as_u16(), r.json().await.unwrap_or_default())
        })
    }
    pub fn everything(&self, account: &str) -> Value {
        self.call(Some("owner"), &format!("projects/{PROJECT}/databases/(default)/documents/users/{account}:runQuery"), json!({ "structuredQuery": { "from": [{ "collectionId": "records" }] } })).1
    }
}
impl Drop for Google {
    fn drop(&mut self) {
        let _ = self.emulator.kill();
        let _ = self.emulator.wait();
    }
}
