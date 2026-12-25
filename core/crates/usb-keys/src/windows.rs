use crate::{Made, Signature};
use std::ptr::null_mut;
use windows_sys::core::{s, w, HRESULT, PCSTR, PCWSTR};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Networking::WindowsWebServices::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const TIMEOUT: u32 = 60_000;

type Get = unsafe extern "system" fn(HWND, PCWSTR, *const WEBAUTHN_CLIENT_DATA, *const WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS, *mut *mut WEBAUTHN_ASSERTION) -> HRESULT;
type Make = unsafe extern "system" fn(
    HWND,
    *const WEBAUTHN_RP_ENTITY_INFORMATION,
    *const WEBAUTHN_USER_ENTITY_INFORMATION,
    *const WEBAUTHN_COSE_CREDENTIAL_PARAMETERS,
    *const WEBAUTHN_CLIENT_DATA,
    *const WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS,
    *mut *mut WEBAUTHN_CREDENTIAL_ATTESTATION,
) -> HRESULT;
type Free<T> = unsafe extern "system" fn(*const T);

/// Looked up when needed: Windows 10 before version 1903 has no webauthn.dll, and the app would not start there.
/// Safe if `F` is the type of the function with this name.
unsafe fn function<F: Copy>(name: PCSTR) -> Result<F, String> {
    const { assert!(size_of::<F>() == size_of::<usize>()) }
    let dll = LoadLibraryExW(w!("webauthn.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    let found = if dll.is_null() { None } else { GetProcAddress(dll, name) };
    found.map(|f| std::mem::transmute_copy(&f)).ok_or("this Windows is too old for security keys. It needs Windows 10 version 1903 or later".into())
}

fn wide(t: &str) -> Vec<u16> {
    t.encode_utf16().chain([0]).collect()
}
fn verification(needed: bool) -> u32 {
    if needed { WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED } else { WEBAUTHN_USER_VERIFICATION_REQUIREMENT_DISCOURAGED }
}
fn client(data: &mut [u8]) -> WEBAUTHN_CLIENT_DATA {
    WEBAUTHN_CLIENT_DATA {
        dwVersion: WEBAUTHN_CLIENT_DATA_CURRENT_VERSION,
        cbClientDataJSON: data.len() as u32,
        pbClientDataJSON: data.as_mut_ptr(),
        pwszHashAlgId: WEBAUTHN_HASH_ALGORITHM_SHA_256,
    }
}
fn explain(e: HRESULT) -> String {
    match e as u32 {
        // NTE_USER_CANCELLED, ERROR_CANCELLED
        0x8009_0036 | 0x8007_04C7 => "cancelled".into(),
        // NTE_NOT_FOUND, NTE_DEVICE_NOT_FOUND
        0x8009_0011 | 0x8009_0035 => "this is not the security key the SSH key was made with".into(),
        // NTE_NOT_SUPPORTED
        0x8009_0029 => "this security key or this Windows does not support this kind of key. Choose ECDSA".into(),
        c => format!("Windows could not use the security key (error {c:#010x})"),
    }
}
/// Safe if `at` points to `long` bytes, or is null.
unsafe fn bytes<'a>(at: *const u8, long: u32) -> &'a [u8] {
    if at.is_null() { &[] } else { std::slice::from_raw_parts(at, long as usize) }
}

/// Windows asks for the PIN itself.
pub fn sign(application: &str, handle: &[u8], data: &[u8], _pin: Option<&str>, verify: bool) -> Result<Signature, String> {
    let (application, mut handle, mut data) = (wide(application), handle.to_vec(), data.to_vec());
    let mut key = WEBAUTHN_CREDENTIAL_EX {
        dwVersion: WEBAUTHN_CREDENTIAL_EX_CURRENT_VERSION,
        cbId: handle.len() as u32,
        pbId: handle.as_mut_ptr(),
        pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
        dwTransports: 0,
    };
    let mut keys = [&mut key as *mut _];
    let mut list = WEBAUTHN_CREDENTIAL_LIST { cCredentials: 1, ppCredentials: keys.as_mut_ptr() };
    let options = WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS {
        dwVersion: WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_4,
        dwTimeoutMilliseconds: TIMEOUT,
        dwAuthenticatorAttachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM,
        dwUserVerificationRequirement: verification(verify),
        pAllowCredentialList: &mut list,
        ..Default::default()
    };
    let mut answer: *mut WEBAUTHN_ASSERTION = null_mut();
    // Safe: everything pointed to lives until the call returns, and the answer is freed once.
    unsafe {
        let get: Get = function(s!("WebAuthNAuthenticatorGetAssertion"))?;
        let free: Free<WEBAUTHN_ASSERTION> = function(s!("WebAuthNFreeAssertion"))?;
        let e = get(GetForegroundWindow(), application.as_ptr(), &client(&mut data), &options, &mut answer);
        if e < 0 || answer.is_null() {
            return Err(explain(e));
        }
        let a = &*answer;
        let s = crate::signature(bytes(a.pbAuthenticatorData, a.cbAuthenticatorData), bytes(a.pbSignature, a.cbSignature));
        free(answer);
        s.ok_or("the security key gave no signature".into())
    }
}

pub fn make(ed25519: bool, application: &str, name: &str, _pin: Option<&str>, verify: bool) -> Result<Made, String> {
    let (application, name) = (wide(application), wide(if name.is_empty() { "SSH" } else { name }));
    let (mut user, mut challenge) = ([0u8; 32], [0u8; 32]);
    getrandom::fill(&mut user).and_then(|()| getrandom::fill(&mut challenge)).map_err(|e| e.to_string())?;
    let place = WEBAUTHN_RP_ENTITY_INFORMATION { dwVersion: WEBAUTHN_RP_ENTITY_INFORMATION_CURRENT_VERSION, pwszId: application.as_ptr(), pwszName: w!("Kodescape Shell"), ..Default::default() };
    let person = WEBAUTHN_USER_ENTITY_INFORMATION {
        dwVersion: WEBAUTHN_USER_ENTITY_INFORMATION_CURRENT_VERSION,
        cbId: user.len() as u32,
        pbId: user.as_mut_ptr(),
        pwszName: name.as_ptr(),
        pwszDisplayName: name.as_ptr(),
        ..Default::default()
    };
    let mut kind = WEBAUTHN_COSE_CREDENTIAL_PARAMETER {
        dwVersion: WEBAUTHN_COSE_CREDENTIAL_PARAMETER_CURRENT_VERSION,
        pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
        // -8 is EdDSA, which the header has no name for.
        lAlg: if ed25519 { -8 } else { WEBAUTHN_COSE_ALGORITHM_ECDSA_P256_WITH_SHA256 },
    };
    let kinds = WEBAUTHN_COSE_CREDENTIAL_PARAMETERS { cCredentialParameters: 1, pCredentialParameters: &mut kind };
    let options = WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS {
        dwVersion: WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS_VERSION_3,
        dwTimeoutMilliseconds: TIMEOUT,
        dwAuthenticatorAttachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_CROSS_PLATFORM,
        dwUserVerificationRequirement: verification(verify),
        dwAttestationConveyancePreference: WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,
        ..Default::default()
    };
    let mut answer: *mut WEBAUTHN_CREDENTIAL_ATTESTATION = null_mut();
    // Safe: everything pointed to lives until the call returns, and the answer is freed once.
    unsafe {
        let make: Make = function(s!("WebAuthNAuthenticatorMakeCredential"))?;
        let free: Free<WEBAUTHN_CREDENTIAL_ATTESTATION> = function(s!("WebAuthNFreeCredentialAttestation"))?;
        let e = make(GetForegroundWindow(), &place, &person, &kinds, &client(&mut challenge), &options, &mut answer);
        if e < 0 || answer.is_null() {
            return Err(explain(e));
        }
        let a = &*answer;
        let m = crate::made(bytes(a.pbAuthenticatorData, a.cbAuthenticatorData));
        free(answer);
        m.ok_or("the security key gave an unusable answer".into())
    }
}
