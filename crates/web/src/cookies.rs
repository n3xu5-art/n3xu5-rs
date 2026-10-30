//! Cookie names. In production every cookie is `__Host-` prefixed: browsers refuse a
//! `__Host-` cookie that names a `Domain`, has a path other than `/`, or isn't `Secure`, so
//! no other host can set or overwrite one. That matters because members' pages
//! (`<handle>.<coop domain>`, `crate::user_pages`) are allowed to run scripts, and a script
//! there could otherwise plant `n3xu5_session=…; Domain=n3xu5.art` on the apps (session
//! fixation) or a forged sign-in state (login CSRF).
//!
//! Test mode keeps the reference's names (`n3xu5_session`, plus `n3xu5_idp` and `n3xu5_rp`),
//! which the parity harness and the tests use. One process runs one mode, so the names are
//! fixed once, when the state is built.

use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Names {
    /// A co-op site's own session (`n3xu5d.test.toml`'s seed sets the test name).
    pub session: &'static str,
    /// The IdP's session.
    pub idp: &'static str,
    /// A relying party's pending sign-in (`state`, PKCE verifier), between `/<app>/login` and
    /// `/auth/callback`.
    pub rp: &'static str,
}

const PRODUCTION: Names = Names {
    session: "__Host-n3xu5_session",
    idp: "__Host-n3xu5_idp",
    rp: "__Host-n3xu5_rp",
};

const TEST: Names = Names {
    session: "n3xu5_session",
    idp: "n3xu5_idp",
    rp: "n3xu5_rp",
};

static NAMES: OnceLock<Names> = OnceLock::new();

/// Fix the names for this process (the first call wins).
pub fn init(test_mode: bool) -> Names {
    *NAMES.get_or_init(|| if test_mode { TEST } else { PRODUCTION })
}

pub fn names() -> Names {
    *NAMES.get().unwrap_or(&TEST)
}

pub fn idp() -> &'static str {
    names().idp
}

pub fn rp() -> &'static str {
    names().rp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_names_are_host_prefixed() {
        for n in [PRODUCTION.session, PRODUCTION.idp, PRODUCTION.rp] {
            assert!(n.starts_with("__Host-"), "{n}");
        }
    }
}
