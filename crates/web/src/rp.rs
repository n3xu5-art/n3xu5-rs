//! First-party sites as OIDC relying parties of the IdP (RS-22g).
//!
//! The reference has a password form at each app's `…/login` (`authStep`). Here every one of
//! them redirects into the IdP instead, and **never reads a password**, even from an old form
//! that still POSTs one (`tasks/00-RESTACK.md` § Identity, consequence 1). The flow:
//!
//! 1. `/<app>/login` (with `?fresh=1`: force a fresh sign-in, `prompt=login`) starts a sign-in: a random `state`, PKCE verifier and `nonce` are stored
//!    server-side (`rp_logins`, 10 minutes), the raw `state` goes into a host-only cookie, and
//!    the browser is sent to the IdP's `/oidc/authorize`.
//! 2. `/auth/callback` (one per origin) completes it only in the browser that started it (the
//!    cookie must match `state`, so nobody can sign a victim into the attacker's account),
//!    checks `iss` (RFC 9207), redeems the code with the verifier, and verifies the ID token
//!    (signature, `iss`, `aud`, `nonce`, `exp`) as any relying party would.
//! 3. It then starts this origin's own session, the reference's `n3xu5_session` (host-only,
//!    `SameSite=Strict`), and forwards to the app.
//!
//! The site is a **public** first-party client: it redeems in-process with the PKCE verifier,
//! so there's no client secret to store. The landing step is a page, not a redirect, because a
//! `Strict` cookie set during a cross-site redirect chain isn't sent on the next hop.
//!
//! `/<app>/logout` ends this origin's session only, as in the reference. Signing out of the IdP
//! (and so of every site) is the IdP's own logout; back-channel logout comes with RS-35.

use askama::Template;
use axum::Router;
use axum::extract::{FromRequestParts, OriginalUri, Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;

use crate::config::TenantKind;
use crate::error::AppError;
use crate::headers::page_headers;
use crate::idp::{is_visit, message, new_token, now_secs};
use crate::session::{sha256_hex, token};
use crate::state::AppState;
use crate::util::see_other;
use crate::{ClientIp, Tenant, oidc};

/// The reference's login surfaces (`authStep` bases), plus `sso` so the `/sso` hub can send a
/// signed-out member to sign in and back to the hub, and `portal` for private portals
/// (`crate::portal`). `/auth/login` (JSON) isn't here: it's
/// retired with the rest of in-app password handling. Every page that shows
/// [`crate::apps::sign_in`] needs its first word here, or its "sign in" link is a 404.
pub const APPS: [&str; 21] = [
    "mail",
    "board",
    "cal",
    "chat",
    "files",
    "project",
    "account",
    "admin",
    "sso",
    "portal",
    "sites",
    "watch",
    "games",
    "share",
    "apps",
    "boards",
    "drive",
    "settings",
    "sneakernet",
    "spaces",
    "podcasts",
];
const PENDING_TTL: i64 = 600;

pub fn routes() -> Router<AppState> {
    let mut r = Router::new()
        .route("/auth/callback", get(callback))
        .route("/auth/native", axum::routing::post(native));
    for app in APPS {
        r = r
            .route(&format!("/{app}/login"), get(login).post(login))
            .route(&format!("/{app}/logout"), get(logout).post(logout));
    }
    r
}

/// A site that signs in through an IdP: its tenant, the IdP tenant, and its client id.
#[derive(Clone)]
pub struct RpSite {
    tenant: Tenant,
    idp: Tenant,
    client_id: String,
}

impl FromRequestParts<AppState> for RpSite {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<RpSite, AppError> {
        let t = parts
            .extensions
            .get::<Tenant>()
            .cloned()
            .ok_or_else(AppError::not_found)?;
        let cfg = state
            .0
            .config
            .tenants
            .iter()
            .find(|c| c.domain.eq_ignore_ascii_case(t.domain.as_str()));
        let (Some(idp), Some(client_id)) = (
            cfg.and_then(|c| c.idp.as_deref()),
            cfg.and_then(|c| c.sso_client.clone()),
        ) else {
            return Err(AppError::not_found());
        };
        let idp = n3xu5_core::Domain::parse(idp)
            .map_err(|_| AppError::Internal("idp domain checked at startup".into()))?;
        Ok(RpSite {
            tenant: t,
            idp: Tenant {
                origin: state.origin(idp.as_str()),
                domain: idp,
                kind: TenantKind::Idp,
            },
            client_id,
        })
    }
}

impl RpSite {
    /// This site's own domain.
    pub fn domain(&self) -> &str {
        self.tenant.domain.as_str()
    }

    /// The IdP this site signs in through.
    pub fn idp_domain(&self) -> &str {
        self.idp.domain.as_str()
    }

    fn redirect_uri(&self) -> String {
        format!("{}/auth/callback", self.tenant.origin)
    }
}

pub(crate) fn cookie(
    name: &str,
    value: &str,
    max_age: i64,
    path: &str,
    same_site: &str,
) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{name}={value}; Max-Age={max_age}; Path={path}; Secure; HttpOnly; SameSite={same_site}"
    ))
    .expect("tokens are base64url")
}

/// `/<app>/login`, GET or POST: start a sign-in at the IdP. A POSTed password is ignored.
async fn login(
    site: RpSite,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    // Anonymous and, without this, unlimited: every call writes a row. Share the IdP's login
    // budget (audit 2026-11-11, §7.1).
    if !state
        .limiters()
        .await
        .allow(crate::ratelimit::Bucket::Auth, &ip)
    {
        return AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
    }
    let app_base = uri
        .path()
        .strip_suffix("/login")
        .filter(|b| APPS.iter().any(|a| b.strip_prefix('/') == Some(a)))
        .unwrap_or("/")
        .to_string();
    // `?return=<path>`: come back to that page of this app (an approval page, say) rather than
    // the app's front page. Only a plain path under the app's own base is taken.
    let app_base = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "return")
        .map(|(_, v)| v)
        .filter(|v| app_base != "/" && return_ok(&app_base, v))
        .unwrap_or(app_base);
    let pending = n3xu5_oidc_rp::Pending::new();
    let db = state.db().await;
    let stored: Result<(), AppError> = async {
        sqlx::query(
            "INSERT INTO rp_logins (state_hash, tenant, verifier, nonce, return_to, expires_at)
             VALUES (?, ?, ?, ?, ?, unixepoch() + ?)",
        )
        .bind(sha256_hex(&pending.state))
        .bind(site.tenant.domain.as_str())
        .bind(&pending.verifier)
        .bind(&pending.nonce)
        .bind(&app_base)
        .bind(PENDING_TTL)
        .execute(&db)
        .await?;
        Ok(())
    }
    .await;
    if let Err(e) = stored {
        return e.into_response();
    }
    // `?fresh=1`: the app needs proof it's really the member right now (RS-24), so the IdP
    // asks for the password (and any second factor) again even if already signed in there.
    let fresh = crate::util::query_pairs(&uri)
        .iter()
        .any(|(k, v)| k == "fresh" && v == "1");
    let extra: &[(&str, &str)] = if fresh { &[("prompt", "login")] } else { &[] };
    let iss = oidc::issuer(&site.idp);
    let idp = n3xu5_oidc_rp::Discovery {
        authorization_endpoint: format!("{iss}/oidc/authorize"),
        token_endpoint: format!("{iss}/oidc/token"),
        jwks_uri: format!("{iss}/oidc/jwks.json"),
        issuer: iss,
    };
    let mut res = see_other(&idp.authorize_url(
        &site.client_id,
        &site.redirect_uri(),
        "openid profile",
        extra,
        &pending,
    ));
    // Lax, not Strict: it must come back on the IdP's top-level redirect to the callback.
    res.headers_mut().insert(
        SET_COOKIE,
        cookie(
            crate::cookies::rp(),
            &pending.state,
            PENDING_TTL,
            "/",
            "Lax",
        ),
    );
    res
}

/// Where "sign in" on the page at `path` leads: the login of its app, and back to that page.
pub fn login_link(path: &str) -> String {
    let app = path.trim_start_matches('/').split('/').next().unwrap_or("");
    debug_assert!(APPS.contains(&app), "{path} has no login");
    let base = format!("/{app}");
    if return_ok(&base, path) {
        return format!("{base}/login?return={path}");
    }
    format!("{base}/login")
}

/// A `return` path for [`login`]: under `base/`, only `[A-Za-z0-9/_-]`, no `//`, at most 200
/// bytes. Nothing that could leave this origin or carry a query.
fn return_ok(base: &str, path: &str) -> bool {
    path.len() <= 200
        && path
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('/'))
        && !path.contains("//")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-'))
}

/// The ID token's `amr` (RFC 8176) as space-separated values, for `sessions.amr`.
fn amr_of(claims: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let list = claims.get("amr")?.as_array()?;
    let words: Vec<&str> = list
        .iter()
        .filter_map(serde_json::Value::as_str)
        .filter(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric()))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// A session on this site for a verified ID token: the session's token and its life in seconds.
/// Only while they may use the client, and the access token that came with the ID token (`at_hash`)
/// is still there. A "sign out everywhere" deletes that one, so an ID token from before it opens
/// nothing: `None`.
async fn open_session(
    state: &AppState,
    db: &sqlx::SqlitePool,
    client_id: &str,
    claims: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<(String, i64)>, AppError> {
    let text = |k: &str| claims.get(k).and_then(serde_json::Value::as_str);
    let user_id = text("sub").and_then(|s| s.parse::<i64>().ok());
    let (Some(user_id), Some(at_hash)) = (user_id, text("at_hash")) else {
        return Ok(None);
    };
    if !oidc::may_use(db, user_id, client_id).await? {
        return Ok(None);
    }
    let ttl = state
        .0
        .env
        .get("SESSION_TTL_H")
        .and_then(|h| h.parse::<i64>().ok())
        .unwrap_or(24)
        * 3600;
    let session = new_token();
    let made = sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, stage, expires_at, auth_time, amr)
         SELECT ?, t.user_id, 'full', unixepoch() + ?, ?, ? FROM oidc_tokens t
          WHERE t.user_id = ? AND t.client_id = ? AND t.expires_at > unixepoch()
            AND substr(t.token_hash, 1, 32) = ?
          LIMIT 1",
    )
    .bind(sha256_hex(&session))
    .bind(ttl)
    .bind(claims.get("auth_time").and_then(serde_json::Value::as_i64))
    .bind(amr_of(claims))
    .bind(user_id)
    .bind(client_id)
    .bind(oidc::at_hash_hex(at_hash))
    .execute(db)
    .await?;
    Ok((made.rows_affected() == 1).then_some((session, ttl)))
}

#[derive(Deserialize)]
struct CallbackQuery {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    iss: String,
    #[serde(default)]
    error: String,
}

#[derive(sqlx::FromRow)]
struct Pending {
    tenant: String,
    verifier: String,
    nonce: String,
    return_to: String,
    expires_at: i64,
}

#[derive(Template)]
#[template(path = "continue.html")]
struct ContinuePage<'a> {
    text: &'a str,
    next: &'a str,
}

/// A page that moves on to `next` by meta refresh (no JS) with a link as fallback. Used where
/// a redirect won't do:
/// - after a form POST whose next stop leads to another origin, because browsers check CSP
///   `form-action 'self'` against every redirect that follows a form submission;
/// - after setting a `SameSite=Strict` cookie in a cross-site redirect chain.
pub(crate) fn continue_page(text: &str, next: &str) -> Response {
    match (ContinuePage { text, next }).render() {
        Ok(body) => (StatusCode::OK, page_headers(), body).into_response(),
        Err(e) => AppError::Internal(format!("template: {e}")).into_response(),
    }
}

async fn callback(
    site: RpSite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let host = site.tenant.domain.as_str();
    let fail = |msg: &str| {
        let mut r = message(
            host,
            StatusCode::BAD_REQUEST,
            "Sign-in didn't finish",
            msg,
            "/",
        );
        r.headers_mut()
            .insert(SET_COOKIE, cookie(crate::cookies::rp(), "", 0, "/", "Lax"));
        r
    };
    // Only the browser that started this sign-in may finish it.
    let started_here = token(&headers, crate::cookies::rp()).is_some_and(|c| {
        !q.state.is_empty() && n3xu5_auth::ct_eq(c.as_bytes(), q.state.as_bytes())
    });
    if !started_here {
        return fail("This sign-in wasn't started in this browser, or it expired. Start again.");
    }
    let db = state.db().await;
    let pending: Option<Pending> = match sqlx::query_as(
        "DELETE FROM rp_logins WHERE state_hash = ?
         RETURNING tenant, verifier, nonce, return_to, expires_at",
    )
    .bind(sha256_hex(&q.state))
    .fetch_optional(&db)
    .await
    {
        Ok(p) => p,
        Err(e) => return AppError::from(e).into_response(),
    };
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    let Some(p) = pending.filter(|p| p.tenant == host && p.expires_at > now) else {
        return fail("This sign-in expired or was already used. Start again.");
    };
    let issuer = oidc::issuer(&site.idp);
    if q.iss != issuer {
        return fail("The sign-in response came from the wrong place.");
    }
    if !q.error.is_empty() || q.code.is_empty() {
        return fail("Sign-in was cancelled or refused.");
    }
    let client = match oidc::load_client(&db, &site.client_id).await {
        Ok(Some(c)) if c.public => c,
        Ok(_) => {
            return AppError::Internal(format!(
                "sso_client {:?} must be a registered public OIDC client",
                site.client_id
            ))
            .into_response();
        }
        Err(e) => return e.into_response(),
    };
    let tokens = match oidc::redeem(
        &state,
        &site.idp,
        &client,
        &site.client_id,
        &q.code,
        &site.redirect_uri(),
        &p.verifier,
    )
    .await
    {
        Ok(Ok(t)) => t,
        Ok(Err(_)) => return fail("The sign-in code didn't work. Start again."),
        Err(e) => return e.into_response(),
    };
    // Verify the ID token as an outside relying party would, with the same checks
    // (crates/oidc-rp, the Rust twin of clients/web/oidc-rp.mjs).
    let keys = state
        .0
        .oidc
        .as_ref()
        .map(|k| n3xu5_oidc_rp::keys_from_jwks(k.jwks()))
        .unwrap_or_default();
    let claims = n3xu5_oidc_rp::verify_id_token(
        &tokens.id_token,
        &keys,
        &n3xu5_oidc_rp::Expect {
            issuer: &issuer,
            client_id: &site.client_id,
            nonce: Some(&p.nonce),
            // Read the clock after the code was redeemed: the token is issued after the pending
            // row was checked, so the earlier `now` can be a second before its `iat`.
            now: i64::try_from(now_secs()).unwrap_or(i64::MAX),
            // Our own tokens, our own clock.
            skew_secs: 0,
        },
    )
    .ok();
    let Some(claims) = claims else {
        return AppError::Internal("ID token failed verification".into()).into_response();
    };
    let (session, ttl) = match open_session(&state, &db, &site.client_id, &claims).await {
        Ok(Some(s)) => s,
        Ok(None) => return fail("You were signed out just now. Start again."),
        Err(e) => return e.into_response(),
    };
    let mut res = continue_page("You're signed in.", &p.return_to);
    let h = res.headers_mut();
    h.append(
        SET_COOKIE,
        cookie(&state.0.cookie_name, &session, ttl, "/", "Strict"),
    );
    h.append(SET_COOKIE, cookie(crate::cookies::rp(), "", 0, "/", "Lax"));
    res
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeSignIn {
    id_token: String,
}

/// A native client signs in at the IdP as a public OIDC client, through the system browser, so
/// no password reaches it and second factors still apply. It trades the ID token here for a
/// bearer session on this site: the same row a browser gets, sent as `Authorization: Bearer`.
async fn native(
    site: RpSite,
    State(state): State<AppState>,
    axum::Json(body): axum::Json<NativeSignIn>,
) -> Response {
    let wanted = state
        .0
        .config
        .tenants
        .iter()
        .find(|c| c.domain.eq_ignore_ascii_case(site.domain()))
        .and_then(|c| c.native_client.clone());
    let Some(wanted) = wanted else {
        return AppError::not_found().into_response();
    };
    let now = crate::idp::now_secs() as i64;
    let keys = state
        .0
        .oidc
        .as_ref()
        .map(|k| n3xu5_oidc_rp::keys_from_jwks(k.jwks()))
        .unwrap_or_default();
    // No nonce here: the native app sent it and checks it itself.
    let claims = n3xu5_oidc_rp::verify_id_token(
        &body.id_token,
        &keys,
        &n3xu5_oidc_rp::Expect {
            issuer: &oidc::issuer(&site.idp),
            client_id: &wanted,
            nonce: None,
            now,
            // Our own tokens, our own clock.
            skew_secs: 0,
        },
    )
    .ok();
    let refused = || AppError::new(StatusCode::UNAUTHORIZED, "invalid id_token").into_response();
    let Some(claims) = claims else {
        return refused();
    };
    let (session, ttl) = match open_session(&state, &state.db().await, &wanted, &claims).await {
        Ok(Some(s)) => s,
        Ok(None) => return refused(),
        Err(e) => return e.into_response(),
    };
    axum::Json(serde_json::json!({ "token": session, "expires_in": ttl })).into_response()
}

/// `/<app>/logout`: end this origin's session. Unlike the reference (back to that app), it
/// lands on `/sso`, which always exists, and that page says the IdP session may still be open
/// and links to signing out there too: "sign out everywhere" until back-channel logout
/// (RS-35) does it for you. A picture or a sound with this address in another page signs nobody out.
async fn logout(
    _site: RpSite, // only on sites that sign in through an IdP
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if !is_visit(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "open this page to sign out").into_response();
    }
    if let Some(t) = token(&headers, &state.0.cookie_name)
        && let Err(e) = sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(sha256_hex(&t))
            .execute(&state.db().await)
            .await
    {
        return AppError::from(e).into_response();
    }
    let mut res = see_other("/sso?signed_out=1");
    res.headers_mut().insert(
        SET_COOKIE,
        cookie(&state.0.cookie_name, "", 0, "/", "Strict"),
    );
    res
}
