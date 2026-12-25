//! SSH keys inside a FIDO2 security key on USB. On Windows the system talks to it, because it lets
//! nobody else, and asks for the PIN and the touch itself.

use serde::{Deserialize, Serialize};

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "direct.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

pub use system::{make, sign};

/// Whether the caller has to ask for a PIN and say that the key wants to be touched.
pub const ASKS: bool = !cfg!(windows);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Signature {
    /// DER for ECDSA, 64 bytes for Ed25519.
    pub signature: Vec<u8>,
    pub flags: u8,
    pub counter: u32,
}
/// What OpenSSH needs for the file of such a key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    /// 32 bytes for Ed25519, an uncompressed point for ECDSA.
    pub point: Vec<u8>,
    pub handle: Vec<u8>,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn signature(authenticator: &[u8], signature: &[u8]) -> Option<Signature> {
    // rpIdHash (32), flags, counter (4), …
    let counter = authenticator.get(33..37)?.try_into().ok()?;
    Some(Signature { signature: signature.to_vec(), flags: authenticator[32], counter: u32::from_be_bytes(counter) })
}
/// The new key and its handle in the data of an authenticator. CTAP fixes the order of the fields,
/// so the public key always looks the same.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn made(data: &[u8]) -> Option<Made> {
    let long = u16::from_be_bytes(data.get(53..55)?.try_into().ok()?) as usize;
    let (handle, key) = data.get(55..)?.split_at_checked(long)?;
    let point = if let Some(x) = key.strip_prefix(b"\xa4\x01\x01\x03\x27\x20\x06\x21\x58\x20") {
        x.get(..32)?.to_vec()
    } else {
        let rest = key.strip_prefix(b"\xa5\x01\x02\x03\x26\x20\x01\x21\x58\x20")?;
        let y = rest.get(32..)?.strip_prefix(b"\x22\x58\x20")?;
        [&[4], rest.get(..32)?, y.get(..32)?].concat()
    };
    Some(Made { point, handle: handle.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_key_answers() {
        let mut data = vec![9; 32];
        data.extend([0x45, 0, 0, 1, 2]);
        assert_eq!(signature(&data, b"sig"), Some(Signature { signature: b"sig".to_vec(), flags: 0x45, counter: 258 }));
        assert_eq!(signature(&data[..36], b"sig"), None);
        data.extend([0; 16]);
        data.extend([0, 3, 7, 8, 9]);
        let start = data.clone();
        data.extend(b"\xa5\x01\x02\x03\x26\x20\x01\x21\x58\x20");
        data.extend([1; 32]);
        data.extend(b"\x22\x58\x20");
        data.extend([2; 32]);
        let m = made(&data).unwrap();
        assert_eq!((m.handle, m.point.len(), m.point[0], m.point[1], m.point[64]), (vec![7, 8, 9], 65, 4, 1, 2));
        for n in 0..data.len() {
            assert_eq!(made(&data[..n]), None);
        }
        data = [&start[..], b"\xa4\x01\x01\x03\x27\x20\x06\x21\x58\x20", &[5; 32]].concat();
        assert_eq!(made(&data).unwrap().point, [5; 32]);
    }
}
