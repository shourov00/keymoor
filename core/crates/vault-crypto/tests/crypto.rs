use proptest::prelude::*;
use vault_crypto::*;

const CTX: RecordContext<'static> = RecordContext { vault_id: "v1", record_id: "r1" };

fn device(id: &str) -> RecipientKind {
    RecipientKind::Device { device_id: id.into() }
}

#[test]
fn record_is_bound_to_its_place() {
    let k = VaultKey::generate();
    let blob = seal_record(&k, 1, CTX, b"secret host");
    assert_eq!(&*open_record(|_| Some(&k), CTX, &blob).unwrap(), b"secret host");
    for ctx in [RecordContext { record_id: "r2", ..CTX }, RecordContext { vault_id: "v2", ..CTX }] {
        assert_eq!(open_record(|_| Some(&k), ctx, &blob).unwrap_err(), CryptoError::Authentication);
    }
    let other = VaultKey::generate();
    assert_eq!(open_record(|_| Some(&other), CTX, &blob).unwrap_err(), CryptoError::Authentication);
    assert_eq!(open_record(|_| None, CTX, &blob).unwrap_err(), CryptoError::MissingEpoch(1));
    // Relabelling the epoch must fail too.
    let mut relabelled = blob.clone();
    relabelled[1] = 2;
    assert!(open_record(|_| Some(&k), CTX, &relabelled).is_err());
}

#[test]
fn every_flipped_byte_is_detected() {
    let k = VaultKey::generate();
    let blob = seal_record(&k, 1, CTX, b"x");
    for i in 0..blob.len() {
        let mut b = blob.clone();
        b[i] ^= 1;
        assert!(open_record(|_| Some(&k), CTX, &b).is_err(), "byte {i}");
    }
}

#[test]
fn small_records_have_the_same_size() {
    let k = VaultKey::generate();
    assert_eq!(seal_record(&k, 1, CTX, b"").len(), seal_record(&k, 1, CTX, &[7; 250]).len());
}

#[test]
fn second_device_opens_through_keychain_recovery_and_passphrase() {
    let keychain = RecipientSecret::generate();
    let recovery = RecoveryKey::generate();
    let p = PassphraseParams::recommended();
    let pass = RecipientSecret::from_passphrase("correct horse", &p).unwrap();
    let mut ring = Keyring::create("v", RecipientKind::Keychain, "iCloud", &keychain);
    ring.add_with_secret(RecipientKind::Recovery, "Recovery key", &recovery.secret()).unwrap();
    ring.add_with_secret(RecipientKind::Passphrase(p), "Passphrase", &pass).unwrap();

    let stored = Keyring::from_bytes(&ring.keyring().to_bytes()).unwrap();
    let typed = RecoveryKey::parse(&recovery.to_text().to_lowercase().replace('-', " ")).unwrap();
    let typed_pass =
        RecipientSecret::from_passphrase("correct horse", &stored.passphrase_params().unwrap()).unwrap();
    for s in [&keychain, &typed.secret(), &typed_pass] {
        assert_eq!(stored.open(s).unwrap().current_key().as_bytes(), ring.current_key().as_bytes());
    }
    let wrong = RecipientSecret::from_passphrase("wrong", &p).unwrap();
    assert_eq!(stored.open(&wrong).unwrap_err(), CryptoError::NotARecipient);
}

#[test]
fn storage_provider_cannot_substitute_its_own_key() {
    let keychain = RecipientSecret::generate();
    let ring = Keyring::create("v", RecipientKind::Keychain, "iCloud", &keychain);
    // The attacker knows only public keys, and builds a valid-looking ring for them.
    let attacker = RecipientSecret::generate();
    let mut evil = Keyring::create("v", RecipientKind::Recovery, "evil", &attacker);
    let code = PairingCode::generate();
    let req = JoinRequest::new("v", device("d"), "x", keychain.public(), &code);
    evil.approve(&req, &code).unwrap();
    let evil = evil.keyring();
    assert_eq!(evil.open(&keychain).unwrap_err(), CryptoError::UntrustedKey);
    assert_eq!(ring.update(evil, &keychain).unwrap_err(), CryptoError::UntrustedKey);
}

#[test]
fn storage_provider_cannot_add_a_recipient() {
    let keychain = RecipientSecret::generate();
    let ring = Keyring::create("v", RecipientKind::Keychain, "iCloud", &keychain);
    let mut bytes = ring.keyring().to_bytes();
    let pos = bytes.windows(6).position(|w| w == b"iCloud").unwrap();
    bytes[pos] = b'X';
    let tampered = Keyring::from_bytes(&bytes).unwrap();
    assert_eq!(tampered.open(&keychain).unwrap_err(), CryptoError::UntrustedKey);
}

#[test]
fn device_approval_needs_the_code() {
    let keychain = RecipientSecret::generate();
    let mut ring = Keyring::create("v", RecipientKind::Keychain, "iCloud", &keychain);
    let new_device = RecipientSecret::generate();
    let code = PairingCode::generate();
    let req = JoinRequest::new("v", device("ipad"), "iPad", new_device.public(), &code);
    let req = JoinRequest::from_bytes(&req.to_bytes()).unwrap();

    assert_eq!(ring.approve(&req, &PairingCode::generate()).unwrap_err(), CryptoError::BadCode);
    let mut swapped = req.clone();
    swapped.public = RecipientSecret::generate().public();
    assert_eq!(ring.approve(&swapped, &code).unwrap_err(), CryptoError::BadCode);

    ring.approve(&req, &PairingCode::parse(&code.to_text()).unwrap()).unwrap();
    let opened = ring.keyring().open_paired(&new_device, &code).unwrap();
    assert_eq!(opened.current_key().as_bytes(), ring.current_key().as_bytes());
    assert_eq!(
        ring.keyring().open_paired(&new_device, &PairingCode::generate()).unwrap_err(),
        CryptoError::UntrustedKey
    );
}

#[test]
fn removed_device_cannot_read_new_records_but_others_read_everything() {
    let keychain = RecipientSecret::generate();
    let mut ring = Keyring::create("v", RecipientKind::Keychain, "iCloud", &keychain);
    let lost = RecipientSecret::generate();
    let code = PairingCode::generate();
    ring.approve(&JoinRequest::new("v", device("lost"), "Lost", lost.public(), &code), &code).unwrap();
    let on_lost = ring.keyring().open_paired(&lost, &code).unwrap();
    let old = seal_record(ring.current_key(), ring.epoch(), CTX, b"old");

    ring.remove("device:lost").unwrap();
    let new = seal_record(ring.current_key(), ring.epoch(), CTX, b"new");
    assert_eq!(on_lost.update(ring.keyring(), &lost).unwrap_err(), CryptoError::NotARecipient);
    assert!(open_record(|e| on_lost.key(e), CTX, &new).is_err());

    // Rotate again: a device that only has the Keychain secret still reads the whole history.
    ring.rotate().unwrap();
    let fresh = ring.keyring().open(&keychain).unwrap();
    assert_eq!(&*open_record(|e| fresh.key(e), CTX, &old).unwrap(), b"old");
    assert_eq!(&*open_record(|e| fresh.key(e), CTX, &new).unwrap(), b"new");
}

#[test]
fn old_keyring_is_refused() {
    let keychain = RecipientSecret::generate();
    let mut ring = Keyring::create("v", RecipientKind::Keychain, "iCloud", &keychain);
    let old = ring.keyring().clone();
    ring.rotate().unwrap();
    assert_eq!(ring.update(&old, &keychain).unwrap_err(), CryptoError::Rollback);
}

#[test]
fn export_file_round_trip() {
    let f = seal_blob("pw", b"data").unwrap();
    assert_eq!(&*open_blob("pw", &f).unwrap(), b"data");
    assert_eq!(open_blob("no", &f).unwrap_err(), CryptoError::Authentication);
    // Lowering the stored Argon2 cost is refused rather than honoured.
    let mut weak = f.clone();
    weak[24..28].copy_from_slice(&8u32.to_le_bytes());
    assert_eq!(open_blob("pw", &weak).unwrap_err(), CryptoError::Malformed("passphrase parameters"));
}

#[test]
fn mistyped_codes_are_caught() {
    let text = RecoveryKey::generate().to_text();
    assert_eq!(text.len(), 47);
    for i in (0..text.len()).filter(|i| text.as_bytes()[*i] != b'-') {
        let mut t = text.clone().into_bytes();
        t[i] = if t[i] == b'7' { b'8' } else { b'7' };
        assert!(RecoveryKey::parse(std::str::from_utf8(&t).unwrap()).is_err());
    }
    assert!(RecoveryKey::parse("").is_err());
}

proptest! {
    #[test]
    fn parsers_never_panic(data in proptest::collection::vec(any::<u8>(), 0..400), s in ".{0,60}") {
        let k = VaultKey::from_bytes([1; 32]);
        let _ = open_record(|_| Some(&k), CTX, &data);
        let _ = Keyring::from_bytes(&data);
        let _ = JoinRequest::from_bytes(&data);
        let _ = RecoveryKey::parse(&s);
        let _ = PairingCode::parse(&s);
    }
    #[test]
    fn any_size_round_trips(data in proptest::collection::vec(any::<u8>(), 0..9000)) {
        let k = VaultKey::from_bytes([1; 32]);
        let blob = seal_record(&k, 3, CTX, &data);
        prop_assert_eq!(&*open_record(|_| Some(&k), CTX, &blob).unwrap(), &data);
    }
}
