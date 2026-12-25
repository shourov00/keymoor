use crate::secrets::{stretch, PassphraseParams};
use crate::{random, CryptoError, Result, SymmetricKey};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

const RECORD_V1: u8 = 1;
const HEADER: usize = 1 + 4 + 24;

pub(crate) fn seal(key: &SymmetricKey, aad: &[u8], msg: &[u8]) -> Vec<u8> {
    let nonce: [u8; 24] = random();
    let mut out = nonce.to_vec();
    let ct = XChaCha20Poly1305::new(&(*key.as_bytes()).into())
        .encrypt(&XNonce::from(nonce), Payload { msg, aad })
        .expect("message fits in memory");
    out.extend(ct);
    out
}

pub(crate) fn open(key: &SymmetricKey, aad: &[u8], data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if data.len() < 24 + 16 {
        return Err(CryptoError::Malformed("too short"));
    }
    let (nonce, ct) = data.split_at(24);
    let nonce: [u8; 24] = nonce.try_into().unwrap();
    XChaCha20Poly1305::new(&(*key.as_bytes()).into())
        .decrypt(&XNonce::from(nonce), Payload { msg: ct, aad })
        .map(Zeroizing::new)
        .map_err(|_| CryptoError::Authentication)
}

/// Where a record lives. Bound into the authentication tag, so a sealed record cannot be moved to
/// another record name or another vault.
#[derive(Clone, Copy, Debug)]
pub struct RecordContext<'a> {
    pub vault_id: &'a str,
    pub record_id: &'a str,
}

fn record_aad(ctx: RecordContext<'_>, epoch: u32) -> Vec<u8> {
    let mut aad = b"record/1\0".to_vec();
    for part in [ctx.vault_id, ctx.record_id] {
        aad.extend((part.len() as u32).to_le_bytes());
        aad.extend(part.as_bytes());
    }
    aad.extend(epoch.to_le_bytes());
    aad
}

/// Size buckets hide what kind of record a ciphertext holds.
fn padded_len(n: usize) -> usize {
    [256, 512, 1024, 2048, 4096].into_iter().find(|b| n <= *b).unwrap_or(n.div_ceil(4096) * 4096)
}

pub fn seal_record(key: &SymmetricKey, epoch: u32, ctx: RecordContext<'_>, data: &[u8]) -> Vec<u8> {
    let mut padded = Zeroizing::new(vec![0u8; padded_len(data.len() + 4)]);
    padded[..4].copy_from_slice(&(data.len() as u32).to_le_bytes());
    padded[4..4 + data.len()].copy_from_slice(data);
    let mut out = vec![RECORD_V1];
    out.extend(epoch.to_le_bytes());
    out.extend(seal(&key.derive("records"), &record_aad(ctx, epoch), &padded));
    out
}

pub fn open_record<'k>(
    key_for: impl Fn(u32) -> Option<&'k SymmetricKey>,
    ctx: RecordContext<'_>,
    blob: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    match blob.first() {
        Some(&RECORD_V1) => {}
        Some(_) => return Err(CryptoError::UnsupportedVersion),
        None => return Err(CryptoError::Malformed("empty record")),
    }
    if blob.len() < HEADER + 16 {
        return Err(CryptoError::Malformed("too short"));
    }
    let epoch = u32::from_le_bytes(blob[1..5].try_into().unwrap());
    let key = key_for(epoch).ok_or(CryptoError::MissingEpoch(epoch))?;
    let padded = open(&key.derive("records"), &record_aad(ctx, epoch), &blob[5..])?;
    let n = padded.get(..4).ok_or(CryptoError::Malformed("padding"))?;
    let n = u32::from_le_bytes(n.try_into().unwrap()) as usize;
    let data = padded.get(4..4 + n).ok_or(CryptoError::Malformed("padding"))?;
    Ok(Zeroizing::new(data.to_vec()))
}

const BLOB_MAGIC: &[u8; 8] = b"SSHVLT\x01\n";

pub fn seal_blob(passphrase: &str, data: &[u8]) -> Result<Vec<u8>> {
    let p = PassphraseParams::recommended();
    let mut out = BLOB_MAGIC.to_vec();
    out.extend(p.salt);
    for v in [p.memory_kib, p.iterations, p.lanes] {
        out.extend(v.to_le_bytes());
    }
    let aad = out.clone();
    out.extend(seal(&stretch(passphrase, &p)?.derive("file"), &aad, data));
    Ok(out)
}

pub fn open_blob(passphrase: &str, file: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    const H: usize = 8 + 16 + 12;
    if file.len() < H || file[..7] != BLOB_MAGIC[..7] {
        // Byte 7 of the magic is a newline so text-mode mangling is caught as well.
        return Err(CryptoError::Malformed("not an export file"));
    }
    if file[..8] != BLOB_MAGIC[..] {
        return Err(CryptoError::UnsupportedVersion);
    }
    let int = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
    let p = PassphraseParams {
        salt: file[8..24].try_into().unwrap(),
        memory_kib: int(24),
        iterations: int(28),
        lanes: int(32),
    };
    open(&stretch(passphrase, &p)?.derive("file"), &file[..H], &file[H..])
}
