//! Throwaway rPGP interop spike: can Rust read/write what openpgp.js 5.11 and gpg 2.4 produce,
//! using the same shapes n3xu5's workers use? Subcommands:
//!   gen <uid> <pass> <out-prefix>          ed25519 primary + cv25519 subkey, pass-protected (= openpgp.js generateKey ecc/ed25519)
//!   enc <in> <out> <armor|binary> <pub>...  encrypt to every encryption-capable subkey of each pub (= email-gate deliver)
//!   dec <sec> <pass> <in>                   decrypt to stdout (= UDK unwrap / client decrypt)
//!   recips <in>                             print recipient key ids (= email-gate encryptedToRecipient)
//!   fpr <pub>                               print uppercase fingerprint (= readKey().getFingerprint())
use anyhow::{bail, Context, Result};
use pgp::composed::{
    ArmorOptions, Deserializable, EncryptionCaps, Esk, KeyType, Message, MessageBuilder,
    SecretKeyParamsBuilder, SignedPublicKey, SignedSecretKey, SubkeyParamsBuilder,
};
use pgp::crypto::{ecc_curve::ECCCurve, sym::SymmetricKeyAlgorithm};
use pgp::types::{KeyDetails, Password};
use rand::thread_rng;
use std::io::{BufReader, Write};

fn read_pub(path: &str) -> Result<SignedPublicKey> {
    let bytes = std::fs::read(path).with_context(|| path.to_string())?;
    let (k, _) = SignedPublicKey::from_reader_single(&bytes[..])?;
    k.verify_bindings()?;
    Ok(k)
}

fn read_sec(path: &str) -> Result<SignedSecretKey> {
    let bytes = std::fs::read(path).with_context(|| path.to_string())?;
    let (k, _) = SignedSecretKey::from_reader_single(&bytes[..])?;
    k.verify_bindings()?;
    Ok(k)
}

fn parse_msg(bytes: &[u8]) -> Result<Message<'_>> {
    if bytes.starts_with(b"-----BEGIN") {
        Ok(Message::from_armor(BufReader::new(bytes))?.0)
    } else {
        Ok(Message::from_bytes(bytes)?)
    }
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("gen") => {
            let (uid, pass, out) = (&a[1], &a[2], &a[3]);
            let mut enc = SubkeyParamsBuilder::default();
            enc.key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .passphrase(Some(pass.clone()));
            let mut p = SecretKeyParamsBuilder::default();
            p.key_type(KeyType::Ed25519Legacy)
                .can_certify(true)
                .can_sign(true)
                .primary_user_id(uid.clone())
                .passphrase(Some(pass.clone()))
                .subkeys(vec![enc.build()?]);
            let sk = p.build()?.generate(thread_rng())?;
            let pk = SignedPublicKey::from(sk.clone());
            std::fs::write(format!("{out}.sec.asc"), sk.to_armored_string(ArmorOptions::default())?)?;
            std::fs::write(format!("{out}.pub.asc"), pk.to_armored_string(ArmorOptions::default())?)?;
            println!("{}", hex(&pk.fingerprint().to_string()));
        }
        Some("enc") => {
            let (input, out, mode) = (&a[1], &a[2], &a[3]);
            let data = std::fs::read(input)?;
            let mut b = MessageBuilder::from_bytes("", data).seipd_v1(thread_rng(), SymmetricKeyAlgorithm::AES256);
            let mut n = 0;
            for path in &a[4..] {
                let k = read_pub(path)?;
                // Spike shortcut: algorithm-capable subkeys only. A real port must check
                // key flags, expiry and revocation (openpgp.js getEncryptionKey does).
                for sub in k.public_subkeys.iter().filter(|s| s.algorithm().can_encrypt()) {
                    b.encrypt_to_key(thread_rng(), sub)?;
                    n += 1;
                }
            }
            if n == 0 { bail!("no encryption-capable subkey"); }
            match mode.as_str() {
                "armor" => std::fs::write(out, b.to_armored_string(thread_rng(), ArmorOptions::default())?)?,
                _ => std::fs::write(out, b.to_vec(thread_rng())?)?,
            }
        }
        Some("dec") => {
            let sk = read_sec(&a[1])?;
            let bytes = std::fs::read(&a[3])?;
            let mut m = parse_msg(&bytes)?.decrypt(&Password::from(a[2].as_str()), &sk)?;
            if m.is_compressed() { m = m.decompress()?; }
            std::io::stdout().write_all(&m.as_data_vec()?)?;
        }
        Some("recips") => {
            let bytes = std::fs::read(&a[1])?;
            match parse_msg(&bytes)? {
                Message::Encrypted { esk, .. } => for e in esk {
                    if let Esk::PublicKeyEncryptedSessionKey(p) = e { println!("{}", hex(&p.id()?.to_string())); }
                },
                _ => bail!("not an encrypted message"),
            }
        }
        Some("fpr") => println!("{}", hex(&read_pub(&a[1])?.fingerprint().to_string())),
        _ => bail!("usage: gen|enc|dec|recips|fpr"),
    }
    Ok(())
}

/// Normalise rPGP's Display output to bare uppercase hex, like openpgp.js toHex().toUpperCase().
fn hex(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_uppercase()
}
