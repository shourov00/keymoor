//! Newer versions of the Mac, iPhone and iPad app, checked against the release key. See the crate `update`.

use crate::{run, CoreError, Result};

/// A newer version and the file this device would use.
#[derive(uniffi::Record, Clone)]
pub struct AppUpdate {
    pub version: String,
    /// The release on GitHub, with what is new.
    pub page: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}
impl From<update::Update> for AppUpdate {
    fn from(u: update::Update) -> Self {
        Self { version: u.version, page: u.page, file: u.file, size: u.size, sha256: u.sha256 }
    }
}
impl From<AppUpdate> for update::Update {
    fn from(u: AppUpdate) -> Self {
        Self { version: u.version, page: u.page, file: u.file, size: u.size, sha256: u.sha256 }
    }
}

/// Whether this build carries the key that checks updates.
#[uniffi::export]
pub fn can_update() -> bool {
    update::can_update()
}

/// A version newer than `current`, or nothing. `phone` asks for the iPhone and iPad file.
#[uniffi::export]
pub async fn check_update(current: String, phone: bool) -> Result<Option<AppUpdate>> {
    let kind = if phone { update::Kind::Ios } else { update::Kind::Mac };
    run(async move { Ok(update::check(update::reqwest::Client::builder(), &current, kind).await.map_err(CoreError::Offline)?.map(Into::into)) }).await
}

/// Downloads the file into `folder` and returns its path once it matches the signed list.
#[uniffi::export]
pub async fn fetch_update(release: AppUpdate, folder: String) -> Result<String> {
    run(async move {
        let file = update::fetch(update::reqwest::Client::builder(), &release.into(), std::path::Path::new(&folder)).await.map_err(CoreError::Failed)?;
        Ok(file.to_string_lossy().into_owned())
    })
    .await
}
