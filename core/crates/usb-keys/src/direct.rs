use crate::{Made, Signature};
use ctap_hid_fido2::fidokey::{CredentialSupportedKeyType, GetAssertionArgsBuilder, MakeCredentialArgsBuilder};
use ctap_hid_fido2::{get_fidokey_devices, FidoKeyHid, LibCfg};

fn devices() -> Result<Vec<FidoKeyHid>, String> {
    let mut config = LibCfg::init();
    config.enable_keep_alive_msg = false;
    let all = get_fidokey_devices();
    let list: Vec<_> = all.iter().filter_map(|d| FidoKeyHid::new(std::slice::from_ref(&d.param), &config).ok()).collect();
    match (all.is_empty(), list.is_empty()) {
        (true, _) => Err("plug in your security key".into()),
        (_, true) => Err("this app may not use the security key. Unplug it and plug it in again".into()),
        _ => Ok(list),
    }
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

/// `verify` matters only where the system asks for the PIN.
pub fn sign(application: &str, handle: &[u8], data: &[u8], pin: Option<&str>, _verify: bool) -> Result<Signature, String> {
    let mut last = String::new();
    for d in devices()? {
        // The library hashes the data, as SSH expects.
        let args = GetAssertionArgsBuilder::new(application, data).credential_id(handle);
        let args = match pin {
            Some(p) => args.pin(p),
            None => args.without_pin_and_uv(),
        };
        match d.get_assertion_with_args(&args.build()).map(|mut l| l.pop()) {
            Ok(Some(a)) => match crate::signature(&a.auth_data, &a.signature) {
                Some(s) => return Ok(s),
                None => last = "the security key gave no signature".into(),
            },
            Ok(None) => last = "the security key gave no signature".into(),
            // Another plugged-in key may be the right one.
            Err(e) => last = explain(&e.to_string()),
        }
    }
    Err(last)
}
pub fn make(ed25519: bool, application: &str, _name: &str, pin: Option<&str>, _verify: bool) -> Result<Made, String> {
    let mut list = devices()?;
    if list.len() > 1 {
        return Err("plug in only the security key you want to use".into());
    }
    let mut challenge = [0; 32];
    getrandom::fill(&mut challenge).map_err(|e| e.to_string())?;
    let kind = if ed25519 { CredentialSupportedKeyType::Ed25519 } else { CredentialSupportedKeyType::Ecdsa256 };
    let args = MakeCredentialArgsBuilder::new(application, &challenge).key_type(kind);
    let args = match pin {
        Some(p) => args.pin(p),
        None => args.without_pin_and_uv(),
    };
    let a = list.remove(0).make_credential_with_args(&args.build()).map_err(|e| explain(&e.to_string()))?;
    Ok(Made { point: a.credential_publickey.der, handle: a.credential_descriptor.id })
}
