//! RS-10 contract (written by Claude before the implementation). Keys are generated inside
//! each test with rPGP itself; nothing here is real key material.

use n3xu5_pgp::{
    Cert, Format, Payload, PgpError, SecretCert, decrypt_binary, decrypt_text, encrypt, recipients,
};
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;
use pgp::types::Timestamp;

const PASS: &str = "correct horse battery staple";
const NOW: i64 = 1_800_000_000;

/// An ed25519 primary (certify + sign) with one cv25519 encryption subkey per entry in
/// `enc_created`, each created at that unix time. An empty slice = no encryption subkey.
fn make_key(enc_created: &[u32]) -> (SecretCert, Cert) {
    let subkeys = enc_created
        .iter()
        .map(|&t| {
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .created_at(Timestamp::from_secs(t))
                .passphrase(Some(PASS.into()))
                .build()
                .unwrap()
        })
        .collect();
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .created_at(Timestamp::from_secs(1_700_000_000))
        .primary_user_id("test <test@example.invalid>".into())
        .passphrase(Some(PASS.into()))
        .subkeys(subkeys)
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    let sec_armored = sk.to_armored_string(ArmorOptions::default()).unwrap();
    let pk = SignedPublicKey::from(sk);
    let cert = Cert::from_armored(&pk.to_armored_string(ArmorOptions::default()).unwrap()).unwrap();
    (SecretCert::from_armored(&sec_armored).unwrap(), cert)
}

fn is_upper_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
}

#[test]
fn fingerprint_and_key_ids_are_uppercase_hex() {
    let (_, cert) = make_key(&[1_700_000_100]);
    let fpr = cert.fingerprint();
    assert!(is_upper_hex(&fpr, 40), "{fpr}");
    let ids = cert.key_ids();
    assert_eq!(ids.len(), 2, "primary + one subkey");
    assert!(ids.iter().all(|id| is_upper_hex(id, 16)), "{ids:?}");
    assert_eq!(
        ids[0],
        fpr[24..],
        "v4 key id = low 64 bits of the fingerprint, primary first"
    );
}

#[test]
fn encryption_key_is_the_newest_valid_subkey() {
    let (_, cert) = make_key(&[1_700_000_100, 1_700_000_900, 1_700_000_500]);
    let ids = cert.key_ids();
    // subkeys are in generation order: [primary, t=100, t=900, t=500]
    assert_eq!(
        cert.encryption_key_id(NOW).unwrap(),
        ids[2],
        "the most recently created"
    );
    assert!(cert.can_encrypt(NOW));
}

#[test]
fn a_key_with_no_encryption_subkey_cannot_be_encrypted_to() {
    let (_, cert) = make_key(&[]);
    assert_eq!(cert.encryption_key_id(NOW), Err(PgpError::NoEncryptionKey));
    assert!(!cert.can_encrypt(NOW));
    let (_, ok) = make_key(&[1_700_000_100]);
    assert_eq!(
        encrypt(&[&ok, &cert], Payload::Text("x"), Format::Armored, NOW),
        Err(PgpError::NoEncryptionKey),
        "one unusable recipient fails the whole call"
    );
    assert_eq!(
        encrypt(&[], Payload::Text("x"), Format::Armored, NOW),
        Err(PgpError::NoRecipients)
    );
}

#[test]
fn round_trips_in_every_mode() {
    let (sec, cert) = make_key(&[1_700_000_100]);
    for format in [Format::Armored, Format::Binary] {
        let ct = encrypt(&[&cert], Payload::Text("hello ✓ ünïcödé"), format, NOW).unwrap();
        assert_eq!(
            ct.starts_with(b"-----BEGIN PGP MESSAGE-----"),
            format == Format::Armored
        );
        assert_eq!(decrypt_text(&ct, &sec, PASS).unwrap(), "hello ✓ ünïcödé");
        assert_eq!(
            recipients(&ct).unwrap(),
            vec![cert.encryption_key_id(NOW).unwrap()]
        );

        let bytes: Vec<u8> = (0u8..=255).collect();
        let ct = encrypt(&[&cert], Payload::Binary(&bytes), format, NOW).unwrap();
        assert_eq!(
            decrypt_binary(&ct, &sec, PASS).unwrap(),
            bytes,
            "binary is untouched"
        );
    }
}

#[test]
fn text_line_endings_follow_openpgp_js() {
    let (sec, cert) = make_key(&[1_700_000_100]);
    let ct = encrypt(
        &[&cert],
        Payload::Text("a\nb\r\nc\rd\r"),
        Format::Binary,
        NOW,
    )
    .unwrap();
    // canonicalizeEOL: every bare LF gets a CR; a lone CR stays as it is
    assert_eq!(
        decrypt_binary(&ct, &sec, PASS).unwrap(),
        b"a\r\nb\r\nc\rd\r"
    );
    // nativeEOL: CRLF -> LF; a lone CR stays
    assert_eq!(decrypt_text(&ct, &sec, PASS).unwrap(), "a\nb\nc\rd\r");
}

#[test]
fn every_recipient_can_decrypt_and_is_listed_in_order() {
    let (sa, a) = make_key(&[1_700_000_100]);
    let (sb, b) = make_key(&[1_700_000_200]);
    let ct = encrypt(&[&a, &b], Payload::Text("to both"), Format::Armored, NOW).unwrap();
    assert_eq!(
        recipients(&ct).unwrap(),
        vec![
            a.encryption_key_id(NOW).unwrap(),
            b.encryption_key_id(NOW).unwrap()
        ]
    );
    assert_eq!(decrypt_text(&ct, &sa, PASS).unwrap(), "to both");
    assert_eq!(decrypt_text(&ct, &sb, PASS).unwrap(), "to both");
}

#[test]
fn the_wrong_key_or_passphrase_cannot_decrypt() {
    let (sec, cert) = make_key(&[1_700_000_100]);
    let (other, _) = make_key(&[1_700_000_100]);
    let ct = encrypt(&[&cert], Payload::Text("secret"), Format::Binary, NOW).unwrap();
    assert_eq!(
        decrypt_text(&ct, &sec, "not the passphrase"),
        Err(PgpError::CannotDecrypt)
    );
    assert_eq!(
        decrypt_text(&ct, &other, PASS),
        Err(PgpError::CannotDecrypt)
    );
}

#[test]
fn keys_are_parsed_strictly() {
    let (sec, cert) = make_key(&[1_700_000_100]);
    let again = Cert::from_armored(&cert.to_armored()).unwrap();
    assert_eq!(again.fingerprint(), cert.fingerprint(), "armor round trip");
    assert_eq!(sec.public().fingerprint(), cert.fingerprint());

    assert_eq!(
        SecretCert::from_armored(&cert.to_armored()).err(),
        Some(PgpError::WrongKeyKind),
        "a public key where a private one is expected"
    );
    for junk in [
        "",
        "hello",
        "-----BEGIN PGP PUBLIC KEY BLOCK-----\n\nAAAA\n-----END PGP PUBLIC KEY BLOCK-----\n",
    ] {
        assert_eq!(
            Cert::from_armored(junk).err(),
            Some(PgpError::UnreadableKey),
            "{junk:?}"
        );
    }
    assert_eq!(recipients(b"not a message"), Err(PgpError::NotAMessage));
}

#[test]
fn a_private_key_block_is_not_a_cert() {
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .primary_user_id("x <x@example.invalid>".into())
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    let armored = sk.to_armored_string(ArmorOptions::default()).unwrap();
    assert_eq!(
        Cert::from_armored(&armored).err(),
        Some(PgpError::WrongKeyKind)
    );
}

#[test]
fn a_binary_key_as_wkd_serves_it_parses_to_the_same_cert() {
    use pgp::composed::Deserializable as _;
    use pgp::ser::Serialize as _;
    let (secret, cert) = make_key(&[1_700_000_100]);
    let armored = cert.to_armored();
    let (pk, _) = SignedPublicKey::from_armor_single(std::io::Cursor::new(armored)).unwrap();
    let binary = pk.to_bytes().unwrap();
    let from_bin = Cert::from_bytes(&binary).unwrap();
    assert_eq!(from_bin.fingerprint(), cert.fingerprint());
    let ct = encrypt(&[&from_bin], Payload::Text("via wkd"), Format::Armored, NOW).unwrap();
    assert_eq!(decrypt_text(&ct, &secret, PASS).unwrap(), "via wkd");
    assert!(matches!(
        Cert::from_bytes(b"not a key"),
        Err(PgpError::UnreadableKey)
    ));
}
