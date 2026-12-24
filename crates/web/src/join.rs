//! `/join`: redeeming an invite (RS-23). The reference's `joinPage` / `doRegister` rules, moved
//! to the IdP, because a password is only ever typed there (`tasks/00-RESTACK.md` § Identity).
//! On an app site `/join` redirects here with its query, so invite links minted by the
//! reference (`https://<site>/join?code=…`) keep working.
//!
//! The rules are the reference's: handle `^[a-z0-9_-]{2,32}$`, password 12+ characters, an
//! unused unexpired invite, a PGP public key optional for members but required for crew and
//! needing an encryption subkey (the crew sign-in challenge is encrypted to it). The invite's
//! scope becomes a `read` grant and its group a membership. With `[join] open` (Nova, 11-04),
//! anyone may join as a plain member without an invite, capped per hour instance-wide. Unlike
//! the reference, the form
//! shares the login rate limit, and a successful join doesn't sign you in: you sign in next,
//! the ordinary way.

use askama::Template;
use axum::Router;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{Method, StatusCode};
use axum::response::Response;
use axum::routing::any;

use crate::config::TenantKind;
use crate::error::AppError;
use crate::idp::{IdpHost, now_secs, origin_ok, page};
use crate::ratelimit::Bucket;
use crate::session::sha256_hex;
use crate::state::AppState;
use crate::{ClientIp, Tenant};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/join", any(join))
        .route("/join/finish", axum::routing::get(finish_page).post(finish))
}

struct Welcome {
    handle: String,
    role: String,
}

#[derive(Template)]
#[template(path = "idp/join.html")]
struct JoinPage<'a> {
    host: &'a str,
    /// Open sign-up: the invite field is optional.
    open: bool,
    code: &'a str,
    error: Option<&'a str>,
    welcome: Option<Welcome>,
}

#[derive(Default)]
struct JoinForm {
    invite: String,
    handle: String,
    password: String,
    auth_salt: String,
    pgp_pubkey: String,
}

async fn join(State(state): State<AppState>, req: Request) -> Result<Response, AppError> {
    let (mut parts, body) = req.into_parts();
    let tenant = parts.extensions.get::<Tenant>().cloned();
    let Some(t) = tenant.filter(|t| t.kind == TenantKind::Idp) else {
        // An app site: invites are redeemed at its IdP.
        let site = crate::rp::RpSite::from_request_parts(&mut parts, &state).await?;
        let query = parts
            .uri
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        return Ok(crate::apps::redirect(&format!(
            "https://{}/join{query}",
            site.idp_domain()
        )));
    };
    let host = t.domain.as_str();
    let open = state.0.config.join.open;
    let render = |status: StatusCode, code: &str, error: Option<&str>, welcome: Option<Welcome>| {
        page(
            status,
            JoinPage {
                host,
                open,
                code,
                error,
                welcome,
            }
            .render(),
        )
    };
    if parts.method == Method::GET || parts.method == Method::HEAD {
        let code = crate::util::query_pairs(&parts.uri)
            .into_iter()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v)
            .unwrap_or_default();
        return Ok(render(StatusCode::OK, &code, None, None));
    }
    if parts.method != Method::POST {
        return Err(AppError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method not allowed",
        ));
    }
    if !origin_ok(&parts.headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let ip = parts
        .extensions
        .get::<ClientIp>()
        .map(|c| c.0.clone())
        .unwrap_or_default();
    let bytes = axum::body::to_bytes(body, 64 * 1024)
        .await
        .map_err(|_| AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "too large"))?;
    let mut f = JoinForm::default();
    for (k, v) in crate::util::form_pairs(&bytes) {
        match k.as_str() {
            "invite" => f.invite = v,
            "handle" => f.handle = v,
            "password" => f.password = v,
            "auth_salt" => f.auth_salt = v,
            "pgp_pubkey" => f.pgp_pubkey = v,
            _ => {}
        }
    }
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return Ok(render(
            StatusCode::TOO_MANY_REQUESTS,
            &f.invite,
            Some("slow down"),
            None,
        ));
    }
    match register(&state, &f).await? {
        Ok(welcome) => Ok(render(StatusCode::OK, "", None, Some(welcome))),
        Err(e) => Ok(render(StatusCode::OK, &f.invite, Some(e), None)),
    }
}

const NO_ENCRYPTION_SUBKEY: &str = "this pgp key has no encryption subkey — it can sign but the login challenge can't be encrypted to it. Generate one with `gpg --quick-generate-key \"you <you@example.com>\" default default 2y` (or add an encryption subkey to this one) and try again.";

fn valid_handle(h: &str) -> bool {
    (2..=32).contains(&h.len())
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(sqlx::FromRow)]
struct Invite {
    code_hash: String,
    role: String,
    scope: Option<String>,
    group_id: Option<i64>,
    created_by: Option<i64>,
}

/// `doRegister`: the member, or the reference's error message.
async fn register(
    state: &AppState,
    f: &JoinForm,
) -> Result<Result<Welcome, &'static str>, AppError> {
    let join = &state.0.config.join;
    let open_signup = join.open && f.invite.trim().is_empty();
    if (f.invite.is_empty() && !open_signup) || f.handle.is_empty() || f.password.is_empty() {
        return Ok(Err("invite, handle, password required"));
    }
    if let Some(problem) = handle_problem(state, &f.handle).await? {
        return Ok(Err(problem));
    }
    // JS `length` counts UTF-16 units; for the 12-character floor, chars is the stricter count.
    if f.password.chars().count() < 12 {
        return Ok(Err("password: 12+ chars"));
    }
    let db = state.db().await;
    if open_signup {
        return open_register(
            state,
            &db,
            f,
            join.open_per_hour,
            state.0.config.files.open_signup_quota,
        )
        .await;
    }
    let inv: Option<Invite> = sqlx::query_as(
        "SELECT code_hash, role, scope, group_id, created_by FROM invites
          WHERE code_hash = ? AND used_by IS NULL
            AND (expires_at IS NULL OR expires_at > unixepoch())",
    )
    .bind(sha256_hex(f.invite.trim()))
    .fetch_optional(&db)
    .await?;
    let Some(inv) = inv else {
        return Ok(Err("invalid or used invite"));
    };
    let pubkey = f.pgp_pubkey.trim();
    let fpr = match pgp_fingerprint(pubkey) {
        Ok(fpr) => fpr,
        Err(e) => return Ok(Err(e)),
    };
    if inv.role == "crew" && fpr.is_none() {
        return Ok(Err("crew invites require a pgp public key"));
    }

    let Some(enrolled) = crate::split::enroll(state, &f.password, &f.auth_salt) else {
        return Ok(Err("could not save that password"));
    };
    let mut tx = db.begin().await?;
    let inserted: Result<i64, sqlx::Error> = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, auth_salt, auth_v, role, pgp_pubkey, pgp_fpr, invited_by, js_enabled)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1) RETURNING id",
    )
    .bind(&f.handle)
    .bind(&enrolled.pass_hash)
    .bind(&enrolled.salt)
    .bind(enrolled.v)
    .bind(&inv.role)
    .bind((!pubkey.is_empty()).then_some(pubkey))
    .bind(&fpr)
    .bind(inv.created_by)
    .fetch_one(&mut *tx)
    .await;
    let id = match inserted {
        Ok(id) => id,
        Err(e) if e.to_string().contains("UNIQUE") => return Ok(Err("handle taken")),
        Err(e) => return Err(e.into()),
    };
    // Claimed only if still unused, so two joins racing on one code can't both succeed (the
    // loser's transaction, and its new account, are rolled back).
    let claimed =
        sqlx::query("UPDATE invites SET used_by = ? WHERE code_hash = ? AND used_by IS NULL")
            .bind(id)
            .bind(&inv.code_hash)
            .execute(&mut *tx)
            .await?;
    if claimed.rows_affected() == 0 {
        return Ok(Err("invalid or used invite"));
    }
    if let Some(scope) = inv.scope.as_ref().filter(|s| !s.is_empty()) {
        sqlx::query(
            "INSERT INTO grants (user_id, scope, level, granted_by) VALUES (?, ?, 'read', ?)",
        )
        .bind(id)
        .bind(scope)
        .bind(inv.created_by)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(group) = inv.group_id {
        sqlx::query("INSERT OR IGNORE INTO group_members (group_id, user_id) VALUES (?, ?)")
            .bind(group)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Ok(Welcome {
        handle: f.handle.clone(),
        role: inv.role,
    }))
}

/// Why a handle can't be taken, before anyone looks for an account with it: the shape, then
/// the reserved and retired lists. Invites, open sign-up and joining through a provider
/// (`upstream`, RS-127) all ask this.
pub(crate) async fn handle_problem(
    state: &AppState,
    handle: &str,
) -> Result<Option<&'static str>, AppError> {
    if !valid_handle(handle) {
        return Ok(Some("handle: 2-32 chars, alnum/_/-"));
    }
    if state.reserved_handle(handle) || state.retired_handle(handle).await? {
        return Ok(Some("that handle is reserved"));
    }
    Ok(None)
}

/// An optional armored PGP public key: its fingerprint, or why it can't be used.
fn pgp_fingerprint(pubkey: &str) -> Result<Option<String>, &'static str> {
    if pubkey.is_empty() {
        return Ok(None);
    }
    let Ok(cert) = n3xu5_pgp::Cert::from_armored(pubkey) else {
        return Err("unreadable pgp key");
    };
    if !cert.can_encrypt(now_secs() as i64) {
        return Err(NO_ENCRYPTION_SUBKEY);
    }
    Ok(Some(cert.fingerprint()))
}

/// Open sign-up's checks before an account is made, for a password join and a join through a
/// provider alike: the instance-wide cap per rolling hour, then the optional PGP key. The key's
/// fingerprint, or the reason to refuse.
pub(crate) async fn open_checks(
    db: &sqlx::SqlitePool,
    per_hour: i64,
    pubkey: &str,
) -> Result<Result<Option<String>, &'static str>, AppError> {
    let recent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE joined_open = 1 AND created_at > unixepoch() - 3600",
    )
    .fetch_one(db)
    .await?;
    if recent >= per_hour {
        return Ok(Err(
            "lots of people are joining right now: please try again in an hour",
        ));
    }
    Ok(pgp_fingerprint(pubkey))
}

/// An open sign-up's account as stored: a plain member, `joined_open = 1`, no invite, no grants.
pub(crate) struct OpenMember<'a> {
    pub handle: &'a str,
    pub pass_hash: &'a str,
    pub auth_salt: Option<&'a str>,
    pub auth_v: i64,
    /// Already trimmed and checked by [`open_checks`]; empty for none.
    pub pgp_pubkey: &'a str,
    pub pgp_fpr: Option<&'a str>,
    pub files_quota: Option<i64>,
}

/// Stores an [`OpenMember`]: its id, or "handle taken".
pub(crate) async fn insert_open<'e, E>(
    db: E,
    m: &OpenMember<'_>,
) -> Result<Result<i64, &'static str>, AppError>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let inserted: Result<i64, sqlx::Error> = sqlx::query_scalar(
        "INSERT INTO users (js_enabled, handle, pass_hash, auth_salt, auth_v, role, pgp_pubkey, pgp_fpr, joined_open, files_quota) VALUES (1, ?, ?, ?, ?, 'user', ?, ?, 1, ?) RETURNING id",
    )
    .bind(m.handle)
    .bind(m.pass_hash)
    .bind(m.auth_salt)
    .bind(m.auth_v)
    .bind((!m.pgp_pubkey.is_empty()).then_some(m.pgp_pubkey))
    .bind(m.pgp_fpr)
    .bind(m.files_quota)
    .fetch_one(db)
    .await;
    match inserted {
        Ok(id) => Ok(Ok(id)),
        Err(e) if e.to_string().contains("UNIQUE") => Ok(Err("handle taken")),
        Err(e) => Err(e.into()),
    }
}

/// Open sign-up: a plain member, no invite, no grants. Capped instance-wide per hour.
async fn open_register(
    state: &AppState,
    db: &sqlx::SqlitePool,
    f: &JoinForm,
    per_hour: i64,
    quota: Option<i64>,
) -> Result<Result<Welcome, &'static str>, AppError> {
    let pubkey = f.pgp_pubkey.trim();
    let fpr = match open_checks(db, per_hour, pubkey).await? {
        Ok(fpr) => fpr,
        Err(e) => return Ok(Err(e)),
    };
    let Some(enrolled) = crate::split::enroll(state, &f.password, &f.auth_salt) else {
        return Ok(Err("could not save that password"));
    };
    let member = OpenMember {
        handle: &f.handle,
        pass_hash: &enrolled.pass_hash,
        auth_salt: enrolled.salt.as_deref(),
        auth_v: enrolled.v,
        pgp_pubkey: pubkey,
        pgp_fpr: fpr.as_deref(),
        files_quota: quota,
    };
    Ok(insert_open(db, &member).await?.map(|_| Welcome {
        handle: f.handle.clone(),
        role: "user".into(),
    }))
}

// ── finishing an account an invitation made (MEDIA-LINKS.md §10) ─────────────────────────

#[derive(Template)]
#[template(path = "idp/finish.html")]
struct FinishPage<'a> {
    host: &'a str,
    handle: &'a str,
    token: &'a str,
    error: Option<&'a str>,
    /// Done: where to sign in next.
    next: Option<&'a str>,
}

/// The unfinished account a token from `/watch` is for, while both are good.
async fn finishing(db: &sqlx::SqlitePool, token: &str) -> Result<Option<(i64, String)>, AppError> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.handle FROM account_finishes f JOIN users u ON u.id = f.user_id
          WHERE f.token_hash = ? AND f.expires_at > unixepoch()
            AND u.unfinished = 1 AND u.disabled = 0",
    )
    .bind(sha256_hex(token))
    .fetch_optional(db)
    .await?)
}

fn finish_gone(host: &str) -> Response {
    crate::idp::message(
        host,
        StatusCode::NOT_FOUND,
        "That page ran out",
        "It works once, for 15 minutes. Go back to your films and shows and choose “Choose a password” again.",
        "/",
    )
}

async fn finish_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    uri: axum::http::Uri,
) -> Result<Response, AppError> {
    let host = t.domain.as_str();
    let token = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "t")
        .map(|(_, v)| v)
        .unwrap_or_default();
    let Some((_, handle)) = finishing(&state.db().await, &token).await? else {
        return Ok(finish_gone(host));
    };
    Ok(page(
        StatusCode::OK,
        FinishPage {
            host,
            handle: &handle,
            token: &token,
            error: None,
            next: None,
        }
        .render(),
    ))
}

#[derive(serde::Deserialize)]
struct FinishForm {
    #[serde(default)]
    t: String,
    #[serde(default)]
    handle: String,
    #[serde(default)]
    next: String,
    #[serde(default)]
    confirm: String,
    #[serde(default)]
    auth_salt: String,
}

/// Give the account its password. From here on it is like any other: the invitation's sessions
/// and links stop, and it signs in the ordinary way.
async fn finish(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: axum::http::HeaderMap,
    axum::extract::Form(f): axum::extract::Form<FinishForm>,
) -> Result<Response, AppError> {
    let host = t.domain.as_str();
    if !origin_ok(&headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let handle = f.handle.trim();
    let show = |status: StatusCode, error: Option<&str>, next: Option<&str>| {
        page(
            status,
            FinishPage {
                host,
                handle,
                token: &f.t,
                error,
                next,
            }
            .render(),
        )
    };
    let fail = |status: StatusCode, e: &str| Ok(show(status, Some(e), None));
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return fail(StatusCode::TOO_MANY_REQUESTS, "slow down");
    }
    let db = state.db().await;
    let Some((user, old)) = finishing(&db, &f.t).await? else {
        return Ok(finish_gone(host));
    };
    if handle != old
        && let Some(problem) = handle_problem(&state, handle).await?
    {
        return fail(StatusCode::OK, problem);
    }
    if f.next.chars().count() < 12 {
        return fail(StatusCode::OK, "password: 12+ chars");
    }
    if f.next != f.confirm {
        return fail(StatusCode::OK, "the two passwords do not match");
    }
    let Some(enrolled) = crate::split::enroll(&state, &f.next, &f.auth_salt) else {
        return fail(StatusCode::OK, "could not save that password");
    };
    let mut tx = db.begin().await?;
    let spent = sqlx::query("DELETE FROM account_finishes WHERE token_hash = ? AND user_id = ?")
        .bind(sha256_hex(&f.t))
        .bind(user)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if spent == 0 {
        return Ok(finish_gone(host));
    }
    let set = sqlx::query(
        "UPDATE users SET pass_hash = ?, auth_salt = ?, auth_v = ?, handle = ?, unfinished = 0
          WHERE id = ? AND unfinished = 1",
    )
    .bind(&enrolled.pass_hash)
    .bind(&enrolled.salt)
    .bind(enrolled.v)
    .bind(handle)
    .bind(user)
    .execute(&mut *tx)
    .await;
    match set {
        Ok(r) if r.rows_affected() == 1 => {}
        Ok(_) => return Ok(finish_gone(host)),
        Err(e) if e.to_string().contains("UNIQUE") => {
            return fail(StatusCode::OK, "handle taken");
        }
        Err(e) => return Err(e.into()),
    }
    for sql in [
        "DELETE FROM account_finishes WHERE user_id = ?",
        // Every way in that whoever invited them could have used.
        "DELETE FROM media_invites WHERE user_id = ?",
        "DELETE FROM sessions WHERE user_id = ?",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(user)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let site = state
        .0
        .config
        .tenants
        .iter()
        .find(|c| c.kind == TenantKind::Coop && c.idp.as_deref() == Some(host))
        .map(|c| format!("{}/watch", state.origin(c.domain.as_str())))
        .unwrap_or_else(|| "/login".into());
    Ok(show(StatusCode::OK, None, Some(&site)))
}
