#[cfg(not(target_arch = "wasm32"))]
mod account;
mod connect;
mod data;
mod files;
mod firebase;
mod history;
#[cfg(not(target_arch = "wasm32"))]
mod hub;
mod insight;
mod security;
#[cfg(not(target_arch = "wasm32"))]
mod security_key;
#[cfg(not(target_arch = "wasm32"))]
mod sharing;
mod sync;
mod terminal;
mod tools;
#[cfg(not(target_arch = "wasm32"))]
mod tunnels;

#[cfg(not(target_arch = "wasm32"))]
pub use hub::{hub_build, Door, HttpAnswer, InstallEvents};
#[cfg(not(target_arch = "wasm32"))]
pub use account::*;
pub use connect::{CommandOutput, ConnectionPrompts, Secret};
pub use data::*;
pub use files::*;
pub use firebase::*;
pub use security::*;
pub use insight::{Inspector, LogEvents, SampleEvents, Watch};
#[doc(hidden)]
pub use web_clients::Endpoints;
#[cfg(not(target_arch = "wasm32"))]
pub use sharing::*;
pub use sync::*;
pub use terminal::*;
pub use tools::*;
#[cfg(not(target_arch = "wasm32"))]
pub use tunnels::*;

use async_trait::async_trait;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use vault_model::Kind;
use vault_store::{Role, Store, StoreError, VaultKind};

uniffi::setup_scaffolding!();

/// The vault that syncs through the user's own iCloud. All their devices use the same name for
/// it, because it is part of what each record is sealed with.
pub const PERSONAL: &str = "personal";

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum CoreError {
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Locked(String),
    #[error("{0}")]
    ReadOnly(String),
    #[error("{0}")]
    Login(String),
    /// The network or the other side is not there right now; trying again may help.
    #[error("{0}")]
    Offline(String),
    /// Possible, but only as an administrator of the server.
    #[error("{0}")]
    NeedsRoot(String),
    #[error("{0}")]
    Failed(String),
}
pub type Result<T, E = CoreError> = std::result::Result<T, E>;

impl From<StoreError> for CoreError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Locked => Self::Locked(e.to_string()),
            StoreError::ReadOnly => Self::ReadOnly(e.to_string()),
            e => Self::Failed(e.to_string()),
        }
    }
}
impl From<net_ssh::NetError> for CoreError {
    fn from(e: net_ssh::NetError) -> Self {
        match e {
            net_ssh::NetError::Cancelled => Self::Cancelled,
            net_ssh::NetError::AuthFailed(_) | net_ssh::NetError::HostKeyRejected(_) => Self::Login(e.to_string()),
            e if e.is_transient() => Self::Offline(e.to_string()),
            e => Self::Failed(e.to_string()),
        }
    }
}
impl From<CoreError> for net_ssh::NetError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Cancelled => Self::Cancelled,
            CoreError::Offline(text) => Self::Offline(text),
            e => Self::Other(e.to_string()),
        }
    }
}
macro_rules! plain_error {
    ($($t:ty),*) => { $(impl From<$t> for CoreError {
        fn from(e: $t) -> Self { Self::Failed(e.to_string()) }
    })* };
}
#[cfg(not(target_arch = "wasm32"))]
impl From<web_clients::ServerError> for CoreError {
    fn from(e: web_clients::ServerError) -> Self {
        match e {
            web_clients::ServerError::Offline => Self::Offline(e.to_string()),
            web_clients::ServerError::SignedOut => Self::Login(e.to_string()),
            e => Self::Failed(e.to_string()),
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
plain_error!(web_clients::CloudError);
plain_error!(import_core::ImportError, web_clients::AssistError, vault_crypto::CryptoError, std::io::Error);

pub(crate) fn fail<T>(text: impl Into<String>) -> Result<T> {
    Err(CoreError::Failed(text.into()))
}

#[uniffi::export(with_foreign)]
#[async_trait]
pub trait Platform: Send + Sync {
    /// Items of these kinds changed, here or on another device.
    fn data_changed(&self, kinds: Vec<Kind>);
    /// Signs with a Secure Enclave key (ECDSA P-256 over SHA-256) and returns the DER signature.
    async fn sign_with_enclave(&self, tag: String, reason: String, data: Vec<u8>) -> std::result::Result<Vec<u8>, PlatformError>;
    async fn sign_with_security_key(&self, request: SecurityKeyRequest) -> std::result::Result<SecurityKeySignature, PlatformError>;
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PlatformError {
    #[error("cancelled")]
    Cancelled,
    #[error("{message}")]
    Failed { message: String },
}
impl From<uniffi::UnexpectedUniFFICallbackError> for PlatformError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { message: e.reason }
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SecurityKeyRequest {
    pub application: String,
    pub key_handle: Vec<u8>,
    /// To be hashed with SHA-256 for the client data hash.
    pub data: Vec<u8>,
    pub require_pin: bool,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct SecurityKeySignature {
    pub signature: Vec<u8>,
    pub flags: u8,
    pub counter: u32,
}

#[derive(uniffi::Object)]
pub struct Core {
    pub(crate) store: Arc<Store>,
    pub(crate) platform: Arc<dyn Platform>,
    pub(crate) pool: connect::Pool,
    pub(crate) highlighter: parking_lot::RwLock<Option<Arc<term_core::Highlighter>>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) server: parking_lot::Mutex<Option<web_clients::Server>>,
    pub(crate) firebase: firebase::State,
    pub(crate) recorders: terminal::Recorders,
}

#[uniffi::export]
impl Core {
    /// `key` is 32 random bytes from this device's Keychain.
    #[uniffi::constructor]
    pub fn open(path: String, key: Vec<u8>, platform: Arc<dyn Platform>) -> Result<Arc<Self>> {
        let Ok(key) = <[u8; 32]>::try_from(key) else { return fail("the database key must have 32 bytes") };
        let core = Self::with_store(Store::open(Path::new(&path), &key)?, platform)?;
        #[cfg(debug_assertions)]
        core.firebase_endpoints_for_tests();
        Ok(core)
    }

    pub fn device_id(&self) -> String {
        self.store.device_id()
    }
}

impl Core {
    pub fn with_store(store: Store, platform: Arc<dyn Platform>) -> Result<Arc<Self>> {
        if store.vault(PERSONAL).is_err() {
            store.create_vault(PERSONAL, "Personal", VaultKind::Personal, Role::Owner)?;
        }
        let _ = store.end_open_logs();
        Ok(Arc::new(Self {
            store: Arc::new(store),
            platform,
            pool: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            server: Default::default(),
            firebase: Default::default(),
            recorders: Default::default(),
            highlighter: Default::default(),
        }))
    }
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }
}

/// Network work runs here, whatever thread the app calls from.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("core").build().expect("threads are available"))
}

/// Runs `work` on the runtime. Dropping the returned future (a cancelled Swift task) stops it.
pub(crate) async fn run<T: Send + 'static>(work: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
    struct StopOnDrop(net_ssh::rt::Task);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _stop = StopOnDrop(start(async move {
        let _ = tx.send(work.await);
    }));
    rx.await.unwrap_or_else(|_| fail("internal error"))
}
/// Starts something in the background, from any thread.
pub(crate) fn start(work: impl Future<Output = ()> + Send + 'static) -> net_ssh::rt::Task {
    #[cfg(not(target_arch = "wasm32"))]
    let _rt = runtime().enter();
    net_ssh::rt::spawn(work)
}

pub(crate) fn now() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
