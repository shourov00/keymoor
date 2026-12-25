//! FIDO2 security keys on USB. Only on the Mac: iPadOS does not let apps talk to them.

use crate::{fail, Result, SecurityKeyRequest, SecurityKeySignature};
use net_ssh::keys::{self, KeyInfo};
use russh::keys::ssh_key::{private, public, LineEnding, PrivateKey};

/// "The key must be touched" and "the PIN is needed", as OpenSSH notes them.
const TOUCH: u8 = 1;
const VERIFY: u8 = 4;

#[cfg_attr(not(any(target_os = "macos", feature = "usb-keys")), allow(dead_code))]
/// The file OpenSSH writes for a security key: it only holds the handle, which is useless without
/// the key itself. `point` is the raw public key.
fn key_file(point: &[u8], handle: &[u8], application: &str, pin: bool, comment: &str) -> Result<KeyInfo> {
    let flags = TOUCH | if pin { VERIFY } else { 0 };
    let error = |e: russh::keys::ssh_key::Error| crate::CoreError::Failed(format!("the security key gave an unusable answer: {e}"));
    let pair = if let Ok(k) = <[u8; 32]>::try_from(point) {
        let p = public::SkEd25519::new(public::Ed25519PublicKey(k), application);
        private::KeypairData::SkEd25519(private::SkEd25519::new(p, flags, handle).map_err(error)?)
    } else {
        let p = keys::public_key_from_p256_point(point, "")?;
        let p = public::PublicKey::from_openssh(&p).map_err(error)?;
        let Some(public::EcdsaPublicKey::NistP256(p)) = p.key_data().ecdsa() else { return fail("unexpected kind of key") };
        let p = public::SkEcdsaSha2NistP256::new(*p, application);
        private::KeypairData::SkEcdsaSha2NistP256(private::SkEcdsaSha2NistP256::new(p, flags, handle).map_err(error)?)
    };
    let key = PrivateKey::new(pair, comment).map_err(error)?;
    Ok(keys::import(&key.to_openssh(LineEnding::LF).map_err(error)?, None)?)
}

#[cfg(any(target_os = "macos", feature = "usb-keys"))]
mod usb {
    use super::*;
    use ctap_hid_fido2::fidokey::{CredentialSupportedKeyType, GetAssertionArgsBuilder, MakeCredentialArgsBuilder};
    use ctap_hid_fido2::{get_fidokey_devices, FidoKeyHid, LibCfg};

    fn devices() -> Result<Vec<FidoKeyHid>> {
        let mut config = LibCfg::init();
        config.enable_keep_alive_msg = false;
        let list: Vec<_> = get_fidokey_devices().into_iter().filter_map(|d| FidoKeyHid::new(&[d.param], &config).ok()).collect();
        if list.is_empty() {
            return fail("plug in your security key");
        }
        Ok(list)
    }
    /// The library reports the key's answer as text with the CTAP status code in it.
    fn explain(e: &str) -> String {
        let has = |codes: &[&str]| codes.iter().any(|c| e.contains(c));
        if has(&["PIN_INVALID", "0x31"]) {
            "the PIN of the security key is wrong"
        } else if has(&["PIN_BLOCKED", "PIN_AUTH_BLOCKED", "0x32", "0x34"]) {
            "the security key is locked after too many wrong PINs. Unplug it and try again"
        } else if has(&["PIN_REQUIRED", "PUAT_REQUIRED", "0x36"]) {
            "the security key needs its PIN"
        } else if has(&["PIN_NOT_SET", "0x35"]) {
            "the security key has no PIN yet"
        } else if has(&["NO_CREDENTIALS", "0x2E"]) {
            "this is not the security key the SSH key was made with"
        } else if has(&["UNSUPPORTED_ALGORITHM", "0x26"]) {
            "this security key does not support Ed25519. Choose ECDSA"
        } else if has(&["OPERATION_DENIED", "ACTION_TIMEOUT", "TIMEOUT", "0x27", "0x3A", "0x2F"]) {
            "the security key was not touched in time"
        } else {
            return format!("the security key reported a problem: {e}");
        }
        .into()
    }

    pub fn sign(r: &SecurityKeyRequest, pin: Option<&str>) -> Result<SecurityKeySignature> {
        let mut last = String::new();
        for d in devices()? {
            // The library hashes the data, as SSH expects.
            let args = GetAssertionArgsBuilder::new(&r.application, &r.data).credential_id(&r.key_handle);
            let args = match pin {
                Some(p) => args.pin(p),
                None => args.without_pin_and_uv(),
            };
            match d.get_assertion_with_args(&args.build()).map(|mut l| l.pop()) {
                // rpIdHash (32), flags, counter (4), …
                Ok(Some(a)) if a.auth_data.len() >= 37 => {
                    let counter = u32::from_be_bytes(a.auth_data[33..37].try_into().expect("four bytes"));
                    return Ok(SecurityKeySignature { signature: a.signature, flags: a.auth_data[32], counter });
                }
                Ok(_) => last = "the security key gave no signature".into(),
                // Another plugged-in key may be the right one.
                Err(e) => last = explain(&e.to_string()),
            }
        }
        fail(last)
    }
    pub fn make(ed25519: bool, application: &str, pin: Option<&str>, always_pin: bool, comment: &str) -> Result<KeyInfo> {
        let mut list = devices()?;
        if list.len() > 1 {
            return fail("plug in only the security key you want to use");
        }
        let challenge = vault_store::new_id();
        let kind = if ed25519 { CredentialSupportedKeyType::Ed25519 } else { CredentialSupportedKeyType::Ecdsa256 };
        let args = MakeCredentialArgsBuilder::new(application, challenge.as_bytes()).key_type(kind);
        let args = match pin {
            Some(p) => args.pin(p),
            None => args.without_pin_and_uv(),
        };
        let a = list.remove(0).make_credential_with_args(&args.build()).map_err(|e| crate::CoreError::Failed(explain(&e.to_string())))?;
        key_file(&a.credential_publickey.der, &a.credential_descriptor.id, application, always_pin, comment)
    }
}

/// The same functions must exist on every platform, because all share one Swift interface.
#[cfg(not(any(target_os = "macos", feature = "usb-keys")))]
mod usb {
    use super::*;
    pub fn sign(_: &SecurityKeyRequest, _: Option<&str>) -> Result<SecurityKeySignature> {
        fail("security keys can only be used on a Mac")
    }
    pub fn make(_: bool, _: &str, _: Option<&str>, _: bool, _: &str) -> Result<KeyInfo> {
        fail("security keys can only be used on a Mac")
    }
}

/// Signs with the plugged-in key that the handle belongs to. Waits for the user to touch it.
#[uniffi::export]
pub async fn sign_with_usb_key(request: SecurityKeyRequest, pin: Option<String>) -> Result<SecurityKeySignature> {
    blocking(move || usb::sign(&request, pin.as_deref())).await
}
/// Makes an SSH key inside the plugged-in security key. `application` starts with `ssh:`.
#[uniffi::export]
pub async fn make_usb_key(ed25519: bool, application: String, pin: Option<String>, always_pin: bool, comment: String) -> Result<KeyInfo> {
    if !application.starts_with("ssh:") {
        return fail("the application must start with ssh:");
    }
    blocking(move || usb::make(ed25519, &application, pin.as_deref(), always_pin, &comment)).await
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    crate::run(async move { crate::runtime().spawn_blocking(f).await.unwrap_or_else(|_| fail("the security key could not be used")) }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_files_are_what_openssh_expects() {
        let p256 = keys::generate(keys::KeyType::EcdsaP256, "", None).unwrap();
        let p256 = public::PublicKey::from_openssh(&p256.public_key).unwrap();
        let point = p256.key_data().ecdsa().unwrap().as_sec1_bytes().to_vec();
        for (point, name) in [(&[7u8; 32][..], "sk-ssh-ed25519@openssh.com"), (&point, "sk-ecdsa-sha2-nistp256@openssh.com")] {
            let k = key_file(point, &[1, 2, 3], "ssh:test", true, "me@mac").unwrap();
            assert_eq!(k.algorithm, name);
            let r = crate::connect::security_key(&k.private_key, None).unwrap();
            assert_eq!((r.application.as_str(), r.key_handle, r.require_pin), ("ssh:test", vec![1, 2, 3], true));
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(file.path(), &k.private_key).unwrap();
            let out = std::process::Command::new("ssh-keygen").args(["-y", "-f"]).arg(file.path()).output().unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), k.public_key.trim());
        }
        assert!(key_file(&[1; 9], &[1], "ssh:", false, "").is_err());
    }
}
