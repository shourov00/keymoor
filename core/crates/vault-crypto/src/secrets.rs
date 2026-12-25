use crate::{random, CryptoError, Result};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// 256-bit symmetric key, wiped from memory on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SymmetricKey([u8; 32]);

pub type VaultKey = SymmetricKey;

impl SymmetricKey {
    pub fn generate() -> Self {
        Self(random())
    }
    pub fn from_bytes(b: [u8; 32]) -> Self {
        Self(b)
    }
    pub fn from_slice(b: &[u8]) -> Result<Self> {
        Ok(Self(b.try_into().map_err(|_| CryptoError::Malformed("key length"))?))
    }
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
    pub fn derive(&self, purpose: &str) -> SymmetricKey {
        derive(&self.0, purpose)
    }
    /// Identifies the key without revealing it.
    pub(crate) fn commitment(&self) -> [u8; 32] {
        *self.derive("commitment").as_bytes()
    }
}

impl std::fmt::Debug for SymmetricKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SymmetricKey(..)")
    }
}

pub(crate) fn derive(secret: &[u8], purpose: &str) -> SymmetricKey {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(b"vault-crypto/1"), secret)
        .expand(purpose.as_bytes(), &mut out)
        .expect("32 bytes is a valid HKDF length");
    SymmetricKey(out)
}

/// Public half of a recipient; safe to store anywhere.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct RecipientPublic(pub [u8; 32]);

/// Private half of a recipient: whoever holds it can open the vault.
#[derive(Clone)]
pub struct RecipientSecret(StaticSecret);

impl RecipientSecret {
    pub fn generate() -> Self {
        Self(StaticSecret::from(random::<32>()))
    }
    pub fn from_bytes(b: [u8; 32]) -> Self {
        Self(StaticSecret::from(b))
    }
    pub fn from_slice(b: &[u8]) -> Result<Self> {
        Ok(Self::from_bytes(b.try_into().map_err(|_| CryptoError::Malformed("key length"))?))
    }
    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }
    pub fn public(&self) -> RecipientPublic {
        RecipientPublic(PublicKey::from(&self.0).to_bytes())
    }
    pub(crate) fn diffie_hellman(&self, other: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>> {
        let shared = self.0.diffie_hellman(&PublicKey::from(*other));
        // Low-order points would give an all-zero, attacker-known secret.
        if !shared.was_contributory() {
            return Err(CryptoError::Authentication);
        }
        Ok(Zeroizing::new(shared.to_bytes()))
    }
    pub(crate) fn auth_key(&self) -> SymmetricKey {
        derive(&*self.to_bytes(), "recipient-auth")
    }
    pub fn from_passphrase(passphrase: &str, p: &PassphraseParams) -> Result<Self> {
        Ok(Self::from_bytes(*stretch(passphrase, p)?.as_bytes()))
    }
}

/// Argon2id cost parameters, stored in the clear beside whatever they protect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PassphraseParams {
    pub salt: [u8; 16],
    pub memory_kib: u32,
    pub iterations: u32,
    pub lanes: u32,
}

impl PassphraseParams {
    pub fn recommended() -> Self {
        Self { salt: random(), memory_kib: 64 * 1024, iterations: 3, lanes: 1 }
    }
    fn check(&self) -> Result<()> {
        // The parameters come from storage: refuse weak ones (downgrade) and absurd ones (denial
        // of service).
        let ok = (19 * 1024..=1024 * 1024).contains(&self.memory_kib)
            && (2..=16).contains(&self.iterations)
            && (1..=4).contains(&self.lanes);
        ok.then_some(()).ok_or(CryptoError::Malformed("passphrase parameters"))
    }
}

pub(crate) fn stretch(passphrase: &str, p: &PassphraseParams) -> Result<SymmetricKey> {
    p.check()?;
    let params = argon2::Params::new(p.memory_kib, p.iterations, p.lanes, Some(32))
        .map_err(|_| CryptoError::Malformed("passphrase parameters"))?;
    let mut out = Zeroizing::new([0u8; 32]);
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), &p.salt, &mut *out)
        .map_err(|_| CryptoError::Malformed("passphrase parameters"))?;
    Ok(SymmetricKey(*out))
}

/// What to store to recognise a short code later, without storing the code: salt and hash.
pub fn hash_pin(pin: &str) -> Result<Vec<u8>> {
    let p = PassphraseParams::recommended();
    Ok([&p.salt[..], &stretch(pin, &p)?.0].concat())
}
pub fn check_pin(pin: &str, stored: &[u8]) -> bool {
    let Some((salt, hash)) = stored.split_first_chunk::<16>().filter(|(_, h)| h.len() == 32) else { return false };
    let p = PassphraseParams { salt: *salt, ..PassphraseParams::recommended() };
    stretch(pin, &p).is_ok_and(|k| subtle::ConstantTimeEq::ct_eq(&k.0[..], hash).into())
}

/// Crockford base32: no I, L, O or U, so it survives handwriting.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn encode_code(data: &[u8]) -> String {
    let mut chars = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for &b in data {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            chars.push(ALPHABET[((acc >> bits) & 31) as usize]);
        }
    }
    debug_assert_eq!(bits, 0, "code sizes are multiples of 5 bytes");
    chars.chunks(5).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("-")
}

fn decode_code<const N: usize>(text: &str) -> Result<Zeroizing<[u8; N]>> {
    let mut out = Zeroizing::new([0u8; N]);
    let (mut acc, mut bits, mut n) = (0u32, 0, 0);
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        let v = ALPHABET.iter().position(|a| *a as char == c).ok_or(CryptoError::BadCode)?;
        acc = (acc << 5) | v as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            *out.get_mut(n).ok_or(CryptoError::BadCode)? = (acc >> bits) as u8;
            n += 1;
        }
    }
    if n != N || bits != 0 {
        return Err(CryptoError::BadCode);
    }
    Ok(out)
}

fn with_checksum(secret: &[u8], out: &mut [u8]) {
    let digest = Sha256::digest(secret);
    let (body, sum) = out.split_at_mut(secret.len());
    body.copy_from_slice(secret);
    let n = sum.len();
    sum.copy_from_slice(&digest[..n]);
}

/// The printed recovery key: 160 random bits plus a 40-bit checksum, as 8 groups of 5 characters.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct RecoveryKey([u8; 20]);

impl RecoveryKey {
    pub fn generate() -> Self {
        Self(random())
    }
    pub fn to_text(&self) -> String {
        let mut b = Zeroizing::new([0u8; 25]);
        with_checksum(&self.0, &mut *b);
        encode_code(&*b)
    }
    pub fn parse(text: &str) -> Result<Self> {
        let b = decode_code::<25>(text)?;
        let key = Self(b[..20].try_into().unwrap());
        let mut expect = Zeroizing::new([0u8; 25]);
        with_checksum(&key.0, &mut *expect);
        if *expect != *b {
            return Err(CryptoError::BadCode);
        }
        Ok(key)
    }
    pub fn secret(&self) -> RecipientSecret {
        RecipientSecret::from_bytes(*derive(&self.0, "recovery-key").as_bytes())
    }
}

/// Code shown on a new device and typed or scanned on an approved one. 100 random bits, so the
/// storage provider cannot guess it even offline.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct PairingCode([u8; 15]);

impl PairingCode {
    pub fn generate() -> Self {
        let mut b = [0u8; 15];
        let secret: [u8; 13] = random();
        with_checksum(&secret, &mut b);
        Self(b)
    }
    pub fn to_text(&self) -> String {
        encode_code(&self.0)
    }
    pub fn parse(text: &str) -> Result<Self> {
        let b = decode_code::<15>(text)?;
        let mut expect = [0u8; 15];
        with_checksum(&b[..13], &mut expect);
        if expect != *b {
            return Err(CryptoError::BadCode);
        }
        Ok(Self(*b))
    }
    pub(crate) fn auth_key(&self) -> SymmetricKey {
        derive(&self.0, "pairing-code")
    }
}
