//! Secrets the server must be able to read back (TOTP seeds, email-code addresses), sealed at rest
//! with an instance key.
//!
//! **Format (D-44, 2026-11-12):** `0x02 || nonce (12) || ciphertext+tag`, AES-256-GCM, a random
//! 96-bit nonce per message, under a key derived from the instance key for this purpose alone.
//! AES-GCM is what the browser and the client crate already use (WebCrypto has no XChaCha), so the
//! server keeps one cipher for encryption with a key (`docs/design/SLIM.md` §2). A random 96-bit
//! nonce is safe far beyond the number of secrets one instance will ever seal.
//!
//! **Legacy format:** `nonce (24) || ciphertext+tag`, XChaCha20-Poly1305 under the instance key
//! itself.
//!
//! **Three deploys, each safe to roll back from** (a binary that can't open what the next one
//! wrote would lock members with an authenticator app or email code out):
//! 1. ([`WRITE_V2`] `false`) reads both formats, still writes the legacy one.
//! 2. ([`WRITE_V2`] `true`) writes the current format, and the server re-seals every row at
//!    startup (`n3xu5_web::sealed_rows`). Rolling back to step 1 is safe: it reads both.
//! 3. removes the legacy branch and the `chacha20poly1305` crate.
//!
//! Every seal takes **associated data** naming what the secret belongs to (e.g.
//! `totp:<user>:<factor>`), so a sealed value copied onto another row or user doesn't open.
//! The key lives in a file outside the database: a stolen DB alone doesn't reveal the
//! secrets.

use aes_gcm::Aes256Gcm;
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use sha2::Digest as _;

/// D-44 step 2 (12-17, one deploy after step 1 went live on 12-16 in `9fa86c4`): new seals use
/// AES-256-GCM and startup re-seals every legacy row. A rollback must go no further back than step
/// 1's image, which reads both formats; anything older can't open what this one writes.
pub const WRITE_V2: bool = true;

/// The version byte that starts every current sealed value.
const V2: u8 = 2;
const NONCE_V2: usize = 12;
const TAG: usize = 16;
const NONCE_LEGACY: usize = 24;

/// The instance sealing key. Debug output never shows the key.
#[derive(Clone)]
pub struct SealKey {
    aes: Aes256Gcm,
    legacy: XChaCha20Poly1305,
    label: [u8; 32],
    fingerprint: [u8; 32],
}

impl std::fmt::Debug for SealKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SealKey(..)")
    }
}

/// SHA-256 over a label and the instance key: one purpose, one derived key.
fn derive(label: &[u8], key: &[u8; 32]) -> [u8; 32] {
    let mut h = sha2::Sha256::new();
    h.update(label);
    h.update(key);
    h.finalize().into()
}

/// What [`SealKey::reseal`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Reseal {
    /// Already in the current format; nothing to write.
    Current,
    /// Was in the legacy format; write this in its place.
    Rewritten(Vec<u8>),
    /// Opens under neither format with this key and associated data; leave it alone.
    Unopenable,
}

impl SealKey {
    pub fn from_bytes(key: &[u8; 32]) -> SealKey {
        use aes_gcm::KeyInit as _;
        use chacha20poly1305::KeyInit as _;
        let aes_key = derive(b"n3xu5 seal aes-256-gcm v2", key);
        SealKey {
            aes: Aes256Gcm::new(&aes_gcm::Key::<Aes256Gcm>::from(aes_key)),
            legacy: XChaCha20Poly1305::new(&chacha20poly1305::Key::from(*key)),
            label: derive(b"n3xu5 label key v1", key),
            fingerprint: derive(b"n3xu5 key fingerprint v1", key),
        }
    }

    /// A value derived from this key for keyed labels, separate from what it seals.
    #[must_use]
    pub fn label_key(&self) -> &[u8; 32] {
        &self.label
    }

    /// Names this key without revealing it, so a server can tell that its key file is the one it
    /// started with (`n3xu5_web::sealed_rows::check_key`). A one-way hash under its own label:
    /// it opens nothing and derives nothing else.
    #[must_use]
    pub fn fingerprint(&self) -> &[u8; 32] {
        &self.fingerprint
    }

    /// A fresh random key (test mode, or `n3x` key generation).
    pub fn generate_bytes() -> [u8; 32] {
        let mut k = [0u8; 32];
        getrandom::getrandom(&mut k).expect("OS RNG");
        k
    }

    /// Seals in the format this deploy writes ([`WRITE_V2`]).
    pub fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
        if WRITE_V2 {
            self.seal_v2(plaintext, aad)
        } else {
            self.seal_legacy(plaintext, aad)
        }
    }

    /// `0x02 || nonce || ciphertext+tag`.
    fn seal_v2(&self, plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
        use aes_gcm::aead::Aead as _;
        let mut nonce = [0u8; NONCE_V2];
        getrandom::getrandom(&mut nonce).expect("OS RNG");
        let ct = self
            .aes
            .encrypt(
                &aes_gcm::Nonce::from(nonce),
                aes_gcm::aead::Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .expect("AES-256-GCM encryption of an in-memory buffer cannot fail");
        let mut out = Vec::with_capacity(1 + NONCE_V2 + ct.len());
        out.push(V2);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        out
    }

    /// `None` if the value was tampered with, sealed under another key, or bound to different
    /// associated data. Reads both formats.
    pub fn open(&self, sealed: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
        self.open_v2(sealed, aad)
            .or_else(|| self.open_legacy(sealed, aad))
    }

    /// Tells a current value from a legacy one and rewrites the legacy one. Both formats are
    /// authenticated, so a legacy value whose first byte happens to be `0x02` fails the AES
    /// check and is then read as legacy: no value can be taken for the other format.
    pub fn reseal(&self, sealed: &[u8], aad: &[u8]) -> Reseal {
        if self.open_v2(sealed, aad).is_some() {
            return Reseal::Current;
        }
        match self.open_legacy(sealed, aad) {
            Some(plain) => Reseal::Rewritten(self.seal_v2(&plain, aad)),
            None => Reseal::Unopenable,
        }
    }

    fn open_v2(&self, sealed: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
        use aes_gcm::aead::Aead as _;
        let rest = sealed.strip_prefix(&[V2])?;
        if rest.len() < NONCE_V2 + TAG {
            return None;
        }
        let (nonce, ct) = rest.split_at(NONCE_V2);
        let nonce: [u8; NONCE_V2] = nonce.try_into().ok()?;
        self.aes
            .decrypt(
                &aes_gcm::Nonce::from(nonce),
                aes_gcm::aead::Payload { msg: ct, aad },
            )
            .ok()
    }

    fn open_legacy(&self, sealed: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
        use chacha20poly1305::aead::Aead as _;
        if sealed.len() < NONCE_LEGACY + TAG {
            return None;
        }
        let (nonce, ct) = sealed.split_at(NONCE_LEGACY);
        let nonce: [u8; NONCE_LEGACY] = nonce.try_into().ok()?;
        self.legacy
            .decrypt(
                &XNonce::from(nonce),
                chacha20poly1305::aead::Payload { msg: ct, aad },
            )
            .ok()
    }

    /// `nonce || ciphertext+tag`, XChaCha20-Poly1305: what step 1 still writes, and what tests of
    /// the re-seal path start from.
    pub fn seal_legacy(&self, plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
        use chacha20poly1305::aead::Aead as _;
        let mut nonce = [0u8; NONCE_LEGACY];
        getrandom::getrandom(&mut nonce).expect("OS RNG");
        let ct = self
            .legacy
            .encrypt(
                &XNonce::from(nonce),
                chacha20poly1305::aead::Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .expect("encryption of an in-memory buffer cannot fail");
        [nonce.as_slice(), &ct].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_every_kind_of_mismatch_fails() {
        let k = SealKey::from_bytes(&[1u8; 32]);
        let s = k.seal_v2(b"JBSWY3DPEHPK3PXP-seed", b"totp:7:3");
        assert_eq!(s[0], V2, "current format");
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
        assert_eq!(k.open(&[], b"totp:7:3"), None, "empty");
        assert_ne!(
            k.seal_v2(b"x", b"a"),
            k.seal_v2(b"x", b"a"),
            "fresh nonce every time"
        );
        let l = k.seal(b"x", b"a");
        assert_eq!(
            k.open(&l, b"a").as_deref(),
            Some(&b"x"[..]),
            "what this deploy writes opens"
        );
        assert_eq!(
            k.reseal(&l, b"a") == Reseal::Current,
            WRITE_V2,
            "and is in the format WRITE_V2 says"
        );
        assert_eq!(format!("{k:?}"), "SealKey(..)", "never prints the key");
    }

    #[test]
    fn legacy_values_open_and_reseal_once() {
        let k = SealKey::from_bytes(&[1u8; 32]);
        let old = k.seal_legacy(b"someone@example.org", b"email:7:4");
        assert_eq!(
            k.open(&old, b"email:7:4").as_deref(),
            Some(&b"someone@example.org"[..])
        );
        let Reseal::Rewritten(new) = k.reseal(&old, b"email:7:4") else {
            panic!("a legacy value is rewritten");
        };
        assert_eq!(new[0], V2);
        assert_eq!(
            k.open(&new, b"email:7:4").as_deref(),
            Some(&b"someone@example.org"[..])
        );
        assert_eq!(k.reseal(&new, b"email:7:4"), Reseal::Current);
        assert_eq!(
            k.reseal(&old, b"email:8:4"),
            Reseal::Unopenable,
            "wrong row"
        );
        assert_eq!(
            SealKey::from_bytes(&[2u8; 32]).reseal(&new, b"email:7:4"),
            Reseal::Unopenable,
            "other key"
        );
    }

    #[test]
    fn a_legacy_value_starting_with_the_version_byte_still_opens() {
        use chacha20poly1305::aead::Aead as _;
        let k = SealKey::from_bytes(&[3u8; 32]);
        // Build the legacy value with a nonce that starts with the version byte, rather than
        // drawing random seals until one does: 2000 draws missed about 1 run in 2500.
        let mut nonce = [7u8; NONCE_LEGACY];
        nonce[0] = V2;
        let ct = k
            .legacy
            .encrypt(
                &XNonce::from(nonce),
                chacha20poly1305::aead::Payload {
                    msg: b"seed",
                    aad: b"totp:1:1",
                },
            )
            .unwrap();
        let found = [nonce.as_slice(), &ct].concat();
        assert_eq!(found[0], V2);
        assert_eq!(k.open(&found, b"totp:1:1").as_deref(), Some(&b"seed"[..]));
        assert!(matches!(
            k.reseal(&found, b"totp:1:1"),
            Reseal::Rewritten(_)
        ));
    }

    #[test]
    fn the_two_ciphers_use_different_keys() {
        let key = [9u8; 32];
        assert_ne!(derive(b"n3xu5 seal aes-256-gcm v2", &key), key);
        assert_ne!(
            derive(b"n3xu5 seal aes-256-gcm v2", &key),
            derive(b"n3xu5 label key v1", &key)
        );
    }
}
