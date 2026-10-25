//! Validated names. Each rule is the reference's regex, cited by line in
//! `reference/workers/auth/src/index.js`; `tests/names.rs` has one test per rule.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use crate::error::CoreError;

fn all_bytes(s: &str, ok: impl Fn(u8) -> bool) -> bool {
    s.bytes().all(ok)
}

fn handle_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// A member handle. `^[a-z0-9_\-]{2,32}$/i` (index.js:298, :2198, :2609).
///
/// **Case is preserved but never significant:** the `users.handle` column is
/// `COLLATE NOCASE`, so `Nova` and `nova` are the same account. `Eq`, `Ord` and `Hash` compare
/// the lowercase form; `as_str` returns the handle as the member typed it.
#[derive(Debug, Clone)]
pub struct Handle(String);

impl Handle {
    /// Validates as-is. Callers that accept pasted input trim first, as `generateOnboarding` does.
    pub fn parse(s: &str) -> Result<Handle, CoreError> {
        if (2..=32).contains(&s.len()) && all_bytes(s, handle_byte) {
            Ok(Handle(s.to_string()))
        } else {
            Err(CoreError::Handle)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The comparison key (ASCII lowercase; handles are ASCII by construction).
    pub fn folded(&self) -> String {
        self.0.to_ascii_lowercase()
    }

    /// Same account? (`COLLATE NOCASE`.)
    pub fn same_as(&self, other: &str) -> bool {
        self.0.eq_ignore_ascii_case(other)
    }
}

impl PartialEq for Handle {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}
impl Eq for Handle {}

impl Hash for Handle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for b in self.0.bytes() {
            state.write_u8(b.to_ascii_lowercase());
        }
        state.write_u8(0xff);
    }
}

impl PartialOrd for Handle {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Handle {
    fn cmp(&self, other: &Self) -> Ordering {
        self.folded().cmp(&other.folded())
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A mail group or project group name, always stored lowercase ASCII.
///
/// The reference has **two paths that differ on one edge**, so there are two constructors:
/// - [`GroupName::parse`]: admin mail groups (`createGroup`, index.js:492). Test
///   `^[a-z0-9_\-]{2,32}$/i`, then lowercase. Non-Unicode `/i` never folds non-ASCII into
///   ASCII, so the Kelvin sign `K` (U+212A) is **rejected**.
/// - [`GroupName::parse_project`]: project groups (`projectGroupCreate`, :3015). Lowercase with
///   Unicode `toLowerCase()` **first**, then test `^[a-z0-9_\-]{2,32}$`. `K` lowercases to ASCII
///   `k`, so `Kab` is **accepted as `kab`**.
///
/// Found by the parity corpus (`tests/parity.rs`), 2026-10-25. Either way the stored name is
/// plain ASCII, so neither path admits a homoglyph.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GroupName(String);

impl GroupName {
    /// Admin mail-group path (`createGroup`).
    pub fn parse(s: &str) -> Result<GroupName, CoreError> {
        if (2..=32).contains(&s.len()) && all_bytes(s, handle_byte) {
            Ok(GroupName(s.to_ascii_lowercase()))
        } else {
            Err(CoreError::GroupName)
        }
    }

    /// Project-group path (`projectGroupCreate`): Unicode lowercase first, then the strict test.
    pub fn parse_project(s: &str) -> Result<GroupName, CoreError> {
        let lower = s.to_lowercase();
        if (2..=32).contains(&lower.len()) && all_bytes(&lower, handle_byte) {
            Ok(GroupName(lower))
        } else {
            Err(CoreError::GroupName)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GroupName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A project id. `^[a-z0-9-]{2,40}$` (index.js:3140, :3539). Lowercase only, with **no
/// underscore**, and uppercase is rejected rather than folded.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectId(String);

impl ProjectId {
    pub fn parse(s: &str) -> Result<ProjectId, CoreError> {
        let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        if (2..=40).contains(&s.len()) && all_bytes(s, ok) {
            Ok(ProjectId(s.to_string()))
        } else {
            Err(CoreError::ProjectId)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A user page. `Home` is the empty slug; otherwise `^[a-z0-9_-]{1,32}$` (index.js:2262).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PageSlug {
    Home,
    Named(String),
}

impl PageSlug {
    /// `""` → [`PageSlug::Home`], as in `savePage`.
    pub fn parse(s: &str) -> Result<PageSlug, CoreError> {
        if s.is_empty() {
            return Ok(PageSlug::Home);
        }
        let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
        if s.len() <= 32 && all_bytes(s, ok) {
            Ok(PageSlug::Named(s.to_string()))
        } else {
            Err(CoreError::PageSlug)
        }
    }

    /// The DB form: `""` for home.
    pub fn as_str(&self) -> &str {
        match self {
            PageSlug::Home => "",
            PageSlug::Named(s) => s,
        }
    }
}

/// An email address, compared case-insensitively (`crew_emails.address COLLATE NOCASE`).
///
/// **Ported as-is: the reference's only rule is "contains `@`"** (index.js:519, :3054).
/// That's weak, and tightening it is a deliberate change for later, not something to slip in
/// during the port.
#[derive(Debug, Clone)]
pub struct EmailAddress(String);

impl EmailAddress {
    pub fn parse(s: &str) -> Result<EmailAddress, CoreError> {
        if s.contains('@') {
            Ok(EmailAddress(s.to_string()))
        } else {
            Err(CoreError::EmailAddress)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The part before the last `@`.
    pub fn local(&self) -> &str {
        self.0.rsplit_once('@').map_or("", |(l, _)| l)
    }

    /// The part after the last `@`.
    pub fn domain(&self) -> &str {
        self.0.rsplit_once('@').map_or("", |(_, d)| d)
    }
}

impl PartialEq for EmailAddress {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}
impl Eq for EmailAddress {}

impl Hash for EmailAddress {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for b in self.0.bytes() {
            state.write_u8(b.to_ascii_lowercase());
        }
        state.write_u8(0xff);
    }
}

impl fmt::Display for EmailAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A hostname: the tenant key (`Host` → tenant) and the domain half of member addresses.
/// `^[a-z0-9.-]{1,253}$/i` (index.js:2007), stored lowercase. **Nothing in the workspace may
/// hardcode a tenant domain**; it comes in as one of these.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Domain(String);

impl Domain {
    pub fn parse(s: &str) -> Result<Domain, CoreError> {
        let lower = s.to_ascii_lowercase();
        let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-';
        if (1..=253).contains(&lower.len()) && all_bytes(&lower, ok) {
            Ok(Domain(lower))
        } else {
            Err(CoreError::Domain)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Domain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
