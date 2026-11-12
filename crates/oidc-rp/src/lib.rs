//! "Sign in with n3xu5" for a Rust site: the OpenID Connect authorization code flow with PKCE,
//! as `docs/SSO.md` describes it. The Rust twin of `clients/web/oidc-rp.mjs` (RUST-ALL.md S1):
//! the same checks, the same refusal codes, the same order.
//!
//! This part does no IO, so `n3xu5d` (which redeems codes in-process) uses it too. A site that
//! runs on its own turns on the `http` feature for discovery, the token exchange and the key set
//! ([`http::Rp`]).
//!
//! It keeps no session for you. [`Pending::new`] makes what to remember until the member returns
//! (keep it where only this browser can send it back: a signed, HttpOnly cookie or a server-side
//! row keyed by `state`), and [`verify_id_token`] hands back the verified claims. Key your session
//! on `claims["sub"]`, never on the handle.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64U;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

#[cfg(feature = "http")]
pub mod http;

/// How far a token's `exp` and `iat` may be off our clock when the provider is another machine.
pub const SKEW_SECS: i64 = 60;

/// Why a sign-in was refused. The names are `oidc-rp.mjs`'s `OidcError.code`s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// The member or the provider said no.
    Denied,
    StateMismatch,
    IssuerMismatch,
    TokenExchangeFailed,
    BadToken,
    IdpUnreachable,
    BadDiscovery,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Code::Denied => "denied",
            Code::StateMismatch => "state_mismatch",
            Code::IssuerMismatch => "issuer_mismatch",
            Code::TokenExchangeFailed => "token_exchange_failed",
            Code::BadToken => "bad_token",
            Code::IdpUnreachable => "idp_unreachable",
            Code::BadDiscovery => "bad_discovery",
        }
    }
}

/// Every refusal. `code` is stable; `detail` is for logs, never for the member.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}: {detail}", code.as_str())]
pub struct Error {
    pub code: Code,
    pub detail: String,
}

pub type Result<T> = std::result::Result<T, Error>;

fn refuse<T>(code: Code, detail: impl Into<String>) -> Result<T> {
    Err(Error {
        code,
        detail: detail.into(),
    })
}

/// Compares without stopping at the first difference (`oidc-rp.mjs`'s `same`). Server crates use
/// `n3xu5_auth::ct_eq`; this one is separate so a site needn't depend on password hashing.
pub fn same(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq as _;
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

fn random(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).expect("the OS random number generator is required");
    B64U.encode(buf)
}

/// What to remember between sending the member to the provider and their return.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub state: String,
    pub nonce: String,
    pub verifier: String,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pending { .. }")
    }
}

impl Pending {
    /// Fresh random values: 128-bit `state` and `nonce`, a 256-bit PKCE verifier.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            state: random(16),
            nonce: random(16),
            verifier: random(32),
        }
    }

    /// The PKCE `S256` challenge for this verifier.
    pub fn challenge(&self) -> String {
        B64U.encode(Sha256::digest(self.verifier.as_bytes()))
    }
}

/// The provider's discovery document, the parts a relying party uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
}

impl Discovery {
    /// Read and check a discovery document: it must name the issuer we asked for, and its
    /// endpoints must be https.
    pub fn from_json(doc: &Value, issuer: &str) -> Result<Self> {
        if doc["issuer"].as_str() != Some(issuer) {
            return refuse(
                Code::BadDiscovery,
                format!("issuer is {}, wanted {issuer}", doc["issuer"]),
            );
        }
        let endpoint = |k: &str| match doc[k].as_str() {
            Some(s) if s.starts_with("https://") => Ok(s.to_string()),
            _ => refuse(Code::BadDiscovery, format!("{k} missing or not https")),
        };
        Ok(Self {
            issuer: issuer.to_string(),
            authorization_endpoint: endpoint("authorization_endpoint")?,
            token_endpoint: endpoint("token_endpoint")?,
            jwks_uri: endpoint("jwks_uri")?,
        })
    }

    /// Where to send the member. `extra` adds authorize parameters such as `("prompt", "login")`;
    /// it can't replace the ones the flow depends on.
    pub fn authorize_url(
        &self,
        client_id: &str,
        redirect_uri: &str,
        scope: &str,
        extra: &[(&str, &str)],
        pending: &Pending,
    ) -> String {
        const FIXED: [&str; 8] = [
            "response_type",
            "client_id",
            "redirect_uri",
            "scope",
            "state",
            "nonce",
            "code_challenge",
            "code_challenge_method",
        ];
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in extra.iter().filter(|(k, _)| !FIXED.contains(k)) {
            q.append_pair(k, v);
        }
        q.append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", scope)
            .append_pair("state", &pending.state)
            .append_pair("nonce", &pending.nonce)
            .append_pair("code_challenge", &pending.challenge())
            .append_pair("code_challenge_method", "S256");
        format!("{}?{}", self.authorization_endpoint, q.finish())
    }
}

/// The callback's query, checked against what was pending, in `oidc-rp.mjs`'s order. Returns the
/// authorization code to redeem. `params` are the decoded query pairs; the first of each name
/// counts.
pub fn check_callback(
    params: &[(String, String)],
    pending: &Pending,
    issuer: &str,
) -> Result<String> {
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if pending.state.is_empty() || pending.nonce.is_empty() || pending.verifier.is_empty() {
        return refuse(Code::StateMismatch, "nothing pending");
    }
    if !same(get("state").unwrap_or(""), &pending.state) {
        return refuse(Code::StateMismatch, "state");
    }
    if let Some(e) = get("error").filter(|e| !e.is_empty()) {
        return refuse(Code::Denied, e);
    }
    // RFC 9207: the provider names itself on the way back. If it does, it must be the one we asked.
    if let Some(iss) = get("iss").filter(|iss| *iss != issuer) {
        return refuse(Code::IssuerMismatch, iss);
    }
    match get("code").filter(|c| !c.is_empty()) {
        Some(code) => Ok(code.to_string()),
        None => refuse(Code::Denied, "no code"),
    }
}

/// A P-256 signing key from the provider's key set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub kid: Option<String>,
    pub x: String,
    pub y: String,
}

/// The usable keys in a JWKS document: EC P-256 only. Anything else is skipped, not an error.
pub fn keys_from_json(jwks: &Value) -> Vec<Key> {
    jwks["keys"]
        .as_array()
        .map(|keys| {
            keys.iter()
                .filter(|k| k["kty"] == "EC" && k["crv"] == "P-256")
                .filter_map(|k| {
                    Some(Key {
                        kid: k["kid"].as_str().map(str::to_string),
                        x: k["x"].as_str()?.to_string(),
                        y: k["y"].as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The keys of a key set we hold as types (n3xu5d's own).
pub fn keys_from_jwks(jwks: &n3xu5_api::federation::Jwks) -> Vec<Key> {
    jwks.keys
        .iter()
        .filter(|k| k.kty == "EC" && k.crv == "P-256")
        .map(|k| Key {
            kid: Some(k.kid.clone()),
            x: k.x.clone(),
            y: k.y.clone(),
        })
        .collect()
}

fn unb64u(s: &str) -> Result<Vec<u8>> {
    B64U.decode(s)
        .or_else(|_| refuse(Code::BadToken, "not base64url"))
}

/// The token header's `kid`, if it names one. `None` also when the token can't be read: the
/// check in [`verify_id_token`] reports that properly.
pub fn token_kid(token: &str) -> Option<String> {
    let header = token.split('.').next()?;
    let header: Value = serde_json::from_slice(&B64U.decode(header).ok()?).ok()?;
    header["kid"]
        .as_str()
        .filter(|k| !k.is_empty())
        .map(str::to_string)
}

/// Whether `keys` has one this token could be signed with (a rotation may need a fresh set).
pub fn has_key(keys: &[Key], kid: Option<&str>) -> bool {
    keys.iter()
        .any(|k| kid.is_none() || k.kid.as_deref() == kid)
}

/// What the ID token must say.
#[derive(Debug, Clone, Copy)]
pub struct Expect<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    /// The nonce sent with the authorize request. `None` only where the nonce was checked by
    /// someone else (n3xu5d's native sign-in: the app checks its own).
    pub nonce: Option<&'a str>,
    /// Seconds since the Unix epoch.
    pub now: i64,
    /// How far `exp` and `iat` may be off `now`: [`SKEW_SECS`] for a provider on another machine,
    /// `0` when the verifier shares the provider's clock (n3xu5d checking its own tokens).
    pub skew_secs: i64,
}

/// The claims of a verified ID token.
pub type Claims = serde_json::Map<String, Value>;

/// Verify an ID token: ES256 only (never `none`, never a symmetric algorithm), signed by a key
/// in `keys`, then `iss`, `aud`/`azp`, `exp`, `iat`, `nonce` and `sub`, as `oidc-rp.mjs` does.
pub fn verify_id_token(token: &str, keys: &[Key], expect: &Expect<'_>) -> Result<Claims> {
    let parts: Vec<&str> = token.split('.').collect();
    let [h, c, sig] = parts[..] else {
        return refuse(Code::BadToken, "not a JWT");
    };
    let header: Value = serde_json::from_slice(&unb64u(h)?)
        .or_else(|_| refuse(Code::BadToken, "unreadable JWT"))?;
    let claims: Value = serde_json::from_slice(&unb64u(c)?)
        .or_else(|_| refuse(Code::BadToken, "unreadable JWT"))?;
    if header["alg"] != "ES256" {
        return refuse(Code::BadToken, format!("alg {}", header["alg"]));
    }
    let kid = header["kid"].as_str().filter(|k| !k.is_empty());
    let Some(key) = keys
        .iter()
        .find(|k| kid.is_none() || k.kid.as_deref() == kid)
    else {
        return refuse(Code::BadToken, "no matching signing key");
    };
    if !signature_ok(key, &format!("{h}.{c}"), sig) {
        return refuse(Code::BadToken, "signature");
    }
    let Value::Object(claims) = claims else {
        return refuse(Code::BadToken, "claims aren't an object");
    };
    if claims.get("iss").and_then(Value::as_str) != Some(expect.issuer) {
        return refuse(Code::BadToken, "iss");
    }
    let aud: Vec<&Value> = match claims.get("aud") {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(v) => vec![v],
        None => vec![],
    };
    if !aud.iter().any(|a| a.as_str() == Some(expect.client_id)) {
        return refuse(Code::BadToken, "aud");
    }
    if aud.len() > 1 && claims.get("azp").and_then(Value::as_str) != Some(expect.client_id) {
        return refuse(Code::BadToken, "azp");
    }
    #[allow(clippy::cast_precision_loss)]
    let (now, skew) = (expect.now as f64, expect.skew_secs as f64);
    match claims.get("exp").and_then(Value::as_f64) {
        Some(exp) if exp + skew >= now => {}
        _ => return refuse(Code::BadToken, "expired"),
    }
    if claims
        .get("iat")
        .and_then(Value::as_f64)
        .is_some_and(|iat| iat - skew > now)
    {
        return refuse(Code::BadToken, "issued in the future");
    }
    if let Some(nonce) = expect.nonce {
        let got = claims.get("nonce").and_then(Value::as_str).unwrap_or("");
        if !same(got, nonce) {
            return refuse(Code::BadToken, "nonce");
        }
    }
    if !claims
        .get("sub")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
    {
        return refuse(Code::BadToken, "sub");
    }
    Ok(claims)
}

fn signature_ok(key: &Key, signed: &str, sig: &str) -> bool {
    let (Ok(x), Ok(y), Ok(sig)) = (B64U.decode(&key.x), B64U.decode(&key.y), B64U.decode(sig))
    else {
        return false;
    };
    let (Ok(x), Ok(y)) = (<[u8; 32]>::try_from(x), <[u8; 32]>::try_from(y)) else {
        return false;
    };
    let point = p256::EncodedPoint::from_affine_coordinates(&x.into(), &y.into(), false);
    let (Ok(vk), Ok(sig)) = (
        VerifyingKey::from_encoded_point(&point),
        Signature::from_slice(&sig),
    ) else {
        return false;
    };
    vk.verify(signed.as_bytes(), &sig).is_ok()
}

#[cfg(test)]
mod tests;
