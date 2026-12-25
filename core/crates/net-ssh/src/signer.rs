//! Keys whose private half this library never sees: Secure Enclave, security keys, OS agents.

use crate::{keys, NetError};
use async_trait::async_trait;
use russh::keys::{agent::AgentIdentity, HashAlg};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum SignatureParts {
    EcdsaP256Der(Vec<u8>),
    /// FIDO2 assertion: DER for `sk-ecdsa`, raw 64 bytes for `sk-ed25519`.
    SecurityKey { signature: Vec<u8>, flags: u8, counter: u32 },
}

#[async_trait]
pub trait ExternalSigner: Send + Sync {
    async fn sign(&self, data: Vec<u8>) -> Result<SignatureParts, String>;
}

pub(crate) struct SignerAdapter {
    pub signer: Arc<dyn ExternalSigner>,
}

impl russh::Signer for SignerAdapter {
    type Error = NetError;
    async fn auth_sign(&mut self, id: &AgentIdentity, _: Option<HashAlg>, mut data: Vec<u8>) -> Result<Vec<u8>, NetError> {
        let parts = self.signer.sign(data.clone()).await.map_err(NetError::Key)?;
        let blob = keys::signature_blob(&id.public_key().algorithm(), &parts)?;
        data.extend((blob.len() as u32).to_be_bytes());
        data.extend(blob);
        Ok(data)
    }
}
