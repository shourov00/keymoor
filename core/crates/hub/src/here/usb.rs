//! Security keys on USB, which no web page may use for SSH.

use crate::access::User;
use crate::{Error, Result};
use axum::Json;
use serde::Deserialize;

/// SSH's own names only: a sign-in at a website must never be signed here.
fn ssh(application: &str) -> Result<()> {
    if application.starts_with("ssh:") { Ok(()) } else { Err(Error::Forbidden) }
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<Json<T>> {
    let r = tokio::task::spawn_blocking(f).await.map_err(|e| Error::Internal(e.to_string()))?;
    r.map(Json).map_err(Error::Invalid)
}

#[derive(Deserialize)]
pub struct Sign {
    application: String,
    key_handle: Vec<u8>,
    data: Vec<u8>,
    require_pin: bool,
    pin: Option<String>,
}
pub async fn sign(_: User, Json(q): Json<Sign>) -> Result<Json<usb_keys::Signature>> {
    ssh(&q.application)?;
    blocking(move || usb_keys::sign(&q.application, &q.key_handle, &q.data, q.pin.as_deref(), q.require_pin)).await
}

#[derive(Deserialize)]
pub struct Make {
    ed25519: bool,
    application: String,
    name: String,
    require_pin: bool,
    pin: Option<String>,
}
pub async fn make(_: User, Json(q): Json<Make>) -> Result<Json<usb_keys::Made>> {
    ssh(&q.application)?;
    blocking(move || usb_keys::make(q.ed25519, &q.application, &q.name, q.pin.as_deref(), q.require_pin)).await
}
