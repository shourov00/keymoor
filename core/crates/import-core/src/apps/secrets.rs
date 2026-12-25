//! How other programs store passwords. Most of it only hides them: the key is in every copy of the program.

use aes::{Aes128, Aes256};
use aes_gcm::aead::{consts::U16, Aead, Payload};
use base64::{engine::general_purpose::STANDARD, Engine};
use blowfish::Blowfish;
use cbc::cipher::block_padding::{NoPadding, Pkcs7};
use cbc::cipher::{BlockCipherDecrypt, BlockModeDecrypt, KeyInit, KeyIvInit};
use des::{Des, TdesEde3};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

fn base64(s: &str) -> Option<Vec<u8>> {
    STANDARD.decode(s.trim()).ok()
}
fn cut<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at + N)?.try_into().ok()
}
fn cbc<C>(key: &[u8], iv: &[u8], data: &[u8], padded: bool) -> Option<Vec<u8>>
where
    C: BlockCipherDecrypt + KeyInit,
    cbc::Decryptor<C>: KeyIvInit + BlockModeDecrypt,
{
    let d = cbc::Decryptor::<C>::new_from_slices(key, iv).ok()?;
    if padded { d.decrypt_padded_vec::<Pkcs7>(data).ok() } else { d.decrypt_padded_vec::<NoPadding>(data).ok() }
}

/// mRemoteNG 1.75 and later. Older files use [`mremoteng_old`].
pub fn mremoteng(text: &str, password: &str, rounds: u32) -> Option<String> {
    let all = base64(text)?;
    let (salt, rest) = all.split_at_checked(16)?;
    let (nonce, sealed) = rest.split_at_checked(16)?;
    let mut key = [0; 32];
    pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), salt, rounds, &mut key);
    let c = aes_gcm::AesGcm::<Aes256, U16>::new_from_slice(&key).ok()?;
    let open = c.decrypt(nonce.try_into().ok()?, Payload { msg: sealed, aad: salt }).ok()?;
    String::from_utf8(open).ok()
}
pub fn mremoteng_old(text: &str, password: &str) -> Option<String> {
    let all = base64(text)?;
    let (iv, data) = all.split_at_checked(16)?;
    String::from_utf8(cbc::<Aes128>(&Md5::digest(password), iv, data, true)?).ok()
}

/// `known` is what WinSCP puts before the password: the user's name and the address.
pub fn winscp(text: &str, known: &str) -> Option<String> {
    let bytes: Vec<u8> = hex::decode(text).ok()?.into_iter().map(|b| !(b ^ 0xa3)).collect();
    let (marked, mut rest) = match bytes.split_first()? {
        (0xff, rest) => (true, rest),
        _ => (false, &bytes[..]),
    };
    let long = if marked {
        let (version, r) = rest.split_first()?;
        let wide = match version {
            0 => 1,
            2 => 2,
            // Encrypted with a master password.
            _ => return None,
        };
        let (n, r) = r.split_at_checked(wide)?;
        rest = r;
        n.iter().fold(0, |n, b| n << 8 | *b as usize)
    } else {
        let (n, r) = rest.split_first()?;
        rest = r;
        *n as usize
    };
    let (skip, rest) = rest.split_first()?;
    let start = *skip as usize;
    let text = String::from_utf8(rest.get(start..start + long)?.to_vec()).ok()?;
    if marked { text.strip_prefix(known).map(Into::into) } else { Some(text) }
}
/// The other way round, for files WinSCP is to read.
pub fn to_winscp(password: &str, known: &str) -> String {
    let data = format!("{known}{password}").into_bytes();
    let long = (data.len() as u16).to_be_bytes();
    let mut all = vec![0xff];
    if long[0] == 0 { all.extend([0, long[1]]) } else { all.extend([2, long[0], long[1]]) }
    all.push(0);
    all.extend(data);
    all.iter().map(|b| format!("{:02X}", !b ^ 0xa3)).collect()
}

/// The user and the security identifier of the Windows account, which newer versions mix in.
pub struct Account {
    pub user: String,
    pub sid: String,
}
fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    let next = |b: &u8| {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
    };
    data.iter().map(next).collect()
}
pub fn xshell(text: &str, master: Option<&str>, account: Option<&Account>) -> Option<String> {
    let all = base64(text)?;
    let checked = |key: &[u8]| {
        let (data, sum) = all.split_at_checked(all.len().checked_sub(32)?)?;
        let open = rc4(key, data);
        (Sha256::digest(&open)[..] == *sum).then(|| String::from_utf8(open).ok())?
    };
    let mut tries = vec![];
    tries.extend(master.map(|m| m.to_owned()));
    if let Some(a) = account {
        tries.extend([a.user.clone() + &a.sid, a.sid.clone()]);
    }
    if let Some(t) = tries.iter().find_map(|k| checked(&Sha256::digest(k))) {
        return Some(t);
    }
    // Before 5.1 there was no checksum, so anything unreadable is taken for a newer one.
    let old = String::from_utf8(rc4(&Md5::digest(b"!X@s#h$e%l^l&"), &all)).ok()?;
    (!old.is_empty() && !old.contains(char::is_control)).then_some(old)
}
/// The account an exported archive (.xts) comes from.
pub fn xshell_account(user: &str, sid: &str) -> Option<Account> {
    let open = |t: &str| {
        let all = base64(t)?;
        let (data, sum) = all.split_at_checked(all.len().checked_sub(16)?)?;
        let open = rc4(&Md5::digest(b"!X@s#c$e%l^l&"), data);
        (Md5::digest(&open)[..] == *sum).then(|| String::from_utf8(open).ok())?
    };
    Some(Account { user: open(user)?, sid: open(sid)? })
}

/// `Password V2` of SecureCRT, with the passphrase of its configuration, usually none.
pub fn securecrt(text: &str, passphrase: &str) -> Option<String> {
    let (version, data) = text.split_once(':')?;
    let data = hex::decode(data).ok()?;
    let open = match version {
        "02" => cbc::<Aes256>(&Sha256::digest(passphrase), &[0; 16], &data, false)?,
        "03" => {
            let (salt, data) = data.split_at_checked(16)?;
            let key = bcrypt_pbkdf(passphrase.as_bytes(), salt);
            cbc::<Aes256>(&key[..32], &key[32..], data, false)?
        }
        _ => return None,
    };
    let long = u32::from_le_bytes(cut(&open, 0)?) as usize;
    let text = open.get(4..)?.get(..long)?;
    (Sha256::digest(text)[..] == *open.get(4 + long..)?.get(..32)?).then(|| String::from_utf8(text.to_vec()).ok())?
}
/// `Password` of SecureCRT before 7.3.3.
pub fn securecrt_old(text: &str) -> Option<String> {
    let data = hex::decode(text.trim_start_matches('u')).ok()?;
    let step = |key: &str, d: &[u8]| cbc::<Blowfish>(&hex::decode(key).ok()?, &[0; 8], d, false);
    let outer = step("24A63DDE5BD3B3829C7E06F40816AA07", &data)?;
    let inner = step("5FB045A29417D916C6C6A2FF064182B7", outer.get(4..outer.len().checked_sub(4)?)?)?;
    let units = inner.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|u| *u != 0);
    String::from_utf16(&units.collect::<Vec<_>>()).ok()
}
/// As in OpenSSH, 16 rounds and 48 bytes. The usual crate refuses an empty password, which is the normal case here.
fn bcrypt_pbkdf(password: &[u8], salt: &[u8]) -> [u8; 48] {
    let password = Sha512::digest(password);
    let hash = |salt: &[u8]| {
        let mut b = Blowfish::bc_init_state();
        b.salted_expand_key(salt, &password);
        for _ in 0..64 {
            b.bc_expand_key(salt);
            b.bc_expand_key(&password);
        }
        let mut out = [0u8; 32];
        for (pair, text) in out.as_chunks_mut::<8>().0.iter_mut().zip(b"OxychromaticBlowfishSwatDynamite".as_chunks::<8>().0) {
            let word = |i: usize| u32::from_be_bytes([text[i], text[i + 1], text[i + 2], text[i + 3]]);
            let two = (0..64).fold([word(0), word(4)], |two, _| b.bc_encrypt(two));
            pair[..4].copy_from_slice(&two[0].to_le_bytes());
            pair[4..].copy_from_slice(&two[1].to_le_bytes());
        }
        out
    };
    let mut key = [0; 48];
    for block in 0..2 {
        let mut last = hash(&Sha512::new().chain_update(salt).chain_update((block as u32 + 1).to_be_bytes()).finalize());
        let mut sum = last;
        for _ in 1..16 {
            last = hash(&Sha512::digest(last));
            sum.iter_mut().zip(last).for_each(|(a, b)| *a ^= b);
        }
        // The blocks are interleaved.
        key.iter_mut().skip(block).step_by(2).zip(sum).for_each(|(k, s)| *k = s);
    }
    key
}

/// `secret` is from `remmina.pref`.
pub fn remmina(text: &str, secret: &str) -> Option<String> {
    let secret = base64(secret)?;
    let open = cbc::<TdesEde3>(secret.get(..24)?, secret.get(24..32)?, &base64(text)?, false)?;
    String::from_utf8(open.split(|b| *b == 0).next()?.to_vec()).ok()
}

/// Ásbrú and PAC: what `openssl enc -bf-cbc` writes, as hexadecimal digits.
pub fn asbru(text: &str) -> Option<String> {
    let all = hex::decode(text).ok()?;
    let salt = all.strip_prefix(b"Salted__")?.get(..8)?;
    let (mut key, mut last) = (vec![], vec![]);
    while key.len() < 64 {
        last = Md5::new().chain_update(&last).chain_update(b"PAC Manager (David Torrejon Vaquerizas, david.tv@gmail.com)").chain_update(salt).finalize().to_vec();
        key.extend(&last);
    }
    String::from_utf8(cbc::<Blowfish>(&key[..56], &key[56..64], &all[16..], true)?).ok()
}

/// The numbers of `java.util.Random`.
struct Java(i64);
impl Java {
    const STEP: i64 = 0x5_DEEC_E66D;
    const MASK: i64 = (1 << 48) - 1;
    fn new(seed: i64) -> Self {
        Self((seed ^ Self::STEP) & Self::MASK)
    }
    fn next(&mut self, bits: u32) -> i32 {
        self.0 = self.0.wrapping_mul(Self::STEP).wrapping_add(11) & Self::MASK;
        (self.0 >> (48 - bits)) as i32
    }
    /// For a `n` that is no power of two.
    fn below(&mut self, n: i32) -> i32 {
        loop {
            let b = self.next(31);
            let v = b % n;
            if b.wrapping_sub(v).wrapping_add(n - 1) >= 0 {
                return v;
            }
        }
    }
    fn long(&mut self) -> i64 {
        ((self.next(32) as i64) << 32).wrapping_add(self.next(32) as i64)
    }
}
pub fn finalshell(text: &str) -> Option<String> {
    let all = base64(text)?;
    let (head, data) = all.split_at_checked(8)?;
    let h: [i64; 8] = std::array::from_fn(|i| head[i] as i8 as i64);
    let mut r = Java::new(3_680_984_568_597_093_857i64.checked_div(Java::new(h[5]).below(127) as i64)?);
    for _ in 0..h[0] {
        r.long();
    }
    let mut r2 = Java::new(r.long());
    let words = [h[4], r2.long(), h[7], h[3], r2.long(), h[1], r.long(), h[2]];
    let key = Md5::digest(words.map(i64::to_be_bytes).concat());
    let des = Des::new_from_slice(&key[..8]).ok()?;
    let mut open = data.to_vec();
    let (blocks, rest) = open.as_chunks_mut::<8>();
    if !rest.is_empty() {
        return None;
    }
    blocks.iter_mut().for_each(|b| des.decrypt_block(b.into()));
    let pad = *open.last()? as usize;
    open.truncate(open.len().checked_sub(pad).filter(|_| (1..=8).contains(&pad))?);
    String::from_utf8(open).ok()
}

/// The vault inside Tabby's configuration.
pub fn tabby(contents: &str, salt: &str, iv: &str, passphrase: &str) -> Option<serde_json::Value> {
    let mut key = [0; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(passphrase.as_bytes(), &hex::decode(salt).ok()?, 100_000, &mut key);
    serde_json::from_slice(&cbc::<Aes256>(&key, &hex::decode(iv).ok()?, &base64(contents)?, true)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Published by others, or made with another implementation: see the names of the programs.
    #[test]
    fn passwords_of_other_programs() {
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(mremoteng("fdZPNiJlK9u/uRr22ViSGc8w69qHSDjWw4oeqJWCqFS+kT03rMOOdCczpCtvs6sX59iIcxetSA==", "mR3m", 1000), some("folder1"));
        assert_eq!(mremoteng("fdZPNiJlK9u/uRr22ViSGc8w69qHSDjWw4oeqJWCqFS+kT03rMOOdCczpCtvs6sX59iIcxetSA==", "other", 1000), None);
        assert_eq!(securecrt_old("c71bd1c86f3b804e42432f53247c50d9287f410c7e59166969acab69daa6eaadbe15c0c54c0e076e945a6d82f9e13df2"), some("DoubleLabyrinth"));
        let v3 = "03:7f59810d05b03f8e49b96e091dad49cb474c2e8435a5dbe53fc5d1e7aa228a8df8938cb01a7dd0c72cc361595ef5c2b675d8b2a64663776b95b065fec9b0fc36f168ffe3ae6fdedc3e1897389609536f";
        assert_eq!(securecrt(v3, ""), some("Hypersine"));
        assert_eq!(securecrt(v3, "x"), None);
        let v2 = "02:28573814b4ad1779a9b635f8455781f5d042dfbe9f1265990ed8970b9c6819e015f97417486fde3b970eb2f38b7ca4052ecbd301e00a0186d574bf06795c4bf8";
        assert_eq!(securecrt(v2, ""), some("sample-pass"));
        assert_eq!(xshell("/6KaTrKwm0cmhr0yAWQ=", None, None), some("This is a test"));
        let account = Account { user: "Administrator".into(), sid: "S-1-5-21-917267712-1342860078-1792151419-512".into() };
        let new = "zv21O1x43qRs3c5NckDHvh7ZAvuN1NSJl8ZFL11+UJ+82+KAixa89O3OTAfRTg==";
        assert_eq!(xshell(new, None, Some(&account)), some("This is a test"));
        assert_eq!(xshell(new, None, None), None);
        assert_eq!(xshell("Rrm3P3AL0iDV7nBbS2bHvh7ZAvuN1NSJl8ZFL11+UJ+82+KAixa89O3OTAfRTg==", Some("123123"), None), some("This is a test"));
        assert_eq!(finalshell("UU8hWV51DmVNgmX/pUd0LlaEo53VTa6s"), some("beac3d85988e"));
        assert_eq!(finalshell("OWNqLj1Le1edL22beyN0Lieupn6LdwOV"), some("sample-pass"));
        assert_eq!(remmina("jgrQwgwzUJSmOfERX3XG5zj7Q+LKWUpH", "adMiL575nVWKY7YAaYNBRTQ07MCAVQ4iE0FVZGPxKSs="), some("key-passphrase-x"));
        assert_eq!(asbru("53616c7465645f5f4e61bc0000000000239c8a3deb68ed7daa8af45c56de9f21"), some("sample-pass"));
        let scp = "A35C7D5BF7D7393759331C38392C3033252B393E6D7239243D312C3039723F33312F3D312C3039712C3D2F2FC777C8E81F96EE28D2DC88F2BAC9C27817";
        assert_eq!(winscp(scp, "deployweb1.example.com"), some("sample-pass"));
        assert_eq!(winscp(scp, "other"), None);
        for long in [3, 300] {
            let p = "ü".repeat(long);
            assert_eq!(winscp(&to_winscp(&p, "me@"), "me@"), Some(p));
        }
        let vault = tabby("5n7Xu6Sof1x9go4s3+5aoJt9sKwJo9zhriK8NmLBi2WRJX/p/Dj3rqPfPk0SihyNPYia47JNRtIzBPBqBjiuQHTp4hJC0/+CaNt973WOMGsZEerAva2qXl7JU36v7bBic3/dUFT/DJYgFqFsrCgY9PR/9L5jEwLpPmPNFW96dws=", "30aa5a4b017aa3e7", "aa11a890c0645344b3a47b7ce02b328b", "master").unwrap();
        assert_eq!(vault["secrets"][0]["value"], "sample-pass");
    }

    #[test]
    fn garbage_is_no_password() {
        for bad in ["", "A3", "A35C", "zz", "====", "QUJD", "Salted__", "02:", "03:00", "53616c7465645f5f", "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVphYmNkZWZnaGlqa2w="] {
            let _ = (mremoteng(bad, "a", 1), mremoteng_old(bad, "a"), winscp(bad, ""), securecrt(bad, ""), securecrt_old(bad), finalshell(bad));
            let _ = (xshell(bad, Some("a"), None), xshell_account(bad, bad), remmina(bad, bad), asbru(bad), tabby(bad, bad, bad, "a"));
        }
    }
}
