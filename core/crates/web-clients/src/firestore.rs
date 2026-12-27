//! Sealed records live at `users/{account}/records` (`data`, `at`, `gone`); Google never gets a key.
//! Sign-ins live at `users/{account}/sessions`; the database rules shut out ended ones.

use base64::prelude::{BASE64_STANDARD as B64, BASE64_URL_SAFE_NO_PAD as URL64};
use base64::Engine;
use parking_lot::Mutex;
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

#[derive(Debug, thiserror::Error)]
pub enum FirebaseError {
    #[error("Google cannot be reached")]
    Offline,
    #[error("your Google sign-in has ended. Sign in again")]
    SignedOut,
    #[error("the database refuses access. Its rules must be published first")]
    Rules,
    #[error("today’s free allowance of the Firebase project is used up. Syncing goes on tomorrow")]
    Quota,
    #[error("changed on another device")]
    Conflict,
    #[error("{0}")]
    Refused(String),
}
type Result<T> = std::result::Result<T, FirebaseError>;

/// What identifies the project. None of this is secret; the database's rules protect the data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct FirebaseProject {
    pub project_id: String,
    pub api_key: String,
    pub auth_domain: String,
}
impl FirebaseProject {
    /// Reads what the Firebase console shows under "SDK setup and configuration", with or without
    /// the code around it.
    pub fn parse(text: &str) -> Option<Self> {
        let find = |name: &str| {
            let r = regex::Regex::new(&format!(r#"\b{name}\b["']?\s*[:=]\s*["']([^"'\s]+)["']"#)).ok()?;
            Some(r.captures(text)?[1].to_owned())
        };
        let (project_id, api_key) = (find("projectId").or_else(|| find("project_id"))?, find("apiKey").or_else(|| find("api_key"))?);
        let plain = |s: &str| s.len() < 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        // Always there, whatever other domains the project has.
        (plain(&project_id) && plain(&api_key)).then(|| Self { auth_domain: format!("{project_id}.firebaseapp.com"), project_id, api_key })
    }
}
/// Belongs in the vault: with the token, the account's sealed records can be read and replaced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirebaseAccount {
    pub uid: String,
    pub email: String,
    pub refresh_token: String,
}

#[derive(Clone, Debug)]
pub struct Endpoints {
    pub firestore: String,
    pub identity: String,
    pub token: String,
}
impl Default for Endpoints {
    fn default() -> Self {
        Self {
            firestore: "https://firestore.googleapis.com".into(),
            identity: "https://identitytoolkit.googleapis.com".into(),
            token: "https://securetoken.googleapis.com".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredRecord {
    pub id: String,
    /// Nothing for a deleted record.
    pub blob: Option<Vec<u8>>,
    /// Changes with every change of the record.
    pub tag: String,
    pub at: String,
}
pub struct Write {
    pub id: String,
    pub blob: Option<Vec<u8>>,
    pub base: Base,
}
/// One sign-in of the account. Times are unix seconds by Google's clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredSession {
    pub id: String,
    pub info: Vec<u8>,
    pub began: i64,
    /// The same as Google writes it.
    pub began_at: String,
    pub seen: i64,
    pub ended: Option<i64>,
    pub by: String,
    pub erase: bool,
    pub erased: bool,
}
pub enum Base {
    New,
    Version(String),
    Any,
}

pub fn earlier(at: &str, seconds: i64) -> String {
    moved(at, time::Duration::seconds(-seconds))
}
/// The next moment that Firestore can tell apart.
pub fn just_after(at: &str) -> String {
    moved(at, time::Duration::microseconds(1))
}
fn moved(at: &str, by: time::Duration) -> String {
    let t = time(at).and_then(|t| t.checked_add(by));
    t.and_then(|t| t.format(&time::format_description::well_known::Rfc3339).ok()).unwrap_or(at.into())
}
fn time(at: &str) -> Option<time::OffsetDateTime> {
    time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).ok()
}
pub fn unix_seconds(at: &str) -> Option<i64> {
    Some(time(at)?.unix_timestamp())
}
pub fn is_later(a: &str, than: &str) -> bool {
    time(a) > time(than)
}

#[derive(Clone)]
pub struct Firestore {
    http: Client,
    endpoints: Endpoints,
    pub project: FirebaseProject,
    pub account: FirebaseAccount,
    /// Good for an hour.
    token: Arc<Mutex<Option<(String, Instant)>>>,
    refused: Arc<AtomicBool>,
}

struct Answer {
    status: u16,
    body: Value,
}

async fn send(r: RequestBuilder) -> Result<Answer> {
    let work = async move {
        let r = r.timeout(Duration::from_secs(60)).send().await.map_err(|_| FirebaseError::Offline)?;
        let status = r.status().as_u16();
        let text = r.bytes().await.map_err(|_| FirebaseError::Offline)?;
        Ok(Answer { status, body: serde_json::from_slice(&text).unwrap_or_default() })
    };
    // In a browser everything runs on one thread.
    #[cfg(target_arch = "wasm32")]
    let work = send_wrapper::SendWrapper::new(work);
    work.await
}
fn client() -> Client {
    Client::new()
}

impl Answer {
    fn error(&self) -> &Value {
        // Queries answer with a list, even when they fail.
        if self.body.is_array() { &self.body[0]["error"] } else { &self.body["error"] }
    }
    fn check(self) -> Result<Value> {
        if self.status < 300 && self.error().is_null() {
            return Ok(self.body);
        }
        let e = self.error();
        let text = e["message"].as_str().unwrap_or_default();
        let off = e["details"].as_array().is_some_and(|d| d.iter().any(|d| d["reason"] == "SERVICE_DISABLED"));
        Err(match (self.status, e["status"].as_str().unwrap_or_default()) {
            (401, _) => FirebaseError::SignedOut,
            (403, _) if off => FirebaseError::Refused("the Firebase project has no Firestore database yet. Create one in the Firebase console".into()),
            (403, _) => FirebaseError::Rules,
            (404, _) if text.contains("database") => FirebaseError::Refused("the Firebase project has no Firestore database yet. Create one in the Firebase console".into()),
            (_, "FAILED_PRECONDITION" | "ALREADY_EXISTS" | "NOT_FOUND" | "ABORTED") => FirebaseError::Conflict,
            (429, _) => FirebaseError::Quota,
            (500.., _) | (0, _) => FirebaseError::Offline,
            (s, _) if text.is_empty() => FirebaseError::Refused(format!("Google refused ({s})")),
            _ => FirebaseError::Refused(format!("Google refused: {text}")),
        })
    }
}

fn sign_in_error(a: Answer) -> FirebaseError {
    let text = a.error()["message"].as_str().unwrap_or_default().to_owned();
    match text.split([' ', ':']).next().unwrap_or_default() {
        "TOKEN_EXPIRED" | "INVALID_REFRESH_TOKEN" | "USER_NOT_FOUND" | "USER_DISABLED" | "INVALID_GRANT" => FirebaseError::SignedOut,
        "OPERATION_NOT_ALLOWED" => FirebaseError::Refused("Google sign-in is not switched on in the Firebase project (Authentication, Sign-in method)".into()),
        "CREDENTIAL_TOO_OLD_LOGIN_AGAIN" => FirebaseError::Refused("Google wants you to sign in again before it deletes the account".into()),
        "INVALID_IDP_RESPONSE" => FirebaseError::Refused("Google did not accept this sign-in for the Firebase project".into()),
        _ if text.contains("API key not valid") => FirebaseError::Refused("the API key of the Firebase project is not right".into()),
        _ => a.check().err().unwrap_or(FirebaseError::SignedOut),
    }
}

fn record(doc: &Value) -> Option<StoredRecord> {
    let id = doc["name"].as_str()?.rsplit('/').next()?.to_owned();
    let f = &doc["fields"];
    let blob = f["data"]["bytesValue"].as_str().and_then(|b| B64.decode(b).ok());
    let gone = f["gone"]["booleanValue"] == true;
    if blob.is_none() && !gone {
        return None;
    }
    Some(StoredRecord { id, blob, tag: doc["updateTime"].as_str()?.into(), at: f["at"]["timestampValue"].as_str().unwrap_or_default().into() })
}

fn session(doc: &Value) -> Option<StoredSession> {
    let f = &doc["fields"];
    let at = |name: &str| unix_seconds(f[name]["timestampValue"].as_str()?);
    Some(StoredSession {
        id: doc["name"].as_str()?.rsplit('/').next()?.to_owned(),
        info: f["info"]["bytesValue"].as_str().and_then(|b| B64.decode(b).ok()).unwrap_or_default(),
        began: at("began")?,
        began_at: f["began"]["timestampValue"].as_str()?.into(),
        seen: at("seen")?,
        ended: at("ended"),
        by: f["by"]["stringValue"].as_str().unwrap_or_default().into(),
        erase: f["erase"]["booleanValue"] == true,
        erased: f["erased"]["booleanValue"] == true,
    })
}

impl Firestore {
    /// Signs in with a Google account's ID token, as made for one of the project's client ids.
    pub async fn sign_in(project: FirebaseProject, endpoints: Endpoints, id_token: &str) -> Result<Self> {
        let body = json!({
            "requestUri": "http://localhost",
            "postBody": format!("id_token={id_token}&providerId=google.com"),
            "returnSecureToken": true,
            "returnIdpCredential": false,
        });
        let http = client();
        let a = send(http.post(format!("{}/v1/accounts:signInWithIdp?key={}", endpoints.identity, project.api_key)).json(&body)).await?;
        let (Some(uid), Some(refresh_token), Some(token)) = (a.body["localId"].as_str(), a.body["refreshToken"].as_str(), a.body["idToken"].as_str()) else {
            return Err(sign_in_error(a));
        };
        let account = FirebaseAccount { uid: uid.into(), email: a.body["email"].as_str().unwrap_or_default().into(), refresh_token: refresh_token.into() };
        let token = Arc::new(Mutex::new(Some((token.to_owned(), Instant::now()))));
        Ok(Self { http, endpoints, project, account, token, refused: Default::default() })
    }
    /// Goes on with an earlier sign-in. Nothing is checked yet.
    pub fn resume(project: FirebaseProject, endpoints: Endpoints, account: FirebaseAccount) -> Self {
        Self { http: client(), endpoints, project, account, token: Default::default(), refused: Default::default() }
    }

    pub async fn verify(&self) -> Result<String> {
        self.refresh().await.map(|(_, uid)| uid)
    }
    async fn refresh(&self) -> Result<(String, String)> {
        let r = self
            .http
            .post(format!("{}/v1/token?key={}", self.endpoints.token, self.project.api_key))
            .form(&[("grant_type", "refresh_token"), ("refresh_token", &self.account.refresh_token)]);
        let a = send(r).await?;
        let (Some(token), Some(uid)) = (a.body["id_token"].as_str(), a.body["user_id"].as_str()) else { return Err(sign_in_error(a)) };
        *self.token.lock() = Some((token.to_owned(), Instant::now()));
        Ok((token.to_owned(), uid.to_owned()))
    }
    async fn token(&self) -> Result<String> {
        let known = self.token.lock().clone().filter(|(_, since)| since.elapsed() < Duration::from_secs(50 * 60));
        match known {
            Some((t, _)) => Ok(t),
            None => Ok(self.refresh().await?.0),
        }
    }

    fn root(&self) -> String {
        format!("projects/{}/databases/(default)/documents", self.project.project_id)
    }
    fn name(&self, id: &str) -> String {
        format!("{}/users/{}/records/{id}", self.root(), self.account.uid)
    }
    async fn call(&self, path: &str, body: &Value) -> Result<Value> {
        for again in [false, true] {
            let token = self.token().await?;
            let r = send(self.http.post(format!("{}/v1/{path}", self.endpoints.firestore)).bearer_auth(token).json(body)).await?;
            match r.check() {
                Err(FirebaseError::SignedOut) if !again => *self.token.lock() = None,
                Err(FirebaseError::Rules) => {
                    self.refused.store(true, Ordering::Relaxed);
                    return Err(FirebaseError::Rules);
                }
                r => return r,
            }
        }
        Err(FirebaseError::SignedOut)
    }

    /// Records in the order they were stored, beginning after `after`: the time and the name of a
    /// record, or only a time.
    pub async fn changes(&self, after: Option<(&str, Option<&str>)>, limit: u32) -> Result<Vec<StoredRecord>> {
        let field = |f: &str| json!({ "field": { "fieldPath": f }, "direction": "ASCENDING" });
        let mut query = json!({ "from": [{ "collectionId": "records" }], "orderBy": [field("at"), field("__name__")], "limit": limit });
        if let Some((at, id)) = after {
            let mut values = vec![json!({ "timestampValue": at })];
            values.extend(id.map(|id| json!({ "referenceValue": self.name(id) })));
            query["startAt"] = json!({ "values": values, "before": id.is_none() });
        }
        let r = self.call(&format!("{}/users/{}:runQuery", self.root(), self.account.uid), &json!({ "structuredQuery": query })).await?;
        Ok(r.as_array().into_iter().flatten().filter_map(|r| record(&r["document"])).collect())
    }
    /// The current state of some records; those that do not exist are left out.
    pub async fn get(&self, ids: &[&str]) -> Result<Vec<StoredRecord>> {
        let names: Vec<_> = ids.iter().map(|id| self.name(id)).collect();
        let r = self.call(&format!("{}:batchGet", self.root()), &json!({ "documents": names })).await?;
        Ok(r.as_array().into_iter().flatten().filter_map(|r| record(&r["found"])).collect())
    }
    /// All of it or nothing. Returns the new tags.
    pub async fn write(&self, writes: &[Write]) -> Result<Vec<String>> {
        let list: Vec<_> = writes
            .iter()
            .map(|w| {
                let fields = match &w.blob {
                    Some(b) => json!({ "data": { "bytesValue": B64.encode(b) } }),
                    None => json!({ "gone": { "booleanValue": true } }),
                };
                let mut v = json!({
                    "update": { "name": self.name(&w.id), "fields": fields },
                    "updateTransforms": [{ "fieldPath": "at", "setToServerValue": "REQUEST_TIME" }],
                });
                match &w.base {
                    Base::Version(t) => v["currentDocument"] = json!({ "updateTime": t }),
                    Base::New => v["currentDocument"] = json!({ "exists": false }),
                    Base::Any => {}
                }
                v
            })
            .collect();
        let r = self.call(&format!("{}:commit", self.root()), &json!({ "writes": list })).await?;
        let tags: Vec<String> = r["writeResults"].as_array().into_iter().flatten().filter_map(|w| Some(w["updateTime"].as_str()?.to_owned())).collect();
        if tags.len() == writes.len() { Ok(tags) } else { Err(FirebaseError::Refused("Google gave an answer this version does not understand".into())) }
    }

    /// Whether the rules refused something since this was last asked.
    pub fn was_refused(&self) -> bool {
        self.refused.swap(false, Ordering::Relaxed)
    }
    /// The name of this sign-in: when it happened, as Google signed it into the token.
    pub async fn session_id(&self) -> Result<String> {
        let token = self.token().await?;
        let claims = token.split('.').nth(1).and_then(|c| URL64.decode(c).ok()).and_then(|c| serde_json::from_slice::<Value>(&c).ok());
        let time = claims.and_then(|c| c["auth_time"].as_i64());
        time.map(|t| t.to_string()).ok_or_else(|| FirebaseError::Refused("Google gave an answer this version does not understand".into()))
    }
    fn session_name(&self, id: &str) -> String {
        format!("{}/users/{}/sessions/{id}", self.root(), self.account.uid)
    }
    pub async fn session(&self, id: &str) -> Result<Option<StoredSession>> {
        let r = self.call(&format!("{}:batchGet", self.root()), &json!({ "documents": [self.session_name(id)] })).await?;
        Ok(r.as_array().into_iter().flatten().find_map(|r| session(&r["found"])))
    }
    pub async fn sessions(&self, after: Option<&str>) -> Result<Vec<StoredSession>> {
        let began = json!({ "fieldPath": "began" });
        let mut query = json!({ "from": [{ "collectionId": "sessions" }], "orderBy": [{ "field": began, "direction": "DESCENDING" }], "limit": 200 });
        if let Some(t) = after {
            query["where"] = json!({ "fieldFilter": { "field": began, "op": "GREATER_THAN", "value": { "timestampValue": t } } });
        }
        let r = self.call(&format!("{}/users/{}:runQuery", self.root(), self.account.uid), &json!({ "structuredQuery": query })).await?;
        Ok(r.as_array().into_iter().flatten().filter_map(|r| session(&r["document"])).collect())
    }
    async fn change_sessions(&self, writes: Vec<Value>) -> Result<()> {
        self.call(&format!("{}:commit", self.root()), &json!({ "writes": writes })).await.map(|_| ())
    }
    /// Lists this sign-in, or says that it is still in use.
    pub async fn show_session(&self, id: &str, info: &[u8], new: bool) -> Result<()> {
        let now = |f: &str| json!({ "fieldPath": f, "setToServerValue": "REQUEST_TIME" });
        let mut w = json!({ "update": { "name": self.session_name(id), "fields": { "info": { "bytesValue": B64.encode(info) } } }, "currentDocument": { "exists": !new } });
        if new {
            w["updateTransforms"] = json!([now("began"), now("seen")]);
        } else {
            w["updateMask"] = json!({ "fieldPaths": ["info"] });
            w["updateTransforms"] = json!([now("seen")]);
        }
        self.change_sessions(vec![w]).await
    }
    /// From then on the database refuses these sign-ins.
    pub async fn end_sessions(&self, by: &str, ids: &[String], erase: bool) -> Result<()> {
        for some in ids.chunks(10) {
            let end = |id: &String| {
                json!({
                    "update": { "name": self.session_name(id), "fields": { "by": { "stringValue": by }, "erase": { "booleanValue": erase } } },
                    "updateMask": { "fieldPaths": ["by", "erase"] },
                    "updateTransforms": [{ "fieldPath": "ended", "setToServerValue": "REQUEST_TIME" }],
                    "currentDocument": { "exists": true },
                })
            };
            self.change_sessions(some.iter().map(end).collect()).await?;
        }
        Ok(())
    }
    pub async fn mark_erased(&self, id: &str) -> Result<()> {
        let update = json!({ "name": self.session_name(id), "fields": { "erased": { "booleanValue": true } } });
        self.change_sessions(vec![json!({ "update": update, "updateMask": { "fieldPaths": ["erased"] }, "currentDocument": { "exists": true } })]).await
    }
    /// Deletes the list of sign-ins, this one last, because the rules look it up.
    pub async fn erase_sessions(&self, mine: &str) -> Result<()> {
        let delete = |id: &str| json!({ "delete": self.session_name(id) });
        loop {
            let others: Vec<_> = self.sessions(None).await?.into_iter().filter(|s| s.id != mine).map(|s| delete(&s.id)).collect();
            if others.is_empty() {
                return self.change_sessions(vec![delete(mine)]).await;
            }
            for some in others.chunks(10) {
                self.change_sessions(some.to_vec()).await?;
            }
        }
    }
    /// Google only does this shortly after a sign-in. The token in use stays good for up to an hour.
    pub async fn delete_account(&self) -> Result<()> {
        let body = json!({ "idToken": self.token().await? });
        let a = send(self.http.post(format!("{}/v1/accounts:delete?key={}", self.endpoints.identity, self.project.api_key)).json(&body)).await?;
        if a.status < 300 { Ok(()) } else { Err(sign_in_error(a)) }
    }
    pub async fn erase(&self) -> Result<()> {
        loop {
            let body = json!({ "structuredQuery": {
                "from": [{ "collectionId": "records" }],
                "select": { "fields": [{ "fieldPath": "__name__" }] },
                "limit": 300,
            }});
            let r = self.call(&format!("{}/users/{}:runQuery", self.root(), self.account.uid), &body).await?;
            let writes: Vec<_> = r.as_array().into_iter().flatten().filter_map(|r| r["document"]["name"].as_str()).map(|n| json!({ "delete": n })).collect();
            if writes.is_empty() {
                return Ok(());
            }
            self.call(&format!("{}:commit", self.root()), &json!({ "writes": writes })).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(earlier("2026-12-22T11:00:05.123456Z", 20), "2026-12-22T10:59:45.123456Z");
        assert_eq!(just_after("2026-12-22T11:00:05.123Z"), "2026-12-22T11:00:05.123001Z");
        assert_eq!(unix_seconds("1970-01-02T00:00:01.5Z"), Some(86401));
        assert!(is_later("2026-12-22T11:00:05.1Z", "2026-12-22T11:00:05Z") && !is_later("2026-12-22T11:00:05Z", "2026-12-22T11:00:05Z"));
    }
    #[test]
    fn projects_as_the_console_shows_them() {
        let want = FirebaseProject { project_id: "my-ssh-1a2b3".into(), api_key: "AIzaSy-x_1".into(), auth_domain: "my-ssh-1a2b3.firebaseapp.com".into() };
        let js = r#"// For Firebase JS SDK v7.20.0 and later, measurementId is optional
            const firebaseConfig = {
              apiKey: "AIzaSy-x_1",
              authDomain: "my-ssh-1a2b3.firebaseapp.com",
              projectId: "my-ssh-1a2b3", storageBucket: "my-ssh-1a2b3.firebasestorage.app",
              messagingSenderId: "1", appId: "1:1:web:1" };"#;
        assert_eq!(FirebaseProject::parse(js), Some(want.clone()));
        assert_eq!(FirebaseProject::parse(r#"{"projectId":"my-ssh-1a2b3","apiKey":"AIzaSy-x_1"}"#), Some(want));
        for bad in ["", "projectId: 'a'", r#"projectId: "../../x", apiKey: "k""#] {
            assert_eq!(FirebaseProject::parse(bad), None);
        }
    }
}
