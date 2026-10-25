//! Length rules and limits, with the reference's units.

use crate::error::CoreError;

/// Minimum password length, in **JavaScript `.length` units (UTF-16 code units)**, because
/// that's what the reference measures (`password.length < 12`, index.js:299, :2184). An emoji
/// counts as 2 there, so counting Rust `char`s would accept passwords the reference rejects.
pub const PASSWORD_MIN: usize = 12;

/// JavaScript `.length` of a string.
pub fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `password: 12+ chars` (the change-password path says `new password: 12+ chars`).
pub fn check_password(pw: &str) -> Result<(), CoreError> {
    if js_len(pw) >= PASSWORD_MIN {
        Ok(())
    } else {
        Err(CoreError::PasswordTooShort)
    }
}

/// OIDC clients need a client secret of at least this many JS chars (index.js:2587).
pub const OIDC_SECRET_MIN: usize = 24;

/// Per user page, in bytes (`PAGE_QUOTA_BYTES`).
pub const PAGE_QUOTA_BYTES: u64 = 200 * 1024;
/// Named pages per member, on top of the home page (`MAX_PROJECT_PAGES`).
pub const MAX_PROJECT_PAGES: u32 = 3;
/// Default encrypted-file quota per member, in bytes (`FILES_DEFAULT_QUOTA`, 10 GiB).
pub const FILES_DEFAULT_QUOTA: u64 = 10_737_418_240;
/// Largest single upload, in bytes (`FILES_MAX_UPLOAD`, 100 MiB).
pub const FILES_MAX_UPLOAD: u64 = 100 * 1024 * 1024;
/// Longest guest message, in JS chars (`guestMessage`).
pub const GUEST_MESSAGE_MAX: usize = 10_000;

/// PKCE `code_verifier`: `^[A-Za-z0-9._~-]{43,128}$` (index.js:1548).
pub fn check_pkce_verifier(v: &str) -> Result<(), CoreError> {
    let ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-');
    if (43..=128).contains(&v.len()) && v.bytes().all(ok) {
        Ok(())
    } else {
        Err(CoreError::PkceVerifier)
    }
}

/// PKCE `code_challenge` (S256, base64url): `^[A-Za-z0-9_-]{43,128}$` (index.js:1474).
pub fn check_pkce_challenge(c: &str) -> Result<(), CoreError> {
    let ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
    if (43..=128).contains(&c.len()) && c.bytes().all(ok) {
        Ok(())
    } else {
        Err(CoreError::PkceChallenge)
    }
}
