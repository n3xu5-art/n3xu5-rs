//! Signing in through an upstream provider (D-49, `docs/design/UPSTREAM-SIGNIN.md`).
//!
//! RS-125 is the ground: the operator's `[[upstream]]` entries, checked and loaded at start
//! (§2), and the keyed subject hash links are stored under (§4). The routes come in RS-126.

use std::fmt;

use sha2::{Digest as _, Sha256};

use crate::config::{UpstreamConfig, UpstreamKind};

/// GitHub's sign-in isn't OpenID Connect, so it has no discovery document; this is the issuer
/// its subjects are keyed under.
pub const GITHUB_ISSUER: &str = "https://github.com";

/// One configured provider, ready to use.
#[derive(Clone)]
pub struct Upstream {
    pub id: String,
    pub label: String,
    pub kind: UpstreamKind,
    /// The OIDC issuer, or [`GITHUB_ISSUER`].
    pub issuer: String,
    pub client_id: String,
    client_secret: String,
    /// Space-separated: `openid` by default for `oidc`, nothing for `github`.
    pub scopes: String,
}

impl Upstream {
    pub fn client_secret(&self) -> &str {
        &self.client_secret
    }
}

/// Never prints the secret.
impl fmt::Debug for Upstream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Upstream")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("issuer", &self.issuer)
            .finish_non_exhaustive()
    }
}

/// Checks the `[[upstream]]` entries (§2) and reads their secrets. A bad entry stops the server.
/// Errors name the entry and the problem, never a secret.
pub fn load(entries: &[UpstreamConfig], test_mode: bool) -> Result<Vec<Upstream>, String> {
    let mut out: Vec<Upstream> = Vec::new();
    for e in entries {
        let name = format!("upstream {:?}", e.id);
        let id_ok = !e.id.is_empty()
            && e.id.len() <= 32
            && e.id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !e.id.starts_with('-')
            && !e.id.ends_with('-');
        if !id_ok {
            return Err(format!(
                "{name}: id must be 1-32 of a-z, 0-9 and -, not starting or ending with -"
            ));
        }
        if out.iter().any(|u| u.id == e.id) {
            return Err(format!("{name}: listed twice"));
        }
        if e.label.trim().is_empty() {
            return Err(format!("{name}: label is empty"));
        }
        if e.client_id.trim().is_empty() {
            return Err(format!("{name}: client_id is empty"));
        }
        let issuer = match (e.kind, e.issuer.as_deref()) {
            (UpstreamKind::Github, None) => GITHUB_ISSUER.to_string(),
            (UpstreamKind::Github, Some(_)) => {
                return Err(format!("{name}: kind = \"github\" takes no issuer"));
            }
            (UpstreamKind::Oidc, None) => {
                return Err(format!("{name}: kind = \"oidc\" needs an issuer"));
            }
            (UpstreamKind::Oidc, Some(i)) => {
                if !issuer_allowed(i, test_mode) {
                    return Err(format!(
                        "{name}: issuer must be an https address (http only for loopback or .test, in test mode)"
                    ));
                }
                i.to_string()
            }
        };
        // One entry per issuer: links are keyed by it (§4), so two entries would share accounts.
        if out.iter().any(|u| u.issuer == issuer) {
            return Err(format!("{name}: issuer is already another entry's"));
        }
        let secret = std::fs::read_to_string(&e.client_secret_file)
            .map_err(|err| format!("{name}: client_secret_file unreadable: {}", err.kind()))?;
        let secret = secret.trim().to_string();
        if secret.is_empty() {
            return Err(format!("{name}: client_secret_file is empty"));
        }
        let scopes = e.scopes.clone().unwrap_or_else(|| match e.kind {
            UpstreamKind::Oidc => "openid".into(),
            UpstreamKind::Github => String::new(),
        });
        if e.kind == UpstreamKind::Oidc && !scopes.split_whitespace().any(|s| s == "openid") {
            return Err(format!("{name}: scopes must include openid"));
        }
        out.push(Upstream {
            id: e.id.clone(),
            label: e.label.trim().to_string(),
            kind: e.kind,
            issuer,
            client_id: e.client_id.trim().to_string(),
            client_secret: secret,
            scopes,
        });
    }
    Ok(out)
}

/// `https` with a host, no query or fragment; in test mode also `http` to a loopback address
/// or a `.test` name.
fn issuer_allowed(issuer: &str, test_mode: bool) -> bool {
    let Ok(u) = url::Url::parse(issuer) else {
        return false;
    };
    if u.query().is_some() || u.fragment().is_some() || !u.username().is_empty() {
        return false;
    }
    let Some(host) = u.host() else {
        return false;
    };
    let local = match host {
        url::Host::Ipv4(a) => a.is_loopback(),
        url::Host::Ipv6(a) => a.is_loopback(),
        url::Host::Domain(d) => d == "localhost" || d.ends_with(".test"),
    };
    match u.scheme() {
        "https" => true,
        "http" => test_mode && local,
        _ => false,
    }
}

/// The key a link is stored under (§4): a hash under the instance's label key, so the database
/// alone doesn't say which upstream account is whose. The issuer, not the config id, goes in,
/// so renaming an entry keeps its links. An issuer is a URL and has no NUL byte, so the
/// separator makes `(issuer, subject)` unambiguous.
pub fn subject_key(label_key: &[u8; 32], issuer: &str, subject: &str) -> String {
    let mut h = Sha256::new();
    h.update(label_key);
    h.update(b"n3xu5 upstream v1");
    h.update([0]);
    h.update(issuer.as_bytes());
    h.update([0]);
    h.update(subject.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_key_is_stable_and_separates_issuers_and_keys() {
        let k = [7u8; 32];
        let a = subject_key(&k, "https://gitlab.com", "42");
        assert_eq!(a, subject_key(&k, "https://gitlab.com", "42"));
        assert_eq!(a.len(), 64);
        assert_ne!(a, subject_key(&k, "https://accounts.google.com", "42"));
        assert_ne!(a, subject_key(&k, "https://gitlab.com", "43"));
        assert_ne!(a, subject_key(&[8u8; 32], "https://gitlab.com", "42"));
        // The separator: moving a character across the boundary changes the key.
        assert_ne!(
            subject_key(&k, "https://a.example", "b"),
            subject_key(&k, "https://a.exampleb", "")
        );
    }

    #[test]
    fn issuers() {
        assert!(issuer_allowed("https://gitlab.com", false));
        assert!(issuer_allowed("https://sso.other.example/", false));
        assert!(!issuer_allowed("http://gitlab.com", false));
        assert!(!issuer_allowed("http://127.0.0.1:9000", false));
        assert!(issuer_allowed("http://127.0.0.1:9000", true));
        assert!(issuer_allowed("http://[::1]:9000", true));
        assert!(issuer_allowed("http://idp.test", true));
        assert!(!issuer_allowed("http://gitlab.com", true));
        assert!(!issuer_allowed("https://gitlab.com/?x=1", false));
        assert!(!issuer_allowed("https://u@gitlab.com", false));
        assert!(!issuer_allowed("ftp://gitlab.com", true));
        assert!(!issuer_allowed("gitlab.com", false));
    }
}
