//! The identity provider (`sso.n3xu5.art`, tenant kind `idp`): the only origin that shows a
//! password field (`tasks/00-RESTACK.md` § Identity). RS-22a: password login, IdP sessions,
//! logout. Second factors (22b–22e), OIDC (RS-35) and security policies (22f) build on this.
//!
//! The session cookie (`n3xu5_idp`) is **host-only** (no `Domain`), `Secure`, `HttpOnly`, and
//! `SameSite=Lax`, so it's sent when a relying party sends the user here by top-level
//! navigation but never on cross-site sub-requests. Only `sha256(token)` is stored.

use askama::Template;
use axum::Form;
use axum::Router;
use axum::extract::{FromRequestParts, State};
use axum::http::header::{HOST, LOCATION, ORIGIN, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use n3xu5_auth::credential::{Credential, PasswordCredential};
use n3xu5_core::Role;
use serde::Deserialize;

use crate::config::TenantKind;
use crate::error::AppError;
use crate::headers::page_headers;
use crate::ratelimit::Bucket;
use crate::session::{sha256_hex, token};
use crate::state::AppState;
use crate::{ClientIp, Tenant};

pub const COOKIE: &str = "n3xu5_idp";

/// Extractor: the request is for the IdP tenant; anything else is a 404, as if the route
/// didn't exist there.
pub struct IdpHost(pub Tenant);

impl<S: Send + Sync> FromRequestParts<S> for IdpHost {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<IdpHost, AppError> {
        match parts.extensions.get::<Tenant>() {
            Some(t) if t.kind == TenantKind::Idp => Ok(IdpHost(t.clone())),
            _ => Err(AppError::not_found()),
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(home))
        .route("/login", get(login_page).post(login))
        .route("/logout", post(logout))
}

#[derive(Template)]
#[template(path = "idp/login.html")]
struct LoginPage<'a> {
    host: &'a str,
    handle: &'a str,
    error: Option<&'a str>,
}

pub enum HomeStage {
    Full,
    Enroll,
    SecondFactor,
}

#[derive(Template)]
#[template(path = "idp/home.html")]
struct HomePage<'a> {
    host: &'a str,
    handle: &'a str,
    stage: HomeStage,
}

fn page(status: StatusCode, html: Result<String, askama::Error>) -> Response {
    match html {
        Ok(body) => (status, page_headers(), body).into_response(),
        Err(e) => AppError::Internal(format!("template: {e}")).into_response(),
    }
}

fn redirect(to: &str) -> Response {
    (
        StatusCode::SEE_OTHER,
        [(LOCATION, HeaderValue::from_str(to).expect("static path"))],
    )
        .into_response()
}

/// The reference's `originOk`: a missing or `null` Origin passes; otherwise its host must be
/// this request's host.
fn origin_ok(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    if origin == "null" {
        return true;
    }
    let host = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let origin_host = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    origin_host.eq_ignore_ascii_case(host)
}

fn session_ttl_secs(state: &AppState) -> i64 {
    let hours: i64 = state
        .0
        .env
        .get("SESSION_TTL_H")
        .and_then(|h| h.parse().ok())
        .unwrap_or(24);
    hours * 3600
}

fn cookie(token: &str, max_age: i64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Max-Age={max_age}; Path=/; Secure; HttpOnly; SameSite=Lax"
    ))
    .expect("token is base64url")
}

fn new_token() -> String {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("OS RNG");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

#[derive(sqlx::FromRow)]
struct IdpSessionRow {
    handle: String,
    stage: String,
}

async fn current(state: &AppState, headers: &HeaderMap) -> Result<Option<IdpSessionRow>, AppError> {
    let Some(t) = token(headers, COOKIE) else {
        return Ok(None);
    };
    Ok(sqlx::query_as(
        "SELECT u.handle, s.stage FROM idp_sessions s JOIN users u ON u.id = s.user_id
          WHERE s.token_hash = ? AND s.expires_at > unixepoch() AND u.disabled = 0",
    )
    .bind(sha256_hex(&t))
    .fetch_optional(&state.db().await)
    .await?)
}

async fn home(IdpHost(t): IdpHost, State(state): State<AppState>, headers: HeaderMap) -> Response {
    let s = match current(&state, &headers).await {
        Ok(Some(s)) => s,
        Ok(None) => return redirect("/login"),
        Err(e) => return e.into_response(),
    };
    let stage = match s.stage.as_str() {
        "full" => HomeStage::Full,
        "enroll" => HomeStage::Enroll,
        _ => HomeStage::SecondFactor,
    };
    page(
        StatusCode::OK,
        HomePage {
            host: t.domain.as_str(),
            handle: &s.handle,
            stage,
        }
        .render(),
    )
}

async fn login_page(IdpHost(t): IdpHost) -> Response {
    page(
        StatusCode::OK,
        LoginPage {
            host: t.domain.as_str(),
            handle: "",
            error: None,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct LoginForm {
    #[serde(default)]
    handle: String,
    #[serde(default)]
    password: String,
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: i64,
    pass_hash: String,
    role: String,
}

/// A real Argon2id hash of nothing anyone knows, verified when the handle doesn't exist so
/// response time doesn't reveal which handles do (the reference hashes for the same reason).
static DUMMY_HASH: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| n3xu5_auth::password::hash("dummy-password-for-timing"));

async fn login(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let fail = |status: StatusCode, msg: &str| {
        page(
            status,
            LoginPage {
                host,
                handle: &form.handle,
                error: Some(msg),
            }
            .render(),
        )
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return fail(StatusCode::TOO_MANY_REQUESTS, "slow down");
    }
    if form.handle.is_empty() || form.password.is_empty() {
        return fail(StatusCode::OK, "handle, password required");
    }
    let db = state.db().await;
    let user: Option<UserRow> = match sqlx::query_as(
        "SELECT id, pass_hash, role FROM users WHERE handle = ? AND disabled = 0",
    )
    .bind(&form.handle)
    .fetch_optional(&db)
    .await
    {
        Ok(u) => u,
        Err(e) => return AppError::from(e).into_response(),
    };
    let cred = PasswordCredential;
    let ok = match &user {
        Some(u) => cred.verify(&form.password, &u.pass_hash),
        None => {
            let _ = cred.verify(&form.password, &DUMMY_HASH);
            false
        }
    };
    let Some(user) = user.filter(|_| ok) else {
        return fail(StatusCode::OK, "bad credentials");
    };
    if cred.needs_upgrade(&user.pass_hash)
        && let Err(e) = sqlx::query("UPDATE users SET pass_hash = ? WHERE id = ?")
            .bind(cred.enroll(&form.password))
            .bind(user.id)
            .execute(&db)
            .await
    {
        return AppError::from(e).into_response();
    }
    // Global floor (D-19): crew and admins need a second factor. Factors arrive in 22b, so
    // for now any crew/admin lands in the enrol-only stage; everyone else is signed in.
    let role: Role = user.role.parse().unwrap_or(Role::User);
    let stage = if role.is_crew() { "enroll" } else { "full" };
    let ttl = session_ttl_secs(&state);
    let tok = new_token();
    if let Err(e) = sqlx::query(
        "INSERT INTO idp_sessions (token_hash, user_id, stage, auth_time, expires_at)
         VALUES (?, ?, ?, unixepoch(), unixepoch() + ?)",
    )
    .bind(sha256_hex(&tok))
    .bind(user.id)
    .bind(stage)
    .bind(ttl)
    .execute(&db)
    .await
    {
        return AppError::from(e).into_response();
    }
    let mut res = redirect("/");
    res.headers_mut().insert(SET_COOKIE, cookie(&tok, ttl));
    res
}

async fn logout(
    IdpHost(_): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    if let Some(t) = token(&headers, COOKIE)
        && let Err(e) = sqlx::query("DELETE FROM idp_sessions WHERE token_hash = ?")
            .bind(sha256_hex(&t))
            .execute(&state.db().await)
            .await
    {
        return AppError::from(e).into_response();
    }
    let mut res = redirect("/login");
    res.headers_mut().insert(SET_COOKIE, cookie("", 0));
    res
}
