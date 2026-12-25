use crate::envelope::{open, seal};
use crate::secrets::{derive, PairingCode, PassphraseParams};
use crate::{CryptoError, RecipientPublic, RecipientSecret, Result, SymmetricKey, VaultKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use subtle::ConstantTimeEq;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipientKind {
    /// Secret stored in iCloud Keychain, shared by the user's own devices.
    Keychain,
    Recovery,
    Passphrase(PassphraseParams),
    /// One specific device, approved with a pairing code.
    Device { device_id: String },
    Member { member_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    pub id: String,
    pub label: String,
    pub kind: RecipientKind,
    pub public: RecipientPublic,
    /// Current vault key, sealed to `public`.
    #[serde(with = "serde_bytes")]
    wrapped: Vec<u8>,
    /// Epoch whose key `voucher` vouches for.
    voucher_epoch: u32,
    /// Proof, made with a secret shared with the recipient, that the vault key of `voucher_epoch`
    /// is genuine.
    #[serde(with = "serde_bytes")]
    voucher: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Link {
    epoch: u32,
    /// The previous key, sealed with this one: holders of the new key can read old records.
    #[serde(with = "serde_bytes")]
    previous: Vec<u8>,
    /// MAC of this key made with the previous one: only an insider can rotate.
    #[serde(with = "serde_bytes")]
    endorsement: Vec<u8>,
}

/// The vault's key material as stored in iCloud. Contains no usable secret on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keyring {
    pub vault_id: String,
    pub epoch: u32,
    /// Increases with every change; devices refuse to go backwards.
    pub revision: u64,
    recipients: Vec<Recipient>,
    links: Vec<Link>,
    /// Authenticates everything above under the current vault key.
    #[serde(with = "serde_bytes")]
    mac: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct OpenedKeyring {
    ring: Keyring,
    keys: BTreeMap<u32, VaultKey>,
}

fn mac(key: &SymmetricKey, purpose: &str, data: &[u8]) -> Vec<u8> {
    // HKDF over a fresh digest is a PRF keyed by `key`.
    let mut input = key.derive(purpose).as_bytes().to_vec();
    input.extend(Sha256::digest(data));
    derive(&input, "mac").as_bytes().to_vec()
}

fn verify(expected: &[u8], actual: &[u8], err: CryptoError) -> Result<()> {
    if expected.ct_eq(actual).into() { Ok(()) } else { Err(err) }
}

fn epoch_statement(vault_id: &str, epoch: u32, key: &VaultKey) -> Vec<u8> {
    let mut s = epoch.to_le_bytes().to_vec();
    s.extend(key.commitment());
    s.extend(vault_id.as_bytes());
    s
}

fn wrap_aad(vault_id: &str, epoch: u32, recipient_id: &str) -> Vec<u8> {
    format!("wrap/1\0{epoch}\0{recipient_id}\0{vault_id}").into_bytes()
}

fn wrap_key(ephemeral: &[u8; 32], recipient: &[u8; 32], shared: &[u8; 32]) -> SymmetricKey {
    let mut ikm = zeroize::Zeroizing::new(shared.to_vec());
    ikm.extend(ephemeral);
    ikm.extend(recipient);
    derive(&ikm, "sealed-box")
}

fn wrap(vault_id: &str, epoch: u32, id: &str, to: &RecipientPublic, key: &VaultKey) -> Result<Vec<u8>> {
    let eph = RecipientSecret::generate();
    let shared = eph.diffie_hellman(&to.0)?;
    let k = wrap_key(&eph.public().0, &to.0, &shared);
    let mut out = eph.public().0.to_vec();
    out.extend(seal(&k, &wrap_aad(vault_id, epoch, id), key.as_bytes()));
    Ok(out)
}

fn unwrap(vault_id: &str, epoch: u32, r: &Recipient, secret: &RecipientSecret) -> Result<VaultKey> {
    let eph: [u8; 32] = r
        .wrapped
        .get(..32)
        .ok_or(CryptoError::Malformed("wrapped key"))?
        .try_into()
        .unwrap();
    let shared = secret.diffie_hellman(&eph)?;
    let k = wrap_key(&eph, &r.public.0, &shared);
    VaultKey::from_slice(&open(&k, &wrap_aad(vault_id, epoch, &r.id), &r.wrapped[32..])?)
}

impl Keyring {
    pub fn create(vault_id: &str, kind: RecipientKind, label: &str, secret: &RecipientSecret) -> OpenedKeyring {
        let mut ring = OpenedKeyring {
            ring: Keyring {
                vault_id: vault_id.into(),
                epoch: 1,
                revision: 0,
                recipients: vec![],
                links: vec![],
                mac: vec![],
            },
            keys: BTreeMap::from([(1, VaultKey::generate())]),
        };
        ring.add_with_secret(kind, label, secret).expect("a freshly generated key is valid");
        ring
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![1u8];
        ciborium::into_writer(self, &mut out).expect("writing to memory");
        out
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        match b.split_first() {
            Some((1, body)) => ciborium::from_reader(body).map_err(|_| CryptoError::Malformed("keyring")),
            Some(_) => Err(CryptoError::UnsupportedVersion),
            None => Err(CryptoError::Malformed("keyring")),
        }
    }

    pub fn recipients(&self) -> &[Recipient] {
        &self.recipients
    }

    pub fn passphrase_params(&self) -> Option<PassphraseParams> {
        self.recipients.iter().find_map(|r| match r.kind {
            RecipientKind::Passphrase(p) => Some(p),
            _ => None,
        })
    }

    pub fn has_recipient(&self, public: &RecipientPublic) -> bool {
        self.recipients.iter().any(|r| r.public == *public)
    }

    pub fn open(&self, secret: &RecipientSecret) -> Result<OpenedKeyring> {
        self.open_vouched(secret, &secret.auth_key())
    }

    pub fn open_paired(&self, secret: &RecipientSecret, code: &PairingCode) -> Result<OpenedKeyring> {
        self.open_vouched(secret, &code.auth_key())
    }

    fn open_vouched(&self, secret: &RecipientSecret, auth: &SymmetricKey) -> Result<OpenedKeyring> {
        let public = secret.public();
        let r = self
            .recipients
            .iter()
            .find(|r| r.public == public)
            .ok_or(CryptoError::NotARecipient)?;
        let opened = self.verified(unwrap(&self.vault_id, self.epoch, r, secret)?)?;
        let vouched = opened.keys.get(&r.voucher_epoch).ok_or(CryptoError::UntrustedKey)?;
        let statement = epoch_statement(&self.vault_id, r.voucher_epoch, vouched);
        verify(&mac(auth, "voucher", &statement), &r.voucher, CryptoError::UntrustedKey)?;
        Ok(opened)
    }

    /// Checks the MAC and walks the chain of keys back to the first epoch.
    fn verified(&self, current: VaultKey) -> Result<OpenedKeyring> {
        verify(&mac(&current, "keyring", &self.signed_bytes()), &self.mac, CryptoError::UntrustedKey)?;
        let mut keys = BTreeMap::from([(self.epoch, current)]);
        for link in self.links.iter().rev() {
            let newer = keys.get(&link.epoch).ok_or(CryptoError::UntrustedKey)?;
            let prev_epoch = link.epoch.checked_sub(1).ok_or(CryptoError::UntrustedKey)?;
            let aad = wrap_aad(&self.vault_id, link.epoch, "link");
            let older = VaultKey::from_slice(&open(&newer.derive("link"), &aad, &link.previous)?)?;
            let statement = epoch_statement(&self.vault_id, link.epoch, newer);
            verify(&mac(&older, "endorsement", &statement), &link.endorsement, CryptoError::UntrustedKey)?;
            keys.insert(prev_epoch, older);
        }
        if keys.len() as u32 != self.epoch {
            return Err(CryptoError::UntrustedKey);
        }
        Ok(OpenedKeyring { ring: self.clone(), keys })
    }

    fn signed_bytes(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.mac.clear();
        unsigned.to_bytes()
    }
}

impl OpenedKeyring {
    /// Everything needed to reopen without a secret. **Contains the vault keys in the clear**:
    /// only for storage that is itself encrypted.
    pub fn to_local_bytes(&self) -> zeroize::Zeroizing<Vec<u8>> {
        let keys: BTreeMap<u32, [u8; 32]> = self.keys.iter().map(|(e, k)| (*e, *k.as_bytes())).collect();
        let mut out = zeroize::Zeroizing::new(vec![]);
        ciborium::into_writer(&(&self.ring, keys), &mut *out).expect("writing to memory");
        out
    }
    pub fn from_local_bytes(b: &[u8]) -> Result<Self> {
        let (ring, keys): (Keyring, BTreeMap<u32, [u8; 32]>) =
            ciborium::from_reader(b).map_err(|_| CryptoError::Malformed("keyring"))?;
        Ok(Self { ring, keys: keys.into_iter().map(|(e, k)| (e, VaultKey::from_bytes(k))).collect() })
    }
    pub fn keyring(&self) -> &Keyring {
        &self.ring
    }
    pub fn epoch(&self) -> u32 {
        self.ring.epoch
    }
    pub fn key(&self, epoch: u32) -> Option<&VaultKey> {
        self.keys.get(&epoch)
    }
    /// The name under which a server keeps a record. It is the same on every device of the vault and
    /// says nothing about the record, whose own id may be guessable.
    pub fn outside_name(&self, record_id: &str) -> Option<String> {
        // The first key, which newer ones lead back to: names outlive a change of keys.
        let name = self.keys.get(&1)?.derive(&format!("record name:{record_id}"));
        Some(name.as_bytes()[..16].iter().map(|b| format!("{b:02x}")).collect())
    }
    pub fn current_key(&self) -> &VaultKey {
        &self.keys[&self.ring.epoch]
    }

    /// Adopts a newer keyring fetched from storage. The new one must descend from the key this
    /// device already trusts.
    pub fn update(&self, newer: &Keyring, secret: &RecipientSecret) -> Result<OpenedKeyring> {
        if newer.vault_id != self.ring.vault_id {
            return Err(CryptoError::UntrustedKey);
        }
        if newer.revision < self.ring.revision || newer.epoch < self.ring.epoch {
            return Err(CryptoError::Rollback);
        }
        let public = secret.public();
        let r = newer.recipients.iter().find(|r| r.public == public).ok_or(CryptoError::NotARecipient)?;
        let opened = newer.verified(unwrap(&newer.vault_id, newer.epoch, r, secret)?)?;
        let same = opened.keys.get(&self.ring.epoch).map(|k| k.commitment());
        verify(
            &self.current_key().commitment(),
            &same.ok_or(CryptoError::UntrustedKey)?,
            CryptoError::UntrustedKey,
        )?;
        Ok(opened)
    }

    /// Like [`update`](Self::update) for a device that has the current vault key but is not listed
    /// itself. Only possible while the key has not been rotated.
    pub fn adopt_same_epoch(&self, newer: &Keyring) -> Result<OpenedKeyring> {
        if newer.vault_id != self.ring.vault_id || newer.epoch != self.ring.epoch {
            return Err(CryptoError::UntrustedKey);
        }
        if newer.revision < self.ring.revision {
            return Err(CryptoError::Rollback);
        }
        newer.verified(self.current_key().clone())
    }

    fn add(&mut self, kind: RecipientKind, label: &str, public: RecipientPublic, auth: &SymmetricKey) -> Result<()> {
        let epoch = self.ring.epoch;
        let id = recipient_id(&kind);
        let r = Recipient {
            wrapped: wrap(&self.ring.vault_id, epoch, &id, &public, self.current_key())?,
            voucher: mac(auth, "voucher", &epoch_statement(&self.ring.vault_id, epoch, self.current_key())),
            voucher_epoch: epoch,
            label: label.into(),
            id: id.clone(),
            kind,
            public,
        };
        self.ring.recipients.retain(|x| x.id != id);
        self.ring.recipients.push(r);
        self.commit();
        Ok(())
    }

    pub fn add_with_secret(&mut self, kind: RecipientKind, label: &str, secret: &RecipientSecret) -> Result<()> {
        self.add(kind, label, secret.public(), &secret.auth_key())
    }

    /// Approves a device or person whose request matches the code the user entered.
    pub fn approve(&mut self, request: &JoinRequest, code: &PairingCode) -> Result<()> {
        request.verify(&self.ring.vault_id, code)?;
        self.add(request.kind.clone(), &request.label, request.public, &code.auth_key())
    }

    /// Removes a recipient and rotates the vault key, so records written from now on are
    /// unreadable to them.
    pub fn remove(&mut self, recipient_id: &str) -> Result<()> {
        if self.ring.recipients.len() == 1 {
            return Err(CryptoError::Malformed("a vault needs at least one recipient"));
        }
        let before = self.ring.recipients.len();
        self.ring.recipients.retain(|r| r.id != recipient_id);
        if self.ring.recipients.len() == before {
            return Err(CryptoError::NotARecipient);
        }
        self.rotate()
    }

    pub fn rotate(&mut self) -> Result<()> {
        let old = self.current_key().clone();
        let new = VaultKey::generate();
        let epoch = self.ring.epoch + 1;
        let vault = self.ring.vault_id.clone();
        self.ring.links.push(Link {
            epoch,
            previous: seal(&new.derive("link"), &wrap_aad(&vault, epoch, "link"), old.as_bytes()),
            endorsement: mac(&old, "endorsement", &epoch_statement(&vault, epoch, &new)),
        });
        for r in &mut self.ring.recipients {
            r.wrapped = wrap(&vault, epoch, &r.id, &r.public, &new)?;
        }
        self.ring.epoch = epoch;
        self.keys.insert(epoch, new);
        self.commit();
        Ok(())
    }

    fn commit(&mut self) {
        self.ring.revision += 1;
        self.ring.mac = mac(self.current_key(), "keyring", &self.ring.signed_bytes());
    }
}

fn recipient_id(kind: &RecipientKind) -> String {
    match kind {
        RecipientKind::Keychain => "keychain".into(),
        RecipientKind::Recovery => "recovery".into(),
        RecipientKind::Passphrase(_) => "passphrase".into(),
        RecipientKind::Device { device_id } => format!("device:{device_id}"),
        RecipientKind::Member { member_id } => format!("member:{member_id}"),
    }
}

/// Published by a new device (or invited person); useless without the pairing code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequest {
    pub vault_id: String,
    pub label: String,
    pub kind: RecipientKind,
    pub public: RecipientPublic,
    #[serde(with = "serde_bytes")]
    proof: Vec<u8>,
}

impl JoinRequest {
    pub fn new(vault_id: &str, kind: RecipientKind, label: &str, public: RecipientPublic, code: &PairingCode) -> Self {
        let mut r = Self { vault_id: vault_id.into(), label: label.into(), kind, public, proof: vec![] };
        r.proof = mac(&code.auth_key(), "join", &r.to_bytes());
        r
    }
    fn verify(&self, vault_id: &str, code: &PairingCode) -> Result<()> {
        let mut unsigned = self.clone();
        unsigned.proof.clear();
        verify(&mac(&code.auth_key(), "join", &unsigned.to_bytes()), &self.proof, CryptoError::BadCode)?;
        if self.vault_id != vault_id
            || !matches!(self.kind, RecipientKind::Device { .. } | RecipientKind::Member { .. })
        {
            return Err(CryptoError::BadCode);
        }
        Ok(())
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![];
        ciborium::into_writer(self, &mut out).expect("writing to memory");
        out
    }
    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        ciborium::from_reader(b).map_err(|_| CryptoError::Malformed("join request"))
    }
}
