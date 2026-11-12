//! "Sign in with n3xu5" for a site, with sessions kept in its own database (as n3xu5d keeps
//! them): the browser holds a random token, the database only its SHA-256.
//!
//! - `GET /auth/login?next=/path`: start; the pending `state` goes in a short cookie, the PKCE
//!   verifier and nonce stay in the database under the state's hash.
//! - `GET /auth/callback`: finish, once (the pending row is deleted as it's read). A missing or
//!   unknown state is `400`; any other failure `403`, with fixed text: the reason goes to the log,
//!   never to the page.
//! - `POST /auth/logout`: end the session. POST only, so a link or an image can't sign anyone out.
//!
//! Both cookies are `__Host-` prefixed (`Secure`, `Path=/`, no `Domain`), so no other host can set
//! one, and `SameSite=Lax`, so they come back on the provider's top-level redirect but not on a
//! cross-site POST.

use axum::extract::{FromRequestParts, OriginalUri, Query};
use axum::http::header::{LOCATION, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64U;
use n3xu5_oidc_rp::http::Finish;
use n3xu5_oidc_rp::{Code, Pending};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::{Site, cookie, now, sha256_hex};

pub(crate) const SESSION: &str = "__Host-n3xu5_session";
pub(crate) const LOGIN: &str = "__Host-n3xu5_login";
/// How long a started sign-in waits for the member to come back.
const PENDING_SECS: i64 = 300;
const MAX_NEXT: usize = 2048;

const STATE_MISMATCH: &str = "sso state mismatch — start again";
const FAILED: &str = "sign-in failed — start again";
const UNCONFIGURED: &str = "sign-in is not configured";
const UNREACHABLE: &str = "sign-in provider unreachable — try again later";

pub(crate) async fn create_tables(db: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS n3xu5_site_logins (
           state_hash TEXT PRIMARY KEY, verifier TEXT NOT NULL, nonce TEXT NOT NULL,
           next TEXT NOT NULL, expires_at INTEGER NOT NULL)",
    )
    .execute(db)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS n3xu5_site_sessions (
           token_hash TEXT PRIMARY KEY, sub TEXT NOT NULL, handle TEXT NOT NULL,
           role TEXT NOT NULL, groups TEXT NOT NULL, expires_at INTEGER NOT NULL)",
    )
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) fn routes() -> Router {
    Router::new()
        .route("/auth/login", get(login))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", post(logout))
}

fn text(status: StatusCode, body: &'static str) -> Response {
    (
        status,
        [("content-type", "text/plain; charset=utf-8")],
        body,
    )
        .into_response()
}

fn see_other(location: &str, cookies: &[String]) -> Response {
    let mut res = StatusCode::SEE_OTHER.into_response();
    if let Ok(l) = HeaderValue::from_str(location) {
        res.headers_mut().insert(LOCATION, l);
    }
    for c in cookies {
        if let Ok(v) = HeaderValue::from_str(c) {
            res.headers_mut().append(SET_COOKIE, v);
        }
    }
    res
}

fn set_cookie(name: &str, value: &str, max_age: i64) -> String {
    format!("{name}={value}; Max-Age={max_age}; Path=/; Secure; HttpOnly; SameSite=Lax")
}

/// A path on this site and nothing else: `/x`, never `//host` or `/\host`.
pub(crate) fn safe_next(next: &str) -> &str {
    let ok = next.starts_with('/')
        && !next.starts_with("//")
        && !next.starts_with("/\\")
        && next.len() <= MAX_NEXT
        && !next.chars().any(char::is_control);
    if ok { next } else { "/" }
}

#[derive(Deserialize)]
struct LoginQuery {
    next: Option<String>,
}

async fn login(Extension(site): Extension<Site>, Query(q): Query<LoginQuery>) -> Response {
    let c = site.config();
    if site.0.secret.is_none() {
        return text(StatusCode::SERVICE_UNAVAILABLE, UNCONFIGURED);
    }
    let next = safe_next(q.next.as_deref().unwrap_or("/")).to_string();
    let started = site
        .0
        .rp
        .begin(
            &c.sign_in.issuer,
            &c.sign_in.client_id,
            &c.redirect_uri(),
            &c.sign_in.scope,
            &[],
        )
        .await;
    let (url, pending) = match started {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(code = e.code.as_str(), "sign-in could not start");
            return text(StatusCode::SERVICE_UNAVAILABLE, UNREACHABLE);
        }
    };
    let db = site.db();
    let at = now();
    let stored = async {
        sqlx::query("DELETE FROM n3xu5_site_logins WHERE expires_at <= ?")
            .bind(at)
            .execute(db)
            .await?;
        sqlx::query(
            "INSERT INTO n3xu5_site_logins (state_hash, verifier, nonce, next, expires_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(sha256_hex(&pending.state))
        .bind(&pending.verifier)
        .bind(&pending.nonce)
        .bind(&next)
        .bind(at + PENDING_SECS)
        .execute(db)
        .await
    }
    .await;
    if let Err(e) = stored {
        tracing::error!(error = %e, "storing a sign-in failed");
        return text(StatusCode::INTERNAL_SERVER_ERROR, FAILED);
    }
    see_other(&url, &[set_cookie(LOGIN, &pending.state, PENDING_SECS)])
}

async fn callback(
    Extension(site): Extension<Site>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Response {
    let c = site.config();
    let Some(secret) = site.0.secret.as_deref() else {
        return text(StatusCode::SERVICE_UNAVAILABLE, UNCONFIGURED);
    };
    let Some(state) = cookie(&headers, LOGIN) else {
        return text(StatusCode::BAD_REQUEST, STATE_MISMATCH);
    };
    let db = site.db();
    // Read and burn the pending row in one statement: a sign-in finishes at most once.
    let row: Option<(String, String, String)> = match sqlx::query_as(
        "DELETE FROM n3xu5_site_logins WHERE state_hash = ? AND expires_at > ?
         RETURNING verifier, nonce, next",
    )
    .bind(sha256_hex(&state))
    .bind(now())
    .fetch_optional(db)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!(error = %e, "reading a sign-in failed");
            return text(StatusCode::INTERNAL_SERVER_ERROR, FAILED);
        }
    };
    let Some((verifier, nonce, next)) = row else {
        return text(StatusCode::BAD_REQUEST, STATE_MISMATCH);
    };
    let pending = Pending {
        state,
        nonce,
        verifier,
    };
    let params: Vec<(String, String)> =
        url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
            .into_owned()
            .collect();
    let redirect_uri = c.redirect_uri();
    let finished = site
        .0
        .rp
        .finish(&Finish {
            issuer: &c.sign_in.issuer,
            client_id: &c.sign_in.client_id,
            client_secret: Some(secret),
            redirect_uri: &redirect_uri,
            params: &params,
            pending: &pending,
            now: now(),
        })
        .await;
    let claims = match finished {
        Ok(claims) => claims,
        Err(e) if e.code == Code::StateMismatch => {
            return text(StatusCode::BAD_REQUEST, STATE_MISMATCH);
        }
        Err(e) => {
            tracing::warn!(code = e.code.as_str(), "sign-in refused");
            return text(StatusCode::FORBIDDEN, FAILED);
        }
    };
    let str_claim = |k: &str| {
        claims
            .get(k)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
    };
    let (sub, handle) = (
        str_claim("sub").to_string(),
        str_claim("preferred_username").to_string(),
    );
    if handle.is_empty() {
        tracing::warn!("sign-in refused: no preferred_username (is `profile` in the scope?)");
        return text(StatusCode::FORBIDDEN, FAILED);
    }
    let role = str_claim("n3xu5_role").to_string();
    let groups: Vec<&str> = claims
        .get("groups")
        .and_then(serde_json::Value::as_array)
        .map(|g| g.iter().filter_map(serde_json::Value::as_str).collect())
        .unwrap_or_default();
    let mut raw = [0u8; 32];
    getrandom::getrandom(&mut raw).expect("the OS random number generator is required");
    let token = B64U.encode(raw);
    let ttl = c.session_hours * 3600;
    let at = now();
    let made = async {
        sqlx::query("DELETE FROM n3xu5_site_sessions WHERE expires_at <= ?")
            .bind(at)
            .execute(db)
            .await?;
        sqlx::query(
            "INSERT INTO n3xu5_site_sessions (token_hash, sub, handle, role, groups, expires_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(sha256_hex(&token))
        .bind(&sub)
        .bind(&handle)
        .bind(&role)
        .bind(serde_json::to_string(&groups).unwrap_or_else(|_| "[]".into()))
        .bind(at + ttl)
        .execute(db)
        .await
    }
    .await;
    if let Err(e) = made {
        tracing::error!(error = %e, "storing a session failed");
        return text(StatusCode::INTERNAL_SERVER_ERROR, FAILED);
    }
    see_other(
        safe_next(&next),
        &[set_cookie(SESSION, &token, ttl), set_cookie(LOGIN, "", 0)],
    )
}

async fn logout(Extension(site): Extension<Site>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie(&headers, SESSION)
        && let Err(e) = sqlx::query("DELETE FROM n3xu5_site_sessions WHERE token_hash = ?")
            .bind(sha256_hex(&token))
            .execute(site.db())
            .await
    {
        tracing::error!(error = %e, "ending a session failed");
    }
    see_other("/", &[set_cookie(SESSION, "", 0)])
}

/// A signed-in member. As an extractor it requires a session: a page (GET or HEAD) without one
/// sends the browser to sign in and back; anything else gets `403`. Key what you store on
/// [`Member::sub`], never on the handle (handles can change).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub sub: String,
    pub handle: String,
    /// `n3xu5_role` from the provider (`member`, `crew`, `admin`), empty if not given.
    pub role: String,
    /// The member's grants (`groups` scope).
    pub groups: Vec<String>,
}

impl Member {
    pub fn in_group(&self, group: &str) -> bool {
        self.groups.iter().any(|g| g == group)
    }

    /// [`NotAllowed`] (a `403`) unless the member holds `group`: the check for a gated area.
    pub fn require_group(&self, group: &str) -> Result<(), NotAllowed> {
        if self.in_group(group) {
            Ok(())
        } else {
            Err(NotAllowed)
        }
    }
}

/// A signed-in member without the grant a page needs: `403`, fixed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAllowed;

impl IntoResponse for NotAllowed {
    fn into_response(self) -> Response {
        text(StatusCode::FORBIDDEN, "not for you")
    }
}

async fn member_of(site: &Site, headers: &HeaderMap) -> Option<Member> {
    let token = cookie(headers, SESSION)?;
    let row: Option<(String, String, String, String)> = sqlx::query_as(
        "SELECT sub, handle, role, groups FROM n3xu5_site_sessions
          WHERE token_hash = ? AND expires_at > ?",
    )
    .bind(sha256_hex(&token))
    .bind(now())
    .fetch_optional(site.db())
    .await
    .ok()?;
    let (sub, handle, role, groups) = row?;
    Some(Member {
        sub,
        handle,
        role,
        groups: serde_json::from_str(&groups).unwrap_or_default(),
    })
}

fn site_of(parts: &Parts) -> Site {
    parts
        .extensions
        .get::<Site>()
        .cloned()
        .expect("the router must come from Site::router")
}

impl<S: Send + Sync> FromRequestParts<S> for Member {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let site = site_of(parts);
        if site.0.secret.is_none() {
            // A gate with sign-in unconfigured serves nothing it guards.
            return Err(text(StatusCode::SERVICE_UNAVAILABLE, UNCONFIGURED));
        }
        if let Some(m) = member_of(&site, &parts.headers).await {
            return Ok(m);
        }
        if parts.method == Method::GET || parts.method == Method::HEAD {
            let here = parts
                .extensions
                .get::<OriginalUri>()
                .map_or_else(|| parts.uri.clone(), |o| o.0.clone());
            let next = here.path_and_query().map_or("/", |p| p.as_str());
            let q = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("next", safe_next(next))
                .finish();
            return Err(see_other(&format!("/auth/login?{q}"), &[]));
        }
        Err(text(StatusCode::FORBIDDEN, "sign in first"))
    }
}

/// The member if signed in, for pages that work either way.
#[derive(Debug, Clone)]
pub struct MaybeMember(pub Option<Member>);

impl<S: Send + Sync> FromRequestParts<S> for MaybeMember {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let site = site_of(parts);
        Ok(MaybeMember(member_of(&site, &parts.headers).await))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn next_stays_on_this_site() {
        use super::safe_next;
        assert_eq!(safe_next("/c/x?y=1"), "/c/x?y=1");
        for bad in [
            "//evil.example",
            "/\\evil.example",
            "https://evil.example",
            "",
            "x",
            "/a\nb",
        ] {
            assert_eq!(safe_next(bad), "/", "{bad:?}");
        }
        assert_eq!(safe_next(&format!("/{}", "a".repeat(3000))), "/");
    }
}
