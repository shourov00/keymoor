//! The keyring is stored by an untrusted party, so it is authenticated: a recipient checks that the vault
//! key descends from one vouched for with its secret, which detects a swapped-in key.

mod envelope;
mod keyring;
mod secrets;

pub use envelope::{open_blob, open_record, seal_blob, seal_record, RecordContext};
pub use keyring::{JoinRequest, Keyring, OpenedKeyring, Recipient, RecipientKind};
pub use secrets::{check_pin, hash_pin, 
    PairingCode, PassphraseParams, RecipientPublic, RecipientSecret, RecoveryKey, SymmetricKey,
    VaultKey,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("wrong key, or the data was modified")]
    Authentication,
    #[error("malformed data: {0}")]
    Malformed(&'static str),
    #[error("encrypted by a newer version of the app")]
    UnsupportedVersion,
    #[error("the recovery key or code is not valid; check for typing mistakes")]
    BadCode,
    #[error("this key is not a recipient of the vault")]
    NotARecipient,
    #[error("the vault key was replaced by someone who did not know the previous one")]
    UntrustedKey,
    #[error("the vault keyring is older than one already seen")]
    Rollback,
    #[error("the vault is sealed with key {0}, which this device does not have")]
    MissingEpoch(u32),
}

pub type Result<T> = std::result::Result<T, CryptoError>;

pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the operating system random generator is unavailable");
    b
}
