//! Email sign-in codes at the IdP (RS-22e, D-18/D-21).
//!
//! The weakest second factor (whoever controls the mailbox controls the account, with the
//! password), offered for members for whom nothing else works. It costs PII the reference never
//! kept: an **outside** address, because a member's own n3xu5 mailbox sits behind this very login.
//! So the address is opt-in, kept only for this factor, **sealed at rest** with the instance key
//! (like TOTP seeds; AAD `email:<user>:<factor>`), shown masked, and deleted with the factor. The
//! relay sees it when sending.
//!
//! Codes: 6 digits, stored as `sha256("<factor_id>:<code>")`, 10 minutes, single use (deleted
//! when accepted), 5 tries each. One outstanding code per factor, at most one send a minute, and
//! sending spends an auth rate-limit token, so the form can't be used to flood someone's inbox.
//! At sign-in, wrong codes also count toward the session's 5-try limit. An enrolment code (for a
//! pending factor) can't sign anyone in, and a sign-in code can't confirm an address.

use askama::Template;
use axum::Router;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use n3xu5_core::security::Method;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::AppError;
use crate::idp::{IdpHost, IdpSession, origin_ok, page, redirect};
use crate::mailer::Message;
use crate::ratelimit::Bucket;
use crate::session::sha256_hex;
use crate::state::AppState;
use crate::{ClientIp, Tenant};

const CODE_TTL_SECS: i64 = 600;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/factors/email/new", get(new_page).post(enrol))
        .route("/factors/email/confirm", post(confirm))
        .route("/verify/email/send", post(send_login_code))
        .route("/verify/email", post(verify))
}

pub(crate) fn aad(user_id: i64, factor_id: i64) -> Vec<u8> {
    format!("email:{user_id}:{factor_id}").into_bytes()
}

fn code_hash(factor_id: i64, code: &str) -> String {
    let digits: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    sha256_hex(&format!("{factor_id}:{digits}"))
}

/// 6 uniformly random digits (rejection sampling, no modulo bias).
pub(crate) fn new_code() -> String {
    loop {
        let mut b = [0u8; 4];
        getrandom::getrandom(&mut b).expect("OS RNG");
        let n = u32::from_le_bytes(b);
        if n < 4_294_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

/// `c***@example.org`: enough to recognise, not to read off a shoulder.
fn mask(address: &str) -> String {
    match address.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}***@{domain}")
        }
        None => "***".into(),
    }
}

/// A plain address an outside mailbox can receive, or why not. The instance's own mail
/// domain (the IdP tenant's `email_domain`) is refused: those mailboxes sit behind this login.
fn check_address(raw: &str, own_domain: Option<&str>) -> Result<String, &'static str> {
    let a = raw.trim();
    let bad = || "That doesn't look like an email address.";
    if a.len() < 3 || a.len() > 254 {
        return Err(bad());
    }
    if a.chars()
        .any(|c| c.is_whitespace() || c.is_control() || "<>\"(),;:[]\\".contains(c))
    {
        return Err(bad());
    }
    let (local, domain) = a.split_once('@').ok_or_else(bad)?;
    if local.is_empty() || local.len() > 64 || domain.contains('@') {
        return Err(bad());
    }
    let domain = domain.to_ascii_lowercase();
    if !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') {
        return Err(bad());
    }
    if let Some(own) = own_domain.map(str::to_ascii_lowercase)
        && (domain == own || domain.ends_with(&format!(".{own}")))
    {
        return Err("Use an address outside n3xu5: your n3xu5 mailbox needs this sign-in to open.");
    }
    Ok(format!("{local}@{domain}"))
}

fn own_mail_domain(state: &AppState, t: &Tenant) -> Option<String> {
    state
        .0
        .config
        .tenants
        .iter()
        .find(|c| c.domain.eq_ignore_ascii_case(t.domain.as_str()))
        .and_then(|c| c.email_domain.clone())
}

enum Sent {
    Ok,
    Cooldown,
    Failed,
}

/// Store a fresh code for `factor_id` and mail it. Refuses within the cooldown.
async fn send_code(
    state: &AppState,
    db: &SqlitePool,
    factor_id: i64,
    to: &str,
    enrolling: bool,
) -> Result<Sent, AppError> {
    let recent: Option<i64> = sqlx::query_scalar(
        "SELECT sent_at FROM email_codes WHERE factor_id = ? AND sent_at > unixepoch() - ?",
    )
    .bind(factor_id)
    .bind(state.0.config.limits.sign_in.email_code_resend_secs)
    .fetch_optional(db)
    .await?;
    if recent.is_some() {
        return Ok(Sent::Cooldown);
    }
    let code = new_code();
    sqlx::query(
        "INSERT INTO email_codes (factor_id, code_hash, expires_at, attempts, sent_at)
         VALUES (?, ?, unixepoch() + ?, 0, unixepoch())
         ON CONFLICT (factor_id) DO UPDATE SET code_hash = excluded.code_hash,
             expires_at = excluded.expires_at, attempts = 0, sent_at = excluded.sent_at",
    )
    .bind(factor_id)
    .bind(code_hash(factor_id, &code))
    .bind(CODE_TTL_SECS)
    .execute(db)
    .await?;
    let (subject, text) = if enrolling {
        (
            "Confirm this address for n3xu5 sign-in".to_string(),
            format!(
                "Your code is {code}. It works once, for 10 minutes.\n\n\
                 Someone (hopefully you) asked to get n3xu5 sign-in codes at this address. \
                 If that wasn't you, ignore this mail: nothing changes without the code."
            ),
        )
    } else {
        (
            "Your n3xu5 sign-in code".to_string(),
            format!(
                "Your code is {code}. It works once, for 10 minutes.\n\n\
                 Never give it to anyone. n3xu5 will never ask you for it.\n\
                 If you didn't just sign in to n3xu5, someone knows your password: change it."
            ),
        )
    };
    match state
        .0
        .mailer
        .send(Message {
            to: to.to_string(),
            subject,
            text,
            ..Message::default()
        })
        .await
    {
        Ok(()) => Ok(Sent::Ok),
        Err(e) => {
            tracing::warn!(error = %e, "email code not sent");
            // A code nobody received mustn't block a retry for the cooldown.
            sqlx::query("DELETE FROM email_codes WHERE factor_id = ?")
                .bind(factor_id)
                .execute(db)
                .await?;
            Ok(Sent::Failed)
        }
    }
}

/// Spend the factor's live code if `code` matches; a wrong code uses up one try.
async fn spend(
    db: &SqlitePool,
    l: &crate::limits::SignInLimits,
    factor_id: i64,
    code: &str,
) -> Result<bool, AppError> {
    let hit: Option<i64> = sqlx::query_scalar(
        "DELETE FROM email_codes
          WHERE factor_id = ? AND code_hash = ? AND expires_at > unixepoch() AND attempts < ?
          RETURNING factor_id",
    )
    .bind(factor_id)
    .bind(code_hash(factor_id, code))
    .bind(l.email_code_tries)
    .fetch_optional(db)
    .await?;
    if hit.is_some() {
        return Ok(true);
    }
    sqlx::query("UPDATE email_codes SET attempts = attempts + 1 WHERE factor_id = ?")
        .bind(factor_id)
        .execute(db)
        .await?;
    Ok(false)
}

#[derive(sqlx::FromRow)]
struct EmailFactor {
    id: i64,
    secret_sealed: Option<Vec<u8>>,
}

/// The address an email factor holds (unsealed).
fn address(state: &AppState, user_id: i64, f: &EmailFactor) -> Option<String> {
    let sealed = f.secret_sealed.as_deref()?;
    let plain = state.0.seal.open(sealed, &aad(user_id, f.id))?;
    String::from_utf8(plain).ok()
}

// ── pages ────────────────────────────────────────────────────────────────────────────────

#[derive(Template)]
#[template(path = "idp/email_new.html")]
struct NewPage<'a> {
    host: &'a str,
    address: &'a str,
    label: &'a str,
    error: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "idp/email_code.html")]
struct CodePage<'a> {
    host: &'a str,
    /// Where the code is posted.
    action: &'a str,
    factor_id: Option<i64>,
    masked: String,
    /// Where "send another" posts (`None` at enrolment: start again instead).
    resend: Option<&'a str>,
    step_up_for: Option<&'a str>,
    error: Option<&'a str>,
}

fn new_page_with(
    host: &str,
    address: &str,
    label: &str,
    status: StatusCode,
    error: &str,
) -> Response {
    page(
        status,
        NewPage {
            host,
            address,
            label,
            error: Some(error),
        }
        .render(),
    )
}

/// Is the email factor available to this session at all?
fn available(state: &AppState, s: &IdpSession) -> bool {
    state.0.mailer.is_on() && s.permits(Method::EmailCode)
}

async fn new_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !available(&state, &s) {
        return redirect("/");
    }
    page(
        StatusCode::OK,
        NewPage {
            host: t.domain.as_str(),
            address: "",
            label: "",
            error: None,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct EnrolForm {
    #[serde(default)]
    address: String,
    #[serde(default)]
    label: String,
}

async fn enrol(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<EnrolForm>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !available(&state, &s) {
        return redirect("/");
    }
    let label: String = f.label.trim().chars().take(40).collect();
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return new_page_with(
            host,
            &f.address,
            &label,
            StatusCode::TOO_MANY_REQUESTS,
            "slow down",
        );
    }
    let address = match check_address(&f.address, own_mail_domain(&state, &t).as_deref()) {
        Ok(a) => a,
        Err(why) => return new_page_with(host, &f.address, &label, StatusCode::OK, why),
    };
    let result: Result<Option<i64>, AppError> = async {
        let has: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM user_factors WHERE user_id = ? AND method = 'email_code' AND confirmed = 1",
        )
        .bind(s.user_id)
        .fetch_one(&db)
        .await?;
        if has > 0 {
            return Ok(None);
        }
        sqlx::query(
            "DELETE FROM user_factors WHERE user_id = ? AND method = 'email_code' AND confirmed = 0",
        )
        .bind(s.user_id)
        .execute(&db)
        .await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO user_factors (user_id, method, label) VALUES (?, 'email_code', ?) RETURNING id",
        )
        .bind(s.user_id)
        .bind(&label)
        .fetch_one(&db)
        .await?;
        sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
            .bind(state.0.seal.seal(address.as_bytes(), &aad(s.user_id, id)))
            .bind(id)
            .execute(&db)
            .await?;
        Ok(Some(id))
    }
    .await;
    let factor_id = match result {
        Ok(Some(id)) => id,
        Ok(None) => {
            return new_page_with(
                host,
                "",
                &label,
                StatusCode::CONFLICT,
                "You already get codes by email. Remove that address first to use another.",
            );
        }
        Err(e) => return e.into_response(),
    };
    match send_code(&state, &db, factor_id, &address, true).await {
        Ok(Sent::Ok | Sent::Cooldown) => code_page(
            host,
            "/factors/email/confirm",
            Some(factor_id),
            &address,
            None,
            None,
            None,
        ),
        Ok(Sent::Failed) => new_page_with(
            host,
            &address,
            &label,
            StatusCode::BAD_GATEWAY,
            "We couldn't send to that address just now. Check it, or try again later.",
        ),
        Err(e) => e.into_response(),
    }
}

fn code_page(
    host: &str,
    action: &str,
    factor_id: Option<i64>,
    address: &str,
    resend: Option<&str>,
    step_up_for: Option<&str>,
    error: Option<&str>,
) -> Response {
    page(
        StatusCode::OK,
        CodePage {
            host,
            action,
            factor_id,
            masked: mask(address),
            resend,
            step_up_for,
            error,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct CodeForm {
    #[serde(default)]
    factor_id: Option<i64>,
    #[serde(default)]
    code: String,
}

async fn confirm(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<CodeForm>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let Some(factor_id) = f.factor_id else {
        return redirect("/factors/email/new");
    };
    let pending: Option<EmailFactor> = match sqlx::query_as(
        "SELECT id, secret_sealed FROM user_factors
          WHERE id = ? AND user_id = ? AND method = 'email_code' AND confirmed = 0",
    )
    .bind(factor_id)
    .bind(s.user_id)
    .fetch_optional(&db)
    .await
    {
        Ok(p) => p,
        Err(e) => return AppError::from(e).into_response(),
    };
    let Some(addr) = pending.as_ref().and_then(|p| address(&state, s.user_id, p)) else {
        return redirect("/factors/email/new");
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return code_page(
            host,
            "/factors/email/confirm",
            Some(factor_id),
            &addr,
            None,
            None,
            Some("slow down"),
        );
    }
    match spend(&db, &state.0.config.limits.sign_in, factor_id, &f.code).await {
        Ok(true) => {}
        Ok(false) => {
            return code_page(
                host,
                "/factors/email/confirm",
                Some(factor_id),
                &addr,
                None,
                None,
                Some(
                    "That code didn't work, or it expired. Check the newest mail, or start again.",
                ),
            );
        }
        Err(e) => return e.into_response(),
    }
    if let Err(e) = sqlx::query("UPDATE user_factors SET confirmed = 1 WHERE id = ?")
        .bind(factor_id)
        .execute(&db)
        .await
    {
        return AppError::from(e).into_response();
    }
    crate::idp::enrolled(&state, &db, host, &s, "email_code").await
}

/// The member's confirmed email factor, if any.
async fn login_factor(db: &SqlitePool, user_id: i64) -> Result<Option<EmailFactor>, AppError> {
    Ok(sqlx::query_as(
        "SELECT id, secret_sealed FROM user_factors
          WHERE user_id = ? AND method = 'email_code' AND confirmed = 1 ORDER BY id LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?)
}

async fn send_login_code(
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
    let s = match crate::idp::require(&db, &headers, &["second_factor"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !available(&state, &s) {
        return redirect("/verify");
    }
    let factor = match login_factor(&db, s.user_id).await {
        Ok(Some(f)) => f,
        Ok(None) => return redirect("/verify"),
        Err(e) => return e.into_response(),
    };
    let Some(addr) = address(&state, s.user_id, &factor) else {
        return AppError::Internal("email factor unreadable".into()).into_response();
    };
    // Sending costs a token from the same bucket as every sign-in attempt.
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return code_page(
            host,
            "/verify/email",
            None,
            &addr,
            Some("/verify/email/send"),
            s.step_up_for.as_deref(),
            Some("slow down"),
        );
    }
    let note = match send_code(&state, &db, factor.id, &addr, false).await {
        Ok(Sent::Ok) => None,
        Ok(Sent::Cooldown) => {
            Some("We sent a code less than a minute ago. Use that one, or wait a moment.")
        }
        Ok(Sent::Failed) => {
            Some("We couldn't send the code just now. Try again, or use another way.")
        }
        Err(e) => return e.into_response(),
    };
    code_page(
        host,
        "/verify/email",
        None,
        &addr,
        Some("/verify/email/send"),
        s.step_up_for.as_deref(),
        note,
    )
}

async fn verify(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<CodeForm>,
) -> Response {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["second_factor"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !available(&state, &s) {
        return redirect("/verify");
    }
    let factor = match login_factor(&db, s.user_id).await {
        Ok(Some(f)) => f,
        Ok(None) => return redirect("/verify"),
        Err(e) => return e.into_response(),
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        let addr = address(&state, s.user_id, &factor).unwrap_or_default();
        return code_page(
            host,
            "/verify/email",
            None,
            &addr,
            Some("/verify/email/send"),
            s.step_up_for.as_deref(),
            Some("slow down"),
        );
    }
    match spend(&db, &state.0.config.limits.sign_in, factor.id, &f.code).await {
        Ok(true) => crate::idp::complete_response(&state, &db, &s, "email_code").await,
        Ok(false) => {
            crate::idp::wrong_factor(
                &state,
                &db,
                host,
                &s,
                "That email code didn't work, or it expired. Ask for a new one.",
            )
            .await
        }
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(
            check_address(" Carol@Example.ORG ", None),
            Ok("Carol@example.org".into())
        );
        for bad in [
            "",
            "a@b",
            "@example.org",
            "a@@example.org",
            "a b@example.org",
            "a@example.",
            "<a@example.org>",
            "a@.example.org",
        ] {
            assert!(check_address(bad, None).is_err(), "{bad:?}");
        }
        let own = Some("n3xu5.art");
        assert!(
            check_address("carol@n3xu5.art", own).is_err(),
            "behind this login"
        );
        assert!(check_address("carol@savug.n3xu5.art", own).is_err());
        assert!(
            check_address("carol@notn3xu5.art", own).is_ok(),
            "only the domain itself and subdomains"
        );
    }

    #[test]
    fn codes_and_masking() {
        for _ in 0..200 {
            let c = new_code();
            assert_eq!(c.len(), 6);
            assert!(c.bytes().all(|b| b.is_ascii_digit()));
        }
        assert_eq!(code_hash(7, "123 456"), code_hash(7, "123456"));
        assert_ne!(
            code_hash(7, "123456"),
            code_hash(8, "123456"),
            "bound to the factor"
        );
        assert_eq!(mask("carol@example.org"), "c***@example.org");
    }
}
