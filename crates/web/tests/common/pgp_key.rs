//! Test OpenPGP keys, made the way a member's GnuPG would: an Ed25519 primary that certifies and signs, and, when asked,
//! a Curve25519 subkey to encrypt to.

use n3xu5_pgp::SecretCert;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

pub struct TestKey {
    pub secret: SecretCert,
    pub secret_armored: String,
    pub public_armored: String,
}

impl TestKey {
    /// The secret key and the armored public key, the two most tests need.
    pub fn pair(self) -> (SecretCert, String) {
        (self.secret, self.public_armored)
    }
}

/// A new key for `user_id` (`name <address>`), locked with `passphrase` when given, with an encryption subkey when
/// `encrypt` is true.
pub fn test_key(user_id: &str, passphrase: Option<&str>, encrypt: bool) -> TestKey {
    let pass = passphrase.map(str::to_owned);
    let subkeys = if encrypt {
        vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .passphrase(pass.clone())
                .build()
                .unwrap(),
        ]
    } else {
        vec![]
    };
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(user_id.into())
        .passphrase(pass)
        .subkeys(subkeys)
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    let secret_armored = sk.to_armored_string(ArmorOptions::default()).unwrap();
    let public_armored = SignedPublicKey::from(sk)
        .to_armored_string(ArmorOptions::default())
        .unwrap();
    TestKey {
        secret: SecretCert::from_armored(&secret_armored).unwrap(),
        secret_armored,
        public_armored,
    }
}
