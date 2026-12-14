//! What other systems call: the SSO ticket API for relying parties (Forsyth Zines, SAVUG),
//! the OpenID Connect provider, and Matrix client discovery.
//!
//! **Tenant note for the port:** the reference builds `issuer` from the request origin, but
//! falls back to a hardcoded `{handle}@n3xu5.art` for the `email` claim. In `n3xu5d` both come
//! from the tenant (constraint 1 in `tasks/00-RESTACK.md`).

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SsoVerifyRequest {
    #[serde(default)]
    pub rp: Option<String>,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    pub ticket: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SsoVerified {
    pub ok: bool,
    pub handle: String,
    pub role: String,
    pub scope: Option<String>,
}

/// `/.well-known/openid-configuration`. 503 [`crate::wire::OAuthError`] when no signing key is configured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: String,
    pub jwks_uri: String,
    pub response_types_supported: Vec<String>,
    pub grant_types_supported: Vec<String>,
    pub subject_types_supported: Vec<String>,
    pub id_token_signing_alg_values_supported: Vec<String>,
    pub scopes_supported: Vec<String>,
    pub token_endpoint_auth_methods_supported: Vec<String>,
    pub code_challenge_methods_supported: Vec<String>,
    pub claims_supported: Vec<String>,
}

/// A public signing key (P-256, ES256). Never carries the private part `d`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jwk {
    pub kty: String,
    pub crv: String,
    pub x: String,
    pub y: String,
    pub kid: String,
    pub alg: String,
    #[serde(rename = "use")]
    pub use_: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jwks {
    pub keys: Vec<Jwk>,
}

/// `POST /oidc/token`, **form-encoded only**. The client authenticates either here
/// (`client_secret_post`) or with HTTP Basic (`client_secret_basic`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TokenRequest {
    /// Only `authorization_code`.
    #[serde(default)]
    pub grant_type: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
    /// Required unless the client is `pkce_optional`; `^[A-Za-z0-9._~-]{43,128}$`.
    #[serde(default)]
    pub code_verifier: Option<String>,
}

/// Served with `Cache-Control: no-store`. No refresh tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    /// `Bearer`.
    pub token_type: String,
    pub expires_in: i64,
    pub id_token: String,
    pub scope: String,
    /// Only for a client registered for refresh tokens (`n3x oidc client add --refresh`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
}

/// ID-token / userinfo claims. Which ones appear depends on the granted scopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    /// The numeric user id as a string, never the handle (handles can be renamed).
    pub sub: String,
    /// `profile` scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n3xu5_role: Option<String>,
    /// `email` scope. Unverified (`false`) means a derived address with no mailbox yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_verified: Option<bool>,
    /// `groups` scope: the role, then every granted scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Homeserver {
    pub base_url: String,
}

/// `/.well-known/matrix/client`; 404 until a homeserver is configured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatrixClient {
    #[serde(rename = "m.homeserver")]
    pub homeserver: Homeserver,
}

endpoint!(
    /// A relying party redeems a one-time ticket for the signed-in user's identity.
    SsoVerify: Post "/sso/verify", SsoVerifyRequest => SsoVerified
);
endpoint!(OidcDiscovery: Get "/.well-known/openid-configuration", () => Discovery);
endpoint!(
    /// Served with `Cache-Control: public, max-age=300`.
    OidcJwks: Get "/oidc/jwks.json", () => Jwks
);
endpoint!(
    /// Rate-limited (`RL_AUTH`). Codes are single-use, even when redemption fails.
    OidcToken: Post "/oidc/token", TokenRequest => TokenResponse
);
endpoint!(
    /// `Authorization: Bearer <access_token>`; 401 + `WWW-Authenticate` otherwise.
    OidcUserinfo: Get "/oidc/userinfo", () => Claims
);
endpoint!(MatrixClientDiscovery: Get "/.well-known/matrix/client", () => MatrixClient);
