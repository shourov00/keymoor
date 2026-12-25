use crate::keys::signature_blob;
use crate::{ExternalSigner, NetError, Result};
use russh::keys::signature::Signer;
use russh::keys::ssh_encoding::Encode;
use russh::keys::ssh_key::private::KeypairData;
use russh::keys::{Certificate, HashAlg, PrivateKey, PublicKey};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[derive(Clone)]
pub enum AgentKey {
    Local { key: Arc<PrivateKey>, certificate: Option<Box<Certificate>> },
    External { public: PublicKey, signer: Arc<dyn ExternalSigner> },
}

impl AgentKey {
    pub fn from_text(private_key: &str, passphrase: Option<&str>, certificate: Option<&str>) -> Result<Self> {
        Ok(Self::Local {
            key: Arc::new(crate::keys::parse_private(private_key, passphrase)?),
            certificate: certificate.map(crate::keys::parse_certificate).transpose()?.map(Box::new),
        })
    }
    fn public(&self) -> &PublicKey {
        match self {
            Self::Local { key, .. } => key.public_key(),
            Self::External { public, .. } => public,
        }
    }
    fn blobs(&self) -> Vec<(Vec<u8>, String)> {
        let name = self.public().comment().as_str_lossy().to_owned();
        let mut out = vec![];
        if let Self::Local { certificate: Some(c), .. } = self {
            out.extend(c.to_bytes().ok().map(|b| (b, name.clone())));
        }
        out.extend(self.public().to_bytes().ok().map(|b| (b, name)));
        out
    }
    async fn sign(&self, data: Vec<u8>, flags: u32) -> Result<Vec<u8>> {
        match self {
            Self::Local { key, .. } => {
                let hash = match flags {
                    f if f & 4 != 0 => Some(HashAlg::Sha512),
                    f if f & 2 != 0 => Some(HashAlg::Sha256),
                    _ => None,
                };
                let sig = match key.key_data() {
                    KeypairData::Rsa(rsa) => (rsa, hash).try_sign(&data),
                    k => k.try_sign(&data),
                };
                let sig = sig.map_err(|e| NetError::Key(e.to_string()))?;
                sig.encode_vec().map_err(|e| NetError::Key(e.to_string()))
            }
            Self::External { public, signer } => {
                signature_blob(&public.algorithm(), &signer.sign(data).await.map_err(NetError::Key)?)
            }
        }
    }
}

#[derive(Default)]
pub struct BuiltInAgent {
    keys: Vec<AgentKey>,
}

impl BuiltInAgent {
    pub fn new(keys: Vec<AgentKey>) -> Self {
        Self { keys }
    }

    /// Speaks the agent protocol: list keys and sign. Everything else (adding, removing, locking)
    /// is refused, because a remote host has no business changing the agent.
    pub(crate) async fn serve(&self, mut s: impl AsyncRead + AsyncWrite + Unpin) -> std::io::Result<()> {
        const FAILURE: &[u8] = &[5];
        loop {
            let len = match s.read_u32().await {
                Ok(n) if (1..=256 * 1024).contains(&n) => n,
                _ => return Ok(()),
            };
            let mut msg = vec![0; len as usize];
            s.read_exact(&mut msg).await?;
            let reply = match msg[0] {
                11 => {
                    let blobs: Vec<_> = self.keys.iter().flat_map(AgentKey::blobs).collect();
                    let mut r = vec![12];
                    r.extend((blobs.len() as u32).to_be_bytes());
                    for (b, name) in blobs {
                        put(&mut r, &b);
                        put(&mut r, name.as_bytes());
                    }
                    r
                }
                13 => self.sign_request(&msg[1..]).await.unwrap_or_else(|| FAILURE.to_vec()),
                _ => FAILURE.to_vec(),
            };
            s.write_u32(reply.len() as u32).await?;
            s.write_all(&reply).await?;
            s.flush().await?;
        }
    }

    async fn sign_request(&self, mut m: &[u8]) -> Option<Vec<u8>> {
        let blob = take(&mut m)?;
        let data = take(&mut m)?.to_vec();
        let flags = u32::from_be_bytes(m.get(..4)?.try_into().ok()?);
        let key = self.keys.iter().find(|k| k.blobs().iter().any(|(b, _)| b == blob))?;
        let sig = key.sign(data, flags).await.ok()?;
        let mut r = vec![14];
        put(&mut r, &sig);
        Some(r)
    }
}

fn put(out: &mut Vec<u8>, s: &[u8]) {
    out.extend((s.len() as u32).to_be_bytes());
    out.extend(s);
}
fn take<'a>(m: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (n, rest) = m.split_at_checked(4)?;
    let (s, rest) = rest.split_at_checked(u32::from_be_bytes(n.try_into().ok()?) as usize)?;
    *m = rest;
    Some(s)
}
