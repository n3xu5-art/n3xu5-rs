//! The hybrid mail bridge (RS-41): `POST /internal/mail` on a co-op tenant. During the hybrid
//! phase, Cloudflare Email Routing still hands inbound mail to the reference's `email-gate`,
//! which encrypts it to the recipient's keys. With `deploy/email-gate-bridge.patch` it asks
//! `/internal/mail/rcpt` who an address belongs to, encrypts, and POSTs the result here. Nothing
//! here ever sees plaintext: the body is a binary OpenPGP message and `enc_meta` an armored one.
//!
//! **Addresses:** a row in `crew_emails`, or `<handle>@<email domain>` for any member (the IdP
//! tenant's `email_domain`). The handle needs no row, so a rename moves the address with it and
//! members get mail without getting a sending identity.
//!
//! **Signed:** `X-N3xu5-Timestamp`, `X-N3xu5-Nonce` and `X-N3xu5-Signature` (base64 ed25519)
//! over `n3xu5_auth::signed`'s canonical message (method, path, time, nonce, body hash), with
//! the key in `[mail_bridge]`. A bad signature, a timestamp outside `max_skew` and a replayed
//! nonce all get the same `401`. The nonce cache lives in memory, so a restart forgets it; a
//! replay after a restart still can't add a copy, because a storage key that's already present
//! is answered as a duplicate.
//!
//! **Body** (JSON): `{"user_id": 5, "key": "5/<uuid v4>", "enc_meta": "-----BEGIN PGP
//! MESSAGE-----…", "body": "<base64 of the binary message>"}`. Stored under the same key in
//! the `mail` namespace, with the same `mail_objects` row `email-gate` writes.

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use n3xu5_store::{Key, Namespace};
use serde::Deserialize;

use crate::Tenant;
use crate::config::TenantKind;
use crate::error::AppError;
use crate::state::AppState;
use crate::util::json;

pub const PATH: &str = "/internal/mail";
pub const RCPT_PATH: &str = "/internal/mail/rcpt";
/// Mail to a role address (`crate::role_mail`).
pub const ROLE_PATH: &str = "/internal/mail/role";
// One bridged letter is bounded by `limits.mail.bridge_max_body_bytes`: by default 40 MiB,
// since Cloudflare Email Routing's own message limit is 25 MiB and base64 and JSON add a third.

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PATH, post(receive))
        .route(RCPT_PATH, post(rcpt))
        .route(ROLE_PATH, post(crate::role_mail::receive))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    user_id: i64,
    key: String,
    enc_meta: String,
    body: String,
    /// For an attachment: its message's key. The message must already be here.
    #[serde(default)]
    parent: Option<String>,
}

fn header_str<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

async fn receive(State(state): State<AppState>, req: Request) -> Result<Response, AppError> {
    let body = signed_body(&state, req, PATH).await?;
    store(&state, &body).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lookup {
    address: String,
}

/// `(user id, PGP key, browser data key, forward address)`.
pub(crate) type Recipient = (i64, Option<String>, Option<String>, Option<String>);

/// Members' own addresses are on this domain, the IdP tenant's `email_domain`, once mail reaches
/// n3xu5d. Without the bridge only `crew_emails` holds addresses, as in the reference.
pub(crate) fn email_domain(state: &AppState) -> Option<&str> {
    let config = &state.0.config;
    config.mail_bridge.as_ref()?;
    config
        .tenants
        .iter()
        .find_map(|t| t.email_domain.as_deref())
}

/// An address's owner: a `crew_emails` row, else a member's `<handle>@<email domain>`.
pub(crate) async fn resolve(
    state: &AppState,
    db: &sqlx::SqlitePool,
    address: &str,
) -> Result<Option<Recipient>, AppError> {
    let row: Option<Recipient> = sqlx::query_as(
        "SELECT u.id, u.pgp_pubkey, u.data_pubkey, ce.forward_to
           FROM crew_emails ce JOIN users u ON u.id = ce.user_id
          WHERE ce.address = ? COLLATE NOCASE AND u.disabled = 0",
    )
    .bind(address)
    .fetch_optional(db)
    .await?;
    if row.is_some() {
        return Ok(row);
    }
    let Some((handle, domain)) = address.rsplit_once('@') else {
        return Ok(None);
    };
    if !email_domain(state).is_some_and(|d| d.eq_ignore_ascii_case(domain)) {
        return Ok(None);
    }
    Ok(sqlx::query_as(
        "SELECT id, pgp_pubkey, data_pubkey, NULL FROM users
          WHERE handle = ? COLLATE NOCASE AND disabled = 0 AND unfinished = 0",
    )
    .bind(handle)
    .fetch_optional(db)
    .await?)
}

/// Who an address belongs to, and the public keys to encrypt to. `404` for anyone else.
async fn rcpt(State(state): State<AppState>, req: Request) -> Result<Response, AppError> {
    let body = signed_body(&state, req, RCPT_PATH).await?;
    let Ok(l) = serde_json::from_slice::<Lookup>(&body) else {
        return Err(AppError::new(StatusCode::BAD_REQUEST, "body: {address}"));
    };
    // A role address (`crate::role_mail`) belongs to the co-op, not a member: email-gate sends
    // its text to `/internal/mail/role` instead of encrypting it to anyone.
    let role = crate::role_mail::role_address(&state, &l.address);
    let is_role = |r: String| Ok(Json(serde_json::json!({ "role": r })).into_response());
    if let Some(r) = role
        .clone()
        .filter(|r| crate::role_mail::is_named(&state, r))
    {
        return is_role(r);
    }
    let db = state.db().await;
    let Some((user_id, pgp_pubkey, data_pubkey, forward_to)) =
        resolve(&state, &db, l.address.trim()).await?
    else {
        if let Some(r) = role
            && !crate::role_mail::was_a_member(&db, &r).await?
        {
            return is_role(r);
        }
        return Ok(json(
            StatusCode::NOT_FOUND,
            "{\"error\":\"no such address\"}".to_string(),
        ));
    };
    Ok(Json(serde_json::json!({
        "user_id": user_id,
        "pgp_pubkey": pgp_pubkey,
        "data_pubkey": data_pubkey,
        "forward_to": forward_to,
    }))
    .into_response())
}

/// The request's body, once its signature, time and nonce check out.
pub(crate) async fn signed_body(
    state: &AppState,
    req: Request,
    path: &str,
) -> Result<Bytes, AppError> {
    let coop = req
        .extensions()
        .get::<Tenant>()
        .is_some_and(|t| t.kind == TenantKind::Coop);
    let Some((key, max_skew, nonces)) = state.0.mail_bridge.as_ref().filter(|_| coop) else {
        return Err(AppError::not_found());
    };
    let (parts, body) = req.into_parts();
    let Ok(body) =
        axum::body::to_bytes(body, state.0.config.limits.mail.bridge_max_body_bytes).await
    else {
        return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too large"));
    };
    let unauthorized = || AppError::new(StatusCode::UNAUTHORIZED, "unauthorized");
    let h = &parts.headers;
    let (Some(ts), Some(nonce), Some(sig)) = (
        header_str(h, "x-n3xu5-timestamp").and_then(|t| t.parse::<i64>().ok()),
        header_str(h, "x-n3xu5-nonce"),
        header_str(h, "x-n3xu5-signature")
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .and_then(|v| <[u8; 64]>::try_from(v).ok()),
    ) else {
        return Err(unauthorized());
    };
    let signed = n3xu5_auth::signed::SignedRequest {
        method: "POST",
        path,
        timestamp: ts,
        nonce,
        body: &body,
    };
    let now = crate::idp::now_secs() as i64;
    if let Err(e) = n3xu5_auth::signed::verify(key, &signed, &sig, now, *max_skew, nonces) {
        tracing::warn!(error = %e, "mail bridge: refused");
        return Err(unauthorized());
    }
    Ok(body)
}

/// The signed delivery, checked and stored.
async fn store(state: &AppState, body: &Bytes) -> Result<Response, AppError> {
    let bad = |m: &'static str| Err(AppError::new(StatusCode::BAD_REQUEST, m));
    let Ok(d) = serde_json::from_slice::<Delivery>(body) else {
        return bad("body: {user_id, key, enc_meta, body}");
    };
    // `email-gate`'s own key shape: `${userId}/${crypto.randomUUID()}`.
    let uuid_ok = d
        .key
        .strip_prefix(&format!("{}/", d.user_id))
        .is_some_and(|suffix| {
            uuid::Uuid::parse_str(suffix)
                .is_ok_and(|u| u.get_version_num() == 4 && u.hyphenated().to_string() == suffix)
        });
    if !uuid_ok {
        return bad("key: <user_id>/<uuid v4>");
    }
    let meta = d.enc_meta.trim();
    if !meta.starts_with("-----BEGIN PGP MESSAGE-----") || meta.len() > 64 * 1024 {
        return bad("enc_meta: an armored PGP message");
    }
    let Ok(cipher) = base64::engine::general_purpose::STANDARD.decode(&d.body) else {
        return bad("body: base64");
    };
    // A binary OpenPGP message starts with a packet tag (bit 7 set): never plaintext here.
    if cipher.first().is_none_or(|b| b & 0x80 == 0) {
        return bad("body: a binary OpenPGP message");
    }
    let db = state.db().await;
    let user: Option<i64> = sqlx::query_scalar("SELECT 1 FROM users WHERE id = ?")
        .bind(d.user_id)
        .fetch_optional(&db)
        .await?;
    if user.is_none() {
        return Err(AppError::new(StatusCode::NOT_FOUND, "no such user"));
    }
    let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM mail_objects WHERE r2_key = ?")
        .bind(&d.key)
        .fetch_optional(&db)
        .await?;
    if existing.is_some() {
        return Ok(json(
            StatusCode::OK,
            "{\"ok\":true,\"duplicate\":true}".to_string(),
        ));
    }
    let parent_id: Option<i64> = match &d.parent {
        None => None,
        Some(p) => {
            let found = sqlx::query_scalar(
                "SELECT id FROM mail_objects WHERE r2_key = ? AND user_id = ? AND parent_id IS NULL",
            )
            .bind(p)
            .bind(d.user_id)
            .fetch_optional(&db)
            .await?;
            if found.is_none() {
                return bad("parent: no such message for this member");
            }
            found
        }
    };
    let k = Key::parse(&d.key).map_err(|e| AppError::Internal(format!("mail key: {e}")))?;
    let size = cipher.len() as i64;
    if let Some(full) = crate::disk::refuse(state, cipher.len() as u64) {
        return Ok(full);
    }
    state
        .store()
        .await
        .put(Namespace::Mail, &k, Bytes::from(cipher))
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))?;
    sqlx::query(
        "INSERT INTO mail_objects (user_id, r2_key, enc_meta, size, parent_id) VALUES (?, ?, ?, ?, ?)",
    )
        .bind(d.user_id)
        .bind(&d.key)
        .bind(meta)
        .bind(size)
        .bind(parent_id)
        .execute(&db)
        .await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".to_string()))
}
