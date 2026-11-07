//! Secrets the server must be able to read back (TOTP seeds), sealed at rest with an instance
//! key: XChaCha20-Poly1305, a random 24-byte nonce per message, stored as `nonce || ciphertext`.
//!
//! Every seal takes **associated data** naming what the secret belongs to (e.g.
//! `totp:<user>:<factor>`), so a sealed value copied onto another row or user doesn't open.
//! The key lives in a file outside the database: a stolen DB alone doesn't reveal the
//! secrets.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use sha2::Digest as _;

const NONCE_LEN: usize = 24;

/// The instance sealing key. Debug output never shows the key.
#[derive(Clone)]
pub struct SealKey(XChaCha20Poly1305, [u8; 32]);

impl std::fmt::Debug for SealKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SealKey(..)")
    }
}

impl SealKey {
    pub fn from_bytes(key: &[u8; 32]) -> SealKey {
        let mut h = sha2::Sha256::new();
        h.update(b"n3xu5 label key v1");
        h.update(key);
        SealKey(
            XChaCha20Poly1305::new(&Key::from(*key)),
            h.finalize().into(),
        )
    }

    /// A value derived from this key for keyed labels, separate from what it seals.
    #[must_use]
    pub fn label_key(&self) -> &[u8; 32] {
        &self.1
    }

    /// A fresh random key (test mode, or `n3x` key generation).
    pub fn generate_bytes() -> [u8; 32] {
        let mut k = [0u8; 32];
        getrandom::getrandom(&mut k).expect("OS RNG");
        k
    }

    /// `nonce || ciphertext+tag`.
    pub fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::getrandom(&mut nonce).expect("OS RNG");
        let ct = self
            .0
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .expect("XChaCha20-Poly1305 encryption of an in-memory buffer cannot fail");
        let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        out
    }

    /// `None` if the value was tampered with, sealed under another key, or bound to different
    /// associated data.
    pub fn open(&self, sealed: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < NONCE_LEN {
            return None;
        }
        let (nonce, ct) = sealed.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().ok()?;
        self.0
            .decrypt(&XNonce::from(nonce), Payload { msg: ct, aad })
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_every_kind_of_mismatch_fails() {
        let k = SealKey::from_bytes(&[1u8; 32]);
        let s = k.seal(b"JBSWY3DPEHPK3PXP-seed", b"totp:7:3");
        assert_eq!(
            k.open(&s, b"totp:7:3").as_deref(),
            Some(&b"JBSWY3DPEHPK3PXP-seed"[..])
        );
        assert_eq!(k.open(&s, b"totp:8:3"), None, "bound to its row");
        assert_eq!(
            SealKey::from_bytes(&[2u8; 32]).open(&s, b"totp:7:3"),
            None,
            "other key"
        );
        let mut t = s.clone();
        *t.last_mut().unwrap() ^= 1;
        assert_eq!(k.open(&t, b"totp:7:3"), None, "tampered");
        assert_eq!(k.open(&s[..10], b"totp:7:3"), None, "truncated");
        assert_ne!(
            k.seal(b"x", b"a"),
            k.seal(b"x", b"a"),
            "fresh nonce every time"
        );
        assert_eq!(format!("{k:?}"), "SealKey(..)", "never prints the key");
    }
}
