//! Messages to browsers (RFC 8030), encrypted so that the browser's maker cannot read them
//! (RFC 8291), signed by this hub (RFC 8292).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::{prelude::BASE64_URL_SAFE_NO_PAD as B64, Engine};
use hkdf::Hkdf;
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use p256::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}
pub struct Keys(SigningKey);
impl Keys {
    pub fn new() -> Self {
        Self(loop {
            let mut b = [0; 32];
            getrandom::fill(&mut b).expect("random numbers are available");
            if let Ok(k) = SigningKey::from_slice(&b) {
                break k;
            }
        })
    }
    pub fn from_text(t: &str) -> Option<Self> {
        SigningKey::from_slice(&B64.decode(t).ok()?).ok().map(Self)
    }
    pub fn text(&self) -> String {
        B64.encode(self.0.to_bytes())
    }
    pub fn public(&self) -> String {
        B64.encode(self.0.verifying_key().to_sec1_point(false).as_bytes())
    }
    /// Allows one hub to write to one service for some hours.
    pub fn header(&self, endpoint: &str, about: &str, now: i64) -> Option<String> {
        let u = reqwest::Url::parse(endpoint).ok()?;
        let claims = serde_json::json!({ "aud": u.origin().ascii_serialization(), "exp": now + 12 * 3600, "sub": about });
        let signed = format!("{}.{}", B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#), B64.encode(claims.to_string()));
        let s: Signature = self.0.sign(signed.as_bytes());
        Some(format!("vapid t={signed}.{}, k={}", B64.encode(s.to_bytes()), self.public()))
    }
}

pub fn encrypt(to: &Subscription, text: &[u8]) -> Option<Vec<u8>> {
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).ok()?;
    encrypt_with(to, text, &SecretKey::from_slice(&Keys::new().0.to_bytes()).ok()?, salt)
}
fn encrypt_with(to: &Subscription, text: &[u8], own: &SecretKey, salt: [u8; 16]) -> Option<Vec<u8>> {
    let any = |t: &str| B64.decode(t.trim_end_matches('=')).ok();
    let theirs = PublicKey::from_sec1_bytes(&any(&to.p256dh)?).ok()?;
    let point = |k: &PublicKey| p256::elliptic_curve::sec1::ToSec1Point::to_sec1_point(k, false).as_bytes().to_vec();
    let (their_point, own_point) = (point(&theirs), point(&own.public_key()));
    let shared = p256::ecdh::diffie_hellman(own.to_nonzero_scalar(), theirs.as_affine());

    let mut info = b"WebPush: info\0".to_vec();
    info.extend_from_slice(&their_point);
    info.extend_from_slice(&own_point);
    let mut first = [0; 32];
    Hkdf::<Sha256>::new(Some(&any(&to.auth)?), shared.raw_secret_bytes()).expand(&info, &mut first).ok()?;
    let h = Hkdf::<Sha256>::new(Some(&salt), &first);
    let (mut key, mut nonce) = ([0; 16], [0; 12]);
    h.expand(b"Content-Encoding: aes128gcm\0", &mut key).ok()?;
    h.expand(b"Content-Encoding: nonce\0", &mut nonce).ok()?;

    let mut out = salt.to_vec();
    out.extend_from_slice(&4096u32.to_be_bytes());
    out.push(own_point.len() as u8);
    out.extend_from_slice(&own_point);
    // One record, the last.
    out.extend(Aes128Gcm::new(&key.into()).encrypt(&Nonce::from(nonce), [text, &[2]].concat().as_slice()).ok()?);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_in_the_standard() {
        let to = Subscription {
            endpoint: "https://push.example.net/push/JzLQ3raZJfFBR0aqvOMsLrt54w4rJUsV".into(),
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        };
        let own = SecretKey::from_slice(&B64.decode("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw").unwrap()).unwrap();
        let salt = B64.decode("DGv6ra1nlYgDCS1FRnbzlw").unwrap().try_into().unwrap();
        let out = encrypt_with(&to, b"When I grow up, I want to be a watermelon", &own, salt).unwrap();
        assert_eq!(
            B64.encode(out),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }
    #[test]
    fn signs_for_one_service() {
        use p256::ecdsa::signature::Verifier;
        let k = Keys::from_text(&Keys::new().text()).unwrap();
        let h = k.header("https://push.example.net/push/abc?d=1", "https://hub.example.com", 1000).unwrap();
        let token = h.strip_prefix("vapid t=").unwrap().split(',').next().unwrap();
        let (signed, s) = token.rsplit_once('.').unwrap();
        k.0.verifying_key().verify(signed.as_bytes(), &Signature::from_slice(&B64.decode(s).unwrap()).unwrap()).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&B64.decode(signed.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://push.example.net");
    }
}
