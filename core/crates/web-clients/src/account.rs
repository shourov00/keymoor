use base64::{prelude::BASE64_STANDARD as B64, Engine};
use reqwest::{Client, Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("the account server cannot be reached")]
    Offline,
    #[error("you are signed out. Sign in again")]
    SignedOut,
    #[error("not found on the server")]
    NotFound,
    #[error("{0}")]
    Refused(String),
}
type Result<T> = std::result::Result<T, ServerError>;
impl From<reqwest::Error> for ServerError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_decode() { Self::Refused("the server gave an answer this version does not understand".into()) } else { Self::Offline }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[cfg_attr(feature = "ffi", uniffi(name = "LoginProvider"))]
pub enum Provider {
    Apple,
    Google,
}
impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::Apple => "apple",
            Self::Google => "google",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct SignedIn {
    /// Belongs in the Keychain. Empty when a second login was added to the current account.
    pub token: Option<String>,
    pub new_account: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct AccountSession {
    pub id: i64,
    pub device: String,
    pub created: i64,
    pub used: i64,
    pub current: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct AccountInfo {
    pub providers: Vec<String>,
    pub sessions: Vec<AccountSession>,
    pub bytes: u64,
    pub quota: u64,
}
#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct RemoteVault {
    pub id: String,
    pub shared: bool,
    pub role: String,
    pub member: String,
}
#[derive(Clone, Debug)]
pub struct RemoteRecord {
    pub id: String,
    pub version: i64,
    pub blob: Option<Vec<u8>>,
}
pub struct Changed {
    pub records: Vec<RemoteRecord>,
    pub cursor: i64,
    pub more: bool,
}
pub struct WriteResult {
    pub ok: bool,
    pub record: RemoteRecord,
}
#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ffi", uniffi(name = "VaultMember"))]
pub struct Member {
    pub id: String,
    pub label: String,
    pub role: String,
    pub me: bool,
}
#[derive(Clone, Debug)]
pub struct MemberRequest {
    pub id: i64,
    pub member: String,
    pub body: Vec<u8>,
    pub created: i64,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Invited {
    pub id: String,
    pub role: String,
    pub member: String,
}
#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct PublishedKey {
    pub id: i64,
    pub key: String,
    pub label: String,
    pub certificate: Option<String>,
    pub created: i64,
}

fn blob(v: &Value) -> Result<Option<Vec<u8>>> {
    match v {
        Value::Null => Ok(None),
        v => B64.decode(v.as_str().unwrap_or("!")).map(Some).map_err(|_| ServerError::Refused("the server sent a damaged record".into())),
    }
}
fn record(v: &Value) -> Result<RemoteRecord> {
    Ok(RemoteRecord { id: v["id"].as_str().unwrap_or_default().into(), version: v["version"].as_i64().unwrap_or(0), blob: blob(&v["blob"])? })
}

#[derive(Clone)]
pub struct Server {
    http: Client,
    pub url: String,
    token: Option<String>,
}

impl Server {
    pub fn new(url: &str, token: Option<String>) -> Result<Self> {
        let url = url.trim().trim_end_matches('/').to_owned();
        let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|l| url.starts_with(l));
        if !url.starts_with("https://") && !local {
            return Err(ServerError::Refused("the server's address must start with https://".into()));
        }
        // HTTP/1.1, because shared terminals use the same client for WebSockets.
        let http = Client::builder().http1_only().connect_timeout(Duration::from_secs(10)).build().map_err(|_| ServerError::Offline)?;
        Ok(Self { http, url, token })
    }
    pub fn signed_in(&self) -> bool {
        self.token.is_some()
    }
    pub(crate) fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let r = self.http.request(method, format!("{}{path}", self.url));
        match &self.token {
            Some(t) => r.bearer_auth(t),
            None => r,
        }
    }
    pub(crate) async fn check(r: reqwest::Response) -> Result<reqwest::Response> {
        #[derive(Deserialize)]
        struct Problem {
            error: String,
        }
        match r.status() {
            s if s.is_success() || s == StatusCode::SWITCHING_PROTOCOLS => Ok(r),
            StatusCode::UNAUTHORIZED => Err(ServerError::SignedOut),
            StatusCode::NOT_FOUND => Err(ServerError::NotFound),
            s if s.is_server_error() && s != StatusCode::INSUFFICIENT_STORAGE => Err(ServerError::Offline),
            s => Err(ServerError::Refused(r.json::<Problem>().await.map_or_else(|_| format!("the server refused ({s})"), |p| p.error))),
        }
    }
    async fn call<T: DeserializeOwned>(&self, method: Method, path: &str, body: Option<Value>) -> Result<T> {
        let mut r = self.request(method, path).timeout(Duration::from_secs(70));
        if let Some(b) = body {
            r = r.json(&b);
        }
        let r = Self::check(r.send().await?).await?;
        let text = r.text().await?;
        serde_json::from_str(if text.is_empty() { "null" } else { &text }).map_err(|_| ServerError::Refused("the server gave an answer this version does not understand".into()))
    }

    pub async fn sign_in(&self, provider: Provider, id_token: &str, nonce: &str, code: Option<&str>, device: &str) -> Result<SignedIn> {
        let body = json!({ "id_token": id_token, "nonce": nonce, "code": code, "device": device });
        self.call(Method::POST, &format!("/v1/auth/{}", provider.name()), Some(body)).await
    }
    pub async fn account(&self) -> Result<AccountInfo> {
        self.call(Method::GET, "/v1/account", None).await
    }
    pub async fn remove_login(&self, provider: Provider) -> Result<()> {
        self.call(Method::DELETE, &format!("/v1/account/providers/{}", provider.name()), None).await
    }
    pub async fn end_session(&self, id: Option<i64>) -> Result<()> {
        self.call(Method::DELETE, &format!("/v1/sessions/{}", id.map_or("current".into(), |i| i.to_string())), None).await
    }
    /// Returns whether the sign-in at Apple, if there was one, could be withdrawn too.
    pub async fn delete_account(&self) -> Result<bool> {
        let v: Value = self.call(Method::DELETE, "/v1/account", None).await?;
        Ok(v["apple_withdrawn"] == true)
    }

    pub async fn vaults(&self) -> Result<Vec<RemoteVault>> {
        #[derive(Deserialize)]
        struct List {
            vaults: Vec<RemoteVault>,
        }
        Ok(self.call::<List>(Method::GET, "/v1/vaults", None).await?.vaults)
    }
    pub async fn create_vault(&self, id: &str, shared: bool, label: &str) -> Result<()> {
        self.call::<Value>(Method::POST, "/v1/vaults", Some(json!({ "id": id, "shared": shared, "label": label }))).await.map(drop)
    }
    /// Deletes an own vault for everyone, or leaves somebody else's.
    pub async fn remove_vault(&self, id: &str) -> Result<()> {
        self.call(Method::DELETE, &format!("/v1/vaults/{id}"), None).await
    }
    pub async fn changes(&self, vault: &str, since: i64, wait_secs: u32) -> Result<Changed> {
        let v: Value = self.call(Method::GET, &format!("/v1/vaults/{vault}/changes?since={since}&wait={wait_secs}"), None).await?;
        let records = v["records"].as_array().into_iter().flatten().map(record).collect::<Result<_>>()?;
        Ok(Changed { records, cursor: v["cursor"].as_i64().unwrap_or(since), more: v["more"] == true })
    }
    pub async fn write(&self, vault: &str, records: &[RemoteRecord]) -> Result<Vec<WriteResult>> {
        let list: Vec<_> = records.iter().map(|r| json!({ "id": r.id, "base": r.version, "blob": r.blob.as_ref().map(|b| B64.encode(b)) })).collect();
        let v: Value = self.call(Method::POST, &format!("/v1/vaults/{vault}/records"), Some(json!({ "records": list }))).await?;
        v["results"].as_array().into_iter().flatten().map(|r| Ok(WriteResult { ok: r["ok"] == true, record: record(r)? })).collect()
    }

    pub async fn members(&self, vault: &str) -> Result<Vec<Member>> {
        #[derive(Deserialize)]
        struct List {
            members: Vec<Member>,
        }
        Ok(self.call::<List>(Method::GET, &format!("/v1/vaults/{vault}/members"), None).await?.members)
    }
    pub async fn set_role(&self, vault: &str, member: &str, role: &str) -> Result<()> {
        self.call(Method::PUT, &format!("/v1/vaults/{vault}/members/{member}"), Some(json!({ "role": role }))).await
    }
    pub async fn remove_member(&self, vault: &str, member: &str) -> Result<()> {
        self.call(Method::DELETE, &format!("/v1/vaults/{vault}/members/{member}"), None).await
    }
    pub async fn invite(&self, vault: &str, role: &str) -> Result<String> {
        let v: Value = self.call(Method::POST, &format!("/v1/vaults/{vault}/invites"), Some(json!({ "role": role }))).await?;
        Ok(v["code"].as_str().unwrap_or_default().into())
    }
    pub async fn accept_invite(&self, code: &str, label: &str) -> Result<Invited> {
        let safe = code.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        if !safe || code.is_empty() {
            return Err(ServerError::NotFound);
        }
        self.call(Method::POST, &format!("/v1/invites/{code}"), Some(json!({ "label": label }))).await
    }
    pub async fn ask_for_key(&self, vault: &str, request: &[u8]) -> Result<()> {
        self.call::<Value>(Method::POST, &format!("/v1/vaults/{vault}/requests"), Some(json!({ "body": B64.encode(request) }))).await.map(drop)
    }
    pub async fn key_requests(&self, vault: &str) -> Result<Vec<MemberRequest>> {
        let v: Value = self.call(Method::GET, &format!("/v1/vaults/{vault}/requests"), None).await?;
        let list = v["requests"].as_array().into_iter().flatten();
        list.map(|r| {
            Ok(MemberRequest {
                id: r["id"].as_i64().unwrap_or(0),
                member: r["member"].as_str().unwrap_or_default().into(),
                body: blob(&r["body"])?.unwrap_or_default(),
                created: r["created"].as_i64().unwrap_or(0),
            })
        })
        .collect()
    }
    pub async fn close_key_request(&self, vault: &str, id: i64) -> Result<()> {
        self.call(Method::DELETE, &format!("/v1/vaults/{vault}/requests/{id}"), None).await
    }

    pub async fn directory(&self) -> Result<(Option<String>, Option<String>, Vec<PublishedKey>)> {
        #[derive(Deserialize)]
        struct Mine {
            handle: Option<String>,
            ca: Option<String>,
            keys: Vec<PublishedKey>,
        }
        let m: Mine = self.call(Method::GET, "/v1/id", None).await?;
        Ok((m.handle, m.ca, m.keys))
    }
    pub async fn claim_handle(&self, handle: &str, ca: Option<&str>) -> Result<()> {
        self.call(Method::PUT, "/v1/id", Some(json!({ "handle": handle, "ca": ca }))).await
    }
    pub async fn release_handle(&self) -> Result<()> {
        self.call(Method::DELETE, "/v1/id", None).await
    }
    pub async fn publish_key(&self, key: &str, label: &str, certificate: Option<&str>) -> Result<i64> {
        let v: Value = self.call(Method::POST, "/v1/id/keys", Some(json!({ "key": key, "label": label, "certificate": certificate }))).await?;
        Ok(v["id"].as_i64().unwrap_or(0))
    }
    pub async fn unpublish_key(&self, id: i64) -> Result<()> {
        self.call(Method::DELETE, &format!("/v1/id/keys/{id}"), None).await
    }
}
