//! `/admin` and the admin operations (RS-31): the reference's `adminWeb`, its `ADMIN_OPS`
//! (`POST /auth/{invite,group,group/member,group/alias,elevate,grant,grant/revoke,email,project,ledger}`)
//! and the admin ticket API. Byte-identical to the reference, with two deliberate exceptions:
//!
//! - **Invite links point at the IdP** (`https://<idp>/join?code=…`), because the password is
//!   chosen there and nowhere else (`tasks/00-RESTACK.md` § Identity). The co-op site's own
//!   `/join` redirects there, so links minted by the reference keep working.
//! - **"Onboard crew" and "reset credentials" aren't offered.** The reference generated the
//!   member's PGP *private* key on the server and showed the admin a temporary password, and
//!   neither may happen here. Their replacements wait on Nova's decision
//!   (`tasks/TASKS.md` RS-31).
//!
//! Every op runs the reference's way: a form POST from the admin page (Origin-checked) runs it
//! and redirects to `/admin?msg=…`; a JSON POST returns its JSON; anything else is
//! `415 json only`.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use n3xu5_core::Role;
use serde_json::{Map, Value};

use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin", any(page))
        .route("/admin/", any(page))
        .route("/auth/invite", post(op_invite))
        .route("/auth/group", post(op_group))
        .route("/auth/group/member", post(op_group_member))
        .route("/auth/group/alias", post(op_group_alias))
        .route("/auth/elevate", post(op_elevate))
        .route("/auth/grant", post(op_grant))
        .route("/auth/grant/revoke", post(op_grant_revoke))
        .route("/auth/email", post(op_email))
        .route("/auth/project", post(op_project))
        .route("/auth/ledger", post(op_ledger))
        .route("/api/admin/tickets", get(api_tickets))
        .route("/api/admin/ticket/reply", post(api_ticket_reply))
        .route("/api/admin/ticket/status", post(api_ticket_status))
}

// ── ordered JSON (the reference's object-literal key order, JS number formatting) ───────

pub(crate) enum J<'a> {
    Bool(bool),
    Str(&'a str),
    Int(i64),
    /// A value echoed from the request body as given.
    Raw(&'a Value),
}

pub(crate) fn obj(fields: &[(&str, J<'_>)]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(k, v)| {
            let v = match v {
                J::Bool(b) => b.to_string(),
                J::Str(s) => serde_json::to_string(s).unwrap_or_default(),
                J::Int(i) => i.to_string(),
                J::Raw(v) => raw(v),
            };
            format!("{}:{v}", serde_json::to_string(k).unwrap_or_default())
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// A JSON value as `JSON.stringify` writes it (numbers the JavaScript way).
pub(crate) fn raw(v: &Value) -> String {
    match v {
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => n
                .as_f64()
                .map_or_else(|| n.to_string(), super::js::number_to_string),
        },
        Value::Array(a) => format!("[{}]", a.iter().map(raw).collect::<Vec<_>>().join(",")),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!(
                    "{}:{}",
                    serde_json::to_string(k).unwrap_or_default(),
                    raw(v)
                ))
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => other.to_string(),
    }
}

/// What an op did: its JSON body, or an error the reference sends as `{error}` with a status.
pub(crate) enum Op {
    Ok(String),
    Err(StatusCode, &'static str),
}

/// The fields of the request body (form or JSON), as JS sees them after `body(req)`.
pub(crate) type Fields = Map<String, Value>;

pub(crate) fn field<'a>(b: &'a Fields, k: &str) -> Option<&'a Value> {
    b.get(k).filter(|v| !v.is_null())
}

/// JS truthiness.
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `String(v)` for a scalar from the body.
pub(crate) fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => raw(other),
    }
}

fn is_form(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("application/x-www-form-urlencoded"))
}

fn json_body(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn admin_of(app: &App) -> Option<&Session> {
    app.session.as_ref().filter(|s| s.role == Role::Admin)
}

/// The reference's admin-op dispatch: the JSON-only gate, then for a form POST the Origin check,
/// the op, and a redirect to `/admin?msg=…` (the op's `link`, `address`, `name`, `reminder` or
/// `handle`, else `done`; or `error: …`).
async fn run<F, Fut>(
    headers: &HeaderMap,
    body: &Bytes,
    json_route: bool,
    f: F,
) -> Result<Response, AppError>
where
    F: FnOnce(Fields) -> Fut,
    Fut: std::future::Future<Output = Result<Op, AppError>>,
{
    let form = is_form(headers);
    if !form {
        if let Some(refused) = super::json_only(headers) {
            return Ok(refused);
        }
        if !json_route {
            // The reference's JSON switch has no case for it, so it falls through to the
            // worker's plain-text 404.
            return Ok((
                StatusCode::NOT_FOUND,
                [(header::CONTENT_TYPE, "text/plain;charset=UTF-8")],
                "not found",
            )
                .into_response());
        }
        let b: Fields = serde_json::from_slice(body).unwrap_or_default();
        return Ok(match f(b).await? {
            Op::Ok(json) => json_body(StatusCode::OK, json),
            Op::Err(status, msg) => AppError::new(status, msg).into_response(),
        });
    }
    if !origin_ok(headers) {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response());
    }
    let b: Fields = url::form_urlencoded::parse(body)
        .into_owned()
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    let msg = match f(b).await? {
        Op::Err(_, e) => format!("error: {e}"),
        Op::Ok(json) => {
            let v: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
            ["link", "address", "name", "reminder", "handle"]
                .iter()
                .find_map(|k| v.get(*k).filter(|x| truthy(Some(x))).map(|x| text(Some(x))))
                .unwrap_or_else(|| "done".into())
        }
    };
    Ok(super::redirect(&format!(
        "/admin?msg={}",
        super::encode_uri_component(&msg)
    )))
}

const ADMIN_ONLY: Op = Op::Err(StatusCode::FORBIDDEN, "admin only");

fn is_unique(e: &sqlx::Error) -> bool {
    e.to_string().contains("UNIQUE")
}

// ── ops ──────────────────────────────────────────────────────────────────────────────────

async fn op_invite(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let idp = app.site.idp_domain().to_string();
    run(&headers, &body, true, |b| async move {
        let Some(admin) = admin_of(&app) else {
            return Ok(ADMIN_ONLY);
        };
        // JS destructuring defaults: only a missing key gets one, not a `null`.
        let role_v = b
            .get("role")
            .cloned()
            .unwrap_or(Value::String("user".into()));
        let role = text(Some(&role_v));
        if role != "user" && role != "crew" {
            return Ok(Op::Err(StatusCode::BAD_REQUEST, "role must be user|crew"));
        }
        let scope = b.get("scope").cloned().unwrap_or(Value::Null);
        let group = b.get("group").cloned().unwrap_or(Value::Null);
        let db = state.db().await;
        let mut group_id: Option<i64> = None;
        if truthy(Some(&group)) {
            group_id = sqlx::query_scalar("SELECT id FROM mail_groups WHERE name = ?")
                .bind(text(Some(&group)))
                .fetch_optional(&db)
                .await?;
            if group_id.is_none() {
                return Ok(Op::Err(StatusCode::NOT_FOUND, "no such group"));
            }
        }
        let ttl_v = b.get("ttl_days").cloned().unwrap_or(Value::from(7));
        let ttl_days = match &ttl_v {
            Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
            other => text(Some(other)).trim().parse::<f64>().unwrap_or(f64::NAN),
        };
        let code = crate::idp::new_token();
        sqlx::query(
            "INSERT INTO invites (code_hash, role, scope, group_id, created_by, expires_at)
             VALUES (?, ?, ?, ?, ?, unixepoch() + ?)",
        )
        .bind(sha256_hex(&code))
        .bind(&role)
        .bind(if scope.is_null() {
            None
        } else {
            Some(text(Some(&scope)))
        })
        .bind(group_id)
        .bind(admin.user_id.0)
        .bind((ttl_days * 86_400.0) as i64)
        .execute(&db)
        .await?;
        // The password is chosen at the IdP, so that's where the link goes.
        let link = format!("https://{idp}/join?code={code}");
        Ok(Op::Ok(obj(&[
            ("ok", J::Bool(true)),
            ("code", J::Str(&code)),
            ("link", J::Str(&link)),
            ("role", J::Raw(&role_v)),
            ("scope", J::Raw(&scope)),
            ("group", J::Raw(&group)),
            ("expires_in_days", J::Raw(&ttl_v)),
        ])))
    })
    .await
}

fn valid_name(s: &str, max: usize) -> bool {
    (2..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

async fn op_group(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        if admin_of(&app).is_none() {
            return Ok(ADMIN_ONLY);
        }
        let name = text(field(&b, "name"));
        if !truthy(field(&b, "name")) || !valid_name(&name, 32) {
            return Ok(Op::Err(
                StatusCode::BAD_REQUEST,
                "name: 2-32 chars, alnum/_/-",
            ));
        }
        let lower = name.to_lowercase();
        match sqlx::query("INSERT INTO mail_groups (name) VALUES (?)")
            .bind(&lower)
            .execute(&state.db().await)
            .await
        {
            Ok(_) => Ok(Op::Ok(obj(&[
                ("ok", J::Bool(true)),
                ("name", J::Str(&lower)),
            ]))),
            Err(e) if is_unique(&e) => Ok(Op::Err(StatusCode::CONFLICT, "group exists")),
            Err(_) => Ok(Op::Err(StatusCode::INTERNAL_SERVER_ERROR, "failed")),
        }
    })
    .await
}

async fn op_group_member(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        if admin_of(&app).is_none() {
            return Ok(ADMIN_ONLY);
        }
        let db = state.db().await;
        let group: Option<i64> = sqlx::query_scalar("SELECT id FROM mail_groups WHERE name = ?")
            .bind(text(field(&b, "group")))
            .fetch_optional(&db)
            .await?;
        let Some(group_id) = group else {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such group"));
        };
        let user: Option<(i64, Option<String>)> =
            sqlx::query_as("SELECT id, pgp_pubkey FROM users WHERE handle = ?")
                .bind(text(field(&b, "handle")))
                .fetch_optional(&db)
                .await?;
        let Some((user_id, key)) = user else {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such user"));
        };
        if key.as_deref().is_none_or(str::is_empty) {
            return Ok(Op::Err(
                StatusCode::CONFLICT,
                "member needs a pgp key to receive group mail",
            ));
        }
        sqlx::query("INSERT OR IGNORE INTO group_members (group_id, user_id) VALUES (?, ?)")
            .bind(group_id)
            .bind(user_id)
            .execute(&db)
            .await?;
        let (g, h) = (
            b.get("group").cloned().unwrap_or(Value::Null),
            b.get("handle").cloned().unwrap_or(Value::Null),
        );
        Ok(Op::Ok(obj(&[
            ("ok", J::Bool(true)),
            ("group", J::Raw(&g)),
            ("handle", J::Raw(&h)),
        ])))
    })
    .await
}

async fn op_group_alias(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        if admin_of(&app).is_none() {
            return Ok(ADMIN_ONLY);
        }
        let db = state.db().await;
        let group: Option<i64> = sqlx::query_scalar("SELECT id FROM mail_groups WHERE name = ?")
            .bind(text(field(&b, "group")))
            .fetch_optional(&db)
            .await?;
        let Some(group_id) = group else {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such group"));
        };
        let address = text(field(&b, "address"));
        if !truthy(field(&b, "address")) || !address.contains('@') {
            return Ok(Op::Err(StatusCode::BAD_REQUEST, "valid address required"));
        }
        let lower = address.to_lowercase();
        match sqlx::query("INSERT INTO group_aliases (address, group_id) VALUES (?, ?)")
            .bind(&lower)
            .bind(group_id)
            .execute(&db)
            .await
        {
            Ok(_) => {
                let g = b.get("group").cloned().unwrap_or(Value::Null);
                Ok(Op::Ok(obj(&[
                    ("ok", J::Bool(true)),
                    ("group", J::Raw(&g)),
                    ("address", J::Str(&lower)),
                ])))
            }
            Err(e) if is_unique(&e) || e.to_string().contains("PRIMARY") => {
                Ok(Op::Err(StatusCode::CONFLICT, "address taken"))
            }
            Err(_) => Ok(Op::Err(StatusCode::INTERNAL_SERVER_ERROR, "failed")),
        }
    })
    .await
}

async fn op_elevate(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        if admin_of(&app).is_none() {
            return Ok(ADMIN_ONLY);
        }
        let db = state.db().await;
        let user: Option<(i64, Option<String>)> =
            sqlx::query_as("SELECT id, pgp_pubkey FROM users WHERE handle = ?")
                .bind(text(field(&b, "handle")))
                .fetch_optional(&db)
                .await?;
        let Some((id, key)) = user else {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such user"));
        };
        if key.as_deref().is_none_or(str::is_empty) {
            return Ok(Op::Err(
                StatusCode::CONFLICT,
                "user has no pgp key on file — required for crew",
            ));
        }
        sqlx::query("UPDATE users SET role = 'crew' WHERE id = ? AND role = 'user'")
            .bind(id)
            .execute(&db)
            .await?;
        let h = b.get("handle").cloned().unwrap_or(Value::Null);
        Ok(Op::Ok(obj(&[
            ("ok", J::Bool(true)),
            ("handle", J::Raw(&h)),
            ("role", J::Str("crew")),
            ("email_eligible", J::Bool(true)),
        ])))
    })
    .await
}

async fn op_grant(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        let Some(admin) = admin_of(&app) else {
            return Ok(ADMIN_ONLY);
        };
        let db = state.db().await;
        let user: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
            .bind(text(field(&b, "handle")))
            .fetch_optional(&db)
            .await?;
        let Some(user_id) = user else {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such user"));
        };
        let level = field(&b, "level")
            .cloned()
            .unwrap_or(Value::String("read".into()));
        let scope = b.get("scope").cloned().unwrap_or(Value::Null);
        sqlx::query(
            "INSERT INTO grants (user_id, scope, level, granted_by) VALUES (?, ?, ?, ?)
             ON CONFLICT (user_id, scope) DO UPDATE SET level = excluded.level",
        )
        .bind(user_id)
        .bind(if scope.is_null() {
            None
        } else {
            Some(text(Some(&scope)))
        })
        .bind(text(Some(&level)))
        .bind(admin.user_id.0)
        .execute(&db)
        .await?;
        let h = b.get("handle").cloned().unwrap_or(Value::Null);
        Ok(Op::Ok(obj(&[
            ("ok", J::Bool(true)),
            ("handle", J::Raw(&h)),
            ("scope", J::Raw(&scope)),
            ("level", J::Raw(&level)),
        ])))
    })
    .await
}

async fn op_grant_revoke(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        if admin_of(&app).is_none() {
            return Ok(ADMIN_ONLY);
        }
        if !truthy(field(&b, "handle")) || !truthy(field(&b, "scope")) {
            return Ok(Op::Err(
                StatusCode::BAD_REQUEST,
                "handle and scope required",
            ));
        }
        let db = state.db().await;
        let user: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
            .bind(text(field(&b, "handle")))
            .fetch_optional(&db)
            .await?;
        let Some(user_id) = user else {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such user"));
        };
        let r = sqlx::query("DELETE FROM grants WHERE user_id = ? AND scope = ?")
            .bind(user_id)
            .bind(text(field(&b, "scope")))
            .execute(&db)
            .await?;
        if r.rows_affected() == 0 {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such grant"));
        }
        let (h, s) = (
            b.get("handle").cloned().unwrap_or(Value::Null),
            b.get("scope").cloned().unwrap_or(Value::Null),
        );
        Ok(Op::Ok(obj(&[
            ("ok", J::Bool(true)),
            ("handle", J::Raw(&h)),
            ("scope", J::Raw(&s)),
            ("revoked", J::Bool(true)),
        ])))
    })
    .await
}

async fn op_email(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        if admin_of(&app).is_none() {
            return Ok(ADMIN_ONLY);
        }
        if !truthy(field(&b, "handle"))
            || !truthy(field(&b, "address"))
            || !truthy(field(&b, "forward_to"))
        {
            return Ok(Op::Err(
                StatusCode::BAD_REQUEST,
                "handle, address, forward_to required",
            ));
        }
        let db = state.db().await;
        let user: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
            .bind(text(field(&b, "handle")))
            .fetch_optional(&db)
            .await?;
        let Some(user_id) = user else {
            return Ok(Op::Err(StatusCode::NOT_FOUND, "no such user"));
        };
        match sqlx::query("INSERT INTO crew_emails (address, user_id, forward_to) VALUES (?, ?, ?)")
            .bind(text(field(&b, "address")))
            .bind(user_id)
            .bind(text(field(&b, "forward_to")))
            .execute(&db)
            .await
        {
            Ok(_) => {
                let get = |k: &str| b.get(k).cloned().unwrap_or(Value::Null);
                let (h, a, f) = (get("handle"), get("address"), get("forward_to"));
                Ok(Op::Ok(obj(&[
                    ("ok", J::Bool(true)),
                    ("handle", J::Raw(&h)),
                    ("address", J::Raw(&a)),
                    ("forward_to", J::Raw(&f)),
                    (
                        "reminder",
                        J::Str(
                            "verify forward_to in Cloudflare Email Routing or delivery will fail",
                        ),
                    ),
                ])))
            }
            // The baseline's crew_emails_role_guard trigger raises this.
            Err(e) if e.to_string().contains("crew/admin only") => Ok(Op::Err(
                StatusCode::CONFLICT,
                "email addresses are crew/admin only — elevate first",
            )),
            Err(_) => Ok(Op::Err(StatusCode::CONFLICT, "address taken or invalid")),
        }
    })
    .await
}

async fn op_project(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    // Only reachable as an admin form in the reference; a JSON POST finds no route.
    run(&headers, &body, false, |b| async move {
        if admin_of(&app).is_none() {
            return Ok(ADMIN_ONLY);
        }
        let id = text(field(&b, "id"));
        let ok = (2..=40).contains(&id.len())
            && id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
        if !ok {
            return Ok(Op::Err(
                StatusCode::BAD_REQUEST,
                "id: 2-40 lowercase/digits/hyphen",
            ));
        }
        let name = if truthy(field(&b, "name")) {
            text(field(&b, "name"))
        } else {
            id.clone()
        };
        match sqlx::query("INSERT INTO projects (id, name) VALUES (?, ?)")
            .bind(&id)
            .bind(name)
            .execute(&state.db().await)
            .await
        {
            Ok(_) => Ok(Op::Ok(obj(&[("ok", J::Bool(true)), ("name", J::Str(&id))]))),
            Err(e) if is_unique(&e) => Ok(Op::Err(StatusCode::CONFLICT, "project exists")),
            Err(_) => Ok(Op::Err(StatusCode::INTERNAL_SERVER_ERROR, "failed")),
        }
    })
    .await
}

async fn op_ledger(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    run(&headers, &body, true, |b| async move {
        let Some(admin) = admin_of(&app) else {
            return Ok(ADMIN_ONLY);
        };
        super::finances::add_entry(&state, admin, &b).await
    })
    .await
}

// ── the admin ticket API (C2-Panel) ─────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct TicketRow {
    id: i64,
    token: String,
    subject: String,
    status: String,
    contact: String,
    updated_at: i64,
}

async fn api_tickets(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    if admin_of(&app).is_none() {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "admin only").into_response());
    }
    let rows: Vec<TicketRow> = sqlx::query_as(
        "SELECT id, token, subject, status, contact, updated_at FROM tickets
          WHERE status != 'closed' ORDER BY (status = 'open') DESC, updated_at DESC LIMIT 50",
    )
    .fetch_all(&state.db().await)
    .await?;
    let items: Vec<String> = rows
        .iter()
        .map(|t| {
            obj(&[
                ("id", J::Int(t.id)),
                ("token", J::Str(&t.token)),
                ("subject", J::Str(&t.subject)),
                ("status", J::Str(&t.status)),
                ("contact", J::Str(&t.contact)),
                ("updated_at", J::Int(t.updated_at)),
            ])
        })
        .collect();
    Ok(json_body(StatusCode::OK, format!("[{}]", items.join(","))))
}

async fn api_ticket_reply(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if let Some(refused) = super::json_only(&headers) {
        return Ok(refused);
    }
    if admin_of(&app).is_none() {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "admin only").into_response());
    }
    let b: Fields = serde_json::from_slice(&body).unwrap_or_default();
    if !truthy(field(&b, "token")) || !truthy(field(&b, "body")) {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "token and body required").into_response(),
        );
    }
    let db = state.db().await;
    let id: Option<i64> = sqlx::query_scalar("SELECT id FROM tickets WHERE token = ?")
        .bind(text(field(&b, "token")))
        .fetch_optional(&db)
        .await?;
    let Some(id) = id else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "ticket not found").into_response());
    };
    sqlx::query("INSERT INTO ticket_messages (ticket_id, author, body) VALUES (?, 'admin', ?)")
        .bind(id)
        .bind(text(field(&b, "body")))
        .execute(&db)
        .await?;
    sqlx::query(
        "UPDATE tickets SET updated_at = unixepoch(), status = CASE WHEN status = 'resolved' THEN 'open' ELSE status END WHERE id = ?",
    )
    .bind(id)
    .execute(&db)
    .await?;
    Ok(json_body(StatusCode::OK, "{\"ok\":true}".into()))
}

async fn api_ticket_status(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if let Some(refused) = super::json_only(&headers) {
        return Ok(refused);
    }
    if admin_of(&app).is_none() {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "admin only").into_response());
    }
    let b: Fields = serde_json::from_slice(&body).unwrap_or_default();
    if !truthy(field(&b, "token")) || !truthy(field(&b, "status")) {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "token and status required").into_response(),
        );
    }
    let status = text(field(&b, "status"));
    if !matches!(
        status.as_str(),
        "open" | "in_progress" | "resolved" | "closed"
    ) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "invalid status").into_response());
    }
    let db = state.db().await;
    let id: Option<i64> = sqlx::query_scalar("SELECT id FROM tickets WHERE token = ?")
        .bind(text(field(&b, "token")))
        .fetch_optional(&db)
        .await?;
    let Some(id) = id else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "ticket not found").into_response());
    };
    sqlx::query("UPDATE tickets SET status = ?, updated_at = unixepoch() WHERE id = ?")
        .bind(&status)
        .bind(id)
        .execute(&db)
        .await?;
    Ok(json_body(StatusCode::OK, "{\"ok\":true}".into()))
}

// ── the page ─────────────────────────────────────────────────────────────────────────────

/// `adminTicketsList(env)`.
async fn tickets_html(db: &sqlx::SqlitePool) -> Result<String, AppError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT token, subject, status FROM tickets
          WHERE status != 'closed' ORDER BY (status = 'open') DESC, updated_at DESC LIMIT 30",
    )
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok("<p class=\"hint\">no open tickets.</p>".into());
    }
    let list: String = rows
        .iter()
        .map(|(token, subject, status)| {
            format!(
                "<tr><td><a href=\"/support/t/{token}\">{}</a></td><td>{}</td></tr>",
                esc(subject),
                esc(status)
            )
        })
        .collect();
    Ok(format!(
        "<table><tr><th>subject</th><th>status</th></tr>{list}</table>"
    ))
}

async fn page(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/admin"));
    };
    if sess.role != Role::Admin {
        return Ok(super::doc(
            "admin",
            "<h1>admin</h1><p class=\"err\">admin only.</p> <a href=\"/admin/logout\">logout</a>",
            StatusCode::FORBIDDEN,
            None,
            "",
        ));
    }
    let db = state.db().await;
    let groups: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM mail_groups ORDER BY name")
            .fetch_all(&db)
            .await?;
    let mut glist = String::new();
    for (id, name) in &groups {
        let members: Vec<String> = sqlx::query_scalar(
            "SELECT u.handle FROM group_members gm JOIN users u ON u.id = gm.user_id WHERE gm.group_id = ?",
        )
        .bind(id)
        .fetch_all(&db)
        .await?;
        let aliases: Vec<String> =
            sqlx::query_scalar("SELECT address FROM group_aliases WHERE group_id = ?")
                .bind(id)
                .fetch_all(&db)
                .await?;
        let join = |v: &[String]| {
            if v.is_empty() {
                "—".to_string()
            } else {
                v.iter().map(|x| esc(x)).collect::<Vec<_>>().join(", ")
            }
        };
        glist.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td></tr>",
            esc(name),
            join(&members),
            join(&aliases)
        ));
    }
    let msg = url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
        .find(|(k, _)| k == "msg")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let note = if msg.is_empty() {
        String::new()
    } else {
        format!("<p class=\"ok\">{}</p>", esc(&msg))
    };
    let groups_table = if groups.is_empty() {
        String::new()
    } else {
        format!("<table><tr><th>group</th><th>members</th><th>aliases</th></tr>{glist}</table>")
    };
    let idp = esc(app.site.idp_domain());
    let body = format!(
        "<h1>admin — {handle}</h1>
{note}
<p class=\"hint\">the C2-Panel desktop app is the full operator suite.</p>
<p class=\"hint\"><a href=\"/admin/members\">members</a> · <a href=\"/admin/invites\">invites</a></p>
<h2>support tickets</h2>
{tickets}
<h2>onboard crew</h2>
<p class=\"hint\">Not in this version. It created the member's PGP key on the server, and n3xu5 never holds a private key. Invite them below instead: crew bring their own key, or join as a plain member first.</p>
<h2>add ledger entry (public at /finances)</h2>
<form method=\"post\" action=\"/auth/ledger\">
  <label>date</label><input aria-label=\"date\" name=\"entry_date\" type=\"date\" required>
  <label>description</label><input aria-label=\"description\" name=\"description\" required placeholder=\"Servers.guru VPS, August\">
  <label>direction</label><select aria-label=\"direction\" name=\"direction\"><option value=\"in\">in (donation)</option><option value=\"out\">out (expense)</option></select>
  <label>amount (USD-equivalent)</label><input aria-label=\"amount (USD-equivalent)\" name=\"amount_usd\" type=\"number\" step=\"0.01\" required>
  <label>currency actually used</label><input aria-label=\"currency actually used\" name=\"currency\" placeholder=\"USD, BTC, LTC, XMR\" value=\"USD\">
  <label>native amount (optional)</label><input aria-label=\"native amount (optional)\" name=\"amount_native\" type=\"number\" step=\"0.00000001\">
  <input type=\"submit\" value=\"add to public ledger →\"></form>
<h2>reset credentials (lost password / lost key)</h2>
<p class=\"hint\">Not in this version yet. The reference set a temporary password for you to relay; here a password is only ever set at <a href=\"https://{idp}/\">{idp}</a>, so a reset will work differently.</p>
<h2>invite</h2>
<form method=\"post\" action=\"/auth/invite\">
  <label>role</label><select aria-label=\"role\" name=\"role\"><option>user</option><option>crew</option></select>
  <label>group (optional)</label><input aria-label=\"group (optional)\" name=\"group\" placeholder=\"zines\">
  <label>scope (optional)</label><input aria-label=\"scope (optional)\" name=\"scope\">
  <input type=\"submit\" value=\"mint invite link →\"></form>
<h2>groups</h2>
<form method=\"post\" action=\"/auth/group\"><label>new group</label><input aria-label=\"new group\" name=\"name\" required><input type=\"submit\" value=\"create →\"></form>
<form method=\"post\" action=\"/auth/group/member\"><label>handle</label><input aria-label=\"handle\" name=\"handle\" required><label>group</label><input aria-label=\"group\" name=\"group\" required><input type=\"submit\" value=\"add member →\"></form>
<form method=\"post\" action=\"/auth/group/alias\"><label>alias address</label><input aria-label=\"alias address\" name=\"address\" placeholder=\"zines@n3xu5.art\" required><label>group</label><input aria-label=\"group\" name=\"group\" required><input type=\"submit\" value=\"create alias →\"></form>
{groups_table}
<h2>crew</h2>
<form method=\"post\" action=\"/auth/elevate\"><label>elevate handle → crew</label><input aria-label=\"elevate handle → crew\" name=\"handle\" required><input type=\"submit\" value=\"elevate →\"></form>
<form method=\"post\" action=\"/auth/grant\"><label>handle</label><input aria-label=\"handle\" name=\"handle\" required><label>scope</label><input aria-label=\"scope\" name=\"scope\" required><label>level</label><select aria-label=\"level\" name=\"level\"><option>read</option><option>write</option><option>manage</option></select><input type=\"submit\" value=\"grant →\"></form>
<form method=\"post\" action=\"/auth/grant/revoke\"><label>handle</label><input aria-label=\"handle\" name=\"handle\" required><label>scope</label><input aria-label=\"scope\" name=\"scope\" required><input type=\"submit\" value=\"revoke grant →\"></form>
<h2>crew email</h2>
<form method=\"post\" action=\"/auth/email\"><label>handle</label><input aria-label=\"handle\" name=\"handle\" required><label>address</label><input aria-label=\"address\" name=\"address\" placeholder=\"them@n3xu5.art\" required><label>forward to (verified)</label><input aria-label=\"forward to (verified)\" name=\"forward_to\" required><input type=\"submit\" value=\"assign →\"></form>
<h2>projects</h2>
<form method=\"post\" action=\"/auth/project\"><label>id (lowercase)</label><input aria-label=\"id (lowercase)\" name=\"id\" placeholder=\"savannah-underground\" required><label>name</label><input aria-label=\"name\" name=\"name\" placeholder=\"Savannah Underground\"><input type=\"submit\" value=\"create project →\"></form>
<p class=\"hint\">Make someone <strong>crew on a project</strong> with a grant: handle + scope <code>crew:&lt;project-id&gt;</code> (using the grant form above). Per-project — crew on one project isn't crew on another.</p>",
        handle = esc(&sess.handle),
        tickets = tickets_html(&db).await?,
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(sess), ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_json_like_json_stringify() {
        let n = Value::from(7);
        let s = Value::Null;
        assert_eq!(
            obj(&[
                ("ok", J::Bool(true)),
                ("code", J::Str("a\"b")),
                ("n", J::Raw(&n)),
                ("scope", J::Raw(&s))
            ]),
            r#"{"ok":true,"code":"a\"b","n":7,"scope":null}"#
        );
    }
}
