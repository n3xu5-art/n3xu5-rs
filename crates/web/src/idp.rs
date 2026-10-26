//! The identity provider (`sso.n3xu5.art`, tenant kind `idp`): the only origin that shows a
//! password field (`tasks/00-RESTACK.md` § Identity).
//!
//! - RS-22a: password login, IdP sessions, logout.
//! - RS-22b: authenticator-app codes (TOTP) and recovery codes: enrol, verify at login,
//!   remove, regenerate. PGP challenge (22c), passkeys (22d), email codes (22e), OIDC (RS-35)
//!   and security policies (22f) build on this.
//!
//! The session cookie (`n3xu5_idp`) is **host-only** (no `Domain`), `Secure`, `HttpOnly`, and
//! `SameSite=Lax`, so it's sent when a relying party sends the user here by top-level
//! navigation but never on cross-site sub-requests. Only `sha256(token)` is stored.
//!
//! Second-factor codes are guarded three ways: the per-IP auth rate limit; a per-session
//! limit ([`MAX_CODE_ATTEMPTS`] wrong codes destroy the half-finished session, so the password
//! must be entered again); and, for TOTP, a replay guard (an accepted 30 s step is never accepted
//! again, enforced by a conditional `UPDATE` so concurrent requests can't both win).

use askama::Template;
use axum::Form;
use axum::Router;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::header::{HOST, LOCATION, ORIGIN, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use n3xu5_auth::credential::{Credential, PasswordCredential};
use n3xu5_auth::{recovery, totp};
use n3xu5_core::Role;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::config::TenantKind;
use crate::error::AppError;
use crate::headers::page_headers;
use crate::ratelimit::Bucket;
use crate::session::{sha256_hex, token};
use crate::state::AppState;
use crate::{ClientIp, Tenant};

pub const COOKIE: &str = "n3xu5_idp";
/// Wrong second-factor codes allowed per half-finished session.
pub const MAX_CODE_ATTEMPTS: i64 = 5;
/// How long a password-accepted, factor-pending session lives (the reference's PGP stage: 600 s).
const PENDING_TTL_SECS: i64 = 600;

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
        .route("/verify", get(verify_page).post(verify_totp))
        .route("/verify/recovery", post(verify_recovery))
        .route("/factors/totp/new", get(totp_new_page).post(totp_confirm))
        .route("/factors/recovery/new", post(recovery_regenerate))
        .route("/factors/{id}/delete", post(factor_delete))
}

// ── templates ────────────────────────────────────────────────────────────────────────────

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

pub struct FactorView {
    pub id: i64,
    pub kind: &'static str,
    pub label: String,
}

#[derive(Template)]
#[template(path = "idp/home.html")]
struct HomePage<'a> {
    host: &'a str,
    handle: &'a str,
    stage: HomeStage,
    factors: Vec<FactorView>,
    has_factor: bool,
    recovery_left: i64,
    used_recovery_left: Option<i64>,
    /// Fewer than three recovery codes left after using one: nudge to make new ones.
    recovery_low: bool,
    /// The factor list is hidden while a factor is still owed.
    show_factors: bool,
}

#[derive(Template)]
#[template(path = "idp/verify.html")]
struct VerifyPage<'a> {
    host: &'a str,
    handle: &'a str,
    has_totp: bool,
    error: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "idp/totp_new.html")]
struct TotpNewPage<'a> {
    host: &'a str,
    factor_id: i64,
    qr_data_uri: String,
    secret_b32: String,
    error: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "idp/codes.html")]
struct CodesPage<'a> {
    host: &'a str,
    codes: Vec<String>,
}

#[derive(Template)]
#[template(path = "idp/message.html")]
struct MessagePage<'a> {
    host: &'a str,
    title: &'a str,
    message: &'a str,
    back: &'a str,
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

fn message(host: &str, status: StatusCode, title: &str, message: &str, back: &str) -> Response {
    page(
        status,
        MessagePage {
            host,
            title,
            message,
            back,
        }
        .render(),
    )
}

// ── helpers ──────────────────────────────────────────────────────────────────────────────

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

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn totp_aad(user_id: i64, factor_id: i64) -> Vec<u8> {
    format!("totp:{user_id}:{factor_id}").into_bytes()
}

/// An `otpauth://` URI as an SVG QR code in a `data:` URI (the page CSP allows `img-src data:`),
/// so phones can scan it with no JavaScript.
fn qr_data_uri(text: &str) -> Option<String> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = qr.size();
    let border = 2;
    let mut path = String::new();
    for y in 0..size {
        for x in 0..size {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
            }
        }
    }
    let dim = size + 2 * border;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {dim} {dim}" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/><path d="{path}" fill="#000"/></svg>"##
    );
    Some(format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    ))
}

#[derive(sqlx::FromRow, Clone)]
struct IdpSession {
    token_hash: String,
    user_id: i64,
    handle: String,
    role: String,
    stage: String,
    factors_used: String,
    failed_attempts: i64,
}

async fn current(db: &SqlitePool, headers: &HeaderMap) -> Result<Option<IdpSession>, AppError> {
    let Some(t) = token(headers, COOKIE) else {
        return Ok(None);
    };
    Ok(sqlx::query_as(
        "SELECT s.token_hash, s.user_id, u.handle, u.role, s.stage, s.factors_used, s.failed_attempts
           FROM idp_sessions s JOIN users u ON u.id = s.user_id
          WHERE s.token_hash = ? AND s.expires_at > unixepoch() AND u.disabled = 0",
    )
    .bind(sha256_hex(&t))
    .fetch_optional(db)
    .await?)
}

/// The session, if it's in one of `stages`; otherwise a response sending the user on.
async fn require(
    db: &SqlitePool,
    headers: &HeaderMap,
    stages: &[&str],
) -> Result<IdpSession, Box<Response>> {
    match current(db, headers).await {
        Ok(Some(s)) if stages.contains(&s.stage.as_str()) => Ok(s),
        Ok(Some(s)) if s.stage == "second_factor" => Err(Box::new(redirect("/verify"))),
        Ok(Some(_)) => Err(Box::new(redirect("/"))),
        Ok(None) => Err(Box::new(redirect("/login"))),
        Err(e) => Err(Box::new(e.into_response())),
    }
}

#[derive(sqlx::FromRow)]
struct FactorRow {
    id: i64,
    method: String,
    label: String,
    secret_sealed: Option<Vec<u8>>,
    last_used_step: Option<i64>,
}

async fn confirmed_factors(db: &SqlitePool, user_id: i64) -> Result<Vec<FactorRow>, AppError> {
    Ok(sqlx::query_as(
        "SELECT id, method, label, secret_sealed, last_used_step FROM user_factors
          WHERE user_id = ? AND confirmed = 1 ORDER BY id",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?)
}

async fn recovery_left(db: &SqlitePool, user_id: i64) -> Result<i64, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ? AND used_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(db)
    .await?)
}

/// Finish signing in with `method`: stage `full`, the method recorded, the attempt counter
/// cleared, and the full session lifetime from now.
async fn complete(
    state: &AppState,
    db: &SqlitePool,
    s: &IdpSession,
    method: &str,
) -> Result<(), AppError> {
    let used = if s.factors_used.is_empty() {
        method.to_string()
    } else {
        format!("{},{method}", s.factors_used)
    };
    sqlx::query(
        "UPDATE idp_sessions SET stage = 'full', factors_used = ?, failed_attempts = 0,
                expires_at = unixepoch() + ? WHERE token_hash = ?",
    )
    .bind(used)
    .bind(session_ttl_secs(state))
    .bind(&s.token_hash)
    .execute(db)
    .await?;
    Ok(())
}

/// Count a wrong code. True if that was the last allowed and the session is now gone.
async fn wrong_code(db: &SqlitePool, s: &IdpSession) -> Result<bool, AppError> {
    if s.failed_attempts + 1 >= MAX_CODE_ATTEMPTS {
        sqlx::query("DELETE FROM idp_sessions WHERE token_hash = ?")
            .bind(&s.token_hash)
            .execute(db)
            .await?;
        return Ok(true);
    }
    sqlx::query(
        "UPDATE idp_sessions SET failed_attempts = failed_attempts + 1 WHERE token_hash = ?",
    )
    .bind(&s.token_hash)
    .execute(db)
    .await?;
    Ok(false)
}

async fn store_recovery_codes(db: &SqlitePool, user_id: i64) -> Result<Vec<String>, AppError> {
    let codes = recovery::generate();
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM recovery_codes WHERE user_id = ?")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    for c in &codes {
        sqlx::query("INSERT INTO recovery_codes (user_id, code_hash) VALUES (?, ?)")
            .bind(user_id)
            .bind(recovery::hash(c))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(codes)
}

fn kind_label(method: &str) -> &'static str {
    match method {
        "totp" => "Authenticator app",
        "passkey" => "Passkey",
        "email_code" => "Email code",
        "pgp_challenge" => "PGP key",
        _ => "Second factor",
    }
}

// ── handlers ─────────────────────────────────────────────────────────────────────────────

async fn home(IdpHost(t): IdpHost, State(state): State<AppState>, headers: HeaderMap) -> Response {
    let db = state.db().await;
    let s = match current(&db, &headers).await {
        Ok(Some(s)) => s,
        Ok(None) => return redirect("/login"),
        Err(e) => return e.into_response(),
    };
    let stage = match s.stage.as_str() {
        "full" => HomeStage::Full,
        "enroll" => HomeStage::Enroll,
        _ => HomeStage::SecondFactor,
    };
    let (factors, left) = match (
        confirmed_factors(&db, s.user_id).await,
        recovery_left(&db, s.user_id).await,
    ) {
        (Ok(f), Ok(l)) => (f, l),
        (Err(e), _) | (_, Err(e)) => return e.into_response(),
    };
    let used_recovery = s.factors_used.split(',').any(|m| m == "recovery_code");
    let show_factors = !matches!(stage, HomeStage::SecondFactor);
    page(
        StatusCode::OK,
        HomePage {
            host: t.domain.as_str(),
            handle: &s.handle,
            stage,
            has_factor: !factors.is_empty(),
            factors: factors
                .into_iter()
                .map(|f| FactorView {
                    id: f.id,
                    kind: kind_label(&f.method),
                    label: f.label,
                })
                .collect(),
            recovery_left: left,
            used_recovery_left: used_recovery.then_some(left),
            recovery_low: used_recovery && left < 3,
            show_factors,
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
    // Anyone with a factor proves it next. Without one, the global floor (D-19) puts crew
    // and admins into enrol-only; everyone else is signed in.
    let has_factor = match confirmed_factors(&db, user.id).await {
        Ok(f) => !f.is_empty(),
        Err(e) => return e.into_response(),
    };
    let role: Role = user.role.parse().unwrap_or(Role::User);
    let (stage, ttl, next) = if has_factor {
        ("second_factor", PENDING_TTL_SECS, "/verify")
    } else if role.is_crew() {
        ("enroll", session_ttl_secs(&state), "/")
    } else {
        ("full", session_ttl_secs(&state), "/")
    };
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
    let mut res = redirect(next);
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

async fn verify_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let db = state.db().await;
    let s = match require(&db, &headers, &["second_factor"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let has_totp = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => f.iter().any(|f| f.method == "totp"),
        Err(e) => return e.into_response(),
    };
    page(
        StatusCode::OK,
        VerifyPage {
            host: t.domain.as_str(),
            handle: &s.handle,
            has_totp,
            error: None,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct CodeForm {
    #[serde(default)]
    code: String,
}

/// Shared tail of a wrong code at `/verify`: count it; at the limit the session is gone.
async fn wrong_code_response(
    host: &str,
    db: &SqlitePool,
    s: &IdpSession,
    has_totp: bool,
    msg: &str,
) -> Response {
    match wrong_code(db, s).await {
        Ok(true) => {
            let mut res = message(
                host,
                StatusCode::OK,
                "Too many tries",
                "That was too many wrong codes. Sign in again with your password.",
                "/login",
            );
            res.headers_mut().insert(SET_COOKIE, cookie("", 0));
            res
        }
        Ok(false) => page(
            StatusCode::OK,
            VerifyPage {
                host,
                handle: &s.handle,
                has_totp,
                error: Some(msg),
            }
            .render(),
        ),
        Err(e) => e.into_response(),
    }
}

async fn verify_totp(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(form): Form<CodeForm>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match require(&db, &headers, &["second_factor"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return page(
            StatusCode::TOO_MANY_REQUESTS,
            VerifyPage {
                host,
                handle: &s.handle,
                has_totp: true,
                error: Some("slow down"),
            }
            .render(),
        );
    }
    let factors = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => f,
        Err(e) => return e.into_response(),
    };
    let now = now_secs();
    for f in factors.iter().filter(|f| f.method == "totp") {
        let Some(secret) = f
            .secret_sealed
            .as_deref()
            .and_then(|sealed| state.0.seal.open(sealed, &totp_aad(s.user_id, f.id)))
        else {
            continue;
        };
        let last = f.last_used_step.and_then(|v| u64::try_from(v).ok());
        let Some(step) = totp::verify(&secret, &form.code, now, last) else {
            continue;
        };
        let step = i64::try_from(step).unwrap_or(i64::MAX);
        // Claim the step atomically: only one request can move it forward.
        let claimed = sqlx::query(
            "UPDATE user_factors SET last_used_step = ?
              WHERE id = ? AND (last_used_step IS NULL OR last_used_step < ?)",
        )
        .bind(step)
        .bind(f.id)
        .bind(step)
        .execute(&db)
        .await;
        match claimed {
            Ok(r) if r.rows_affected() == 1 => {
                return match complete(&state, &db, &s, "totp").await {
                    Ok(()) => redirect("/"),
                    Err(e) => e.into_response(),
                };
            }
            Ok(_) => {}
            Err(e) => return AppError::from(e).into_response(),
        }
    }
    wrong_code_response(
        host,
        &db,
        &s,
        true,
        "That code didn't work. Check your app and try again.",
    )
    .await
}

async fn verify_recovery(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(form): Form<CodeForm>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match require(&db, &headers, &["second_factor"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let has_totp = matches!(confirmed_factors(&db, s.user_id).await, Ok(f) if f.iter().any(|f| f.method == "totp"));
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return page(
            StatusCode::TOO_MANY_REQUESTS,
            VerifyPage {
                host,
                handle: &s.handle,
                has_totp,
                error: Some("slow down"),
            }
            .render(),
        );
    }
    let spent = sqlx::query(
        "UPDATE recovery_codes SET used_at = unixepoch()
          WHERE user_id = ? AND code_hash = ? AND used_at IS NULL",
    )
    .bind(s.user_id)
    .bind(recovery::hash(&form.code))
    .execute(&db)
    .await;
    match spent {
        Ok(r) if r.rows_affected() == 1 => match complete(&state, &db, &s, "recovery_code").await {
            Ok(()) => redirect("/"),
            Err(e) => e.into_response(),
        },
        Ok(_) => {
            wrong_code_response(
                host,
                &db,
                &s,
                has_totp,
                "That recovery code didn't work, or it's been used.",
            )
            .await
        }
        Err(e) => AppError::from(e).into_response(),
    }
}

/// Start (or restart) enrolling an authenticator app: a fresh secret, sealed, in a pending row.
async fn totp_new_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let db = state.db().await;
    let s = match require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let result: Result<i64, AppError> = async {
        sqlx::query(
            "DELETE FROM user_factors WHERE user_id = ? AND method = 'totp' AND confirmed = 0",
        )
        .bind(s.user_id)
        .execute(&db)
        .await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO user_factors (user_id, method) VALUES (?, 'totp') RETURNING id",
        )
        .bind(s.user_id)
        .fetch_one(&db)
        .await?;
        let secret = totp::new_secret();
        sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
            .bind(state.0.seal.seal(&secret, &totp_aad(s.user_id, id)))
            .bind(id)
            .execute(&db)
            .await?;
        Ok(id)
    }
    .await;
    match result {
        Ok(id) => render_totp_new(&state, &db, t.domain.as_str(), &s, id, None).await,
        Err(e) => e.into_response(),
    }
}

async fn render_totp_new(
    state: &AppState,
    db: &SqlitePool,
    host: &str,
    s: &IdpSession,
    factor_id: i64,
    error: Option<&str>,
) -> Response {
    let sealed: Option<Option<Vec<u8>>> = match sqlx::query_scalar(
        "SELECT secret_sealed FROM user_factors WHERE id = ? AND user_id = ? AND confirmed = 0",
    )
    .bind(factor_id)
    .bind(s.user_id)
    .fetch_optional(db)
    .await
    {
        Ok(v) => v,
        Err(e) => return AppError::from(e).into_response(),
    };
    let Some(secret) = sealed
        .flatten()
        .and_then(|v| state.0.seal.open(&v, &totp_aad(s.user_id, factor_id)))
    else {
        return redirect("/factors/totp/new");
    };
    let uri = totp::otpauth_uri("n3xu5", &format!("{}@{host}", s.handle), &secret);
    let Some(qr) = qr_data_uri(&uri) else {
        return AppError::Internal("qr encoding failed".into()).into_response();
    };
    page(
        StatusCode::OK,
        TotpNewPage {
            host,
            factor_id,
            qr_data_uri: qr,
            secret_b32: totp::base32(&secret),
            error,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct TotpConfirmForm {
    #[serde(default)]
    factor_id: i64,
    #[serde(default)]
    code: String,
    #[serde(default)]
    label: String,
}

async fn totp_confirm(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(form): Form<TotpConfirmForm>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return render_totp_new(&state, &db, host, &s, form.factor_id, Some("slow down")).await;
    }
    let sealed: Option<Option<Vec<u8>>> = match sqlx::query_scalar(
        "SELECT secret_sealed FROM user_factors WHERE id = ? AND user_id = ? AND method = 'totp' AND confirmed = 0",
    )
    .bind(form.factor_id)
    .bind(s.user_id)
    .fetch_optional(&db)
    .await
    {
        Ok(v) => v,
        Err(e) => return AppError::from(e).into_response(),
    };
    let Some(secret) = sealed
        .flatten()
        .and_then(|v| state.0.seal.open(&v, &totp_aad(s.user_id, form.factor_id)))
    else {
        return redirect("/factors/totp/new");
    };
    let Some(step) = totp::verify(&secret, &form.code, now_secs(), None) else {
        return render_totp_new(
            &state,
            &db,
            host,
            &s,
            form.factor_id,
            Some("That code didn't match. Wait for the next one and try again."),
        )
        .await;
    };
    let label: String = form.label.trim().chars().take(40).collect();
    let result: Result<Option<Vec<String>>, AppError> = async {
        sqlx::query(
            "UPDATE user_factors SET confirmed = 1, last_used_step = ?, label = ? WHERE id = ?",
        )
        .bind(i64::try_from(step).unwrap_or(i64::MAX))
        .bind(&label)
        .bind(form.factor_id)
        .execute(&db)
        .await?;
        if s.stage == "enroll" {
            complete(&state, &db, &s, "totp").await?;
        }
        // First factor: hand out recovery codes now, while the member is paying attention.
        if recovery_left(&db, s.user_id).await? == 0 {
            Ok(Some(store_recovery_codes(&db, s.user_id).await?))
        } else {
            Ok(None)
        }
    }
    .await;
    match result {
        Ok(Some(codes)) => page(StatusCode::OK, CodesPage { host, codes }.render()),
        Ok(None) => redirect("/"),
        Err(e) => e.into_response(),
    }
}

async fn recovery_regenerate(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match require(&db, &headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    match confirmed_factors(&db, s.user_id).await {
        Ok(f) if f.is_empty() => {
            return message(
                host,
                StatusCode::CONFLICT,
                "No second factor",
                "Recovery codes back up a second factor. Add one first.",
                "/",
            );
        }
        Ok(_) => {}
        Err(e) => return e.into_response(),
    }
    match store_recovery_codes(&db, s.user_id).await {
        Ok(codes) => page(StatusCode::OK, CodesPage { host, codes }.render()),
        Err(e) => e.into_response(),
    }
}

async fn factor_delete(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match require(&db, &headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let factors = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => f,
        Err(e) => return e.into_response(),
    };
    if !factors.iter().any(|f| f.id == id) {
        return AppError::not_found().into_response();
    }
    let role: Role = s.role.parse().unwrap_or(Role::User);
    if role.is_crew() && factors.len() == 1 {
        return message(
            host,
            StatusCode::CONFLICT,
            "Can't remove your only second factor",
            "Crew and admin accounts need at least one second factor. Add another one first, then remove this.",
            "/",
        );
    }
    let result: Result<(), AppError> = async {
        sqlx::query("DELETE FROM user_factors WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(s.user_id)
            .execute(&db)
            .await?;
        if factors.len() == 1 {
            // No factor left: recovery codes back up nothing, so they go too.
            sqlx::query("DELETE FROM recovery_codes WHERE user_id = ?")
                .bind(s.user_id)
                .execute(&db)
                .await?;
        }
        Ok(())
    }
    .await;
    match result {
        Ok(()) => redirect("/"),
        Err(e) => e.into_response(),
    }
}
