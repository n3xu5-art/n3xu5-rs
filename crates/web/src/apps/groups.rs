//! Group keys (docs/design/GROUPS.md, RS-90): the JSON API for shared document groups
//! (`kind = shared`) and private boards (`kind = board`). A group key is made in a member's
//! browser and wrapped (armored OpenPGP encrypted) to each member's `data_pubkey`; the server
//! stores those opaque strings and enforces who may do what. It never sees a group key or
//! plaintext: names, file bodies and posts arrive as ciphertext and are stored as they came.
//!
//! Rules members rely on:
//! - **A non-member gets 404 for anything under a group, never 403**: a group's existence
//!   isn't theirs to learn. 403 is for a member who isn't the owner.
//! - **Removing a member rotates the key**: the owner's browser makes version n+1 and wraps it
//!   for the remaining members; this API bumps `key_version` and stores those rows in the same
//!   transaction as the removal. Old versions stay, so remaining members keep reading history.
//! - A shared file has a `rev`; a save names the `rev` it started from and gets a 409 if
//!   someone else saved first, so nobody silently overwrites anyone.
//! - A board never has files; a shared group never has posts (both answered 404).
//!
//! File bodies live in the store's `files` namespace and count against **the group owner's**
//! quota (the same accounting as the member's own files in [`super::files`], plus this table),
//! so a member's own quota isn't drained by other people's documents.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{OriginalUri, Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use n3xu5_store::{Key, Namespace};
use serde_json::{Map, Value};
use sqlx::Row;
use sqlx::SqlitePool;

use super::App;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;
use crate::util::json;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/spaces", get(spaces_list))
        .route("/spaces/", get(spaces_list))
        .route("/spaces/{id}", get(space_page))
        .route("/boards", get(boards_list))
        .route("/boards/", get(boards_list))
        .route("/boards/{id}", get(board_page))
        .route("/api/groups", post(api_create).get(api_list))
        .route("/api/groups/pubkey", get(api_pubkey))
        .route("/api/groups/{id}", get(api_get))
        .route("/api/groups/{id}/name", post(api_name))
        .route("/api/groups/{id}/members", post(api_add))
        .route("/api/groups/{id}/members/remove", post(api_remove))
        .route("/api/groups/{id}/leave", post(api_leave))
        .route("/api/groups/{id}/delete", post(api_delete_group))
        .route(
            "/api/groups/{id}/files",
            get(api_files)
                .post(api_files_upload)
                .layer(axum::extract::DefaultBodyLimit::max(MAX_UPLOAD)),
        )
        .route(
            "/api/groups/{id}/files/{file}",
            get(api_file_get)
                .post(api_file_put)
                .layer(axum::extract::DefaultBodyLimit::max(MAX_UPLOAD)),
        )
        .route(
            "/api/groups/{id}/posts",
            get(api_posts).post(api_post_create),
        )
        .route(
            "/api/groups/{id}/posts/{post}/delete",
            post(api_post_delete),
        )
}

/// `group_files`: id, name_ct, key_version, size, rev, uploaded_by, updated_by, updated_at.
type FileRow = (i64, String, i64, i64, i64, Option<i64>, Option<i64>, i64);
/// A post in a thread: id, parent_id, key_version, author_id, author_handle, body_ct, created_at.
type ThreadRow = (
    i64,
    Option<i64>,
    i64,
    Option<i64>,
    Option<String>,
    String,
    i64,
);
/// A topic: id, key_version, author_id, author_handle, body_ct, created_at, reply_count.
type TopicRow = (i64, i64, Option<i64>, Option<String>, String, i64, i64);

/// `name_ct` / `body_ct`: ciphertext text, up to 256 KiB.
const MAX_CT: usize = 256 * 1024;
/// `wrapped`: one armored OpenPGP message (one key version for one member), up to 64 KiB.
const MAX_WRAPPED: usize = 64 * 1024;
/// Like [`super::files`]: a file body is `IV || ciphertext`, up to 100 MB.
const MAX_UPLOAD: usize = 100 * 1024 * 1024;
/// Groups one member may own (D-48).
const GROUPS_OWNED_MAX: i64 = 50;

// ── the page ─────────────────────────────────────────────────────────────────

/// `/boards` and `/boards/{id}`: a shell. Everything readable is decrypted in the browser
/// (`/boards.mjs`), so the server has nothing to render but the frame.
fn boards_page(app: &App, board: i64, path: &str) -> Response {
    let Some(sess) = app.session.as_ref() else {
        return super::sign_in(&app.site, path);
    };
    let title = "private boards";
    if !sess.js_enabled {
        return super::doc(
            title,
            "<h1><em>n3xu5</em> // private boards</h1>
<p class=\"note\">Boards are encrypted in your browser, so they need in-browser decryption turned on. Enable it in <a href=\"/account\">account</a>, then come back.</p>",
            StatusCode::OK,
            Some(sess),
            "",
        );
    }
    let body = format!(
        "<h1><em>n3xu5</em> // private boards</h1>
<p class=\"sub\">Boards only their members can read. Not even the co-op can open them.{forum}</p>
{unlock}
<div id=\"spaces\" data-space=\"{board}\"></div>
<script src=\"/boards.mjs\" type=\"module\"></script>",
        forum = app.site_forum(),
        unlock = super::unlock_panel(sess),
    );
    super::doc(title, &body, StatusCode::OK, Some(sess), "")
}

async fn boards_list(app: App) -> Result<Response, AppError> {
    Ok(boards_page(&app, 0, "/boards"))
}

async fn board_page(app: App, Path(id): Path<i64>) -> Result<Response, AppError> {
    Ok(boards_page(&app, id, &format!("/boards/{id}")))
}

/// `/spaces` retired: boards went to `/boards`, shared documents to Drive (DRIVE.md).
async fn spaces_list() -> Response {
    axum::response::Redirect::to("/boards").into_response()
}

async fn space_page(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    // Signed out, which it is can't be told yet: sign in and come back here.
    let Some(s) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, &format!("/spaces/{id}")));
    };
    let db = state.db().await;
    if kind_ok(&db, id, s.user_id.0, "shared").await?.is_some() {
        return Ok(axum::response::Redirect::to(&format!("/drive#g{id}")).into_response());
    }
    Ok(axum::response::Redirect::to(&format!("/boards/{id}")).into_response())
}

// ── the shared little pieces ──────────────────────────────────────────────────────────────

macro_rules! try_r {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(r) => return Ok(*r),
        }
    };
}

/// A number from a JSON body, accepting the string form too (browser forms send strings).
pub(super) fn num(b: &Map<String, Value>, k: &str) -> Option<i64> {
    match b.get(k) {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The JSON-only gate and the session: every route of this API needs a signed-in session, and
/// a body arrives as JSON or not at all (`415 json only`, the API's CSRF stance).
pub(super) fn gate(
    app: &App,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(Session, Map<String, Value>), Box<Response>> {
    if let Some(r) = super::json_only(headers) {
        return Err(Box::new(r));
    }
    let Some(sess) = app.session.clone() else {
        return Err(Box::new(
            AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response(),
        ));
    };
    Ok((sess, serde_json::from_slice(body).unwrap_or_default()))
}

/// Signed in, or 401 (for GET routes, which take no body).
pub(super) fn session(app: &App) -> Result<Session, Box<Response>> {
    let Some(sess) = app.session.clone() else {
        return Err(Box::new(
            AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response(),
        ));
    };
    Ok(sess)
}

/// A group's kind, key state and owner.
#[derive(sqlx::FromRow)]
pub(super) struct GroupRow {
    kind: String,
    name_ct: String,
    name_version: i64,
    pub(super) key_version: i64,
    owner_id: i64,
}

async fn group(db: &SqlitePool, gid: i64) -> Result<Option<GroupRow>, AppError> {
    Ok(sqlx::query_as(
        "SELECT kind, name_ct, name_version, key_version, owner_id FROM groups WHERE id = ?",
    )
    .bind(gid)
    .fetch_optional(db)
    .await?)
}

/// The caller's role in a group: `owner`, `member`, or `None` — not a member, or no such
/// group. The caller answers 404, never 403.
async fn role_of(db: &SqlitePool, gid: i64, uid: i64) -> Result<Option<String>, AppError> {
    Ok(
        sqlx::query("SELECT role FROM key_group_members WHERE group_id = ? AND user_id = ?")
            .bind(gid)
            .bind(uid)
            .fetch_optional(db)
            .await?
            .and_then(|r| r.try_get("role").ok()),
    )
}

/// The owner-only gate: `Ok(true)` to go ahead; `Ok(false)` to answer 404 (a non-member) or 403
/// (a plain member) — the branch every owner-only handler opens with.
async fn owner_ok(db: &SqlitePool, gid: i64, uid: i64) -> Result<bool, AppError> {
    match role_of(db, gid, uid).await? {
        Some(r) => Ok(r == "owner"),
        None => Ok(false),
    }
}

/// 404 → non-member, 403 → member-but-not-owner. With [`owner_ok`].
async fn owner_refusal(db: &SqlitePool, gid: i64, uid: i64) -> Result<Response, AppError> {
    Ok(if role_of(db, gid, uid).await?.is_some() {
        AppError::new(StatusCode::FORBIDDEN, "owner only").into_response()
    } else {
        AppError::new(StatusCode::NOT_FOUND, "not found").into_response()
    })
}

/// The membership + kind gate for the area routes: `Ok(None)` means answer 404 — either the
/// caller isn't a member (never 403), or the group's kind doesn't match the route (files on a
/// board, posts on a shared group).
pub(super) async fn kind_ok(
    db: &SqlitePool,
    gid: i64,
    uid: i64,
    want: &str,
) -> Result<Option<(String, GroupRow)>, AppError> {
    let Some(role) = role_of(db, gid, uid).await? else {
        return Ok(None);
    };
    match group(db, gid).await? {
        Some(g) if g.kind == want => Ok(Some((role, g))),
        _ => Ok(None),
    }
}

const CT_MSG: &str = "name_ct: non-empty, up to 256 KiB";
const WRAPPED_MSG: &str = "wrapped: non-empty, up to 64 KiB";

/// `name_ct` / `body_ct` shape: non-empty, at most [`MAX_CT`].
fn ct_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_CT
}

/// `wrapped` shape: non-empty, at most [`MAX_WRAPPED`].
fn wrapped_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_WRAPPED
}

fn query(uri: &Uri, key: &str) -> Option<String> {
    crate::util::query_pairs(uri)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// The upload's own gate, as in [`super::files`]: JSON (which the reference's API allowed), or
/// the raw ciphertext the browser module sends, from this site's Origin.
fn upload_refused(headers: &HeaderMap) -> Option<Response> {
    let essence = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| {
            ct.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        });
    match essence.as_deref() {
        Some("application/json") => None,
        None | Some("") | Some("application/octet-stream") if origin_ok(headers) => None,
        _ => Some(AppError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "json only").into_response()),
    }
}

/// `b64urlDecode` succeeds: base64(url) characters, no stray character past a group (the same
/// rule as [`super::files::b64url_ok`]; the ciphertext the browser sends as a name).
fn b64url_ok(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'/'))
        && s.len() % 4 != 1
}

/// The declared body length: `Content-Length`, else the body's own exact size. `None` is an
/// unknown size, refused like a too-big body. The body is taken unread (`Body`, not `Bytes`), so
/// the size, quota, slot and buffer checks all come before any of it is read (RS-111, D-47).
fn declared_len(headers: &HeaderMap, raw: &Body) -> Option<usize> {
    use axum::body::HttpBody as _;
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<usize>().ok())
        .or_else(|| {
            raw.size_hint()
                .exact()
                .and_then(|n| usize::try_from(n).ok())
        })
}

/// A member's own files plus the files of the groups they own: the [`super::files`] accounting
/// plus this table (GROUPS.md §2: group files count against the group owner).
async fn used_by_owner(db: &SqlitePool, owner_id: i64) -> Result<i64, AppError> {
    let used: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT SUM(size) FROM user_files WHERE user_id = ?1), 0)
                + COALESCE((SELECT SUM(gf.size) FROM group_files gf
                            JOIN groups g ON g.id = gf.group_id
                            WHERE g.owner_id = ?1), 0)",
    )
    .bind(owner_id)
    .fetch_one(db)
    .await?;
    Ok(used)
}

/// The owner's per-member quota, else `[files] default_quota`.
async fn quota_of(db: &SqlitePool, state: &AppState, owner_id: i64) -> Result<i64, AppError> {
    let q: Option<i64> = sqlx::query_scalar("SELECT files_quota FROM users WHERE id = ?")
        .bind(owner_id)
        .fetch_one(db)
        .await?;
    Ok(q.filter(|&q| q > 0)
        .unwrap_or(state.0.config.files.default_quota))
}

// ── groups: create, list, look up, rename, members ────────────────────────────────────────

/// `POST /api/groups` `{kind, name_ct, wrapped}`: a new group and the creator's copy of key
/// version 1, wrapped (by their browser) to their `data_pubkey`. One transaction: the group,
/// its owner row and the key row, so a group can never exist without its owner's key.
async fn api_create(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let kind = b.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind != "shared" && kind != "board" {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "kind: shared or board").into_response());
    }
    let Some(name_ct) = b.get("name_ct").and_then(Value::as_str) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, CT_MSG).into_response());
    };
    if !ct_ok(name_ct) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, CT_MSG).into_response());
    }
    let Some(wrapped) = b.get("wrapped").and_then(Value::as_str) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, WRAPPED_MSG).into_response());
    };
    if !wrapped_ok(wrapped) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, WRAPPED_MSG).into_response());
    }
    let db = state.db().await;
    let uid = sess.user_id.0;
    let pubkey: Option<String> = sqlx::query_scalar("SELECT data_pubkey FROM users WHERE id = ?")
        .bind(uid)
        .fetch_one(&db)
        .await?;
    if pubkey.as_deref().is_none_or(str::is_empty) {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            "you have no data key yet (open mail or files once with JavaScript on)",
        )
        .into_response());
    }
    let owned: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM groups WHERE owner_id = ?")
        .bind(uid)
        .fetch_one(&db)
        .await?;
    if owned >= GROUPS_OWNED_MAX {
        return Ok(AppError::new(
            StatusCode::FORBIDDEN,
            "you own 50 groups, the most one member can; delete one first",
        )
        .into_response());
    }
    if let Some(full) = crate::disk::refuse(&state, (name_ct.len() + wrapped.len()) as u64) {
        return Ok(full);
    }
    let mut tx = db.begin().await?;
    let gid = sqlx::query("INSERT INTO groups (kind, owner_id, name_ct) VALUES (?, ?, ?)")
        .bind(kind)
        .bind(uid)
        .bind(name_ct)
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
    sqlx::query("INSERT INTO key_group_members (group_id, user_id, role) VALUES (?, ?, 'owner')")
        .bind(gid)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO group_keys (group_id, version, user_id, wrapped) VALUES (?, 1, ?, ?)")
        .bind(gid)
        .bind(uid)
        .bind(wrapped)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json(StatusCode::OK, format!("{{\"id\":{gid}}}")))
}

/// `GET /api/groups`: the caller's groups, with only the caller's own key rows.
async fn api_list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let sess = try_r!(session(&app));
    let db = state.db().await;
    let uid = sess.user_id.0;
    let rows: Vec<(i64, String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT g.id, g.kind, gm.role, g.name_ct, g.name_version, g.key_version
           FROM groups g JOIN key_group_members gm ON gm.group_id = g.id
          WHERE gm.user_id = ? ORDER BY g.id",
    )
    .bind(uid)
    .fetch_all(&db)
    .await?;
    let mut groups: Vec<String> = Vec::with_capacity(rows.len());
    for (id, kind, role, name_ct, name_version, key_version) in rows {
        let keys: Vec<(i64, String)> = sqlx::query_as(
            "SELECT version, wrapped FROM group_keys WHERE group_id = ? AND user_id = ? ORDER BY version",
        )
        .bind(id)
        .bind(uid)
        .fetch_all(&db)
        .await?;
        let keys = keys
            .iter()
            .map(|(version, wrapped)| {
                format!(
                    "{{\"version\":{version},\"wrapped\":{}}}",
                    super::rows::json_str(wrapped)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        groups.push(format!(
            "{{\"id\":{id},\"kind\":{},\"role\":{},\"name_ct\":{},\"name_version\":{name_version},\"key_version\":{key_version},\"keys\":[{keys}]}}",
            super::rows::json_str(&kind),
            super::rows::json_str(&role),
            super::rows::json_str(&name_ct),
        ));
    }
    Ok(json(
        StatusCode::OK,
        format!("{{\"groups\":[{}]}}", groups.join(",")),
    ))
}

/// `GET /api/groups/pubkey?handle=`: a member's data key and its fingerprint, so a browser can
/// wrap the group key for them — and members can compare fingerprints out of band, the step
/// that limits a dishonest operator swapping a key (GROUPS.md §3, like Signal's safety numbers).
async fn api_pubkey(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let _ = try_r!(session(&app));
    let Some(handle) = query(&uri, "handle").filter(|h| !h.is_empty()) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "handle required").into_response());
    };
    let db = state.db().await;
    let row: Option<(i64, String)> =
        sqlx::query_as("SELECT id, data_pubkey FROM users WHERE handle = ?")
            .bind(&handle)
            .fetch_optional(&db)
            .await?;
    let Some((uid, pubkey)) = row.filter(|(_, k)| !k.is_empty()) else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let fingerprint = n3xu5_pgp::Cert::from_armored(&pubkey)
        .map(|c| c.fingerprint())
        .unwrap_or_default();
    Ok(json(
        StatusCode::OK,
        format!(
            "{{\"handle\":{},\"user_id\":{uid},\"data_pubkey\":{},\"fingerprint\":{}}}",
            super::rows::json_str(&handle),
            super::rows::json_str(&pubkey),
            super::rows::json_str(&fingerprint),
        ),
    ))
}

/// `GET /api/groups/{id}`: the group's members and key state. A member sees everything the
/// server can see about the group; that's the honest metadata limit (GROUPS.md §3).
async fn api_get(
    app: App,
    State(state): State<AppState>,
    Path(gid): Path<i64>,
) -> Result<Response, AppError> {
    let sess = try_r!(session(&app));
    let db = state.db().await;
    if role_of(&db, gid, sess.user_id.0).await?.is_none() {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    let Some(g) = group(&db, gid).await? else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let members: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT gm.user_id, u.handle, gm.role, u.data_pubkey
           FROM key_group_members gm LEFT JOIN users u ON u.id = gm.user_id
          WHERE gm.group_id = ? ORDER BY gm.user_id",
    )
    .bind(gid)
    .fetch_all(&db)
    .await?;
    let list: Vec<String> = members
        .iter()
        .map(|(uid, handle, role, pubkey)| {
            format!(
                "{{\"user_id\":{uid},\"handle\":{},\"role\":{},\"data_pubkey\":{}}}",
                super::rows::json_str(handle),
                super::rows::json_str(role),
                pubkey
                    .as_deref()
                    .filter(|k| !k.is_empty())
                    .map_or_else(|| "null".to_string(), super::rows::json_str,),
            )
        })
        .collect();
    Ok(json(
        StatusCode::OK,
        format!(
            "{{\"id\":{gid},\"kind\":{},\"name_ct\":{},\"name_version\":{},\"key_version\":{},\"owner_id\":{},\"members\":[{}]}}",
            super::rows::json_str(&g.kind),
            super::rows::json_str(&g.name_ct),
            g.name_version,
            g.key_version,
            g.owner_id,
            list.join(","),
        ),
    ))
}

/// `POST /api/groups/{id}/name` `{name_ct, name_version}` (owner): a renamed group, encrypted
/// under a key version the owner holds.
async fn api_name(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    // Who may act comes before whether the request is well formed.
    {
        let db = state.db().await;
        if !owner_ok(&db, gid, sess.user_id.0).await? {
            return owner_refusal(&db, gid, sess.user_id.0).await;
        }
    }
    let Some(name_ct) = b.get("name_ct").and_then(Value::as_str) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, CT_MSG).into_response());
    };
    if !ct_ok(name_ct) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, CT_MSG).into_response());
    }
    let Some(name_version) = num(&b, "name_version") else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "name_version required").into_response());
    };
    let db = state.db().await;
    if !owner_ok(&db, gid, sess.user_id.0).await? {
        return owner_refusal(&db, gid, sess.user_id.0).await;
    }
    // The owner encrypted the name under this version, so this owner must hold its key.
    let held: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM group_keys WHERE group_id = ? AND version = ? AND user_id = ?",
    )
    .bind(gid)
    .bind(name_version)
    .bind(sess.user_id.0)
    .fetch_one(&db)
    .await?;
    if held == 0 {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "name_version: no such key version")
                .into_response(),
        );
    }
    sqlx::query("UPDATE groups SET name_ct = ?, name_version = ? WHERE id = ?")
        .bind(name_ct)
        .bind(name_version)
        .bind(gid)
        .execute(&db)
        .await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}

/// Versions this group has keys for.
async fn known_versions(db: &SqlitePool, gid: i64) -> Result<Vec<i64>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT version FROM group_keys WHERE group_id = ? ORDER BY version",
    )
    .bind(gid)
    .fetch_all(db)
    .await?)
}

/// `POST /api/groups/{id}/members` `{user_id, keys:[{version, wrapped}]}` (owner): add a
/// member, giving them wrapped copies — the current `key_version` required, and only versions
/// the group keeps. The member row and the key rows land in one transaction.
async fn api_add(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    if !owner_ok(&db, gid, sess.user_id.0).await? {
        return owner_refusal(&db, gid, sess.user_id.0).await;
    }
    let Some(new_id) = num(&b, "user_id") else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "user_id required").into_response());
    };
    let pubkey: Option<String> = sqlx::query_scalar("SELECT data_pubkey FROM users WHERE id = ?")
        .bind(new_id)
        .fetch_optional(&db)
        .await?;
    if pubkey.as_deref().is_none_or(str::is_empty) {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "that member has no data key yet")
                .into_response(),
        );
    }
    let already: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM key_group_members WHERE group_id = ? AND user_id = ?",
    )
    .bind(gid)
    .bind(new_id)
    .fetch_one(&db)
    .await?;
    if already > 0 {
        return Ok(AppError::new(StatusCode::CONFLICT, "already a member").into_response());
    }
    let keys = match b.get("keys").and_then(Value::as_array) {
        Some(k) if !k.is_empty() => k,
        _ => {
            return Ok(
                AppError::new(StatusCode::BAD_REQUEST, "keys: the wrapped key versions")
                    .into_response(),
            );
        }
    };
    let known = known_versions(&db, gid).await?;
    let current = group(&db, gid).await?.map_or(0, |g| g.key_version);
    let mut wrapped: Vec<(i64, String)> = Vec::with_capacity(keys.len());
    for k in keys {
        let Some(obj) = k.as_object() else {
            return Ok(
                AppError::new(StatusCode::BAD_REQUEST, "keys: {version, wrapped} each")
                    .into_response(),
            );
        };
        let Some(version) = num(obj, "version") else {
            return Ok(
                AppError::new(StatusCode::BAD_REQUEST, "keys: {version, wrapped} each")
                    .into_response(),
            );
        };
        let Some(w) = obj.get("wrapped").and_then(Value::as_str) else {
            return Ok(AppError::new(StatusCode::BAD_REQUEST, WRAPPED_MSG).into_response());
        };
        if !wrapped_ok(w) {
            return Ok(AppError::new(StatusCode::BAD_REQUEST, WRAPPED_MSG).into_response());
        }
        if !known.contains(&version) {
            return Ok(AppError::new(
                StatusCode::BAD_REQUEST,
                "keys: a version this group doesn't keep",
            )
            .into_response());
        }
        if wrapped.iter().any(|(v, _)| *v == version) {
            return Ok(
                AppError::new(StatusCode::BAD_REQUEST, "keys: a version given twice")
                    .into_response(),
            );
        }
        wrapped.push((version, w.to_string()));
    }
    if !wrapped.iter().any(|(v, _)| *v == current) {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            "keys: the current key version is required",
        )
        .into_response());
    }
    let mut tx = db.begin().await?;
    sqlx::query("INSERT INTO key_group_members (group_id, user_id, role) VALUES (?, ?, 'member')")
        .bind(gid)
        .bind(new_id)
        .execute(&mut *tx)
        .await?;
    for (version, w) in wrapped {
        sqlx::query(
            "INSERT INTO group_keys (group_id, version, user_id, wrapped) VALUES (?, ?, ?, ?)",
        )
        .bind(gid)
        .bind(version)
        .bind(new_id)
        .bind(w)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}

/// `POST /api/groups/{id}/members/remove` `{user_id, rekey:[{user_id, wrapped}]}` (owner):
/// remove a member and rotate the key. `rekey` must cover **exactly** the remaining members.
/// One transaction: their membership and every key row they hold go, version n+1 is stored for
/// the rest, and `key_version` moves up, so a member's removal is never half-applied. The
/// owner can't be removed.
async fn api_remove(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    if !owner_ok(&db, gid, sess.user_id.0).await? {
        return owner_refusal(&db, gid, sess.user_id.0).await;
    }
    let Some(target) = num(&b, "user_id") else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "user_id required").into_response());
    };
    let Some(g) = group(&db, gid).await? else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    if role_of(&db, gid, target).await?.is_none() {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    if g.owner_id == target {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "the owner can't be removed").into_response(),
        );
    }
    let remaining: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM key_group_members WHERE group_id = ? AND user_id != ? ORDER BY user_id",
    )
    .bind(gid)
    .bind(target)
    .fetch_all(&db)
    .await?;
    let keys = match b.get("rekey").and_then(Value::as_array) {
        Some(k) if !k.is_empty() => k,
        _ => return Ok(AppError::new(StatusCode::BAD_REQUEST, "rekey required").into_response()),
    };
    let mut rekey: Vec<(i64, String)> = Vec::with_capacity(keys.len());
    for k in keys {
        let Some(obj) = k.as_object() else {
            return Ok(
                AppError::new(StatusCode::BAD_REQUEST, "rekey: {user_id, wrapped} each")
                    .into_response(),
            );
        };
        let Some(uid) = num(obj, "user_id") else {
            return Ok(
                AppError::new(StatusCode::BAD_REQUEST, "rekey: {user_id, wrapped} each")
                    .into_response(),
            );
        };
        let Some(w) = obj.get("wrapped").and_then(Value::as_str) else {
            return Ok(AppError::new(StatusCode::BAD_REQUEST, WRAPPED_MSG).into_response());
        };
        if !wrapped_ok(w) {
            return Ok(AppError::new(StatusCode::BAD_REQUEST, WRAPPED_MSG).into_response());
        }
        if !remaining.contains(&uid) || rekey.iter().any(|(v, _)| *v == uid) {
            return Ok(AppError::new(
                StatusCode::BAD_REQUEST,
                "rekey: cover exactly the remaining members",
            )
            .into_response());
        }
        rekey.push((uid, w.to_string()));
    }
    if rekey.len() != remaining.len() {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            "rekey: cover exactly the remaining members",
        )
        .into_response());
    }
    // One transaction: nothing changes unless the removal and the rotation both land.
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM key_group_members WHERE group_id = ? AND user_id = ?")
        .bind(gid)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM group_keys WHERE group_id = ? AND user_id = ?")
        .bind(gid)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    let new_version = g.key_version + 1;
    for (uid, w) in rekey {
        sqlx::query(
            "INSERT INTO group_keys (group_id, version, user_id, wrapped) VALUES (?, ?, ?, ?)",
        )
        .bind(gid)
        .bind(new_version)
        .bind(uid)
        .bind(w)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE groups SET key_version = ? WHERE id = ?")
        .bind(new_version)
        .bind(gid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}

/// `POST /api/groups/{id}/leave` `{}`: a plain member leaves; their membership and their key
/// rows go (no rotation — the owner rotates, GROUPS.md §1). The owner gets 400.
async fn api_leave(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, _b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    let role = match role_of(&db, gid, sess.user_id.0).await? {
        Some(r) => r,
        None => return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response()),
    };
    if role == "owner" {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            "the owner can't leave; delete the group instead",
        )
        .into_response());
    }
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM key_group_members WHERE group_id = ? AND user_id = ?")
        .bind(gid)
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM group_keys WHERE group_id = ? AND user_id = ?")
        .bind(gid)
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}

/// `POST /api/groups/{id}/delete` `{}` (owner): the rows cascade; the group's stored objects
/// go afterwards, the way [`super::account`] deletes an account's objects.
async fn api_delete_group(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, _b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    if !owner_ok(&db, gid, sess.user_id.0).await? {
        return owner_refusal(&db, gid, sess.user_id.0).await;
    }
    let objects: Vec<String> =
        sqlx::query_scalar("SELECT r2_key FROM group_files WHERE group_id = ?")
            .bind(gid)
            .fetch_all(&db)
            .await?;
    sqlx::query("DELETE FROM groups WHERE id = ?")
        .bind(gid)
        .execute(&db)
        .await?;
    // A missing object isn't an error; a refusal here only leaves unreachable ciphertext.
    let store = state.store().await;
    for key in objects {
        if let Ok(k) = Key::parse(&key)
            && let Err(e) = store.delete(Namespace::Files, &k).await
        {
            tracing::warn!(%e, "group delete: a stored object stays (unreachable)");
        }
    }
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}

// ── files (kind = shared only; a member of a board gets 404) ──────────────────────────────

/// `GET /api/groups/{id}/files`: the group's files, ciphertext names included.
async fn api_files(
    app: App,
    State(state): State<AppState>,
    Path(gid): Path<i64>,
) -> Result<Response, AppError> {
    let sess = try_r!(session(&app));
    let db = state.db().await;
    if kind_ok(&db, gid, sess.user_id.0, "shared").await?.is_none() {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    let rows: Vec<FileRow> = sqlx::query_as(
        "SELECT id, name_ct, key_version, size, rev, uploaded_by, updated_by, updated_at
           FROM group_files WHERE group_id = ? AND deleted_at IS NULL ORDER BY id DESC LIMIT 500",
    )
    .bind(gid)
    .fetch_all(&db)
    .await?;
    let files: Vec<String> = rows
        .iter()
        .map(
            |(id, name_ct, key_version, size, rev, uploaded_by, updated_by, updated_at)| {
                format!(
                    "{{\"id\":{id},\"name_ct\":{},\"key_version\":{key_version},\"size\":{size},\"rev\":{rev},\"uploaded_by\":{},\"updated_by\":{},\"updated_at\":{updated_at}}}",
                    super::rows::json_str(name_ct),
                    uploaded_by.map_or_else(|| "null".to_string(), |v| v.to_string()),
                    updated_by.map_or_else(|| "null".to_string(), |v| v.to_string()),
                )
            },
        )
        .collect();
    Ok(json(
        StatusCode::OK,
        format!("{{\"files\":[{}]}}", files.join(",")),
    ))
}

/// `POST /api/groups/{id}/files?name=&key_version=` — the body is the ciphertext, exactly as
/// the browser sends it, under the group's **current** key version. Against the owner's quota.
async fn api_files_upload(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    raw: Body,
) -> Result<Response, AppError> {
    if let Some(r) = upload_refused(&headers) {
        return Ok(r);
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let db = state.db().await;
    let Some((_, g)) = kind_ok(&db, gid, sess.user_id.0, "shared").await? else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let name = query(&uri, "name").unwrap_or_default();
    if name.is_empty() || name.chars().count() < 16 || name.chars().count() > 4096 {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            "name (base64url IV||ciphertext) required",
        )
        .into_response());
    }
    if !b64url_ok(&name) {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "name is not valid base64url").into_response(),
        );
    }
    let Some(key_version) = query(&uri, "key_version").and_then(|v| v.trim().parse::<i64>().ok())
    else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "key_version required").into_response());
    };
    if key_version != g.key_version {
        return Ok(AppError::new(StatusCode::CONFLICT, "stale key_version").into_response());
    }
    // `?folder=<id>`: Drive uploads into the folder on screen (DRIVE.md).
    let folder = match query(&uri, "folder").map(|f| f.parse::<i64>()) {
        None => None,
        Some(Ok(id)) if super::group_drive::folder_of_group(&db, gid, id).await? => Some(id),
        Some(_) => return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response()),
    };
    let too_big = || {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "body must be IV||ciphertext, 16 bytes..100 MB",
        )
        .into_response()
    };
    // Refuse on the declared length and the quota before buffering the inner body
    // (RS-111, D-47).
    let Some(declared) = declared_len(&headers, &raw).filter(|n| *n <= MAX_UPLOAD) else {
        return Ok(too_big());
    };
    let used = used_by_owner(&db, g.owner_id).await?;
    if used + declared as i64 > quota_of(&db, &state, g.owner_id).await? {
        return Ok(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded").into_response());
    }
    if let Some(full) = crate::disk::refuse(&state, declared as u64) {
        return Ok(full);
    }
    // A group's live-file cap (RS-111, D-47).
    let live: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM group_files WHERE group_id = ? AND deleted_at IS NULL",
    )
    .bind(gid)
    .fetch_one(&db)
    .await?;
    if live >= super::files::MAX_FILES {
        return Ok(
            AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "file limit reached (10,000)")
                .into_response(),
        );
    }
    // One upload at a time per group owner, and at most four bodies buffering (RS-111, D-47).
    let Some(_slot) = super::files::UploadSlot::take(&state, g.owner_id) else {
        return Ok(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "one upload at a time, please",
        )
        .into_response());
    };
    let _permit = state
        .0
        .upload_bodies
        .acquire()
        .await
        .map_err(|e| AppError::Internal(format!("upload gate: {e}")))?;
    let Ok(body) = axum::body::to_bytes(raw, MAX_UPLOAD).await else {
        return Ok(too_big());
    };
    if body.len() < 16 {
        return Ok(too_big());
    }
    if let Some(full) = crate::disk::refuse(&state, body.len() as u64) {
        return Ok(full);
    }
    // Keep the checks after reading too: the real length is what's stored (RS-111).
    let used = used_by_owner(&db, g.owner_id).await?;
    if used + body.len() as i64 > quota_of(&db, &state, g.owner_id).await? {
        return Ok(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded").into_response());
    }
    // Objects live in the `files` namespace, keyed under the quota they count against.
    let key = n3xu5_store::keys::file(g.owner_id);
    let size = body.len() as i64;
    state
        .store()
        .await
        .put(Namespace::Files, &key, body)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))?;
    let id = sqlx::query(
        "INSERT INTO group_files (group_id, key_version, r2_key, name_ct, size, uploaded_by, updated_by, folder_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(gid)
    .bind(g.key_version)
    .bind(key.as_str())
    .bind(&name)
    .bind(size)
    .bind(sess.user_id.0)
    .bind(sess.user_id.0)
    .bind(folder)
    .execute(&db)
    .await?
    .last_insert_rowid();
    Ok(json(StatusCode::OK, format!("{{\"ok\":true,\"id\":{id}}}")))
}

/// `GET /api/groups/{id}/files/{file}`: the stored ciphertext, like [`super::files::api_download`].
async fn api_file_get(
    app: App,
    State(state): State<AppState>,
    Path((gid, fid)): Path<(i64, i64)>,
) -> Result<Response, AppError> {
    let sess = try_r!(session(&app));
    let db = state.db().await;
    if kind_ok(&db, gid, sess.user_id.0, "shared").await?.is_none() {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    let r2_key: Option<String> = sqlx::query_scalar(
        "SELECT r2_key FROM group_files WHERE id = ? AND group_id = ? AND deleted_at IS NULL",
    )
    .bind(fid)
    .bind(gid)
    .fetch_optional(&db)
    .await?;
    let Some(r2_key) = r2_key else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let obj: Option<Bytes> = match Key::parse(&r2_key) {
        Ok(k) => state
            .store()
            .await
            .get(Namespace::Files, &k)
            .await
            .map_err(|e| AppError::Internal(format!("store: {e}")))?,
        Err(_) => None,
    };
    let Some(obj) = obj else {
        return Ok(AppError::new(StatusCode::GONE, "object missing").into_response());
    };
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment"),
        ],
        Body::from(obj),
    )
        .into_response())
}

/// `POST /api/groups/{id}/files/{file}?rev=N` — replace the body. A save names the `rev` it
/// started from; someone else (or this same member on another device) saving first gets a 409
/// with the current `rev`, and nothing changes. On success the row points at the new object
/// and carries the group's current key version.
async fn api_file_put(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    Path((gid, fid)): Path<(i64, i64)>,
    raw: Body,
) -> Result<Response, AppError> {
    if let Some(r) = upload_refused(&headers) {
        return Ok(r);
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let db = state.db().await;
    let Some((_, g)) = kind_ok(&db, gid, sess.user_id.0, "shared").await? else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let Some(rev) = query(&uri, "rev").and_then(|v| v.trim().parse::<i64>().ok()) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "rev required").into_response());
    };
    // A tab opened before a rotation would seal this under an old key, and labelling that as the
    // current version would leave the document unreadable for everyone.
    let Some(key_version) = query(&uri, "key_version").and_then(|v| v.trim().parse::<i64>().ok())
    else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "key_version required").into_response());
    };
    if key_version != g.key_version {
        return Ok(json(
            StatusCode::CONFLICT,
            format!(
                "{{\"error\":\"stale key_version\",\"key_version\":{}}}",
                g.key_version
            ),
        ));
    }
    let row: Option<(String, i64, i64)> =
        sqlx::query_as("SELECT r2_key, rev, size FROM group_files WHERE id = ? AND group_id = ? AND deleted_at IS NULL")
            .bind(fid)
            .bind(gid)
            .fetch_optional(&db)
            .await?;
    let Some((old_key, current, old_size)) = row else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    if rev != current {
        return Ok(json(
            StatusCode::CONFLICT,
            format!("{{\"error\":\"stale rev\",\"rev\":{current}}}"),
        ));
    }
    let too_big = || {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "body must be IV||ciphertext, 16 bytes..100 MB",
        )
        .into_response()
    };
    // Refuse on the declared length and the quota before buffering the inner body
    // (RS-111, D-47).
    let Some(declared) = declared_len(&headers, &raw).filter(|n| *n <= MAX_UPLOAD) else {
        return Ok(too_big());
    };
    let used = used_by_owner(&db, g.owner_id).await?;
    if used - old_size + declared as i64 > quota_of(&db, &state, g.owner_id).await? {
        return Ok(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded").into_response());
    }
    if let Some(full) = crate::disk::refuse(&state, declared as u64) {
        return Ok(full);
    }
    // One upload at a time per group owner, and at most four bodies buffering (RS-111, D-47).
    let Some(_slot) = super::files::UploadSlot::take(&state, g.owner_id) else {
        return Ok(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "one upload at a time, please",
        )
        .into_response());
    };
    let _permit = state
        .0
        .upload_bodies
        .acquire()
        .await
        .map_err(|e| AppError::Internal(format!("upload gate: {e}")))?;
    let Ok(body) = axum::body::to_bytes(raw, MAX_UPLOAD).await else {
        return Ok(too_big());
    };
    if body.len() < 16 {
        return Ok(too_big());
    }
    if let Some(full) = crate::disk::refuse(&state, body.len() as u64) {
        return Ok(full);
    }
    // Keep the checks after reading too: the real length is what's stored (RS-111).
    let used = used_by_owner(&db, g.owner_id).await?;
    if used - old_size + body.len() as i64 > quota_of(&db, &state, g.owner_id).await? {
        return Ok(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded").into_response());
    }
    let new_rev = current + 1;
    let key = n3xu5_store::keys::file(g.owner_id);
    let size = body.len() as i64;
    state
        .store()
        .await
        .put(Namespace::Files, &key, body)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))?;
    // `rev` in the WHERE: the check above can't see a save landing between it and here, and
    // two saves must never both win.
    let saved = sqlx::query(
        "UPDATE group_files SET name_version = COALESCE(name_version, key_version), r2_key = ?, size = ?, rev = ?, key_version = ?, updated_by = ?, updated_at = unixepoch()
         WHERE id = ? AND group_id = ? AND rev = ?",
    )
    .bind(key.as_str())
    .bind(size)
    .bind(new_rev)
    .bind(g.key_version)
    .bind(sess.user_id.0)
    .bind(fid)
    .bind(gid)
    .bind(current)
    .execute(&db)
    .await?
    .rows_affected();
    if saved == 0 {
        let _ = state.store().await.delete(Namespace::Files, &key).await;
        return Ok(json(
            StatusCode::CONFLICT,
            "{\"error\":\"stale rev\"}".to_string(),
        ));
    }
    if let Ok(k) = Key::parse(&old_key) {
        let _ = state.store().await.delete(Namespace::Files, &k).await;
    }
    Ok(json(StatusCode::OK, format!("{{\"rev\":{new_rev}}}")))
}

// ── posts (kind = board only; a member of a shared group gets 404) ────────────────────────

/// One post/ticket row as JSON. `author_handle` is `null` when the author's account is gone
/// (`author_id` falls to NULL with it).
#[allow(clippy::too_many_arguments)] // one post's columns, in order
fn post_json(
    id: i64,
    parent: Option<i64>,
    key_version: i64,
    author: Option<i64>,
    handle: Option<&str>,
    body_ct: &str,
    created_at: i64,
    tail: &str,
) -> String {
    format!(
        "{{\"id\":{id},\"parent_id\":{},\"key_version\":{key_version},\"author_id\":{},\"author_handle\":{},\"body_ct\":{},\"created_at\":{created_at}{tail}}}",
        parent.map_or_else(|| "null".to_string(), |v| v.to_string()),
        author.map_or_else(|| "null".to_string(), |v| v.to_string()),
        handle.map_or_else(|| "null".to_string(), super::rows::json_str,),
        super::rows::json_str(body_ct),
    )
}

/// `POST /api/groups/{id}/posts` `{parent_id?, body_ct, key_version}`: a topic, or a reply to
/// a topic in this group (replies don't nest), under the group's current key version.
async fn api_post_create(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    let Some((_, g)) = kind_ok(&db, gid, sess.user_id.0, "board").await? else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let Some(body_ct) = b.get("body_ct").and_then(Value::as_str) else {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "body_ct: non-empty, up to 256 KiB")
                .into_response(),
        );
    };
    if !ct_ok(body_ct) {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "body_ct: non-empty, up to 256 KiB")
                .into_response(),
        );
    }
    let Some(key_version) = num(&b, "key_version") else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "key_version required").into_response());
    };
    if key_version != g.key_version {
        return Ok(AppError::new(StatusCode::CONFLICT, "stale key_version").into_response());
    }
    let parent = match b.get("parent_id") {
        None | Some(Value::Null) => None,
        Some(_) => {
            let Some(pid) = num(&b, "parent_id") else {
                return Ok(AppError::new(StatusCode::BAD_REQUEST, "no such topic").into_response());
            };
            let pid_row: Option<Option<i64>> =
                sqlx::query("SELECT parent_id FROM group_posts WHERE id = ? AND group_id = ?")
                    .bind(pid)
                    .bind(gid)
                    .fetch_optional(&db)
                    .await?
                    .and_then(|r| r.try_get("parent_id").ok());
            match pid_row {
                None => {
                    return Ok(
                        AppError::new(StatusCode::BAD_REQUEST, "no such topic").into_response()
                    );
                }
                Some(Some(_p)) => {
                    return Ok(AppError::new(StatusCode::BAD_REQUEST, "replies don't nest")
                        .into_response());
                }
                Some(None) => Some(pid),
            }
        }
    };
    if super::board::posts_today(&db, sess.user_id.0).await? >= super::board::POSTS_PER_DAY {
        return Ok(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            super::board::POSTS_PER_DAY_MSG,
        )
        .into_response());
    }
    if let Some(full) = crate::disk::refuse(&state, body_ct.len() as u64) {
        return Ok(full);
    }
    let id = sqlx::query(
        "INSERT INTO group_posts (group_id, parent_id, key_version, author_id, body_ct)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(gid)
    .bind(parent)
    .bind(key_version)
    .bind(sess.user_id.0)
    .bind(body_ct)
    .execute(&db)
    .await?
    .last_insert_rowid();
    Ok(json(StatusCode::OK, format!("{{\"id\":{id}}}")))
}

/// `GET /api/groups/{id}/posts`: topics newest first, each with `reply_count`; `?topic=T`
/// thread: that topic then its replies, oldest first. At most 100; `?before=<id>` pages topics.
async fn api_posts(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    Path(gid): Path<i64>,
) -> Result<Response, AppError> {
    let sess = try_r!(session(&app));
    let db = state.db().await;
    if kind_ok(&db, gid, sess.user_id.0, "board").await?.is_none() {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    let mut posts: Vec<String> = Vec::new();
    match query(&uri, "topic") {
        Some(t) => {
            let Ok(tid) = t.trim().parse::<i64>() else {
                return Ok(
                    AppError::new(StatusCode::BAD_REQUEST, "topic: a post id").into_response()
                );
            };
            let is_topic: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM group_posts WHERE id = ? AND group_id = ? AND parent_id IS NULL",
            )
            .bind(tid)
            .bind(gid)
            .fetch_optional(&db)
            .await?;
            if is_topic.is_none() {
                return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
            }
            // The topic, then its replies, oldest first (the topic started before them).
            let rows: Vec<ThreadRow> =
                sqlx::query_as(
                    "SELECT p.id, p.parent_id, p.key_version, p.author_id, u.handle, p.body_ct, p.created_at
                       FROM group_posts p LEFT JOIN users u ON u.id = p.author_id
                      WHERE p.group_id = ? AND (p.id = ? OR p.parent_id = ?)
                      ORDER BY p.created_at, p.id LIMIT 100",
                )
                .bind(gid)
                .bind(tid)
                .bind(tid)
                .fetch_all(&db)
                .await?;
            for (id, parent, kv, author, handle, ct, ts) in rows {
                posts.push(post_json(
                    id,
                    parent,
                    kv,
                    author,
                    handle.as_deref(),
                    &ct,
                    ts,
                    "",
                ));
            }
        }
        None => {
            // Topics newest first; `?before=` pages through with 100 more of the older ones.
            let rows: Vec<TopicRow> = sqlx::query_as(
                "SELECT p.id, p.key_version, p.author_id, u.handle, p.body_ct, p.created_at,
                        (SELECT COUNT(*) FROM group_posts r WHERE r.parent_id = p.id) AS reply_count
                   FROM group_posts p LEFT JOIN users u ON u.id = p.author_id
                  WHERE p.group_id = ? AND p.parent_id IS NULL AND (? IS NULL OR p.id < ?)
                  ORDER BY p.id DESC LIMIT 100",
            )
            .bind(gid)
            .bind(query(&uri, "before").and_then(|v| v.trim().parse::<i64>().ok()))
            .bind(query(&uri, "before").and_then(|v| v.trim().parse::<i64>().ok()))
            .fetch_all(&db)
            .await?;
            for (id, kv, author, handle, ct, ts, replies) in rows {
                posts.push(post_json(
                    id,
                    None,
                    kv,
                    author,
                    handle.as_deref(),
                    &ct,
                    ts,
                    &format!(",\"reply_count\":{replies}"),
                ));
            }
        }
    }
    Ok(json(
        StatusCode::OK,
        format!("{{\"posts\":[{}]}}", posts.join(",")),
    ))
}

/// `POST /api/groups/{id}/posts/{post}/delete` `{}`: the author or the owner (deleting a topic
/// takes its replies with it, by cascade).
async fn api_post_delete(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((gid, pid)): Path<(i64, i64)>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, _b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    let Some((role, _g)) = kind_ok(&db, gid, sess.user_id.0, "board").await? else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let author: Option<Option<i64>> =
        sqlx::query("SELECT author_id FROM group_posts WHERE id = ? AND group_id = ?")
            .bind(pid)
            .bind(gid)
            .fetch_optional(&db)
            .await?
            .and_then(|r| r.try_get("author_id").ok());
    let Some(author) = author else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    if role != "owner" && author != Some(sess.user_id.0) {
        return Ok(
            AppError::new(StatusCode::FORBIDDEN, "only the author or the owner").into_response(),
        );
    }
    sqlx::query("DELETE FROM group_posts WHERE id = ? AND group_id = ?")
        .bind(pid)
        .bind(gid)
        .execute(&db)
        .await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}
