//! The seam for how a member proves who they are at login.
//!
//! Today that's a password checked against a stored hash ([`PasswordCredential`], backed by
//! [`crate::password`]). The north star (`tasks/00-RESTACK.md`) wants **OPAQUE**, so the
//! server never sees the password at all. Be honest about what this trait buys: OPAQUE isn't
//! "verify a string against a hash", it's a two-message exchange with server-side state between
//! the messages. So swapping it in changes the **login handler's protocol** as well as the
//! implementation behind this trait. What the trait does guarantee is that nothing outside the
//! login flow depends on passwords being hashed in any particular way.

use crate::password;

pub trait Credential: Send + Sync {
    /// Does `presented` prove knowledge of the secret behind `stored`? Never panics; a
    /// malformed `stored` is simply `false`.
    fn verify(&self, presented: &str, stored: &str) -> bool;
    /// What to store for a newly chosen secret.
    fn enroll(&self, secret: &str) -> String;
    /// Should `stored` be replaced (via [`Credential::enroll`]) after a successful login?
    fn needs_upgrade(&self, stored: &str) -> bool;
}

/// Passwords: verifies the reference's PBKDF2 hashes and Argon2id; enrolls Argon2id.
#[derive(Debug, Clone, Copy, Default)]
pub struct PasswordCredential;

impl Credential for PasswordCredential {
    fn verify(&self, presented: &str, stored: &str) -> bool {
        password::verify(presented, stored)
    }

    fn enroll(&self, secret: &str) -> String {
        password::hash(secret)
    }

    fn needs_upgrade(&self, stored: &str) -> bool {
        password::needs_rehash(stored)
    }
}
