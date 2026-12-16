//! The password split at the IdP (`docs/design/PASSWORD-SPLIT.md`), on with `password_split`.
//!
//! With JavaScript, `assets/split.mjs` posts `n3xu5-auth-v1:<hex>` in the password's place, and
//! that's what `pass_hash` hashes. Without it the password arrives as typed, and the server
//! derives the same value and forgets the password, so both kinds of client reach one account.
//! An account made before the split has `auth_v = 0`, and moves at its next sign-in, until
//! `password_v0_until`. After that its password no longer opens it and `/login/salt` answers
//! for it as for a handle nobody has, so the answer can't single out an old, unused account
//! (audit 2026-11-11 §7.5; Nova chose this 11-18). Recovery sets a new password the split way.

use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use n3xu5_auth::credential::{Credential, PasswordCredential};
use n3xu5_client::{AUTH_PREFIX, split_password};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::ClientIp;
use crate::error::AppError;
use crate::idp::{IdpHost, origin_ok};
use crate::state::AppState;

const SALT_LEN: usize = 16;

/// The `pass_hash` of an account with no password (`UPSTREAM-SIGNIN.md` §4): no stored format,
/// so no password verifies against it.
pub const NO_PASSWORD: &str = "!";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/login/salt", post(salt))
        .route("/idp/split.mjs", get(script))
        .route("/idp/argon2id.min.mjs", get(argon2))
}

/// The browser half, compiled into the binary like `passkey.mjs`.
async fn script() -> Response {
    (
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../assets/split.mjs"),
    )
        .into_response()
}

async fn argon2() -> Response {
    (
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_bytes!("../../../static/vendor/argon2id.min.mjs").as_slice(),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaltAsk {
    handle: String,
}

/// A member's salt, or a stable made-up one, so this doesn't show who exists. `404` while the
/// split is off, which tells the page to post the password as it always has.
async fn salt(
    _: IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Json(ask): Json<SaltAsk>,
) -> Result<Response, AppError> {
    if !is_on(&state) {
        return Err(AppError::not_found());
    }
    if !origin_ok(&headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    // A cheap but open oracle: share the login budget (audit 2026-11-11, §7.5).
    if !state
        .limiters()
        .await
        .allow(crate::ratelimit::Bucket::Auth, &ip)
    {
        return Err(AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down"));
    }
    let db = state.db().await;
    let row: Option<(Option<String>, i64)> =
        sqlx::query_as("SELECT auth_salt, auth_v FROM users WHERE handle = ? AND disabled = 0")
            .bind(&ask.handle)
            .fetch_optional(&db)
            .await?;
    // An account with no password (`auth_v = 1`, no salt: made through a provider, RS-127)
    // answers as a handle nobody has, as a closed old account does.
    let (salt, v) = match row {
        Some((Some(s), 1)) => (s, 1),
        Some((_, 0)) if !v0_closed(&state) => (String::new(), 0),
        _ => (fake_salt(&state, &ask.handle), 1),
    };
    Ok(Json(serde_json::json!({ "salt": salt, "v": v })).into_response())
}

fn fake_salt(state: &AppState, handle: &str) -> String {
    let mut h = Sha256::new();
    h.update(state.0.seal.label_key());
    h.update(handle.as_bytes());
    STANDARD.encode(&h.finalize()[..SALT_LEN])
}

pub fn is_on(state: &AppState) -> bool {
    state.0.config.password_split
}

/// Past `password_v0_until`, with the split on: an old account's password no longer opens it.
pub fn v0_closed(state: &AppState) -> bool {
    is_on(state) && crate::util::now_secs() >= state.0.config.password_v0_until
}

fn is_derived(s: &str) -> bool {
    s.strip_prefix(AUTH_PREFIX)
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// What `pass_hash` hashes for an account on the split.
fn secret(typed: &str, salt: &str) -> Option<String> {
    if is_derived(typed) {
        return Some(typed.to_string());
    }
    split_password(typed, salt).ok().map(|s| s.auth)
}

/// Does what was typed, or derived, match this account? A wrong kind of value simply fails, and
/// so does an old account's password once [`v0_closed`] (after the same work, so it takes as long).
pub fn verify(state: &AppState, typed: &str, pass_hash: &str, salt: Option<&str>, v: i64) -> bool {
    let cred = PasswordCredential;
    match (v, salt) {
        (1, Some(salt)) => secret(typed, salt).is_some_and(|s| cred.verify(&s, pass_hash)),
        _ => {
            // The hash runs first, always, so a derived value costs what it costs for nobody
            // (`verify_nobody`): otherwise timing would single out an old account.
            let matches = cred.verify(typed, pass_hash) && !is_derived(typed);
            matches && !v0_closed(state)
        }
    }
}

/// Spend what a real sign-in would, so response time doesn't show which handles exist.
pub fn verify_nobody(state: &AppState, typed: &str, dummy_hash: &str) {
    let cred = PasswordCredential;
    if is_on(state) && !is_derived(typed) {
        let _ = split_password(typed, &STANDARD.encode([0u8; SALT_LEN]));
    }
    let _ = cred.verify(typed, dummy_hash);
}

/// What to store for a new password.
pub struct Enrolled {
    pub pass_hash: String,
    pub salt: Option<String>,
    pub v: i64,
}

/// `posted_salt` comes with a derived value. A password as typed gets a new salt here.
pub fn enroll(state: &AppState, typed: &str, posted_salt: &str) -> Option<Enrolled> {
    let cred = PasswordCredential;
    if !is_on(state) {
        return Some(Enrolled {
            pass_hash: cred.enroll(typed),
            salt: None,
            v: 0,
        });
    }
    let salt = if is_derived(typed) {
        let good = STANDARD
            .decode(posted_salt)
            .is_ok_and(|s| s.len() == SALT_LEN);
        good.then(|| posted_salt.to_string())?
    } else {
        let mut bytes = [0u8; SALT_LEN];
        getrandom::getrandom(&mut bytes).ok()?;
        STANDARD.encode(bytes)
    };
    let secret = secret(typed, &salt)?;
    Some(Enrolled {
        pass_hash: cred.enroll(&secret),
        salt: Some(salt),
        v: 1,
    })
}
