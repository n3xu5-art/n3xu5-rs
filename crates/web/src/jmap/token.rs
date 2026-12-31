//! The JMAP token (`docs/design/JMAP.md` §3): a short-lived OIDC access token whose only scope
//! is `jmap`, minted from a member's session for MailCraft's hosted page, and the check every
//! `/jmap/` handler makes.
//!
//! - **Mint:** `POST /api/jmap/token` on the co-op tenant. It needs a full-stage session (the
//!   cookie, as every co-op API) and an `Origin` that is this host. That's stricter than
//!   `idp::origin_ok`, which lets a request without one through: a browser `fetch` always sends
//!   it. The answer is `{"token", "expires_in"}`, never cached. A member can hold at most
//!   [`MAX_LIVE`] unexpired tokens, so a loop can't fill the table before `purge` empties it.
//! - **Store:** a row in `oidc_tokens` (`sha256(token)`, client [`CLIENT_ID`], scope [`SCOPE`],
//!   [`TTL`] seconds). The token itself is never stored or logged.
//! - **Verify:** [`verify`] reads only `Authorization: Bearer`, never a cookie, and accepts only
//!   an unexpired row whose scope list holds `jmap`, for a member who isn't disabled. A session
//!   token isn't in `oidc_tokens`, so it can't pass. Every refusal is the same [`unauthorized`].
//! - **Not elsewhere:** the IdP's `userinfo` answers only tokens with `openid` (`oidc.rs`), so
//!   this token reads nothing there. `session::lookup` reads `sessions`, so it isn't a session.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, HOST, ORIGIN, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use n3xu5_core::UserId;
use sqlx::SqlitePool;

use crate::Tenant;
use crate::config::TenantKind;
use crate::error::AppError;
use crate::session::{Stage, lookup, sha256_hex};
use crate::state::AppState;

/// Where the hosted page asks for a token.
pub const PATH: &str = "/api/jmap/token";
/// The one scope `/jmap/` accepts.
pub const SCOPE: &str = "jmap";
/// The client id the minted rows carry. It has no `sso_clients` row: nothing redirects to it.
pub const CLIENT_ID: &str = "office-mailcraft";
/// How long a minted token lasts, in seconds.
pub const TTL: i64 = 600;
// Unexpired tokens one member may hold at once: `limits.jmap.max_live_tokens`.
/// Longer than any token `idp::new_token` makes (43 characters); anything longer is refused
/// before it's hashed.
const MAX_TOKEN_LEN: usize = 128;

pub fn routes() -> Router<AppState> {
    Router::new().route(PATH, post(mint))
}

/// The answer to any request whose token doesn't check out.
pub fn unauthorized() -> Response {
    let mut r = AppError::new(StatusCode::UNAUTHORIZED, "invalid_token").into_response();
    let h = r.headers_mut();
    h.insert(
        WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer error=\"invalid_token\""),
    );
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// The bearer token in `headers`, if there's exactly one well-formed `Authorization: Bearer`.
pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    let mut all = headers.get_all(AUTHORIZATION).iter();
    let (Some(v), None) = (all.next(), all.next()) else {
        return None;
    };
    v.to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .filter(|t| !t.is_empty() && t.len() <= MAX_TOKEN_LEN)
        .filter(|t| {
            t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

/// The member a `/jmap/` request is for, or `None` (answer it with [`unauthorized`]).
pub async fn verify(db: &SqlitePool, headers: &HeaderMap) -> Result<Option<UserId>, sqlx::Error> {
    let Some(tok) = bearer(headers) else {
        return Ok(None);
    };
    let row: Option<(i64, String)> = sqlx::query_as(
        "SELECT t.user_id, t.scope FROM oidc_tokens t JOIN users u ON u.id = t.user_id
         WHERE t.token_hash = ? AND t.expires_at > unixepoch() AND u.disabled = 0",
    )
    .bind(sha256_hex(tok))
    .fetch_optional(db)
    .await?;
    Ok(row
        .filter(|(_, scope)| scope.split(' ').any(|s| s == SCOPE))
        .map(|(id, _)| UserId(id)))
}

/// `Origin` is present and names this host (scheme aside, as `origin_ok` compares).
fn same_origin(headers: &HeaderMap) -> bool {
    let (Some(origin), Some(host)) = (
        headers.get(ORIGIN).and_then(|v| v.to_str().ok()),
        headers.get(HOST).and_then(|v| v.to_str().ok()),
    ) else {
        return false;
    };
    origin
        .split_once("://")
        .is_some_and(|(_, rest)| !host.is_empty() && rest.eq_ignore_ascii_case(host))
}

async fn mint(State(state): State<AppState>, req: Request) -> Result<Response, AppError> {
    if !req
        .extensions()
        .get::<Tenant>()
        .is_some_and(|t| t.kind == TenantKind::Coop)
    {
        return Err(AppError::not_found());
    }
    let headers = req.headers();
    if !same_origin(headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let db = state.db().await;
    let Some(sess) = lookup(&db, headers, &state.0.cookie_name, Stage::Full).await? else {
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "no session"));
    };
    let live: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oidc_tokens
         WHERE user_id = ? AND client_id = ? AND expires_at > unixepoch()",
    )
    .bind(sess.user_id.0)
    .bind(CLIENT_ID)
    .fetch_one(&db)
    .await?;
    if live >= state.0.config.limits.jmap.max_live_tokens {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many tokens",
        ));
    }
    let token = crate::idp::new_token();
    // Only while the session still stands: a "sign out everywhere" in this same moment wins.
    let made = sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         SELECT ?, ?, ?, ?, unixepoch() + ?
          WHERE EXISTS (SELECT 1 FROM sessions WHERE token_hash = ?)",
    )
    .bind(sha256_hex(&token))
    .bind(CLIENT_ID)
    .bind(sess.user_id.0)
    .bind(SCOPE)
    .bind(TTL)
    .bind(&sess.token_hash)
    .execute(&db)
    .await?;
    if made.rows_affected() == 0 {
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "no session"));
    }
    let body = serde_json::json!({ "token": token, "expires_in": TTL }).to_string();
    let mut r = crate::util::json(StatusCode::OK, body);
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.append(*k, HeaderValue::from_str(v).unwrap());
        }
        m
    }

    #[test]
    fn bearer_takes_one_plain_token_only() {
        assert_eq!(
            bearer(&h(&[("authorization", "Bearer abc_D-9")])),
            Some("abc_D-9")
        );
        for bad in [
            "",
            "Bearer ",
            "bearer abc",
            "Basic abc",
            "Bearer a b",
            "Bearer a\"b",
        ] {
            assert_eq!(bearer(&h(&[("authorization", bad)])), None, "{bad:?}");
        }
        let long = format!("Bearer {}", "a".repeat(MAX_TOKEN_LEN + 1));
        assert_eq!(bearer(&h(&[("authorization", &long)])), None);
        let two = h(&[("authorization", "Bearer a"), ("authorization", "Bearer b")]);
        assert_eq!(bearer(&two), None, "two Authorization headers");
        assert_eq!(bearer(&h(&[("cookie", "n3xu5_session=a")])), None);
    }

    #[test]
    fn same_origin_needs_an_origin_that_is_this_host() {
        assert!(same_origin(&h(&[
            ("origin", "https://n3xu5.art"),
            ("host", "n3xu5.art")
        ])));
        assert!(same_origin(&h(&[
            ("origin", "https://N3XU5.art"),
            ("host", "n3xu5.art")
        ])));
        assert!(!same_origin(&h(&[("host", "n3xu5.art")])), "no Origin");
        assert!(!same_origin(&h(&[
            ("origin", "null"),
            ("host", "n3xu5.art")
        ])));
        assert!(!same_origin(&h(&[
            ("origin", "https://office.n3xu5.art"),
            ("host", "n3xu5.art")
        ])));
        assert!(!same_origin(&h(&[
            ("origin", "https://n3xu5.art.evil"),
            ("host", "n3xu5.art")
        ])));
        assert!(
            !same_origin(&h(&[("origin", "https://n3xu5.art")])),
            "no Host"
        );
    }
}
