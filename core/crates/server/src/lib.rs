//! The app's optional server. It knows accounts by the number Apple or Google gives them and holds
//! vault records it cannot read: they are sealed on the devices, and the keys never come here.

mod accounts;
mod db;
mod keys;
mod pages;
mod relay;
mod vaults;

use axum::extract::{ConnectInfo, FromRequestParts, State};
use axum::http::{header, request::Parts, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct Config {
    pub database: String,
    pub apple_audiences: Vec<String>,
    pub google_audiences: Vec<String>,
    pub apple_url: String,
    pub google_keys_url: String,
    /// Needed to withdraw the sign-in at Apple when an account is deleted.
    pub apple_key: Option<AppleKey>,
    /// Behind a reverse proxy: take the caller's address from `X-Forwarded-For`.
    pub trust_proxy: bool,
    /// Bytes of records per account.
    pub quota: u64,
    pub links: Links,
}
#[derive(Clone, Debug, Default)]
pub struct Links {
    pub app_name: String,
    pub scheme: String,
    /// `TEAMID.bundle.id` of each app.
    pub app_ids: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct AppleKey {
    pub team_id: String,
    pub key_id: String,
    pub private_pem: String,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let list = |k: &str| get(k).unwrap_or_default().split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect::<Vec<_>>();
        let apple_key = match (get("APPLE_TEAM_ID"), get("APPLE_KEY_ID"), get("APPLE_PRIVATE_KEY_FILE")) {
            (Some(team_id), Some(key_id), Some(file)) => {
                Some(AppleKey { team_id, key_id, private_pem: std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))? })
            }
            _ => None,
        };
        let c = Self {
            database: get("DATABASE").unwrap_or("server.db".into()),
            apple_audiences: list("APPLE_AUDIENCES"),
            google_audiences: list("GOOGLE_AUDIENCES"),
            apple_url: "https://appleid.apple.com".into(),
            google_keys_url: "https://www.googleapis.com/oauth2/v3/certs".into(),
            apple_key,
            trust_proxy: get("TRUST_PROXY").is_some_and(|v| v == "1" || v == "true"),
            quota: get("QUOTA_MB").and_then(|v| v.parse::<u64>().ok()).unwrap_or(500) << 20,
            links: Links { app_name: get("APP_NAME").unwrap_or("the app".into()), scheme: get("APP_SCHEME").unwrap_or_default(), app_ids: list("APP_IDS") },
        };
        if c.apple_audiences.is_empty() && c.google_audiences.is_empty() {
            return Err("set APPLE_AUDIENCES and GOOGLE_AUDIENCES, or nobody can sign in".into());
        }
        Ok(c)
    }
}

/// What is left of each allowance, by address and purpose, and since when.
type Limits = HashMap<(IpAddr, &'static str), (f64, Instant)>;

pub struct App {
    config: Config,
    db: Mutex<rusqlite::Connection>,
    http: reqwest::Client,
    signing_keys: accounts::SigningKeys,
    limits: Mutex<Limits>,
    relay: relay::Relay,
    changed: tokio::sync::broadcast::Sender<String>,
}
type Shared = State<Arc<App>>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("sign in again")]
    SignedOut,
    #[error("{0}")]
    Bad(&'static str),
    #[error("not allowed")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Conflict(&'static str),
    #[error("too many requests")]
    Slow,
    #[error("the storage of this account is full")]
    Full,
    #[error("{0}")]
    Upstream(&'static str),
    #[error("internal error")]
    Database(#[from] rusqlite::Error),
}
type Result<T, E = Error> = std::result::Result<T, E>;

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::SignedOut => StatusCode::UNAUTHORIZED,
            Self::Bad(_) => StatusCode::BAD_REQUEST,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Slow => StatusCode::TOO_MANY_REQUESTS,
            Self::Full => StatusCode::INSUFFICIENT_STORAGE,
            Self::Upstream(_) => StatusCode::BAD_GATEWAY,
            Self::Database(e) => {
                tracing::error!("database: {e}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        (status, Json(serde_json::json!({ "error": self.to_string() }))).into_response()
    }
}

struct User {
    account: i64,
    session: i64,
}
impl FromRequestParts<Arc<App>> for User {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self> {
        let token = parts.headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
        app.user(token.ok_or(Error::SignedOut)?)
    }
}

struct Caller(IpAddr);
impl FromRequestParts<Arc<App>> for Caller {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self> {
        // The proxy adds the address it saw at the end; anything before that is the caller's claim.
        let forwarded = parts.headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit(',').next()?.trim().parse().ok());
        let direct = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        forwarded.filter(|_| app.config.trust_proxy).or(direct).map(Self).ok_or(Error::Forbidden)
    }
}

impl App {
    pub fn new(config: Config) -> rusqlite::Result<Arc<Self>> {
        let db = db::open(&config.database)?;
        let http = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().expect("TLS is available");
        Ok(Arc::new(Self {
            db: Mutex::new(db),
            http,
            signing_keys: Default::default(),
            limits: Default::default(),
            relay: Default::default(),
            changed: tokio::sync::broadcast::channel(1024).0,
            config,
        }))
    }

    /// Allows bursts of `per_minute` and that many a minute from one address.
    fn limit(&self, caller: &Caller, what: &'static str, per_minute: f64) -> Result<()> {
        let mut map = self.limits.lock();
        let now = Instant::now();
        if map.len() > 50_000 {
            map.retain(|_, (_, at)| now.duration_since(*at) < Duration::from_secs(60));
        }
        let (left, at) = map.entry((caller.0, what)).or_insert((per_minute, now));
        *left = (*left + now.duration_since(*at).as_secs_f64() * per_minute / 60.0).min(per_minute);
        *at = now;
        if *left < 1.0 {
            return Err(Error::Slow);
        }
        *left -= 1.0;
        Ok(())
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/v1/auth/apple", post(accounts::apple))
        .route("/v1/auth/google", post(accounts::google))
        .route("/v1/account", get(accounts::account).delete(accounts::delete_account))
        .route("/v1/account/providers/{provider}", delete(accounts::unlink))
        .route("/v1/sessions/{id}", delete(accounts::end_session))
        .route("/v1/vaults", get(vaults::list).post(vaults::create))
        .route("/v1/vaults/{vault}", delete(vaults::remove))
        .route("/v1/vaults/{vault}/changes", get(vaults::changes))
        .route("/v1/vaults/{vault}/records", post(vaults::write))
        .route("/v1/vaults/{vault}/members", get(vaults::members))
        .route("/v1/vaults/{vault}/members/{member}", put(vaults::set_role).delete(vaults::remove_member))
        .route("/v1/vaults/{vault}/invites", post(vaults::invite))
        .route("/v1/vaults/{vault}/requests", get(vaults::requests).post(vaults::ask))
        .route("/v1/vaults/{vault}/requests/{id}", delete(vaults::close_request))
        .route("/v1/invites/{code}", post(vaults::accept))
        .route("/v1/id", get(keys::mine).put(keys::claim).delete(keys::release))
        .route("/v1/id/keys", post(keys::add))
        .route("/v1/id/keys/{id}", delete(keys::remove))
        .route("/s/{id}", get(pages::invitation))
        .route("/i/{code}", get(pages::invitation))
        .route("/.well-known/apple-app-site-association", get(pages::association))
        .route("/id/{handle}", get(keys::public))
        .route("/id/{handle}/ca", get(keys::public_ca))
        .route("/id/{handle}/certificates", get(keys::public_certificates))
        .route("/v1/shares", get(relay::host))
        .route("/v1/shares/{id}", get(relay::guest))
        .layer(axum::extract::DefaultBodyLimit::max(8 << 20))
        .with_state(app)
}

pub async fn serve(app: Arc<App>, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    axum::serve(listener, router(app).into_make_service_with_connect_info::<SocketAddr>()).await
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
fn random_token() -> String {
    use base64::{prelude::BASE64_URL_SAFE_NO_PAD, Engine};
    let mut b = [0; 32];
    getrandom::fill(&mut b).expect("the operating system provides randomness");
    BASE64_URL_SAFE_NO_PAD.encode(b)
}
/// Tokens are stored hashed: a copy of the database lets nobody in.
fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token))
}
