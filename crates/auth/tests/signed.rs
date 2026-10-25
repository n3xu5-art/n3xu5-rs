//! The signed internal-request verifier (RS-41's mail bridge relies on it).

use ed25519_dalek::{Signer, SigningKey};
use n3xu5_auth::signed::{NonceCache, SignedError, SignedRequest, verify};

const NOW: i64 = 1_800_000_000;
const SKEW: i64 = 300;

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32]) // fixed test key; never a real one
}

fn req<'a>(body: &'a [u8], nonce: &'a str, ts: i64) -> SignedRequest<'a> {
    SignedRequest {
        method: "POST",
        path: "/internal/mail",
        timestamp: ts,
        nonce,
        body,
    }
}

fn sign(r: &SignedRequest<'_>) -> [u8; 64] {
    key().sign(&r.message()).to_bytes()
}

#[test]
fn accepts_a_good_request_once() {
    let cache = NonceCache::default();
    let r = req(b"ciphertext", "nonce-0123456789abcdef", NOW);
    let sig = sign(&r);
    let pk = key().verifying_key();
    assert_eq!(verify(&pk, &r, &sig, NOW, SKEW, &cache), Ok(()));
    assert_eq!(
        verify(&pk, &r, &sig, NOW + 1, SKEW, &cache),
        Err(SignedError::Replay)
    );
}

#[test]
fn every_signed_field_is_bound() {
    let pk = key().verifying_key();
    let good = req(b"ciphertext", "nonce-0123456789abcdef", NOW);
    let sig = sign(&good);
    let tampered = [
        SignedRequest {
            body: b"Ciphertext",
            ..good
        },
        SignedRequest {
            path: "/internal/mail2",
            ..good
        },
        SignedRequest {
            method: "PUT",
            ..good
        },
        SignedRequest {
            timestamp: NOW + 1,
            ..good
        },
        SignedRequest {
            nonce: "nonce-0123456789abcdeX",
            ..good
        },
    ];
    for t in tampered {
        assert_eq!(
            verify(&pk, &t, &sig, NOW, SKEW, &NonceCache::default()),
            Err(SignedError::BadSignature),
            "{t:?}"
        );
    }
}

#[test]
fn wrong_key_stale_future_and_bad_nonce_are_refused() {
    let r = req(b"x", "nonce-0123456789abcdef", NOW);
    let sig = sign(&r);
    let other = SigningKey::from_bytes(&[8u8; 32]).verifying_key();
    let c = NonceCache::default();
    assert_eq!(
        verify(&other, &r, &sig, NOW, SKEW, &c),
        Err(SignedError::BadSignature)
    );
    let pk = key().verifying_key();
    assert_eq!(
        verify(&pk, &r, &sig, NOW + SKEW + 1, SKEW, &c),
        Err(SignedError::Skew)
    );
    assert_eq!(
        verify(&pk, &r, &sig, NOW - SKEW - 1, SKEW, &c),
        Err(SignedError::Skew)
    );
    for bad in ["short", "has space in it 0123", "ünïcode-0123456789abc"] {
        let r = req(b"x", bad, NOW);
        assert_eq!(
            verify(&pk, &r, &sign(&r), NOW, SKEW, &c),
            Err(SignedError::BadNonce),
            "{bad}"
        );
    }
}

#[test]
fn a_forged_request_does_not_burn_the_nonce() {
    let pk = key().verifying_key();
    let cache = NonceCache::default();
    let r = req(b"x", "nonce-0123456789abcdef", NOW);
    assert_eq!(
        verify(&pk, &r, &[0u8; 64], NOW, SKEW, &cache),
        Err(SignedError::BadSignature)
    );
    assert_eq!(
        verify(&pk, &r, &sign(&r), NOW, SKEW, &cache),
        Ok(()),
        "the real one still passes"
    );
}
