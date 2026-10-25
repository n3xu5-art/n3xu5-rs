//! Signed internal requests (zero-trust between our own services). The first user is the
//! hybrid mail bridge (RS-41): Cloudflare's `email-gate` POSTs ciphertext to `n3xu5d`, signed
//! with an ed25519 key only it holds.
//!
//! The signature covers a canonical message, so method, path, time, nonce and body are all
//! bound together:
//!
//! ```text
//! n3xu5-internal-v1\n<METHOD>\n<path>\n<unix seconds>\n<nonce>\n<sha256 hex of body>
//! ```
//!
//! A request is accepted only if the signature verifies **strictly** (no malleable
//! signatures), its timestamp is within `max_skew` of now, and its nonce hasn't been seen
//! inside that window (replay protection).

use std::collections::HashMap;
use std::sync::Mutex;

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

pub const CONTEXT: &str = "n3xu5-internal-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedRequest<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub timestamp: i64,
    pub nonce: &'a str,
    pub body: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignedError {
    #[error("bad signature")]
    BadSignature,
    #[error("stale or future timestamp")]
    Skew,
    #[error("replayed nonce")]
    Replay,
    #[error("malformed nonce")]
    BadNonce,
}

impl SignedRequest<'_> {
    /// The exact bytes that are signed.
    pub fn message(&self) -> Vec<u8> {
        let body_hash = Sha256::digest(self.body);
        let mut hex = String::with_capacity(64);
        for b in body_hash {
            hex.push_str(&format!("{b:02x}"));
        }
        format!(
            "{CONTEXT}\n{}\n{}\n{}\n{}\n{hex}",
            self.method, self.path, self.timestamp, self.nonce
        )
        .into_bytes()
    }
}

/// Nonces seen recently, each remembered until its window closes.
#[derive(Debug, Default)]
pub struct NonceCache {
    seen: Mutex<HashMap<String, i64>>,
}

impl NonceCache {
    /// True if `nonce` is new (and records it until `expires_at`); false if it's a replay.
    fn check_and_insert(&self, nonce: &str, now: i64, expires_at: i64) -> bool {
        let mut seen = self.seen.lock().expect("nonce cache lock");
        seen.retain(|_, exp| *exp > now);
        if seen.contains_key(nonce) {
            return false;
        }
        seen.insert(nonce.to_string(), expires_at);
        true
    }
}

/// Verify a signed internal request. Checks run cheapest-first, but the nonce is only
/// recorded once the signature is known good, so forged requests can't fill the cache.
pub fn verify(
    key: &VerifyingKey,
    req: &SignedRequest<'_>,
    signature: &[u8; 64],
    now: i64,
    max_skew: i64,
    nonces: &NonceCache,
) -> Result<(), SignedError> {
    let nonce_ok = (16..=128).contains(&req.nonce.len())
        && req
            .nonce
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !nonce_ok {
        return Err(SignedError::BadNonce);
    }
    if (now - req.timestamp).abs() > max_skew {
        return Err(SignedError::Skew);
    }
    let sig = Signature::from_bytes(signature);
    key.verify_strict(&req.message(), &sig)
        .map_err(|_| SignedError::BadSignature)?;
    if !nonces.check_and_insert(req.nonce, now, req.timestamp + max_skew + 1) {
        return Err(SignedError::Replay);
    }
    Ok(())
}
