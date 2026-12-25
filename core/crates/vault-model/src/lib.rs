mod item;
mod settings;
mod snippet;
mod types;

pub use item::{Clock, Item, Stamp};
pub use settings::{resolve, Effective, SettingSource};
pub use snippet::{parse_variables, render, SnippetVariable, VariableValue};
pub use types::*;

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();

/// Fields that hold secrets. "Keep credentials on this device" leaves them out of sync.
pub const SECRET_FIELDS: &[&str] = &[
    "password", "username", "identity_id", "key_id", "telnet_password", "telnet_username", "proxy_username",
    "proxy_password", "private_key", "passphrase", "secret", "token",
];
pub const SECRET_KINDS: &[Kind] = &[Kind::Identity, Kind::Key, Kind::CredentialOverride, Kind::CloudAccount];
