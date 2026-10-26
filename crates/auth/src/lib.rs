//! n3xu5-auth — Credentials (PBKDF2 verify, Argon2id, later OPAQUE), sessions, PGP challenge 2FA, rate limits, SSO, OIDC.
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
