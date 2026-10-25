//! n3xu5-auth — Credentials (PBKDF2 verify, Argon2id, later OPAQUE), sessions, PGP challenge 2FA, rate limits, SSO, OIDC.
//!
//! [`password`] is the credential seam: PBKDF2 verify for legacy hashes, Argon2id for new
//! ones. A future OPAQUE implementation replaces the trait behind it without touching routes.

pub mod password;
