use crate::{NetError, Result, SignatureParts};
use russh::keys::ssh_key::{self, LineEnding};
use russh::keys::{Algorithm, Certificate, EcdsaCurve, HashAlg, PrivateKey, PublicKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyType {
    Ed25519,
    EcdsaP256,
    EcdsaP384,
    EcdsaP521,
    Rsa { bits: u32 },
    /// Post-quantum hybrid; needs a very recent server.
    MlDsa44Ed25519,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct KeyInfo {
    pub algorithm: String,
    pub fingerprint: String,
    pub public_key: String,
    pub private_key: String,
    pub comment: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct CertificateInfo {
    pub key_id: String,
    pub principals: Vec<String>,
    pub valid_after: u64,
    pub valid_before: u64,
    pub ca_fingerprint: String,
    pub is_host_certificate: bool,
}

fn err(e: impl std::fmt::Display) -> NetError {
    NetError::Key(e.to_string())
}

pub fn generate(kind: KeyType, comment: &str, passphrase: Option<&str>) -> Result<KeyInfo> {
    let mut rng = russh::keys::key::safe_rng();
    let ecdsa = |curve| Algorithm::Ecdsa { curve };
    let mut key = match kind {
        KeyType::Rsa { bits } => {
            if !(2048..=8192).contains(&bits) {
                return Err(err("RSA keys must have 2048 to 8192 bits"));
            }
            let pair = ssh_key::private::RsaKeypair::random(&mut rng, bits as usize).map_err(err)?;
            PrivateKey::new(ssh_key::private::KeypairData::from(pair), "").map_err(err)?
        }
        KeyType::Ed25519 => PrivateKey::random(&mut rng, Algorithm::Ed25519).map_err(err)?,
        KeyType::EcdsaP256 => PrivateKey::random(&mut rng, ecdsa(EcdsaCurve::NistP256)).map_err(err)?,
        KeyType::EcdsaP384 => PrivateKey::random(&mut rng, ecdsa(EcdsaCurve::NistP384)).map_err(err)?,
        KeyType::EcdsaP521 => PrivateKey::random(&mut rng, ecdsa(EcdsaCurve::NistP521)).map_err(err)?,
        KeyType::MlDsa44Ed25519 => PrivateKey::random(&mut rng, Algorithm::MlDsa44Ed25519).map_err(err)?,
    };
    key.set_comment(comment);
    describe(&key, passphrase)
}

fn describe(key: &PrivateKey, passphrase: Option<&str>) -> Result<KeyInfo> {
    let public = key.public_key();
    let stored = match passphrase.filter(|p| !p.is_empty()) {
        Some(p) => key.encrypt(&mut russh::keys::key::safe_rng(), p).map_err(err)?,
        None => key.clone(),
    };
    Ok(KeyInfo {
        algorithm: public.algorithm().as_str().to_owned(),
        fingerprint: fingerprint(public),
        public_key: public.to_openssh().map_err(err)?,
        private_key: stored.to_openssh(LineEnding::LF).map_err(err)?.to_string(),
        comment: key.comment().as_str_lossy().to_owned(),
    })
}

/// Reads OpenSSH, PEM (PKCS#1, PKCS#8, SEC1) and PuTTY keys and converts them to OpenSSH format.
/// The passphrase is kept on the converted key.
pub fn import(text: &str, passphrase: Option<&str>) -> Result<KeyInfo> {
    describe(&parse_private(text, passphrase)?, passphrase)
}

pub fn needs_passphrase(text: &str) -> bool {
    let t = text.trim_start();
    if t.starts_with("PuTTY-User-Key-File-") {
        return !t.lines().any(|l| l.trim() == "Encryption: none");
    }
    if t.contains("ENCRYPTED") {
        return true;
    }
    PrivateKey::from_openssh(t).is_ok_and(|k| k.is_encrypted())
}

pub(crate) fn parse_private(text: &str, passphrase: Option<&str>) -> Result<PrivateKey> {
    let text = text.replace("\r\n", "\n");
    let passphrase = passphrase.filter(|p| !p.is_empty());
    let key = russh::keys::decode_secret_key(text.trim_start(), passphrase).map_err(|e| {
        if needs_passphrase(&text) {
            err(if passphrase.is_some() { "wrong passphrase" } else { "this key needs its passphrase" })
        } else {
            err(format!("this is not a private key the app can read ({e})"))
        }
    })?;
    if key.is_encrypted() {
        return Err(err("this key needs its passphrase"));
    }
    Ok(key)
}

pub fn parse_public(line: &str) -> Result<PublicKey> {
    PublicKey::from_openssh(line.trim()).map_err(|_| err("this is not a public key"))
}

pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

pub fn fingerprint_of_line(line: &str) -> Result<String> {
    Ok(fingerprint(&parse_public(line)?))
}

/// DSA, or an RSA key shorter than what is advised today.
pub fn is_weak(line: &str) -> bool {
    match parse_public(line) {
        Ok(k) => k.key_data().rsa().is_some_and(|r| r.key_size() < 3072),
        Err(_) => line.trim_start().starts_with("ssh-dss "),
    }
}

pub fn parse_certificate(text: &str) -> Result<Certificate> {
    Certificate::from_openssh(text.trim()).map_err(|_| err("this is not an OpenSSH certificate"))
}

pub fn certificate_info(cert: &str, public_key: Option<&str>) -> Result<CertificateInfo> {
    let c = parse_certificate(cert)?;
    if let Some(p) = public_key {
        if parse_public(p)?.key_data() != c.public_key() {
            return Err(err("this certificate was issued for a different key"));
        }
    }
    Ok(CertificateInfo {
        key_id: c.key_id().to_owned(),
        principals: c.valid_principals().to_vec(),
        valid_after: c.valid_after(),
        valid_before: c.valid_before(),
        ca_fingerprint: c.signature_key().fingerprint(HashAlg::Sha256).to_string(),
        is_host_certificate: c.cert_type().is_host(),
    })
}

/// Public key line for a Secure Enclave key, from its 65-byte uncompressed point.
pub fn public_key_from_p256_point(point: &[u8], comment: &str) -> Result<String> {
    let key = ssh_key::public::EcdsaPublicKey::from_sec1_bytes(point).map_err(err)?;
    PublicKey::new(ssh_key::public::KeyData::Ecdsa(key), comment).to_openssh().map_err(err)
}

/// Shell command that adds a public key to `authorized_keys` once, with the permissions sshd
/// insists on. The key is checked first, so nothing in it can break out of the quotes.
pub fn install_command(public_key: &str) -> Result<String> {
    let key = parse_public(public_key)?;
    let comment: String =
        key.comment().as_str_lossy().chars().filter(|c| c.is_ascii_alphanumeric() || "@._- ".contains(*c)).collect();
    let line = PublicKey::new(key.key_data().clone(), comment).to_openssh().map_err(err)?;
    Ok(format!(
        "umask 077; mkdir -p ~/.ssh && touch ~/.ssh/authorized_keys && \
         {{ grep -qxF '{line}' ~/.ssh/authorized_keys || {{ \
         [ -z \"$(tail -c1 ~/.ssh/authorized_keys)\" ] || echo >> ~/.ssh/authorized_keys; \
         echo '{line}' >> ~/.ssh/authorized_keys; }}; }}"
    ))
}

fn put(out: &mut Vec<u8>, s: &[u8]) {
    out.extend((s.len() as u32).to_be_bytes());
    out.extend(s);
}

/// Splits a DER `SEQUENCE { r INTEGER, s INTEGER }`. DER integers have the same minimal signed
/// form as SSH mpints, so they can be copied over unchanged.
fn der_integers(der: &[u8]) -> Option<(&[u8], &[u8])> {
    fn tlv(d: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
        let (&t, d) = d.split_first()?;
        let (&n, d) = d.split_first()?;
        (t == tag && n < 0x80 && n > 0).then(|| d.split_at_checked(n as usize)).flatten()
    }
    let (seq, rest) = tlv(der, 0x30)?;
    let (r, seq) = tlv(seq, 2)?;
    let (s, end) = tlv(seq, 2)?;
    (rest.is_empty() && end.is_empty()).then_some((r, s))
}

pub(crate) fn signature_blob(algorithm: &Algorithm, parts: &SignatureParts) -> Result<Vec<u8>> {
    let mut out = vec![];
    put(&mut out, algorithm.as_str().as_bytes());
    let ecdsa = |der: &[u8]| -> Result<Vec<u8>> {
        let (r, s) = der_integers(der).ok_or_else(|| err("the signing hardware returned an invalid signature"))?;
        let mut b = vec![];
        put(&mut b, r);
        put(&mut b, s);
        Ok(b)
    };
    match (algorithm, parts) {
        (Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 }, SignatureParts::EcdsaP256Der(der)) => put(&mut out, &ecdsa(der)?),
        (Algorithm::SkEcdsaSha2NistP256, SignatureParts::SecurityKey { signature, flags, counter }) => {
            put(&mut out, &ecdsa(signature)?);
            out.push(*flags);
            out.extend(counter.to_be_bytes());
        }
        (Algorithm::SkEd25519, SignatureParts::SecurityKey { signature, flags, counter }) if signature.len() == 64 => {
            put(&mut out, signature);
            out.push(*flags);
            out.extend(counter.to_be_bytes());
        }
        _ => return Err(err("the signature does not match the key type")),
    }
    Ok(out)
}
