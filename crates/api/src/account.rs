//! A member's own account: handle, password, PGP key rotation, the User Data Key, passphrase
//! ("keyless") unlock, and their pages.
//!
//! Every wrapped/armored blob here is opaque to the server: it stores and returns it, never
//! interprets it.

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;
use crate::rows::UserPage;
use crate::wire::{Ack, Reply};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChangeHandleRequest {
    /// Current password.
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub new_handle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandleChanged {
    pub ok: bool,
    pub handle: String,
    #[serde(rename = "oldHandle")]
    pub old_handle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChangePasswordRequest {
    #[serde(default)]
    pub current: Option<String>,
    /// 12+ chars.
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeyRotationRequest {
    /// Current password.
    #[serde(default)]
    pub current: Option<String>,
    /// ASCII-armored public key; needs an encryption subkey.
    #[serde(default)]
    pub new_pubkey: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRotationStarted {
    pub ok: bool,
    /// Armored PGP message to the *new* key; decrypt it to prove possession.
    pub challenge: String,
    pub fpr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeyRotationCommit {
    #[serde(default)]
    pub nonce: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRotated {
    pub ok: bool,
    pub fpr: String,
}

/// Argon2id parameters for the passphrase wrapper. Validated by the server: `alg` =
/// `argon2id`, `t` 2–10, `m` 19456–262144 KiB, `p` 1–4, `salt` base64 (≥16 bytes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kdf {
    pub alg: String,
    pub t: i64,
    pub m: i64,
    pub p: i64,
    pub salt: String,
}

/// `GET /api/account/keyless`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeylessState {
    pub kdf: Option<Kdf>,
    pub udk_pass_wrapped: Option<String>,
    pub data_pubkey: Option<String>,
    pub data_privkey_wrapped: Option<String>,
}

/// `POST /api/account/keyless`: one-time enrollment. The data key can't be replaced later (409).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeylessEnroll {
    #[serde(default)]
    pub kdf: Option<Kdf>,
    #[serde(default)]
    pub udk_pass_wrapped: Option<String>,
    /// Armored PGP public key with an encryption subkey.
    #[serde(default)]
    pub data_pubkey: Option<String>,
    #[serde(default)]
    pub data_privkey_wrapped: Option<String>,
}

/// `GET /api/account/udk`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UdkState {
    pub udk_wrapped: Option<String>,
    pub udk_created_at: Option<i64>,
    pub has_pgp: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UdkSet {
    #[serde(default)]
    pub udk_wrapped: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SavePageRequest {
    /// Empty or absent = the home page; else `^[a-z0-9_-]{1,32}$`.
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    /// n3xu5d only: `true` publishes, `false` unpublishes, absent keeps the page as it was. A
    /// new page starts unpublished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSaved {
    pub ok: bool,
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeletePageRequest {
    #[serde(default)]
    pub slug: Option<String>,
}

/// n3xu5d only: make a saved page public (`publish: true`) or only its owner's again.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PublishPageRequest {
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub publish: bool,
}

endpoint!(
    /// 200-with-error quirk: failures come back as `{error}` with HTTP 200.
    ChangeHandle: Post "/api/account/handle", ChangeHandleRequest => Reply<HandleChanged>
);
endpoint!(
    /// 200-with-error quirk.
    StartKeyRotation: Post "/api/account/key", KeyRotationRequest => Reply<KeyRotationStarted>
);
endpoint!(
    /// 200-with-error quirk.
    CommitKeyRotation: Post "/api/account/key/verify", KeyRotationCommit => Reply<KeyRotated>
);
endpoint!(GetKeyless: Get "/api/account/keyless", () => KeylessState);
endpoint!(SetKeyless: Post "/api/account/keyless", KeylessEnroll => Ack);
endpoint!(
    /// 200-with-error quirk.
    SavePage: Post "/api/account/page", SavePageRequest => Reply<PageSaved>
);
endpoint!(
    /// 200-with-error quirk.
    DeletePage: Post "/api/account/page/delete", DeletePageRequest => Reply<Ack>
);
endpoint!(
    /// 200-with-error quirk. n3xu5d only.
    PublishPage: Post "/api/account/page/publish", PublishPageRequest => Reply<Ack>
);
endpoint!(ListPages: Get "/api/account/pages", () => Vec<UserPage>);
endpoint!(
    /// 200-with-error quirk.
    ChangePassword: Post "/api/account/password", ChangePasswordRequest => Reply<Ack>
);
endpoint!(GetUdk: Get "/api/account/udk", () => UdkState);
endpoint!(SetUdk: Post "/api/account/udk", UdkSet => Ack);
