//! The hub never sees passwords, keys or terminal content: SSH is encrypted in the browser.

mod access;
pub mod embed;
mod handoff;
#[cfg(feature = "here")]
mod here;
mod relay;
mod store;
mod watch;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use parking_lot::Mutex;
use serde_json::Value;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceBuilder;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

#[derive(Clone, Debug)]
pub struct Config {
    pub listen: String,
    pub data: PathBuf,
    pub web: PathBuf,
    /// The address people use, such as `https://hub.example.com`. Empty when used on one machine.
    pub public_url: Option<String>,
    pub relay_to_itself: Option<bool>,
    /// Inside an app, whose page may then use this device. Only with the feature `here`.
    pub app: bool,
}
impl Config {
    pub fn from_env() -> Result<Self, String> {
        let var = |n: &str| std::env::var(n).ok().filter(|v| !v.trim().is_empty());
        let public_url = var("HUB_URL").map(|u| u.trim_end_matches('/').to_owned());
        if public_url.as_deref().is_some_and(|u| !u.starts_with("https://") && !u.starts_with("http://")) {
            return Err("HUB_URL must start with https://".into());
        }
        Ok(Self {
            listen: var("HUB_LISTEN").unwrap_or("127.0.0.1:8484".into()),
            data: var("HUB_DATA").unwrap_or("hub-data".into()).into(),
            web: var("HUB_WEB").unwrap_or("web/dist".into()).into(),
            public_url,
            relay_to_itself: var("HUB_RELAY_TO_ITSELF").map(|v| v == "1" || v == "true"),
            app: false,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sign in again")]
    SignedOut,
    #[error("not allowed")]
    Forbidden,
    #[error("too many attempts; wait a minute")]
    Slow,
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
    #[error("internal error")]
    Internal(String),
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Internal(e.to_string())
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::SignedOut => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::Slow => StatusCode::TOO_MANY_REQUESTS,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Invalid(_) => StatusCode::BAD_REQUEST,
            Self::Internal(why) => {
                tracing::error!("{why}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        (status, Json(serde_json::json!({ "error": self.to_string() }))).into_response()
    }
}
pub type Result<T, E = Error> = std::result::Result<T, E>;

pub struct Hub {
    config: Config,
    local: SocketAddr,
    db: Mutex<rusqlite::Connection>,
    key: access::Key,
    attempts: access::Attempts,
    watch: watch::Watch,
    handoff: handoff::Handoff,
    #[cfg(feature = "here")]
    here: here::Here,
    ended: tokio::sync::broadcast::Sender<String>,
}

impl Hub {
    pub fn open(config: Config, local: SocketAddr) -> Result<Arc<Self>> {
        std::fs::create_dir_all(&config.data).map_err(|e| Error::Internal(format!("{}: {e}", config.data.display())))?;
        let key = access::Key::load(&config.data)?;
        let db = store::open(&config.data.join("hub.db"))?;
        let watch = watch::Watch::new(&db)?;
        Ok(Arc::new(Self {
            config,
            local,
            db: Mutex::new(db),
            key,
            watch,
            handoff: Default::default(),
            #[cfg(feature = "here")]
            here: Default::default(),
            attempts: Default::default(),
            ended: tokio::sync::broadcast::channel(64).0,
        }))
    }
    pub fn address(&self) -> String {
        self.config.public_url.clone().unwrap_or_else(|| {
            let host = if self.local.ip().is_unspecified() { "localhost".to_owned() } else { self.local.ip().to_string() };
            format!("http://{host}:{}", self.local.port())
        })
    }
    /// The key is after the `#`, which browsers never send anywhere.
    pub fn sign_in_address(&self) -> String {
        format!("{}/#key={}", self.address(), self.key.text())
    }
    /// Only a hub that serves nobody but its own machine may let the relay reach that machine: on a
    /// rented server the services listening there are not meant to be reached from outside.
    fn relay_to_itself(&self) -> bool {
        self.config.relay_to_itself.unwrap_or(self.local.ip().is_loopback() && self.config.public_url.is_none())
    }
}

/// Which Firebase project the user syncs with, so a new browser need not be told. Nothing about it
/// is secret, and the hub itself never uses it.
async fn firebase(_: access::User, State(hub): State<Arc<Hub>>) -> Result<Json<Value>> {
    let text = store::setting(&hub.db.lock(), "firebase")?;
    Ok(Json(text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)))
}
async fn set_firebase(_: access::User, State(hub): State<Arc<Hub>>, Json(project): Json<Value>) -> Result<StatusCode> {
    let field = |n: &str| project[n].as_str().filter(|v| (1..200).contains(&v.len())).ok_or_else(|| Error::Invalid(format!("{n} is missing")));
    let kept = serde_json::json!({ "project_id": field("project_id")?, "api_key": field("api_key")? });
    store::set_setting(&hub.db.lock(), "firebase", &kept.to_string())?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn router(hub: Arc<Hub>) -> Router {
    let index = hub.config.web.join("index.html");
    let files = ServeDir::new(&hub.config.web).precompressed_br().precompressed_gzip().fallback(ServeFile::new(index));
    // These have their content's hash in their name. A missing one is one of an older version.
    let assets = ServeDir::new(hub.config.web.join("assets")).precompressed_br().precompressed_gzip();
    let set = |name: HeaderName, value: &'static str| SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value));
    #[cfg(feature = "here")]
    let here = if hub.config.app { here::routes() } else { Router::new() };
    #[cfg(not(feature = "here"))]
    let here = Router::new();
    let api = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/session", get(access::session).post(access::sign_in).delete(access::sign_out))
        .route("/sessions", get(access::sessions))
        .route("/sessions/{id}", delete(access::end_session))
        .route("/relay", get(relay::connect))
        .route("/firebase", get(firebase).put(set_firebase))
        .route("/handoff", get(handoff::fetch).post(handoff::ask))
        .route("/handoff/answer", post(handoff::answer))
        .route("/ping", post(|_: access::User, State(_): State<Arc<Hub>>| async { StatusCode::NO_CONTENT }))
        .merge(watch::routes())
        .merge(here)
        .fallback(|| async { Error::NotFound })
        .layer(DefaultBodyLimit::max(1 << 20))
        .layer(set(header::CACHE_CONTROL, "no-store"));
    Router::new()
        .nest("/api", api)
        .route("/status", get(watch::status_page))
        .nest_service("/assets", ServiceBuilder::new().layer(set(header::CACHE_CONTROL, "max-age=31536000, immutable")).service(assets))
        .fallback_service(ServiceBuilder::new().layer(set(header::CACHE_CONTROL, "no-cache")).service(files))
        // The page may only run its own code and talk to the hub, for sync to Google, and to the list of leaked passwords.
        .layer(set(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self' 'wasm-unsafe-eval' https://apis.google.com; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob:; font-src 'self'; manifest-src 'self'; worker-src 'self'; \
             connect-src 'self' https://*.googleapis.com https://api.anthropic.com https://api.openai.com https://api.pwnedpasswords.com; frame-src https://*.firebaseapp.com; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ))
        .layer(set(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(set(header::REFERRER_POLICY, "no-referrer"))
        .layer(set(HeaderName::from_static("cross-origin-resource-policy"), "same-origin"))
        .with_state(hub)
}

pub async fn serve(hub: Arc<Hub>, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    watch::start(&hub).map_err(|e| std::io::Error::other(format!("{e:?}")))?;
    answer(hub, listener).await
}
/// Only answers: for a second address of a hub that [`serve`] runs already.
pub async fn answer(hub: Arc<Hub>, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    axum::serve(listener, router(hub).into_make_service_with_connect_info::<SocketAddr>()).await
}
