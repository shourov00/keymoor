//! FIDO2 security keys on USB. iPadOS does not let apps talk to them; for a page the app around it does.

use crate::{fail, Result, SecurityKeyRequest, SecurityKeySignature};
use net_ssh::keys::KeyInfo;

#[cfg(target_os = "macos")]
mod usb {
    use super::*;
    use crate::CoreError;
    pub fn sign(r: &SecurityKeyRequest, pin: Option<&str>) -> Result<SecurityKeySignature> {
        let s = usb_keys::sign(&r.application, &r.key_handle, &r.data, pin, r.require_pin).map_err(CoreError::Failed)?;
        Ok(SecurityKeySignature { signature: s.signature, flags: s.flags, counter: s.counter })
    }
    pub fn make(ed25519: bool, application: &str, pin: Option<&str>, always_pin: bool, comment: &str) -> Result<KeyInfo> {
        let m = usb_keys::make(ed25519, application, comment, pin, always_pin).map_err(CoreError::Failed)?;
        crate::security_key_file(&m.point, &m.handle, application, always_pin, comment)
    }
}

/// The same functions must exist on every platform, because all share one Swift interface.
#[cfg(not(target_os = "macos"))]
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
    use crate::security_key_file;
    use net_ssh::keys;
    use russh::keys::ssh_key::public;

    #[test]
    fn key_files_are_what_openssh_expects() {
        let p256 = keys::generate(keys::KeyType::EcdsaP256, "", None).unwrap();
        let p256 = public::PublicKey::from_openssh(&p256.public_key).unwrap();
        let point = p256.key_data().ecdsa().unwrap().as_sec1_bytes().to_vec();
        for (point, name) in [(&[7u8; 32][..], "sk-ssh-ed25519@openssh.com"), (&point, "sk-ecdsa-sha2-nistp256@openssh.com")] {
            let k = security_key_file(point, &[1, 2, 3], "ssh:test", true, "me@mac").unwrap();
            assert_eq!(k.algorithm, name);
            let r = crate::connect::security_key(&k.private_key, None).unwrap();
            assert_eq!((r.application.as_str(), r.key_handle, r.require_pin), ("ssh:test", vec![1, 2, 3], true));
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(file.path(), &k.private_key).unwrap();
            let out = std::process::Command::new("ssh-keygen").args(["-y", "-f"]).arg(file.path()).output().unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), k.public_key.trim());
        }
        assert!(security_key_file(&[1; 9], &[1], "ssh:", false, "").is_err());
    }
}
