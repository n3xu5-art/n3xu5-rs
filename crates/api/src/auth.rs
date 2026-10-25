//! Accounts and sessions: register, password login, PGP 2FA, whoami, logout.

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;
use crate::rows::Grant;
use crate::wire::{Ack, Empty};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RegisterRequest {
    #[serde(default)]
    pub invite: Option<String>,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    /// Required when the invite is for crew.
    #[serde(default)]
    pub pgp_pubkey: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registered {
    pub ok: bool,
    pub handle: String,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

/// Password accepted. `stage` says whether a PGP challenge is still owed (crew/admin).
/// Both variants also set the `n3xu5_session` cookie (`Full`) or return a stage token (`Pgp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "lowercase")]
pub enum LoginResponse {
    Full {
        ok: bool,
        role: String,
        token: String,
    },
    Pgp {
        ok: bool,
        token: String,
        /// ASCII-armored PGP message holding the nonce; decrypt it client-side.
        challenge: String,
        hint: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VerifyRequest {
    /// The decrypted challenge nonce.
    #[serde(default)]
    pub nonce: Option<String>,
}

/// A full session was issued (also set as the `n3xu5_session` cookie). `stage` is always `"full"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionGranted {
    pub ok: bool,
    pub stage: String,
    pub role: String,
    pub token: String,
}

/// `GET /auth/session`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Whoami {
    pub handle: String,
    pub role: String,
    pub pgp_fpr: Option<String>,
    pub pgp_pubkey: Option<String>,
    pub udk_created_at: Option<i64>,
    pub has_data_key: bool,
    pub grants: Vec<Grant>,
}

endpoint!(Register: Post "/auth/register", RegisterRequest => Registered);
endpoint!(
    /// Rate-limited (`RL_AUTH`).
    Login: Post "/auth/login", LoginRequest => LoginResponse
);
endpoint!(
    /// Needs the PGP-stage token from [`Login`]. Rate-limited (`RL_AUTH`).
    Verify: Post "/auth/verify", VerifyRequest => SessionGranted
);
endpoint!(Session: Get "/auth/session", () => Whoami);
endpoint!(Logout: Post "/auth/logout", Empty => Ack);
