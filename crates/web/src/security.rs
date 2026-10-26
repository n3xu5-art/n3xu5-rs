//! Per-project security requirements at the IdP (RS-22f, D-22). The rules themselves are in
//! `n3xu5_core::security`; this module stores policies, lets a project's managers edit them,
//! and enforces them when a member signs in to one of the project's apps.
//!
//! - **Who edits:** a project's managers (a grant on its scope at level `manage`, which in the
//!   reference *is* the ownership record) and instance admins.
//! - **Projects only tighten:** a policy looser than the members' floor in any field is refused,
//!   with the reasons. The floor itself is config (`[security]`).
//! - **Enforcement** (`enforce`): at `/oidc/authorize`, for the client's `require_scope`. The
//!   member's floor and the project's policy combine (strictest of each field), and a session
//!   that falls short is asked to **step up** (use or enrol a qualifying factor, or sign in
//!   again), not refused. A step-up can be abandoned ("Not now"), which only undoes the step-up.
//! - **Suggestions** come from facts about the project and are never enforced. Two facts, a
//!   public mail alias and an encrypted space, aren't known until mail and files are ported, so
//!   they're `false` for now.

use askama::Template;
use axum::Router;
use axum::extract::{Form, Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use n3xu5_core::Role;
use n3xu5_core::security::{
    Decision, Method, Methods, ProjectFacts, Requirements, SecondFactor, check, suggestions,
};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::AppError;
use crate::idp::{IdpHost, IdpSession, current, message, now_secs, origin_ok, page, redirect};
use crate::session::sha256_hex;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/security", get(list))
        .route("/security/policy", get(policy_page).post(policy_save))
        .route("/security/policy/delete", post(policy_delete))
        .route("/step-up/cancel", post(step_up_cancel))
}

// ── storage ──────────────────────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct PolicyRow {
    second_factor: String,
    allowed: String,
    max_session_secs: i64,
    reauth_within_secs: Option<i64>,
}

impl PolicyRow {
    fn requirements(&self) -> Option<Requirements> {
        Some(Requirements::new(
            self.second_factor.parse().ok()?,
            Methods::parse_csv(&self.allowed).ok()?,
            u32::try_from(self.max_session_secs).ok()?,
            match self.reauth_within_secs {
                Some(r) => Some(u32::try_from(r).ok()?),
                None => None,
            },
        ))
    }
}

/// A project's stored policy. A row that no longer parses is an error, never "no policy":
/// failing open would silently drop a project's requirements.
pub async fn load_policy(db: &SqlitePool, scope: &str) -> Result<Option<Requirements>, AppError> {
    let row: Option<PolicyRow> = sqlx::query_as(
        "SELECT second_factor, allowed, max_session_secs, reauth_within_secs
           FROM security_policies WHERE scope = ?",
    )
    .bind(scope)
    .fetch_optional(db)
    .await?;
    match row {
        None => Ok(None),
        Some(r) => r
            .requirements()
            .map(Some)
            .ok_or_else(|| AppError::Internal(format!("security policy {scope:?} is unreadable"))),
    }
}

/// Second-factor methods the member could use right now: confirmed factors, plus recovery
/// codes while any are left.
pub async fn enrolled_methods(db: &SqlitePool, user_id: i64) -> Result<Methods, AppError> {
    let methods: Vec<String> =
        sqlx::query_scalar("SELECT method FROM user_factors WHERE user_id = ? AND confirmed = 1")
            .bind(user_id)
            .fetch_all(db)
            .await?;
    let codes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ? AND used_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(db)
    .await?;
    let mut m: Methods = methods.iter().filter_map(|n| n.parse().ok()).collect();
    if codes > 0 {
        m = m.with(Method::RecoveryCode);
    }
    Ok(m)
}

/// Scopes this member manages (a `manage` grant).
pub(crate) async fn managed_scopes(
    db: &SqlitePool,
    s: &IdpSession,
) -> Result<Vec<String>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT scope FROM grants WHERE user_id = ? AND level = 'manage' ORDER BY scope",
    )
    .bind(s.user_id)
    .fetch_all(db)
    .await?)
}

/// Scopes whose policy this member may edit: the ones they manage, or, for an admin, every
/// scope the instance knows (granted, required by a client, or already with a policy).
async fn editable_scopes(db: &SqlitePool, s: &IdpSession) -> Result<Vec<String>, AppError> {
    if s.role != "admin" {
        return managed_scopes(db, s).await;
    }
    Ok(sqlx::query_scalar(
        "SELECT scope FROM grants
         UNION SELECT require_scope FROM sso_clients WHERE require_scope != ''
         UNION SELECT scope FROM security_policies
         ORDER BY 1",
    )
    .fetch_all(db)
    .await?)
}

async fn facts(db: &SqlitePool, scope: &str) -> Result<ProjectFacts, AppError> {
    let count = |sql: &'static str| async move {
        sqlx::query_scalar::<_, i64>(sql)
            .bind(scope)
            .fetch_one(db)
            .await
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
    };
    Ok(ProjectFacts {
        members: count("SELECT COUNT(*) FROM grants WHERE scope = ?").await?,
        managers: count("SELECT COUNT(*) FROM grants WHERE scope = ? AND level = 'manage'").await?,
        public_mail_alias: false,
        oidc_clients: count(
            "SELECT COUNT(*) FROM sso_clients WHERE require_scope = ? AND oidc = 1",
        )
        .await?,
        encrypted_space: false,
    })
}

// ── enforcement ──────────────────────────────────────────────────────────────────────────

/// Check a full IdP session against the member's floor and `scope`'s policy (if any). `None`:
/// go ahead. Otherwise the response that starts the step-up; afterwards the member comes back
/// to `return_to` (an `/oidc/authorize?…` URL), where this runs again.
pub(crate) async fn enforce(
    state: &AppState,
    db: &SqlitePool,
    s: &IdpSession,
    scope: &str,
    asking: &str,
    return_to: &str,
) -> Result<Option<Response>, AppError> {
    let role: Role = s.role.parse().unwrap_or(Role::User);
    let policy = if scope.is_empty() {
        None
    } else {
        load_policy(db, scope).await?
    };
    let req = Requirements::effective(state.floor(role), policy.iter());
    let enrolled = enrolled_methods(db, s.user_id).await?;
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    match check(&s.auth_state(enrolled), &req, now) {
        Decision::Allow => Ok(None),
        Decision::Reauthenticate => {
            sqlx::query("DELETE FROM idp_sessions WHERE token_hash = ?")
                .bind(&s.token_hash)
                .execute(db)
                .await?;
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            q.append_pair("return_to", return_to);
            let mut res = redirect(&format!("/login?{}", q.finish()));
            res.headers_mut().insert(
                SET_COOKIE,
                axum::http::HeaderValue::from_static(
                    "n3xu5_idp=; Max-Age=0; Path=/; Secure; HttpOnly; SameSite=Lax",
                ),
            );
            Ok(Some(res))
        }
        Decision::StepUp(methods) => {
            demote(db, s, "second_factor", methods, asking, return_to).await?;
            Ok(Some(redirect("/verify")))
        }
        Decision::Enroll(methods) => {
            // Passkeys arrive with 22d; until then a passkey-only requirement can't be met here.
            let can_enrol =
                methods.contains(Method::Totp) || methods.contains(Method::PgpChallenge);
            if !can_enrol {
                return Ok(Some(message(
                    &s_host(state),
                    StatusCode::FORBIDDEN,
                    "A passkey is required",
                    &format!(
                        "{asking} requires a passkey, and n3xu5 can't register passkeys yet. Ask the project's managers, or try again once passkeys are available."
                    ),
                    "/",
                )));
            }
            demote(db, s, "enroll", methods, asking, return_to).await?;
            Ok(Some(redirect("/")))
        }
    }
}

fn s_host(state: &AppState) -> String {
    state
        .0
        .config
        .tenants
        .iter()
        .find(|t| t.kind == crate::config::TenantKind::Idp)
        .map(|t| t.domain.clone())
        .unwrap_or_default()
}

/// Put a full session into a step-up: `stage` until a qualifying factor is used or enrolled.
async fn demote(
    db: &SqlitePool,
    s: &IdpSession,
    stage: &str,
    methods: Methods,
    asking: &str,
    return_to: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE idp_sessions SET stage = ?, required_methods = ?, step_up_for = ?, return_to = ?,
                failed_attempts = 0
          WHERE token_hash = ? AND stage = 'full'",
    )
    .bind(stage)
    .bind(methods.to_csv())
    .bind(asking)
    .bind(return_to)
    .bind(&s.token_hash)
    .execute(db)
    .await?;
    Ok(())
}

/// "Not now": undo a step-up, back to the full session it came from. Only a step-up can be
/// undone; the second factor owed at login (no `required_methods`) can't be skipped this way.
async fn step_up_cancel(
    IdpHost(_): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let Some(tok) = crate::session::token(&headers, crate::idp::COOKIE) else {
        return redirect("/login");
    };
    match sqlx::query(
        "UPDATE idp_sessions SET stage = 'full', required_methods = NULL, step_up_for = NULL,
                return_to = NULL, failed_attempts = 0
          WHERE token_hash = ? AND required_methods IS NOT NULL AND expires_at > unixepoch()",
    )
    .bind(sha256_hex(&tok))
    .execute(&state.db().await)
    .await
    {
        Ok(_) => redirect("/"),
        Err(e) => AppError::from(e).into_response(),
    }
}

// ── management ───────────────────────────────────────────────────────────────────────────

/// A full session that may edit security requirements, or where to send them instead.
async fn editor(
    db: &SqlitePool,
    headers: &HeaderMap,
) -> Result<(IdpSession, Vec<String>), Box<Response>> {
    let s = match current(db, headers).await {
        Ok(Some(s)) if s.stage == "full" => s,
        Ok(Some(_)) => return Err(Box::new(redirect("/"))),
        Ok(None) => return Err(Box::new(redirect("/login"))),
        Err(e) => return Err(Box::new(e.into_response())),
    };
    match editable_scopes(db, &s).await {
        Ok(scopes) => Ok((s, scopes)),
        Err(e) => Err(Box::new(e.into_response())),
    }
}

#[derive(Template)]
#[template(path = "idp/security_list.html")]
struct ListPage<'a> {
    host: &'a str,
    scopes: Vec<(String, bool)>,
}

async fn list(IdpHost(t): IdpHost, State(state): State<AppState>, headers: HeaderMap) -> Response {
    let db = state.db().await;
    let (_, scopes) = match editor(&db, &headers).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let mut rows = Vec::new();
    for scope in scopes {
        match load_policy(&db, &scope).await {
            Ok(p) => rows.push((scope, p.is_some())),
            Err(e) => return e.into_response(),
        }
    }
    page(
        StatusCode::OK,
        ListPage {
            host: t.domain.as_str(),
            scopes: rows,
        }
        .render(),
    )
}

struct MethodBox {
    name: &'static str,
    label: &'static str,
    checked: bool,
}

struct SuggestionView {
    advice: &'static str,
    reason: String,
}

#[derive(Template)]
#[template(path = "idp/security_policy.html")]
struct PolicyPage<'a> {
    host: &'a str,
    scope: &'a str,
    has_policy: bool,
    level: &'static str,
    levels: Vec<(&'static str, &'static str)>,
    methods: Vec<MethodBox>,
    max_session_hours: u32,
    reauth_minutes: String,
    floor: String,
    errors: Vec<String>,
    saved: bool,
    suggestions: Vec<SuggestionView>,
}

const METHOD_LABELS: [(Method, &str); 4] = [
    (Method::Totp, "Authenticator app"),
    (Method::RecoveryCode, "Recovery codes"),
    (Method::EmailCode, "Email codes"),
    (Method::PgpChallenge, "PGP key"),
];

fn describe_floor(f: &Requirements) -> String {
    let mut s = format!(
        "Members need {}; sessions last at most {} h",
        f.second_factor.describe(),
        f.max_session_secs / 3600
    );
    if let Some(r) = f.reauth_within_secs {
        s.push_str(&format!(
            "; sensitive access needs a sign-in within {} min",
            r / 60
        ));
    }
    s.push('.');
    s
}

#[allow(clippy::too_many_arguments)]
fn render_policy(
    host: &str,
    scope: &str,
    has_policy: bool,
    req: &Requirements,
    floor: &Requirements,
    facts: &ProjectFacts,
    errors: Vec<String>,
    saved: bool,
) -> Response {
    let status = if errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    page(
        status,
        PolicyPage {
            host,
            scope,
            has_policy,
            level: req.second_factor.as_str(),
            levels: SecondFactor::ALL
                .into_iter()
                .map(|l| (l.as_str(), l.describe()))
                .collect(),
            methods: METHOD_LABELS
                .into_iter()
                .map(|(m, label)| MethodBox {
                    name: m.as_str(),
                    label,
                    checked: req.allowed().contains(m),
                })
                .collect(),
            max_session_hours: req.max_session_secs / 3600,
            reauth_minutes: req
                .reauth_within_secs
                .map(|r| (r / 60).to_string())
                .unwrap_or_default(),
            floor: describe_floor(floor),
            errors,
            saved,
            suggestions: suggestions(facts, req)
                .into_iter()
                .map(|s| SuggestionView {
                    advice: s.advice,
                    reason: s.reason,
                })
                .collect(),
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct ScopeQuery {
    #[serde(default)]
    scope: String,
    #[serde(default)]
    saved: Option<String>,
}

async fn policy_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ScopeQuery>,
) -> Response {
    let db = state.db().await;
    let (_, scopes) = match editor(&db, &headers).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    if !scopes.contains(&q.scope) {
        return AppError::not_found().into_response();
    }
    let floor = state.0.floor_members;
    let (policy, facts) = match (load_policy(&db, &q.scope).await, facts(&db, &q.scope).await) {
        (Ok(p), Ok(f)) => (p, f),
        (Err(e), _) | (_, Err(e)) => return e.into_response(),
    };
    render_policy(
        t.domain.as_str(),
        &q.scope,
        policy.is_some(),
        &policy.unwrap_or(floor),
        &floor,
        &facts,
        Vec::new(),
        q.saved.is_some(),
    )
}

#[derive(Deserialize)]
struct PolicyForm {
    #[serde(default)]
    scope: String,
    #[serde(default)]
    second_factor: String,
    #[serde(default)]
    allow_totp: Option<String>,
    #[serde(default)]
    allow_recovery_code: Option<String>,
    #[serde(default)]
    allow_email_code: Option<String>,
    #[serde(default)]
    allow_pgp_challenge: Option<String>,
    #[serde(default)]
    max_session_hours: String,
    #[serde(default)]
    reauth_minutes: String,
}

async fn policy_save(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<PolicyForm>,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let (s, scopes) = match editor(&db, &headers).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    if !scopes.contains(&f.scope) {
        return AppError::not_found().into_response();
    }
    let floor = state.0.floor_members;
    let facts = match facts(&db, &f.scope).await {
        Ok(x) => x,
        Err(e) => return e.into_response(),
    };
    let mut errors = Vec::new();
    let level = f.second_factor.parse::<SecondFactor>().unwrap_or_else(|_| {
        errors.push("choose a second-factor level".to_string());
        floor.second_factor
    });
    let mut allowed = Methods::NONE;
    for (on, m) in [
        (&f.allow_totp, Method::Totp),
        (&f.allow_recovery_code, Method::RecoveryCode),
        (&f.allow_email_code, Method::EmailCode),
        (&f.allow_pgp_challenge, Method::PgpChallenge),
    ] {
        if on.is_some() {
            allowed = allowed.with(m);
        }
    }
    let hours = match f.max_session_hours.trim().parse::<u32>() {
        Ok(h) if (1..=24 * 365).contains(&h) => h,
        _ => {
            errors.push("session length must be a whole number of hours, at least 1".to_string());
            floor.max_session_secs / 3600
        }
    };
    let reauth = match f.reauth_minutes.trim() {
        "" => None,
        m => match m.parse::<u32>() {
            Ok(m) if m >= 1 && m * 60 <= hours * 3600 => Some(m * 60),
            _ => {
                errors.push(
                    "the recent sign-in window must be at least 1 minute and no longer than a session"
                        .to_string(),
                );
                None
            }
        },
    };
    let req = Requirements::new(level, allowed, hours * 3600, reauth);
    errors.extend(req.loosens(&floor).iter().map(ToString::to_string));
    let host = t.domain.as_str();
    if !errors.is_empty() {
        let has = matches!(load_policy(&db, &f.scope).await, Ok(Some(_)));
        return render_policy(host, &f.scope, has, &req, &floor, &facts, errors, false);
    }
    let saved = sqlx::query(
        "INSERT INTO security_policies
             (scope, second_factor, allowed, max_session_secs, reauth_within_secs, updated_by)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (scope) DO UPDATE SET second_factor = excluded.second_factor,
             allowed = excluded.allowed, max_session_secs = excluded.max_session_secs,
             reauth_within_secs = excluded.reauth_within_secs,
             updated_by = excluded.updated_by, updated_at = unixepoch()",
    )
    .bind(&f.scope)
    .bind(req.second_factor.as_str())
    .bind(req.allowed().to_csv())
    .bind(i64::from(req.max_session_secs))
    .bind(req.reauth_within_secs.map(i64::from))
    .bind(s.user_id)
    .execute(&db)
    .await;
    match saved {
        Ok(_) => {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            q.append_pair("scope", &f.scope).append_pair("saved", "1");
            redirect(&format!("/security/policy?{}", q.finish()))
        }
        Err(e) => AppError::from(e).into_response(),
    }
}

async fn policy_delete(
    IdpHost(_): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<ScopeQuery>,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let (_, scopes) = match editor(&db, &headers).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    if !scopes.contains(&f.scope) {
        return AppError::not_found().into_response();
    }
    match sqlx::query("DELETE FROM security_policies WHERE scope = ?")
        .bind(&f.scope)
        .execute(&db)
        .await
    {
        Ok(_) => redirect("/security"),
        Err(e) => AppError::from(e).into_response(),
    }
}
