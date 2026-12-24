//! Password recovery, chosen by each member (Nova, 2026-10-30). At the IdP, the only place a
//! password is ever typed:
//!
//! - **`/recovery`**: the member picks which ways back in they trust.
//! - **`/security/recovery?scope=…`**: a project's managers (or an admin) limit which ways its
//!   members may keep. The strictest of a member's projects wins.
//! - **`/recover`**: setting a new password with one of them, signed out.
//!
//! **Methods**, strongest and most operator-blind first:
//! - `codes`: a second-factor recovery code (spent by the reset);
//! - `pgp`: decrypt a challenge encrypted to the account's PGP key;
//! - `email`: a code sent to the outside address of a confirmed email sign-in factor. Weaker:
//!   whoever controls that mailbox controls the account (D-21);
//! - `admin`: a one-time link an admin issues from `/admin/members`. The admin still sees no
//!   data, but whoever holds the link can take the account until it expires.
//!
//! **Defaults** (no choice recorded): codes and PGP on, email and admin off. A method also needs
//! its prerequisite (codes left, a key, a confirmed email factor).
//!
//! **A reset** sets the password only, so the second factor still applies at the next sign-in.
//! It also ends every IdP and app session, spends any outstanding tokens, and, if the member has
//! an email sign-in factor, tells that address. Every attempt shares the login rate limit.
//! Failures all read the same ("That didn't work"). Handles are public in n3xu5 (pages, posts),
//! so the PGP step showing a challenge or not isn't treated as a secret.

use askama::Template;
use axum::Router;
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use n3xu5_auth::recovery;
use n3xu5_pgp::{Cert, Format, Payload};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::ClientIp;
use crate::error::AppError;
use crate::idp::{IdpHost, new_token, now_secs, origin_ok, page, require};
use crate::mailer::Message;
use crate::ratelimit::Bucket;
use crate::session::sha256_hex;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/recovery", get(settings).post(settings_save))
        .route("/security/recovery", get(policy_page).post(policy_save))
        .route("/recover", get(start))
        .route("/recover/code", post(with_code))
        .route("/recover/pgp", post(pgp_start))
        .route("/recover/pgp/finish", post(pgp_finish))
        .route("/recover/email", post(email_start))
        .route("/recover/email/finish", post(email_finish))
        .route("/recover/link", get(link_page).post(link_finish))
}

const TOKEN_TTL_SECS: i64 = 15 * 60;
const LINK_TTL_SECS: i64 = 24 * 3600;

// ── methods and who may use which ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryMethod {
    Codes,
    Pgp,
    Email,
    Admin,
}

impl RecoveryMethod {
    pub const ALL: [RecoveryMethod; 4] = [Self::Codes, Self::Pgp, Self::Email, Self::Admin];

    pub fn name(self) -> &'static str {
        match self {
            Self::Codes => "codes",
            Self::Pgp => "pgp",
            Self::Email => "email",
            Self::Admin => "admin",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Codes => "A recovery code",
            Self::Pgp => "Your PGP key",
            Self::Email => "A code to your outside email",
            Self::Admin => "A one-time link from an admin",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Codes => {
                "One of the single-use codes you saved when you set up a second factor. Using one for this spends it."
            }
            Self::Pgp => {
                "Decrypt a challenge encrypted to the PGP key on your account. Only whoever holds your private key can."
            }
            Self::Email => {
                "A code sent to the address you set up for email sign-in codes. Weaker: whoever controls that mailbox can take over your account."
            }
            Self::Admin => {
                "An admin makes a link that lets you set a new password. They still can't see your data, but anyone who gets the link could take over your account until it expires (24 hours)."
            }
        }
    }

    fn default_on(self) -> bool {
        matches!(self, Self::Codes | Self::Pgp)
    }
}

/// One method as it stands for one member.
pub struct MethodState {
    pub method: RecoveryMethod,
    /// The member's choice (or the default).
    pub chosen: bool,
    /// Why it can't be used yet, if it can't.
    pub unavailable: Option<&'static str>,
    /// Projects whose policy doesn't allow it.
    pub blocked_by: Vec<String>,
}

impl MethodState {
    pub fn effective(&self) -> bool {
        self.chosen && self.unavailable.is_none() && self.blocked_by.is_empty()
    }
}

pub async fn methods_for(db: &SqlitePool, user_id: i64) -> Result<Vec<MethodState>, AppError> {
    let choices: Vec<(String, i64)> =
        sqlx::query_as("SELECT method, enabled FROM recovery_choices WHERE user_id = ?")
            .bind(user_id)
            .fetch_all(db)
            .await?;
    let codes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ? AND used_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(db)
    .await?;
    let has_key: Option<String> = sqlx::query_scalar("SELECT pgp_pubkey FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .flatten();
    let email: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user_factors WHERE user_id = ? AND method = 'email_code' AND confirmed = 1",
    )
    .bind(user_id)
    .fetch_one(db)
    .await?;
    let policies: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.scope, p.recovery_allowed FROM security_policies p
          JOIN grants g ON g.scope = p.scope AND g.user_id = ?
         WHERE p.recovery_allowed IS NOT NULL ORDER BY p.scope",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(RecoveryMethod::ALL
        .iter()
        .map(|&m| {
            let chosen = choices
                .iter()
                .find(|(name, _)| name == m.name())
                .map_or(m.default_on(), |(_, on)| *on != 0);
            let unavailable = match m {
                RecoveryMethod::Codes if codes == 0 => {
                    Some("you have no recovery codes left (make new ones on your sign-in page)")
                }
                RecoveryMethod::Pgp if has_key.as_deref().is_none_or(str::is_empty) => {
                    Some("there's no PGP key on your account")
                }
                RecoveryMethod::Email if email == 0 => Some("set up email sign-in codes first"),
                _ => None,
            };
            let blocked_by = policies
                .iter()
                .filter(|(_, allowed)| !allowed.split(',').any(|a| a == m.name()))
                .map(|(scope, _)| scope.clone())
                .collect();
            MethodState {
                method: m,
                chosen,
                unavailable,
                blocked_by,
            }
        })
        .collect())
}

pub async fn can_use(db: &SqlitePool, user_id: i64, m: RecoveryMethod) -> Result<bool, AppError> {
    Ok(methods_for(db, user_id)
        .await?
        .iter()
        .any(|s| s.method == m && s.effective()))
}

// ── the member's choices ────────────────────────────────────────────────────────────────

struct Row {
    name: &'static str,
    label: &'static str,
    about: &'static str,
    chosen: bool,
    usable: bool,
    unavailable: Option<&'static str>,
    blocked_by: String,
    effective: bool,
}

#[derive(Template)]
#[template(path = "idp/recovery.html")]
struct SettingsPage<'a> {
    host: &'a str,
    methods: Vec<Row>,
    saved: bool,
    any_on: bool,
}

async fn render_settings(
    host: &str,
    db: &SqlitePool,
    user_id: i64,
    saved: bool,
) -> Result<Response, AppError> {
    let states = methods_for(db, user_id).await?;
    let any_on = states.iter().any(MethodState::effective);
    let methods = states
        .iter()
        .map(|s| Row {
            name: s.method.name(),
            label: s.method.label(),
            about: s.method.about(),
            chosen: s.chosen,
            usable: s.blocked_by.is_empty(),
            unavailable: s.unavailable,
            blocked_by: s.blocked_by.join(", "),
            effective: s.effective(),
        })
        .collect();
    Ok(page(
        StatusCode::OK,
        SettingsPage {
            host,
            methods,
            saved,
            any_on,
        }
        .render(),
    ))
}

async fn settings(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let db = state.db().await;
    let s = match require(&db, &headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    render_settings(t.domain.as_str(), &db, s.user_id, false).await
}

async fn settings_save(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    if !origin_ok(&headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let db = state.db().await;
    let s = match require(&db, &headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let on: Vec<String> = crate::util::form_pairs(&body)
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    let current = methods_for(&db, s.user_id).await?;
    for m in RecoveryMethod::ALL {
        // A method a project blocks shows as disabled, so the form never sends it: keep the
        // member's own choice for when they leave the project.
        if current
            .iter()
            .any(|c| c.method == m && !c.blocked_by.is_empty())
        {
            continue;
        }
        sqlx::query(
            "INSERT INTO recovery_choices (user_id, method, enabled) VALUES (?, ?, ?)
             ON CONFLICT (user_id, method) DO UPDATE SET enabled = excluded.enabled",
        )
        .bind(s.user_id)
        .bind(m.name())
        .bind(on.iter().any(|n| n == m.name()))
        .execute(&db)
        .await?;
    }
    render_settings(t.domain.as_str(), &db, s.user_id, true).await
}

// ── a project's limits ──────────────────────────────────────────────────────────────────

#[derive(Template)]
#[template(path = "idp/recovery_policy.html")]
struct PolicyPage<'a> {
    host: &'a str,
    scope: &'a str,
    methods: Vec<(&'static str, &'static str, bool)>,
    saved: bool,
}

#[derive(Deserialize)]
struct ScopeQuery {
    #[serde(default)]
    scope: String,
}

async fn may_edit(
    db: &SqlitePool,
    headers: &HeaderMap,
    scope: &str,
) -> Result<Result<(), Response>, AppError> {
    let s = match require(db, headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return Ok(Err(*r)),
    };
    if crate::security::editable_scopes(db, &s)
        .await?
        .iter()
        .any(|x| x == scope)
    {
        Ok(Ok(()))
    } else {
        Ok(Err(AppError::new(
            StatusCode::FORBIDDEN,
            "not a project you manage",
        )
        .into_response()))
    }
}

async fn render_policy(
    host: &str,
    db: &SqlitePool,
    scope: &str,
    saved: bool,
) -> Result<Response, AppError> {
    let allowed: Option<Option<String>> =
        sqlx::query_scalar("SELECT recovery_allowed FROM security_policies WHERE scope = ?")
            .bind(scope)
            .fetch_optional(db)
            .await?;
    let allowed = allowed.flatten();
    let methods = RecoveryMethod::ALL
        .iter()
        .map(|m| {
            let on = allowed
                .as_deref()
                .is_none_or(|a| a.split(',').any(|x| x == m.name()));
            (m.name(), m.label(), on)
        })
        .collect();
    Ok(page(
        StatusCode::OK,
        PolicyPage {
            host,
            scope,
            methods,
            saved,
        }
        .render(),
    ))
}

async fn policy_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ScopeQuery>,
) -> Result<Response, AppError> {
    let db = state.db().await;
    if let Err(r) = may_edit(&db, &headers, &q.scope).await? {
        return Ok(r);
    }
    render_policy(t.domain.as_str(), &db, &q.scope, false).await
}

async fn policy_save(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    if !origin_ok(&headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let fields: Vec<(String, String)> = crate::util::form_pairs(&body);
    let scope = fields
        .iter()
        .find(|(k, _)| k == "scope")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let db = state.db().await;
    if let Err(r) = may_edit(&db, &headers, &scope).await? {
        return Ok(r);
    }
    let allowed: Vec<&str> = RecoveryMethod::ALL
        .iter()
        .map(|m| m.name())
        .filter(|n| fields.iter().any(|(k, _)| k == n))
        .collect();
    // Everything allowed is the same as no limit.
    let stored = (allowed.len() < RecoveryMethod::ALL.len()).then(|| allowed.join(","));
    let has_policy: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM security_policies WHERE scope = ?")
            .bind(&scope)
            .fetch_optional(&db)
            .await?;
    if has_policy.is_some() {
        sqlx::query("UPDATE security_policies SET recovery_allowed = ? WHERE scope = ?")
            .bind(&stored)
            .bind(&scope)
            .execute(&db)
            .await?;
    } else if stored.is_some() {
        // A recovery limit with otherwise the instance defaults: store those defaults too.
        let floor = state.floor(n3xu5_core::Role::User);
        sqlx::query(
            "INSERT INTO security_policies (scope, second_factor, allowed, max_session_secs, reauth_within_secs, recovery_allowed)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&scope)
        .bind(floor.second_factor.as_str())
        .bind(floor.allowed().to_csv())
        .bind(i64::from(floor.max_session_secs))
        .bind(floor.reauth_within_secs.map(i64::from))
        .bind(&stored)
        .execute(&db)
        .await?;
    }
    render_policy(t.domain.as_str(), &db, &scope, true).await
}

// ── /recover ────────────────────────────────────────────────────────────────────────────

pub enum Step {
    Start,
    Pgp(String, Option<String>),
    Email(String),
    Link(String),
}

#[derive(Template)]
#[template(path = "idp/recover.html")]
struct RecoverPage<'a> {
    host: &'a str,
    step: Step,
    error: Option<&'a str>,
    notice: Option<&'a str>,
    done: bool,
}

fn show(host: &str, status: StatusCode, step: Step, error: Option<&str>) -> Response {
    page(
        status,
        RecoverPage {
            host,
            step,
            error,
            notice: None,
            done: false,
        }
        .render(),
    )
}

const DIDNT_WORK: &str = "That didn't work. Check the details and try again.";

async fn start(IdpHost(t): IdpHost) -> Response {
    show(t.domain.as_str(), StatusCode::OK, Step::Start, None)
}

#[derive(Deserialize, Default)]
struct ResetForm {
    #[serde(default)]
    handle: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    next: String,
    #[serde(default)]
    confirm: String,
    #[serde(default)]
    auth_salt: String,
}

/// The checks every POST shares: Origin, then the login rate limit.
async fn gate(host: &str, state: &AppState, headers: &HeaderMap, ip: &str) -> Option<Response> {
    if !origin_ok(headers) {
        return Some(AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response());
    }
    if !state.limiters().await.allow(Bucket::Auth, ip) {
        return Some(show(
            host,
            StatusCode::TOO_MANY_REQUESTS,
            Step::Start,
            Some("slow down"),
        ));
    }
    None
}

fn password_problem(f: &ResetForm) -> Option<&'static str> {
    if f.next.chars().count() < 12 {
        Some("new password: 12+ chars")
    } else if f.next != f.confirm {
        Some("new passwords do not match")
    } else {
        None
    }
}

async fn user_by_handle(db: &SqlitePool, handle: &str) -> Result<Option<i64>, AppError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM users WHERE handle = ? COLLATE NOCASE AND disabled = 0")
            .bind(handle.trim())
            .fetch_optional(db)
            .await?,
    )
}

/// Set the password, end every session, spend every outstanding token, and tell the member's
/// outside address if they have one.
async fn reset(
    host: &str,
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    via: RecoveryMethod,
    next: &str,
    auth_salt: &str,
) -> Result<Response, AppError> {
    let mut tx = db.begin().await?;
    let Some(enrolled) = crate::split::enroll(state, next, auth_salt) else {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "could not save that password",
        ));
    };
    sqlx::query("UPDATE users SET pass_hash = ?, auth_salt = ?, auth_v = ? WHERE id = ?")
        .bind(&enrolled.pass_hash)
        .bind(&enrolled.salt)
        .bind(enrolled.v)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    for sql in [
        "DELETE FROM idp_sessions WHERE user_id = ?",
        "DELETE FROM sessions WHERE user_id = ?",
        "DELETE FROM recovery_tokens WHERE user_id = ?",
        "DELETE FROM oidc_refresh WHERE user_id = ?",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    tracing::info!(user_id, method = via.name(), "password reset by recovery");
    if let Some(to) = outside_address(state, db, user_id).await? {
        let _ = state
            .0
            .mailer
            .send(Message {
                to,
                subject: "Your n3xu5 password was changed".into(),
                text: format!(
                    "Your n3xu5 password was just reset ({}), and every device was signed out.\n\n\
                     If that was you, there's nothing to do. If it wasn't, someone could use that \
                     way into your account: sign in if you still can, change your recovery choices, \
                     and tell an admin.",
                    via.label().to_lowercase()
                ),
                ..Message::default()
            })
            .await;
    }
    Ok(page(
        StatusCode::OK,
        RecoverPage {
            host,
            step: Step::Start,
            error: None,
            notice: None,
            done: true,
        }
        .render(),
    ))
}

/// The outside address of a confirmed email sign-in factor.
pub(crate) async fn outside_address(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
) -> Result<Option<String>, AppError> {
    let f: Option<(i64, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT id, secret_sealed FROM user_factors WHERE user_id = ? AND method = 'email_code' AND confirmed = 1
          ORDER BY id LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(f.and_then(|(id, sealed)| {
        let plain = state
            .0
            .seal
            .open(&sealed?, &crate::email_code::aad(user_id, id))?;
        String::from_utf8(plain).ok()
    }))
}

async fn with_code(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<ResetForm>,
) -> Result<Response, AppError> {
    let host = t.domain.as_str();
    if let Some(r) = gate(host, &state, &headers, &ip).await {
        return Ok(r);
    }
    if let Some(p) = password_problem(&f) {
        return Ok(show(host, StatusCode::OK, Step::Start, Some(p)));
    }
    let db = state.db().await;
    let Some(uid) = user_by_handle(&db, &f.handle).await? else {
        return Ok(show(host, StatusCode::OK, Step::Start, Some(DIDNT_WORK)));
    };
    if !can_use(&db, uid, RecoveryMethod::Codes).await? {
        return Ok(show(host, StatusCode::OK, Step::Start, Some(DIDNT_WORK)));
    }
    let spent = sqlx::query(
        "UPDATE recovery_codes SET used_at = unixepoch() WHERE user_id = ? AND code_hash = ? AND used_at IS NULL",
    )
    .bind(uid)
    .bind(recovery::hash(&f.code))
    .execute(&db)
    .await?;
    if spent.rows_affected() != 1 {
        return Ok(show(host, StatusCode::OK, Step::Start, Some(DIDNT_WORK)));
    }
    reset(
        host,
        &state,
        &db,
        uid,
        RecoveryMethod::Codes,
        &f.next,
        &f.auth_salt,
    )
    .await
}

async fn issue_token(
    db: &SqlitePool,
    user_id: i64,
    m: RecoveryMethod,
    token: &str,
    ttl: i64,
    by: Option<i64>,
) -> Result<(), AppError> {
    sqlx::query("DELETE FROM recovery_tokens WHERE user_id = ? AND method = ?")
        .bind(user_id)
        .bind(m.name())
        .execute(db)
        .await?;
    sqlx::query(
        "INSERT INTO recovery_tokens (user_id, method, token_hash, expires_at, created_by)
         VALUES (?, ?, ?, unixepoch() + ?, ?)",
    )
    .bind(user_id)
    .bind(m.name())
    .bind(sha256_hex(&format!("{user_id}:{}", token.trim())))
    .bind(ttl)
    .bind(by)
    .execute(db)
    .await?;
    Ok(())
}

/// The member's outstanding token for `m` matches `given` (counting failures).
async fn token_ok(
    db: &SqlitePool,
    attempts_allowed: i64,
    user_id: i64,
    m: RecoveryMethod,
    given: &str,
) -> Result<bool, AppError> {
    let row: Option<(i64, String, i64)> = sqlx::query_as(
        "SELECT id, token_hash, attempts FROM recovery_tokens
          WHERE user_id = ? AND method = ? AND expires_at > unixepoch()",
    )
    .bind(user_id)
    .bind(m.name())
    .fetch_optional(db)
    .await?;
    let Some((id, hash, attempts)) = row else {
        return Ok(false);
    };
    if hash == sha256_hex(&format!("{user_id}:{}", given.trim())) {
        return Ok(true);
    }
    if attempts + 1 >= attempts_allowed {
        sqlx::query("DELETE FROM recovery_tokens WHERE id = ?")
            .bind(id)
            .execute(db)
            .await?;
    } else {
        sqlx::query("UPDATE recovery_tokens SET attempts = attempts + 1 WHERE id = ?")
            .bind(id)
            .execute(db)
            .await?;
    }
    Ok(false)
}

async fn pgp_start(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<ResetForm>,
) -> Result<Response, AppError> {
    let host = t.domain.as_str();
    if let Some(r) = gate(host, &state, &headers, &ip).await {
        return Ok(r);
    }
    let db = state.db().await;
    let handle = f.handle.trim().to_string();
    let mut challenge = None;
    if let Some(uid) = user_by_handle(&db, &handle).await?
        && can_use(&db, uid, RecoveryMethod::Pgp).await?
    {
        let key: Option<String> = sqlx::query_scalar("SELECT pgp_pubkey FROM users WHERE id = ?")
            .bind(uid)
            .fetch_one(&db)
            .await?;
        if let Some(cert) = key.as_deref().and_then(|k| Cert::from_armored(k).ok()) {
            let nonce = new_token();
            let now = now_secs() as i64;
            if let Ok(ct) =
                n3xu5_pgp::encrypt(&[&cert], Payload::Text(&nonce), Format::Armored, now)
            {
                issue_token(&db, uid, RecoveryMethod::Pgp, &nonce, TOKEN_TTL_SECS, None).await?;
                challenge = String::from_utf8(ct).ok();
            }
        }
    }
    Ok(show(
        host,
        StatusCode::OK,
        Step::Pgp(handle, challenge),
        None,
    ))
}

async fn finish_with_token(
    host: &str,
    state: &AppState,
    ip: &str,
    headers: &HeaderMap,
    f: &ResetForm,
    m: RecoveryMethod,
    again: Step,
) -> Result<Response, AppError> {
    if let Some(r) = gate(host, state, headers, ip).await {
        return Ok(r);
    }
    if let Some(p) = password_problem(f) {
        return Ok(show(host, StatusCode::OK, again, Some(p)));
    }
    let db = state.db().await;
    let Some(uid) = user_by_handle(&db, &f.handle).await? else {
        return Ok(show(host, StatusCode::OK, again, Some(DIDNT_WORK)));
    };
    if !can_use(&db, uid, m).await?
        || !token_ok(
            &db,
            state.0.config.limits.sign_in.recover_attempts,
            uid,
            m,
            &f.code,
        )
        .await?
    {
        return Ok(show(host, StatusCode::OK, again, Some(DIDNT_WORK)));
    }
    reset(host, state, &db, uid, m, &f.next, &f.auth_salt).await
}

async fn pgp_finish(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<ResetForm>,
) -> Result<Response, AppError> {
    let again = Step::Pgp(f.handle.trim().to_string(), None);
    finish_with_token(
        t.domain.as_str(),
        &state,
        &ip,
        &headers,
        &f,
        RecoveryMethod::Pgp,
        again,
    )
    .await
}

async fn email_start(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<ResetForm>,
) -> Result<Response, AppError> {
    let host = t.domain.as_str();
    if let Some(r) = gate(host, &state, &headers, &ip).await {
        return Ok(r);
    }
    let db = state.db().await;
    let handle = f.handle.trim().to_string();
    if let Some(uid) = user_by_handle(&db, &handle).await?
        && can_use(&db, uid, RecoveryMethod::Email).await?
        && let Some(to) = outside_address(&state, &db, uid).await?
    {
        // One code per minute at most.
        let recent: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM recovery_tokens WHERE user_id = ? AND method = 'email' AND created_at > unixepoch() - 60",
        )
        .bind(uid)
        .fetch_optional(&db)
        .await?;
        if recent.is_none() {
            let code = crate::email_code::new_code();
            issue_token(&db, uid, RecoveryMethod::Email, &code, TOKEN_TTL_SECS, None).await?;
            let _ = state
                .0
                .mailer
                .send(Message {
                    to,
                    subject: "Your n3xu5 password recovery code".into(),
                    text: format!(
                        "Your code is {code}. It works once, for 15 minutes, to set a new password.\n\n\
                         If you didn't ask for this, someone knows your handle and that this address \
                         can recover your account. Nothing changes without the code; consider \
                         switching email recovery off."
                    ),
                    ..Message::default()
                })
                .await;
        }
    }
    Ok(show(host, StatusCode::OK, Step::Email(handle), None))
}

async fn email_finish(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<ResetForm>,
) -> Result<Response, AppError> {
    let again = Step::Email(f.handle.trim().to_string());
    finish_with_token(
        t.domain.as_str(),
        &state,
        &ip,
        &headers,
        &f,
        RecoveryMethod::Email,
        again,
    )
    .await
}

// ── admin-issued links ──────────────────────────────────────────────────────────────────

/// A one-time link for `user_id`, if they allow admin recovery: `<idp origin>/recover/link?t=…`.
pub async fn issue_admin_link(
    db: &SqlitePool,
    idp_origin: &str,
    user_id: i64,
    admin_id: i64,
) -> Result<Option<String>, AppError> {
    if !can_use(db, user_id, RecoveryMethod::Admin).await? {
        return Ok(None);
    }
    // The token names the member, so the link alone is enough: `<user_id>.<random>`.
    let token = format!("{user_id}.{}", new_token());
    issue_token(
        db,
        user_id,
        RecoveryMethod::Admin,
        &token,
        LINK_TTL_SECS,
        Some(admin_id),
    )
    .await?;
    Ok(Some(format!("{idp_origin}/recover/link?t={token}")))
}

#[derive(Deserialize)]
struct LinkQuery {
    #[serde(default)]
    t: String,
}

async fn link_page(IdpHost(t): IdpHost, Query(q): Query<LinkQuery>) -> Response {
    show(t.domain.as_str(), StatusCode::OK, Step::Link(q.t), None)
}

async fn link_finish(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(mut f): Form<ResetForm>,
) -> Result<Response, AppError> {
    let host = t.domain.as_str();
    let again = Step::Link(f.code.clone());
    let Some(uid) = f
        .code
        .split_once('.')
        .and_then(|(id, _)| id.parse::<i64>().ok())
    else {
        return Ok(show(host, StatusCode::OK, again, Some(DIDNT_WORK)));
    };
    let handle: Option<String> = sqlx::query_scalar("SELECT handle FROM users WHERE id = ?")
        .bind(uid)
        .fetch_optional(&state.db().await)
        .await?;
    f.handle = handle.unwrap_or_default();
    finish_with_token(
        t.domain.as_str(),
        &state,
        &ip,
        &headers,
        &f,
        RecoveryMethod::Admin,
        again,
    )
    .await
}
