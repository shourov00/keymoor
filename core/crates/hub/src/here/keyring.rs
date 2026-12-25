//! Keeps one secret of the page in the desktop's keyring: WebKit on Linux cannot store a key that it never gives out.

use crate::access::User;
use crate::{Error, Result};
use axum::body::Bytes;
use axum::http::StatusCode;
use secret_service::{EncryptionType, SecretService};
use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

const LONG: usize = 32;

fn name() -> HashMap<&'static str, &'static str> {
    [("service", "Kodescape Shell"), ("account", "vault")].into()
}
/// The keyring may ask the user for its password, and does not answer before.
async fn soon<T>(work: impl Future<Output = std::result::Result<T, secret_service::Error>>) -> Result<T> {
    let words = |why: String| Error::Invalid(format!("The keyring of this computer did not open: {why}"));
    tokio::time::timeout(Duration::from_secs(120), work).await.map_err(|_| words("it did not answer".into()))?.map_err(|e| words(e.to_string()))
}

pub async fn read(_: User) -> Result<Vec<u8>> {
    let found = soon(async {
        let service = SecretService::connect(EncryptionType::Dh).await?;
        let all = service.search_items(name()).await?;
        let Some(item) = all.unlocked.first().or(all.locked.first()) else { return Ok(None) };
        item.unlock().await?;
        item.get_secret().await.map(Some)
    });
    found.await?.ok_or(Error::NotFound)
}

pub async fn write(_: User, secret: Bytes) -> Result<StatusCode> {
    if secret.len() != LONG {
        return Err(Error::Invalid(format!("A key of {LONG} bytes is needed.")));
    }
    let done = soon(async {
        let service = SecretService::connect(EncryptionType::Dh).await?;
        let keyring = match service.get_default_collection().await {
            Ok(c) => c,
            Err(_) => service.get_any_collection().await?,
        };
        keyring.unlock().await?;
        keyring.create_item("Kodescape Shell", name(), &secret, true, "application/octet-stream").await.map(drop)
    });
    done.await.map(|()| StatusCode::NO_CONTENT)
}
