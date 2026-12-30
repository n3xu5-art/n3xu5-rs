//! The identity provider (`sso.n3xu5.art`, tenant kind `idp`): the only origin that shows a
//! password field (`tasks/00-RESTACK.md` § Identity).
//!
//! - RS-22a: password login, IdP sessions, logout.
//! - RS-22b: authenticator-app codes (TOTP) and recovery codes: enrol, verify at login,
//!   remove, regenerate. Passkeys (22d), email codes (22e), OIDC (RS-35) and security policies
//!   (22f) build on this.
//! - RS-22c: the PGP challenge. A random nonce is encrypted to the member's key; decrypting it
//!   (`gpg --decrypt`) and pasting it back proves they hold the private key. The server only
//!   ever sees public keys.
//! - RS-35: sign-in started by `/oidc/authorize` (`crate::oidc`) carries a `return_to` back
//!   to it through login, the second factor and enrolment.
//!
//! The session cookie (`crate::cookies::idp()`: `__Host-n3xu5_idp` in production) is **host-only** (no `Domain`), `Secure`, `HttpOnly`, and
//! `SameSite=Lax`, so it's sent when a relying party sends the user here by top-level
//! navigation but never on cross-site sub-requests. Only `sha256(token)` is stored.
//!
//! Second-factor codes are guarded three ways: the per-IP auth rate limit; a per-session
//! limit (`limits.sign_in.second_factor_attempts` wrong codes, 5 by default, destroy the half-finished session, so the password
//! must be entered again); and, for TOTP, a replay guard (an accepted 30 s step is never accepted
//! again, enforced by a conditional `UPDATE` so concurrent requests can't both win). PGP
//! challenges are 256-bit, single use (also a conditional `UPDATE`) and expire after
//! `PGP_CHALLENGE_TTL_M` minutes (default 10, as in the reference).

use askama::Template;
use axum::Form;
use axum::Router;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::header::{HOST, LOCATION, ORIGIN, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use n3xu5_auth::credential::{Credential, PasswordCredential};
use n3xu5_auth::{recovery, totp};
use n3xu5_core::Role;
use n3xu5_core::security::{AuthState, Method, Methods, SecondFactor};
use n3xu5_pgp::{Cert, Format, Payload, PgpError};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::config::TenantKind;
use crate::error::AppError;
use crate::headers::page_headers;
use crate::ratelimit::Bucket;
use crate::session::{sha256_hex, token};
use crate::state::AppState;
use crate::{ClientIp, Tenant};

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
        .route("/", axum::routing::any(root))
        .route("/index.html", axum::routing::any(root))
        .route("/login", get(login_page).post(login))
        .route("/logout", post(logout))
        .route("/password", get(password_page).post(password_change))
        .route("/verify", get(verify_page).post(verify_totp))
        .route("/verify/recovery", post(verify_recovery))
        .route("/factors/totp/new", get(totp_new_page).post(totp_confirm))
        .route("/verify/pgp", post(verify_pgp))
        .route("/verify/pgp/challenge", post(verify_pgp_challenge))
        .route("/factors/pgp/new", get(pgp_new_page).post(pgp_enrol))
        .route("/factors/pgp/confirm", post(pgp_confirm))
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
    /// Where to go after signing in (validated by [`valid_return_to`]); empty for none.
    return_to: &'a str,
    /// The registered label of the app that sent the user here, so a look-alike is noticeable.
    asking: Option<String>,
    /// "Or sign in with …", one per configured provider (UPSTREAM-SIGNIN §6, RS-128).
    providers: Vec<crate::upstream::ProviderLink>,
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
    /// Where signing in leads: the co-op site that uses this IdP.
    enter: Option<String>,
    /// During a step-up: the app asking, and what it needs.
    step_up_for: Option<String>,
    needs: &'static str,
    /// Which factors may be added now (a step-up narrows this).
    can_totp: bool,
    can_pgp: bool,
    can_passkey: bool,
    can_email: bool,
    /// An admin, or a manager of some project: may edit security requirements.
    manages_policies: bool,
    /// Has a n3xu5 password (an account made through a provider may not, RS-127).
    has_password: bool,
    /// Sign-in through providers (UPSTREAM-SIGNIN §6): this account's links, and the
    /// providers it could link.
    links: Vec<crate::upstream::LinkView>,
    linkable: Vec<crate::upstream::Linkable>,
}

#[derive(Template)]
#[template(path = "idp/verify.html")]
struct VerifyPage<'a> {
    host: &'a str,
    handle: &'a str,
    has_totp: bool,
    has_pgp: bool,
    has_passkey: bool,
    has_email: bool,
    has_recovery: bool,
    /// A step-up: the app asking for more (RS-22f).
    step_up_for: Option<&'a str>,
    error: Option<&'a str>,
}

/// Which ways to confirm `/verify` offers: the member's factors, narrowed during a step-up to
/// the methods that would satisfy it.
#[derive(Clone, Copy)]
struct Offered {
    totp: bool,
    pgp: bool,
    passkey: bool,
    email: bool,
    recovery: bool,
}

impl Offered {
    fn of(factors: &[FactorRow], s: &IdpSession) -> Offered {
        let ok = |m: Method| s.permits(m);
        Offered {
            totp: ok(Method::Totp) && factors.iter().any(|f| f.method == "totp"),
            pgp: ok(Method::PgpChallenge) && factors.iter().any(|f| f.method == "pgp_challenge"),
            passkey: ok(Method::Passkey) && factors.iter().any(|f| f.method == "passkey"),
            email: ok(Method::EmailCode) && factors.iter().any(|f| f.method == "email_code"),
            recovery: ok(Method::RecoveryCode),
        }
    }
}

fn verify_page_with(
    host: &str,
    s: &IdpSession,
    offered: Offered,
    status: StatusCode,
    error: &str,
) -> Response {
    page(
        status,
        VerifyPage {
            host,
            handle: &s.handle,
            has_totp: offered.totp,
            has_pgp: offered.pgp,
            has_passkey: offered.passkey,
            has_email: offered.email,
            has_recovery: offered.recovery,
            step_up_for: s.step_up_for.as_deref(),
            error: Some(error),
        }
        .render(),
    )
}

#[derive(Template)]
#[template(path = "idp/pgp_new.html")]
struct PgpNewPage<'a> {
    host: &'a str,
    public_key: &'a str,
    label: &'a str,
    error: Option<&'a str>,
}

/// An encrypted challenge to decrypt and paste back, at enrolment or at sign-in.
#[derive(Template)]
#[template(path = "idp/pgp_challenge.html")]
struct PgpChallengePage<'a> {
    host: &'a str,
    /// Where the answer is posted.
    action: &'a str,
    /// Set at enrolment: the pending factor.
    factor_id: Option<i64>,
    challenge: String,
    fingerprints: Vec<String>,
    ttl_minutes: i64,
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
    /// Where "continue" goes.
    next: String,
}

#[derive(Template)]
#[template(path = "idp/message.html")]
struct MessagePage<'a> {
    host: &'a str,
    title: &'a str,
    message: &'a str,
    back: &'a str,
}

pub(crate) fn page(status: StatusCode, html: Result<String, askama::Error>) -> Response {
    match html {
        Ok(body) => (status, page_headers(), body).into_response(),
        Err(e) => AppError::Internal(format!("template: {e}")).into_response(),
    }
}

/// Where a form POST goes next. On to `/oidc/authorize` (which may redirect to another
/// origin) it's a continue page, since `form-action 'self'` also covers redirects after a form
/// submission; anything else is an ordinary redirect.
fn go(next: &str) -> Response {
    if next.starts_with("/oidc/authorize?") {
        crate::rp::continue_page("Signed in.", next)
    } else {
        redirect(next)
    }
}

pub(crate) fn redirect(to: &str) -> Response {
    let to = HeaderValue::from_str(to).unwrap_or(HeaderValue::from_static("/"));
    (StatusCode::SEE_OTHER, [(LOCATION, to)]).into_response()
}

pub(crate) fn message(
    host: &str,
    status: StatusCode,
    title: &str,
    message: &str,
    back: &str,
) -> Response {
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

/// The CSRF check on every form and state-changing request.
///
/// An `Origin` that names a host must be this request's host. A missing or `null` Origin is
/// decided by `Sec-Fetch-Site`, which a page can't set: `same-origin` or `none` passes, anything
/// else (`same-site`, `cross-site`) fails. Member sites and drafts are same-site with the co-op,
/// and a page there with `Referrer-Policy: no-referrer` sends `Origin: null` (Fetch, "append a
/// request Origin header"), so `null` alone can't be trusted (audit 2026-12-02 §2.1, RS-133).
/// Our own Craft pages are `no-referrer` too, so their same-origin `null` still passes here.
/// With neither header the request is not from a current browser (`n3x`, the desktop app,
/// curl): a missing Origin passes, a `null` one fails.
pub(crate) fn origin_ok(headers: &HeaderMap) -> bool {
    let origin = headers.get(ORIGIN).map(|v| v.to_str().unwrap_or("\u{0}"));
    match origin {
        Some(o) if o != "null" => {
            let host = headers
                .get(HOST)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            let origin_host = o.split_once("://").map_or(o, |(_, rest)| rest);
            origin_host.eq_ignore_ascii_case(host)
        }
        _ => match headers
            .get("sec-fetch-site")
            .map(|v| v.to_str().unwrap_or(""))
        {
            Some(site) => {
                site.eq_ignore_ascii_case("same-origin") || site.eq_ignore_ascii_case("none")
            }
            None => origin.is_none(),
        },
    }
}

/// The person opened this page: it isn't a picture, a sound, a frame or a script's request in another
/// page. For a `GET` that does something. Browsers say so in headers that a page can't set; without
/// them the request isn't from a current browser. Member sites are same-site, so their pages can send
/// the session cookie, also with an `<img>`.
pub(crate) fn is_visit(headers: &HeaderMap) -> bool {
    let is = |name: &str, want: &str| headers.get(name).is_none_or(|v| v == want);
    is("sec-fetch-dest", "document") && !headers.contains_key("sec-purpose")
}

#[cfg(test)]
mod origin_tests {
    use super::{is_visit, origin_ok};
    use axum::http::{HeaderMap, HeaderValue};

    fn h(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        m.insert("host", HeaderValue::from_static("n3xu5.art"));
        for (k, v) in pairs {
            m.insert(*k, HeaderValue::from_static(v));
        }
        m
    }

    #[test]
    fn same_host_origin_passes_and_another_fails() {
        assert!(origin_ok(&h(&[("origin", "https://n3xu5.art")])));
        assert!(!origin_ok(&h(&[("origin", "https://a.b.n3xu5.art")])));
        assert!(!origin_ok(&h(&[("origin", "https://n3xu5.art.evil")])));
    }

    #[test]
    fn null_origin_is_decided_by_sec_fetch_site() {
        assert!(!origin_ok(&h(&[
            ("origin", "null"),
            ("sec-fetch-site", "same-site")
        ])));
        assert!(!origin_ok(&h(&[
            ("origin", "null"),
            ("sec-fetch-site", "cross-site")
        ])));
        assert!(origin_ok(&h(&[
            ("origin", "null"),
            ("sec-fetch-site", "same-origin")
        ])));
        assert!(!origin_ok(&h(&[("origin", "null")])));
    }

    #[test]
    fn missing_origin_passes_only_without_a_cross_site_fetch_site() {
        assert!(origin_ok(&h(&[])));
        assert!(origin_ok(&h(&[("sec-fetch-site", "same-origin")])));
        assert!(!origin_ok(&h(&[("sec-fetch-site", "same-site")])));
        assert!(!origin_ok(&h(&[("sec-fetch-site", "cross-site")])));
        assert!(is_visit(&h(&[])) && is_visit(&h(&[("sec-fetch-dest", "document")])));
        for dest in ["image", "audio", "iframe", "empty", ""] {
            assert!(!is_visit(&h(&[("sec-fetch-dest", dest)])), "{dest}");
        }
        let ahead = [
            ("sec-fetch-dest", "document"),
            ("sec-purpose", "prefetch;prerender"),
        ];
        assert!(!is_visit(&h(&ahead)));
    }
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
        "{}={token}; Max-Age={max_age}; Path=/; Secure; HttpOnly; SameSite=Lax",
        crate::cookies::idp()
    ))
    .expect("token is base64url")
}

pub(crate) fn new_token() -> String {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("OS RNG");
    crate::util::b64u(&b)
}

pub(crate) use crate::util::now_secs;

pub(crate) fn totp_aad(user_id: i64, factor_id: i64) -> Vec<u8> {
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

/// Only `/oidc/authorize?…` on this host: a `return_to` can never send anyone off-site.
pub(crate) fn valid_return_to(s: &str) -> bool {
    s.starts_with("/oidc/authorize?") && s.len() <= 4096 && !s.bytes().any(|b| b.is_ascii_control())
}

#[derive(sqlx::FromRow, Clone)]
pub(crate) struct IdpSession {
    pub token_hash: String,
    pub user_id: i64,
    pub handle: String,
    pub role: String,
    pub stage: String,
    pub factors_used: String,
    /// `pwd` or `fed` (an upstream provider): how the sign-in was first proven (UPSTREAM-SIGNIN §4).
    pub first_factor: String,
    pub failed_attempts: i64,
    pub auth_time: i64,
    pub created_at: i64,
    pub return_to: Option<String>,
    /// During a step-up: the methods that would satisfy it (comma-separated).
    pub required_methods: Option<String>,
    pub step_up_for: Option<String>,
}

impl IdpSession {
    /// May `m` be used now? Always, except during a step-up that asks for other methods.
    pub fn permits(&self, m: Method) -> bool {
        self.required_methods
            .as_deref()
            .is_none_or(|r| Methods::from_used(r).contains(m))
    }

    /// What the session has proven, for [`n3xu5_core::security::check`].
    pub fn auth_state(&self, enrolled: Methods) -> AuthState {
        AuthState {
            used: Methods::from_used(&self.factors_used),
            enrolled,
            auth_time: self.auth_time,
            session_started: self.created_at,
        }
    }
}

pub(crate) async fn current(
    db: &SqlitePool,
    headers: &HeaderMap,
) -> Result<Option<IdpSession>, AppError> {
    let Some(t) = token(headers, crate::cookies::idp()) else {
        return Ok(None);
    };
    Ok(sqlx::query_as(
        "SELECT s.token_hash, s.user_id, u.handle, u.role, s.stage, s.factors_used, s.first_factor, s.failed_attempts,
                s.auth_time, s.created_at, s.return_to, s.required_methods, s.step_up_for
           FROM idp_sessions s JOIN users u ON u.id = s.user_id
          WHERE s.token_hash = ? AND s.expires_at > unixepoch() AND u.disabled = 0",
    )
    .bind(sha256_hex(&t))
    .fetch_optional(db)
    .await?)
}

/// The session, if it's in one of `stages`; otherwise a response sending the user on.
pub(crate) async fn require(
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
    public_key: Option<String>,
}

async fn confirmed_factors(db: &SqlitePool, user_id: i64) -> Result<Vec<FactorRow>, AppError> {
    Ok(sqlx::query_as(
        "SELECT id, method, label, secret_sealed, last_used_step, public_key FROM user_factors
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
/// cleared, and the full session lifetime from now. Returns where to go next (the pending
/// `return_to`, now cleared, or home).
async fn complete(
    state: &AppState,
    db: &SqlitePool,
    s: &IdpSession,
    method: &str,
) -> Result<String, AppError> {
    let used = if s.factors_used.is_empty() {
        method.to_string()
    } else {
        format!("{},{method}", s.factors_used)
    };
    sqlx::query(
        "UPDATE idp_sessions SET stage = 'full', factors_used = ?, failed_attempts = 0,
                expires_at = unixepoch() + ?, return_to = NULL, required_methods = NULL,
                step_up_for = NULL WHERE token_hash = ?",
    )
    .bind(used)
    .bind(session_ttl_secs(state))
    .bind(&s.token_hash)
    .execute(db)
    .await?;
    Ok(s.return_to.clone().unwrap_or_else(|| "/".into()))
}

/// Count a wrong code. True if that was the last allowed and the session is now gone.
async fn wrong_code(db: &SqlitePool, attempts: i64, s: &IdpSession) -> Result<bool, AppError> {
    if s.failed_attempts + 1 >= attempts {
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
        "email_code" => "Email codes",
        "pgp_challenge" => "PGP key",
        _ => "Second factor",
    }
}

// ── handlers ─────────────────────────────────────────────────────────────────────────────

/// `/` for every tenant: the IdP's home here (GET only, as before), and on a coop tenant the
/// co-op landing page at `/` and `/index.html` (the reference's `n3xu5-home` worker, which
/// answered any method).
async fn root(State(state): State<AppState>, req: axum::extract::Request) -> Response {
    let tenant = req.extensions().get::<Tenant>().cloned();
    match tenant {
        Some(t) if t.kind == TenantKind::Idp && req.uri().path() == "/" => {
            let m = req.method();
            if m == axum::http::Method::GET || m == axum::http::Method::HEAD {
                home(IdpHost(t), State(state), req.headers().clone()).await
            } else {
                StatusCode::METHOD_NOT_ALLOWED.into_response()
            }
        }
        Some(t) if t.kind == TenantKind::Coop => crate::user_pages::home(),
        _ => AppError::not_found().into_response(),
    }
}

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
    let manages_policies = match crate::security::managed_scopes(&db, &s).await {
        Ok(scopes) => s.role == "admin" || !scopes.is_empty(),
        Err(e) => return e.into_response(),
    };
    let has_password: bool =
        match sqlx::query_scalar::<_, String>("SELECT pass_hash FROM users WHERE id = ?")
            .bind(s.user_id)
            .fetch_one(&db)
            .await
        {
            Ok(h) => h != crate::split::NO_PASSWORD,
            Err(e) => return AppError::from(e).into_response(),
        };
    let (links, linkable) = if show_factors {
        match crate::upstream::links_of(&state, &db, s.user_id).await {
            Ok(l) => l,
            Err(e) => return e.into_response(),
        }
    } else {
        (Vec::new(), Vec::new())
    };
    let needs = match s.required_methods.as_deref().map(Methods::from_used) {
        Some(m) if m == Methods::NONE.with(Method::Passkey) => "a passkey",
        _ => "a second factor",
    };
    page(
        StatusCode::OK,
        HomePage {
            host: t.domain.as_str(),
            handle: &s.handle,
            enter: state
                .0
                .config
                .tenants
                .iter()
                .find(|c| c.kind == TenantKind::Coop && c.idp.as_deref() == Some(t.domain.as_str()))
                .map(|c| format!("{}/sso/login", state.origin(&c.domain))),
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
            step_up_for: s.step_up_for.clone(),
            needs,
            can_totp: s.permits(Method::Totp),
            can_pgp: s.permits(Method::PgpChallenge),
            can_passkey: s.permits(Method::Passkey),
            can_email: s.permits(Method::EmailCode) && state.0.mailer.is_on(),
            manages_policies,
            has_password,
            links,
            linkable,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct ReturnTo {
    #[serde(default)]
    return_to: String,
}

/// The label of the OIDC client a `return_to` names, if it's a registered one.
async fn asking_label(db: &SqlitePool, return_to: &str) -> Option<String> {
    let query = return_to.split_once('?')?.1;
    let client_id = crate::util::form_pairs(query.as_bytes())
        .into_iter()
        .find(|(k, _)| k == "client_id")?
        .1;
    sqlx::query_scalar::<_, String>(
        "SELECT CASE label WHEN '' THEN rp_id ELSE label END FROM sso_clients WHERE rp_id = ? AND oidc = 1",
    )
    .bind(client_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

async fn login_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    Query(q): Query<ReturnTo>,
) -> Response {
    let return_to = if valid_return_to(&q.return_to) {
        q.return_to.as_str()
    } else {
        ""
    };
    let asking = asking_label(&state.db().await, return_to).await;
    page(
        StatusCode::OK,
        LoginPage {
            host: t.domain.as_str(),
            handle: "",
            error: None,
            return_to,
            asking,
            providers: crate::upstream::provider_links(&state, return_to),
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
    #[serde(default)]
    return_to: String,
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: i64,
    pass_hash: String,
    role: String,
    auth_salt: Option<String>,
    auth_v: i64,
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
    let db = state.db().await;
    let return_to = valid_return_to(&form.return_to).then_some(form.return_to.as_str());
    let asking = match return_to {
        Some(r) => asking_label(&db, r).await,
        None => None,
    };
    let fail = |status: StatusCode, msg: &str| {
        page(
            status,
            LoginPage {
                host,
                handle: &form.handle,
                error: Some(msg),
                return_to: return_to.unwrap_or(""),
                asking: asking.clone(),
                providers: crate::upstream::provider_links(&state, return_to.unwrap_or("")),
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
    let user: Option<UserRow> = match sqlx::query_as(
        "SELECT id, pass_hash, role, auth_salt, auth_v FROM users WHERE handle = ? AND disabled = 0",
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
        // No password opens it, and refusing straight away would show the handle exists.
        Some(u) if u.pass_hash == crate::split::NO_PASSWORD => {
            crate::split::verify_nobody(&state, &form.password, &DUMMY_HASH);
            false
        }
        Some(u) => crate::split::verify(
            &state,
            &form.password,
            &u.pass_hash,
            u.auth_salt.as_deref(),
            u.auth_v,
        ),
        None => {
            crate::split::verify_nobody(&state, &form.password, &DUMMY_HASH);
            false
        }
    };
    let Some(user) = user.filter(|_| ok) else {
        return fail(StatusCode::OK, "bad credentials");
    };
    if user.auth_v == 0 && crate::split::is_on(&state) {
        // The last time this account's password arrives as it is.
        let Some(next) = crate::split::enroll(&state, &form.password, "") else {
            return fail(StatusCode::OK, "could not update your sign-in: try again");
        };
        if let Err(e) =
            sqlx::query("UPDATE users SET pass_hash = ?, auth_salt = ?, auth_v = ? WHERE id = ?")
                .bind(&next.pass_hash)
                .bind(&next.salt)
                .bind(next.v)
                .bind(user.id)
                .execute(&db)
                .await
        {
            return AppError::from(e).into_response();
        }
    } else if user.auth_v == 0
        && cred.needs_upgrade(&user.pass_hash)
        && let Err(e) = sqlx::query("UPDATE users SET pass_hash = ? WHERE id = ?")
            .bind(cred.enroll(&form.password))
            .bind(user.id)
            .execute(&db)
            .await
    {
        return AppError::from(e).into_response();
    }
    match begin_session(&state, &db, user.id, &user.role, return_to, "pwd").await {
        Ok(res) => res,
        Err(e) => e.into_response(),
    }
}

/// The step after a first factor is accepted, shared by `/login` (a password, `pwd`) and an
/// upstream provider's callback (`fed`, UPSTREAM-SIGNIN §3.4): a confirmed second factor means
/// `/verify` next; without one, the global floor (D-19) puts crew and admins into enrol-only;
/// everyone else is signed in. Makes the session, records the sign-in, and sets the cookie.
pub(crate) async fn begin_session(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    role: &str,
    return_to: Option<&str>,
    first_factor: &str,
) -> Result<Response, AppError> {
    let has_factor = !confirmed_factors(db, user_id).await?.is_empty();
    let role: Role = role.parse().unwrap_or(Role::User);
    let (stage, ttl, next) = if has_factor {
        ("second_factor", PENDING_TTL_SECS, "/verify")
    } else if state.floor(role).second_factor > SecondFactor::Optional {
        ("enroll", session_ttl_secs(state), "/")
    } else {
        ("full", session_ttl_secs(state), return_to.unwrap_or("/"))
    };
    // A pending session keeps the return_to until the factor is done.
    let pending_return = (stage != "full").then_some(return_to).flatten();
    let tok = new_token();
    sqlx::query(
        "INSERT INTO idp_sessions (token_hash, user_id, stage, auth_time, expires_at, return_to, first_factor)
         VALUES (?, ?, ?, unixepoch(), unixepoch() + ?, ?, ?)",
    )
    .bind(sha256_hex(&tok))
    .bind(user_id)
    .bind(stage)
    .bind(ttl)
    .bind(pending_return)
    .bind(first_factor)
    .execute(db)
    .await?;
    // The admin directory's "last sign-in": the first factor was just accepted.
    let _ = sqlx::query("UPDATE users SET last_sign_in = unixepoch() WHERE id = ?")
        .bind(user_id)
        .execute(db)
        .await;
    let mut res = go(next);
    res.headers_mut().insert(SET_COOKIE, cookie(&tok, ttl));
    Ok(res)
}

async fn logout(
    IdpHost(_): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    if let Some(t) = token(&headers, crate::cookies::idp())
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
    let offered = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => Offered::of(&f, &s),
        Err(e) => return e.into_response(),
    };
    page(
        StatusCode::OK,
        VerifyPage {
            host: t.domain.as_str(),
            handle: &s.handle,
            has_totp: offered.totp,
            has_pgp: offered.pgp,
            has_passkey: offered.passkey,
            has_email: offered.email,
            has_recovery: offered.recovery,
            step_up_for: s.step_up_for.as_deref(),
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

/// A failed second factor outside the code forms (a passkey): counted like a wrong code.
pub(crate) async fn wrong_factor(
    state: &AppState,
    db: &SqlitePool,
    host: &str,
    s: &IdpSession,
    msg: &str,
) -> Response {
    match confirmed_factors(db, s.user_id).await {
        Ok(f) => wrong_code_response(state, host, db, s, Offered::of(&f, s), msg).await,
        Err(e) => e.into_response(),
    }
}

/// Finish signing in with `method` and go on (see [`complete`]).
pub(crate) async fn complete_response(
    state: &AppState,
    db: &SqlitePool,
    s: &IdpSession,
    method: &str,
) -> Response {
    match complete(state, db, s, method).await {
        Ok(next) => go(&next),
        Err(e) => e.into_response(),
    }
}

/// Shared tail of a wrong code at `/verify`: count it; at the limit the session is gone.
async fn wrong_code_response(
    state: &AppState,
    host: &str,
    db: &SqlitePool,
    s: &IdpSession,
    offered: Offered,
    msg: &str,
) -> Response {
    match wrong_code(db, state.0.config.limits.sign_in.second_factor_attempts, s).await {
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
        Ok(false) => verify_page_with(host, s, offered, StatusCode::OK, msg),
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
    let factors = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => f,
        Err(e) => return e.into_response(),
    };
    let offered = Offered::of(&factors, &s);
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::TOO_MANY_REQUESTS,
            "slow down",
        );
    }
    if !offered.totp {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::OK,
            "That way of confirming isn't accepted here. Use one of the ways shown.",
        );
    }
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
                    Ok(next) => go(&next),
                    Err(e) => e.into_response(),
                };
            }
            Ok(_) => {}
            Err(e) => return AppError::from(e).into_response(),
        }
    }
    wrong_code_response(
        &state,
        host,
        &db,
        &s,
        offered,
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
    let offered = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => Offered::of(&f, &s),
        Err(e) => return e.into_response(),
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::TOO_MANY_REQUESTS,
            "slow down",
        );
    }
    if !offered.recovery {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::OK,
            "That way of confirming isn't accepted here. Use one of the ways shown.",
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
            Ok(next) => go(&next),
            Err(e) => e.into_response(),
        },
        Ok(_) => {
            wrong_code_response(
                &state,
                host,
                &db,
                &s,
                offered,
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
    let result: Result<(), AppError> = async {
        sqlx::query(
            "UPDATE user_factors SET confirmed = 1, last_used_step = ?, label = ? WHERE id = ?",
        )
        .bind(i64::try_from(step).unwrap_or(i64::MAX))
        .bind(&label)
        .bind(form.factor_id)
        .execute(&db)
        .await?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => enrolled(&state, &db, host, &s, "totp").await,
        Err(e) => e.into_response(),
    }
}

/// After a factor is confirmed: an enrol-only session is now signed in with it, and a first
/// factor gets recovery codes, shown now while the member is paying attention.
pub(crate) async fn enrolled(
    state: &AppState,
    db: &SqlitePool,
    host: &str,
    s: &IdpSession,
    method: &str,
) -> Response {
    let result: Result<(String, Option<Vec<String>>), AppError> = async {
        let next = if s.stage == "enroll" {
            complete(state, db, s, method).await?
        } else {
            "/".into()
        };
        if recovery_left(db, s.user_id).await? == 0 {
            Ok((next, Some(store_recovery_codes(db, s.user_id).await?)))
        } else {
            Ok((next, None))
        }
    }
    .await;
    match result {
        Ok((next, Some(codes))) => page(StatusCode::OK, CodesPage { host, codes, next }.render()),
        Ok((next, None)) => go(&next),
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
        Ok(codes) => page(
            StatusCode::OK,
            CodesPage {
                host,
                codes,
                next: "/".into(),
            }
            .render(),
        ),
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
    if state.floor(role).second_factor > SecondFactor::Optional && factors.len() == 1 {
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

// ── password change (RS-24: the only place a password is changed) ───────────────────

#[derive(Template)]
#[template(path = "idp/password.html")]
struct PasswordPage<'a> {
    host: &'a str,
    handle: &'a str,
    done: bool,
    error: Option<&'a str>,
    /// The account has no password yet (made through a provider): no "current" field, and a
    /// sign-in under ten minutes old instead (UPSTREAM-SIGNIN §9).
    first: bool,
}

/// Does this account have no password yet?
async fn has_no_password(db: &SqlitePool, user_id: i64) -> Result<bool, AppError> {
    let h: String = sqlx::query_scalar("SELECT pass_hash FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await?;
    Ok(h == crate::split::NO_PASSWORD)
}

async fn password_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let db = state.db().await;
    let s = match require(&db, &headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let first = match has_no_password(&db, s.user_id).await {
        Ok(f) => f,
        Err(e) => return e.into_response(),
    };
    if first && !crate::upstream::fresh(&s) {
        return crate::upstream::sign_in_again(t.domain.as_str(), "add a password");
    }
    page(
        StatusCode::OK,
        PasswordPage {
            host: t.domain.as_str(),
            handle: &s.handle,
            done: false,
            error: None,
            first,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct PasswordForm {
    #[serde(default)]
    current: String,
    #[serde(default)]
    next: String,
    #[serde(default)]
    confirm: String,
    #[serde(default)]
    auth_salt: String,
}

/// The reference's `doChangePassword` rules (12+ characters, confirmed, current password
/// checked), moved to the IdP. The current-password check shares the login rate limit, and a
/// change ends this member's other IdP sessions (the reference didn't).
async fn password_change(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<PasswordForm>,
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
    let first = match has_no_password(&db, s.user_id).await {
        Ok(f) => f,
        Err(e) => return e.into_response(),
    };
    let fail = |status: StatusCode, msg: &str| {
        page(
            status,
            PasswordPage {
                host,
                handle: &s.handle,
                done: false,
                error: Some(msg),
                first,
            }
            .render(),
        )
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return fail(StatusCode::TOO_MANY_REQUESTS, "slow down");
    }
    // A first password (§9): no old one to check, so the sign-in must be recent instead.
    if first && !crate::upstream::fresh(&s) {
        return crate::upstream::sign_in_again(host, "add a password");
    }
    if (!first && f.current.is_empty()) || f.next.is_empty() {
        return fail(StatusCode::OK, "current and new password required");
    }
    if f.next.chars().count() < 12 {
        return fail(StatusCode::OK, "new password: 12+ chars");
    }
    if f.next != f.confirm {
        return fail(StatusCode::OK, "new passwords do not match");
    }
    let stored: Option<(String, Option<String>, i64)> =
        match sqlx::query_as("SELECT pass_hash, auth_salt, auth_v FROM users WHERE id = ?")
            .bind(s.user_id)
            .fetch_optional(&db)
            .await
        {
            Ok(h) => h,
            Err(e) => return AppError::from(e).into_response(),
        };
    if !first
        && !stored.is_some_and(|(h, salt, v)| {
            crate::split::verify(&state, &f.current, &h, salt.as_deref(), v)
        })
    {
        return fail(StatusCode::OK, "current password is wrong");
    }
    let Some(next) = crate::split::enroll(&state, &f.next, &f.auth_salt) else {
        return fail(StatusCode::OK, "could not save that password: try again");
    };
    let result: Result<(), AppError> = async {
        let mut tx = db.begin().await?;
        sqlx::query("UPDATE users SET pass_hash = ?, auth_salt = ?, auth_v = ? WHERE id = ?")
            .bind(&next.pass_hash)
            .bind(&next.salt)
            .bind(next.v)
            .bind(s.user_id)
            .execute(&mut *tx)
            .await?;
        // Anyone else signed in with the old password is signed out here.
        sqlx::query("DELETE FROM idp_sessions WHERE user_id = ? AND token_hash != ?")
            .bind(s.user_id)
            .bind(&s.token_hash)
            .execute(&mut *tx)
            .await?;
        // So is every site session and native-client token: they were minted under the old
        // password and would otherwise live out their day (audit 2026-11-11). This browser keeps
        // its sign-in here, so the sites take it back in one redirect.
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(s.user_id)
            .execute(&mut *tx)
            .await?;
        // And connectors: a refresh token would otherwise keep one connected for a month.
        sqlx::query("DELETE FROM oidc_refresh WHERE user_id = ?")
            .bind(s.user_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => page(
            StatusCode::OK,
            PasswordPage {
                host,
                handle: &s.handle,
                done: true,
                error: None,
                first: false,
            }
            .render(),
        ),
        Err(e) => e.into_response(),
    }
}

// ── PGP challenge (22c) ──────────────────────────────────────────────────────────────────

/// Pasted keys larger than this are refused before parsing (a real public key with a few
/// subkeys and signatures is a few KiB).
const MAX_PUBLIC_KEY_BYTES: usize = 64 * 1024;

fn now_i64() -> i64 {
    i64::try_from(now_secs()).unwrap_or(i64::MAX)
}

fn pgp_ttl_minutes(state: &AppState) -> i64 {
    state
        .0
        .env
        .get("PGP_CHALLENGE_TTL_M")
        .and_then(|m| m.parse().ok())
        .filter(|m: &i64| *m > 0)
        .unwrap_or(10)
}

/// The nonce as people paste it back: surrounding whitespace dropped (gpg prints a newline).
fn nonce_hash(nonce: &str) -> String {
    sha256_hex(nonce.trim())
}

/// Store a fresh challenge for `user_id` (replacing any outstanding one for the same purpose:
/// sign-in when `factor_id` is `None`, else that pending factor) and encrypt its nonce to
/// `certs`. Returns the armored message.
async fn issue_challenge(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    factor_id: Option<i64>,
    certs: &[&Cert],
) -> Result<Result<String, PgpError>, AppError> {
    let nonce = new_token();
    let armored = match n3xu5_pgp::encrypt(certs, Payload::Text(&nonce), Format::Armored, now_i64())
    {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| AppError::Internal("armor".into()))?,
        Err(e) => return Ok(Err(e)),
    };
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM pgp_challenges WHERE user_id = ? AND factor_id IS ?")
        .bind(user_id)
        .bind(factor_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO pgp_challenges (user_id, nonce_hash, expires_at, factor_id)
         VALUES (?, ?, unixepoch() + ?, ?)",
    )
    .bind(user_id)
    .bind(nonce_hash(&nonce))
    .bind(pgp_ttl_minutes(state) * 60)
    .bind(factor_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Ok(armored))
}

/// Spend the matching live challenge. True only for the one request that spends it.
async fn spend_challenge(
    db: &SqlitePool,
    user_id: i64,
    factor_id: Option<i64>,
    nonce: &str,
) -> Result<bool, AppError> {
    let r = sqlx::query(
        "UPDATE pgp_challenges SET used = 1
          WHERE user_id = ? AND factor_id IS ? AND nonce_hash = ? AND used = 0
            AND expires_at > unixepoch()",
    )
    .bind(user_id)
    .bind(factor_id)
    .bind(nonce_hash(nonce))
    .execute(db)
    .await?;
    Ok(r.rows_affected() == 1)
}

fn challenge_page(
    state: &AppState,
    host: &str,
    action: &str,
    factor_id: Option<i64>,
    challenge: String,
    certs: &[&Cert],
    error: Option<&str>,
) -> Response {
    page(
        StatusCode::OK,
        PgpChallengePage {
            host,
            action,
            factor_id,
            challenge,
            fingerprints: certs.iter().map(|c| c.fingerprint()).collect(),
            ttl_minutes: pgp_ttl_minutes(state),
            error,
        }
        .render(),
    )
}

/// The member's confirmed PGP factors' keys that can be encrypted to right now.
fn usable_certs(factors: &[FactorRow]) -> Vec<Cert> {
    let now = now_i64();
    factors
        .iter()
        .filter(|f| f.method == "pgp_challenge")
        .filter_map(|f| f.public_key.as_deref())
        .filter_map(|k| Cert::from_armored(k).ok())
        .filter(|c| c.can_encrypt(now))
        .collect()
}

/// Sign-in: a challenge encrypted to every usable PGP factor key the member has, so any one
/// of their keys can answer it.
async fn verify_pgp_challenge(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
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
    let factors = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => f,
        Err(e) => return e.into_response(),
    };
    let offered = Offered::of(&factors, &s);
    // Issuing costs an encryption: it shares the auth bucket like every other attempt.
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::TOO_MANY_REQUESTS,
            "slow down",
        );
    }
    if !offered.pgp {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::OK,
            "That way of confirming isn't accepted here. Use one of the ways shown.",
        );
    }
    let certs = usable_certs(&factors);
    if certs.is_empty() {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::OK,
            "Your PGP key has expired or been revoked, so we can't send it a challenge. Use another way below.",
        );
    }
    let refs: Vec<&Cert> = certs.iter().collect();
    match issue_challenge(&state, &db, s.user_id, None, &refs).await {
        Ok(Ok(armored)) => challenge_page(&state, host, "/verify/pgp", None, armored, &refs, None),
        Ok(Err(_)) => verify_page_with(
            host,
            &s,
            offered,
            StatusCode::OK,
            "We couldn't encrypt a challenge to your PGP key. Use another way below.",
        ),
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
struct NonceForm {
    #[serde(default)]
    factor_id: Option<i64>,
    #[serde(default)]
    nonce: String,
}

async fn verify_pgp(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(form): Form<NonceForm>,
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
    let offered = match confirmed_factors(&db, s.user_id).await {
        Ok(f) => Offered::of(&f, &s),
        Err(e) => return e.into_response(),
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return verify_page_with(
            host,
            &s,
            offered,
            StatusCode::TOO_MANY_REQUESTS,
            "slow down",
        );
    }
    if !offered.pgp {
        return redirect("/verify");
    }
    match spend_challenge(&db, s.user_id, None, &form.nonce).await {
        Ok(true) => match complete(&state, &db, &s, "pgp_challenge").await {
            Ok(next) => go(&next),
            Err(e) => e.into_response(),
        },
        Ok(false) => {
            wrong_code_response(
                &state,
                host,
                &db,
                &s,
                offered,
                "That didn't match the challenge, or the challenge expired. Ask for a new one.",
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

async fn pgp_new_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let db = state.db().await;
    let s = match require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    // Prefill with the mail key, if the member has one: most people use the same key.
    let mail_key: Option<Option<String>> =
        match sqlx::query_scalar("SELECT pgp_pubkey FROM users WHERE id = ?")
            .bind(s.user_id)
            .fetch_optional(&db)
            .await
        {
            Ok(k) => k,
            Err(e) => return AppError::from(e).into_response(),
        };
    let mail_key = mail_key.flatten().unwrap_or_default();
    page(
        StatusCode::OK,
        PgpNewPage {
            host: t.domain.as_str(),
            public_key: &mail_key,
            label: "",
            error: None,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct PgpEnrolForm {
    #[serde(default)]
    public_key: String,
    #[serde(default)]
    label: String,
}

/// Check the pasted key, store it as a pending factor, and send it a challenge.
async fn pgp_enrol(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(form): Form<PgpEnrolForm>,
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
    let label: String = form.label.trim().chars().take(40).collect();
    let refuse = |key: &str, msg: &str| {
        page(
            StatusCode::OK,
            PgpNewPage {
                host,
                public_key: key,
                label: &label,
                error: Some(msg),
            }
            .render(),
        )
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return refuse(&form.public_key, "slow down");
    }
    if form.public_key.len() > MAX_PUBLIC_KEY_BYTES {
        return refuse("", "That's too large to be a public key.");
    }
    let cert = match Cert::from_armored(form.public_key.trim()) {
        Ok(c) => c,
        // Never echo a private key back into the page.
        Err(PgpError::WrongKeyKind) => {
            return refuse(
                "",
                "That's a PRIVATE key. Never paste your private key anywhere, here included. It \
                 wasn't saved. If you think anyone else could have seen it, revoke it and make a new \
                 one. Paste the PUBLIC key (gpg --armor --export you@example.org).",
            );
        }
        Err(_) => {
            return refuse(
                &form.public_key,
                "That isn't a readable PGP public key. Paste the whole block, from -----BEGIN PGP PUBLIC KEY BLOCK----- to the END line.",
            );
        }
    };
    if !cert.can_encrypt(now_i64()) {
        return refuse(
            &form.public_key,
            "That key has no usable encryption key: it may have expired or been revoked, or have no encryption subkey.",
        );
    }
    let result: Result<i64, AppError> = async {
        sqlx::query(
            "DELETE FROM user_factors WHERE user_id = ? AND method = 'pgp_challenge' AND confirmed = 0",
        )
        .bind(s.user_id)
        .execute(&db)
        .await?;
        Ok(sqlx::query_scalar(
            "INSERT INTO user_factors (user_id, method, label, public_key)
             VALUES (?, 'pgp_challenge', ?, ?) RETURNING id",
        )
        .bind(s.user_id)
        .bind(&label)
        .bind(cert.to_armored())
        .fetch_one(&db)
        .await?)
    }
    .await;
    let factor_id = match result {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match issue_challenge(&state, &db, s.user_id, Some(factor_id), &[&cert]).await {
        Ok(Ok(armored)) => challenge_page(
            &state,
            host,
            "/factors/pgp/confirm",
            Some(factor_id),
            armored,
            &[&cert],
            None,
        ),
        Ok(Err(_)) => refuse(&form.public_key, "We couldn't encrypt to that key."),
        Err(e) => e.into_response(),
    }
}

/// The pasted nonce proves the member can decrypt with the pending key: turn it on.
async fn pgp_confirm(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(form): Form<NonceForm>,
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
    let Some(factor_id) = form.factor_id else {
        return redirect("/factors/pgp/new");
    };
    let key: Option<Option<String>> = match sqlx::query_scalar(
        "SELECT public_key FROM user_factors
          WHERE id = ? AND user_id = ? AND method = 'pgp_challenge' AND confirmed = 0",
    )
    .bind(factor_id)
    .bind(s.user_id)
    .fetch_optional(&db)
    .await
    {
        Ok(k) => k,
        Err(e) => return AppError::from(e).into_response(),
    };
    let Some(cert) = key.flatten().and_then(|k| Cert::from_armored(&k).ok()) else {
        return redirect("/factors/pgp/new");
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return message(
            host,
            StatusCode::TOO_MANY_REQUESTS,
            "slow down",
            "Too many tries in a minute. Wait a moment, then start again.",
            "/factors/pgp/new",
        );
    }
    let spent = match spend_challenge(&db, s.user_id, Some(factor_id), &form.nonce).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    if !spent {
        // A fresh challenge each miss: the old one may have expired, and a guess teaches nothing.
        let msg = "That didn't match, or the challenge expired. Here's a new one.";
        return match issue_challenge(&state, &db, s.user_id, Some(factor_id), &[&cert]).await {
            Ok(Ok(armored)) => challenge_page(
                &state,
                host,
                "/factors/pgp/confirm",
                Some(factor_id),
                armored,
                &[&cert],
                Some(msg),
            ),
            Ok(Err(_)) => redirect("/factors/pgp/new"),
            Err(e) => e.into_response(),
        };
    }
    if let Err(e) = sqlx::query("UPDATE user_factors SET confirmed = 1 WHERE id = ?")
        .bind(factor_id)
        .execute(&db)
        .await
    {
        return AppError::from(e).into_response();
    }
    enrolled(&state, &db, host, &s, "pgp_challenge").await
}
