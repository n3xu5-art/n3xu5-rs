//! Validation failures. `Display` is the reference's own message for the common context, so
//! a handler that just forwards it answers exactly as the JS did (`{"error": "<message>"}`).

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// `handle: 2-32 chars, alnum/_/-`
    Handle,
    /// `name: 2-32 chars, alnum/_/-`
    GroupName,
    /// `id: 2-40 lowercase/digits/hyphen`
    ProjectId,
    /// `slug: lowercase, 1-32 chars, a-z 0-9 _ -`
    PageSlug,
    /// `password: 12+ chars`
    PasswordTooShort,
    /// `valid address required`
    EmailAddress,
    /// A hostname that isn't `^[a-z0-9.-]{1,253}$` (case-insensitive).
    Domain,
    /// An unknown enum value, with the field and what was given.
    Unknown { field: &'static str, value: String },
    /// `malformed code_verifier`
    PkceVerifier,
    /// A PKCE `code_challenge` that isn't 43–128 base64url chars.
    PkceChallenge,
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Handle => f.write_str("handle: 2-32 chars, alnum/_/-"),
            CoreError::GroupName => f.write_str("name: 2-32 chars, alnum/_/-"),
            CoreError::ProjectId => f.write_str("id: 2-40 lowercase/digits/hyphen"),
            CoreError::PageSlug => f.write_str("slug: lowercase, 1-32 chars, a-z 0-9 _ -"),
            CoreError::PasswordTooShort => f.write_str("password: 12+ chars"),
            CoreError::EmailAddress => f.write_str("valid address required"),
            CoreError::Domain => f.write_str("invalid domain"),
            CoreError::Unknown { field, value } => write!(f, "{field}: unknown value {value:?}"),
            CoreError::PkceVerifier => f.write_str("malformed code_verifier"),
            CoreError::PkceChallenge => f.write_str("malformed code_challenge"),
        }
    }
}

impl std::error::Error for CoreError {}
