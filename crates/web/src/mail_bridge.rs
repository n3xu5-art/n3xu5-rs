//! The hybrid mail bridge (RS-41): `POST /internal/mail` on a co-op tenant. During the hybrid
//! phase, Cloudflare Email Routing still hands inbound mail to the reference's `email-gate`,
//! which encrypts it to the recipient's keys. With the dual-write in
//! `deploy/email-gate-bridge.patch`, it then POSTs the result here as well as storing it in R2
//! and D1. Nothing here ever sees plaintext: the body is the binary OpenPGP message
//! `email-gate` put in R2, and `enc_meta` the armored one it put in `mail_objects`.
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

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use n3xu5_store::{Key, Namespace};
use serde::Deserialize;

use crate::Tenant;
use crate::config::TenantKind;
use crate::error::AppError;
use crate::state::AppState;

pub const PATH: &str = "/internal/mail";
/// Cloudflare Email Routing's own message limit is 25 MiB; base64 and JSON add a third.
const MAX_BODY: usize = 40 * 1024 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new().route(PATH, post(receive))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    user_id: i64,
    key: String,
    enc_meta: String,
    body: String,
}

fn json(status: StatusCode, body: &'static str) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn header_str<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

async fn receive(State(state): State<AppState>, req: Request) -> Result<Response, AppError> {
    let coop = req
        .extensions()
        .get::<Tenant>()
        .is_some_and(|t| t.kind == TenantKind::Coop);
    let Some((key, max_skew, nonces)) = state.0.mail_bridge.as_ref().filter(|_| coop) else {
        return Err(AppError::not_found());
    };
    let (parts, body) = req.into_parts();
    let Ok(body) = axum::body::to_bytes(body, MAX_BODY).await else {
        return Err(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too large"));
    };
    let unauthorized = || Err(AppError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    let h = &parts.headers;
    let (Some(ts), Some(nonce), Some(sig)) = (
        header_str(h, "x-n3xu5-timestamp").and_then(|t| t.parse::<i64>().ok()),
        header_str(h, "x-n3xu5-nonce"),
        header_str(h, "x-n3xu5-signature")
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .and_then(|v| <[u8; 64]>::try_from(v).ok()),
    ) else {
        return unauthorized();
    };
    let signed = n3xu5_auth::signed::SignedRequest {
        method: "POST",
        path: PATH,
        timestamp: ts,
        nonce,
        body: &body,
    };
    let now = crate::idp::now_secs() as i64;
    if let Err(e) = n3xu5_auth::signed::verify(key, &signed, &sig, now, *max_skew, nonces) {
        tracing::warn!(error = %e, "mail bridge: refused");
        return unauthorized();
    }
    store(&state, &body).await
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
        return Ok(json(StatusCode::OK, "{\"ok\":true,\"duplicate\":true}"));
    }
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
    sqlx::query("INSERT INTO mail_objects (user_id, r2_key, enc_meta, size) VALUES (?, ?, ?, ?)")
        .bind(d.user_id)
        .bind(&d.key)
        .bind(meta)
        .bind(size)
        .execute(&db)
        .await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}"))
}
