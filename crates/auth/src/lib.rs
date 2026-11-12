//! n3xu5-auth — Credentials (PBKDF2 verify, Argon2id, later OPAQUE), authenticator codes, recovery codes, signed internal requests.
//! Sessions, rate limits, the PGP challenge, SSO and OIDC live in `n3xu5-web`.
//!
//! - [`password`]: the reference's PBKDF2 hashes (verify) and Argon2id (new hashes).
//! - [`credential`]: the [`credential::Credential`] seam the login flow uses. OPAQUE would
//!   also change the login *exchange* (see that module's docs), so it isn't a drop-in swap.
//! - [`signed`]: ed25519-signed internal requests (the RS-41 mail bridge).
//! - [`totp`], [`recovery`], [`sealed`]: authenticator-app codes, recovery codes, and the
//!   instance key that seals TOTP secrets at rest (RS-22b).

pub mod credential;
pub mod password;
pub mod recovery;
pub mod sealed;
pub mod signed;
pub mod totp;

/// The one constant-time comparison (SLIM.md §4): secrets, hashes, state values. Unequal lengths
/// are unequal (the length itself isn't secret anywhere it's used).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    use subtle::ConstantTimeEq as _;
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

#[cfg(test)]
mod ct_tests {
    #[test]
    fn ct_eq_compares_bytes_and_lengths() {
        assert!(super::ct_eq(b"", b""));
        assert!(super::ct_eq(b"abc", b"abc"));
        assert!(!super::ct_eq(b"abc", b"abx"));
        assert!(!super::ct_eq(b"abc", b"ab"));
        assert!(!super::ct_eq(b"", b"a"));
    }
}
