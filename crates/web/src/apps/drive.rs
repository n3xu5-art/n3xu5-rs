//! `/drive` and `/api/drive/*` (`docs/design/DRIVE.md`): folders and the page that replaces the
//! flat `/files` list for anyone with in-browser decryption on. Files themselves stay in
//! `user_files` and the `/api/files` routes; a name here is ciphertext like a file's. `/files`
//! stays as the page that works without JavaScript.

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bytes::Bytes;
use serde_json::{Map, Value, json as j};
use sqlx::SqlitePool;

use super::App;
use super::files::{b64url_ok, purge_row, quota, used};
use super::groups::{gate, num};
use crate::error::AppError;
use crate::state::AppState;
use crate::util::json;

/// More folders than anyone needs; it only stops a script filling the table.
pub(super) const MAX_FOLDERS: i64 = 20_000;
pub(super) const NAME_MSG: &str = "name_ct (base64url IV||ciphertext) required";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/drive", get(page))
        .route("/drive/", get(page))
        .route("/drive.mjs", get(module))
        .route("/api/drive/list", get(api_list))
        .route("/api/drive/folders", post(api_create))
        .route("/api/drive/rename", post(api_rename))
        .route("/api/drive/move", post(api_move))
        .route("/api/drive/trash", post(api_trash))
        .route("/api/drive/restore", post(api_restore))
        .route("/api/drive/purge", post(api_purge))
}

async fn module() -> Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../static-pages/drive.mjs"),
    )
        .into_response()
}

const SHELL: &str = "<div class=\"drive\" id=\"drive\">
<aside class=\"drive-side\">
<div class=\"drive-new\"><button id=\"new-btn\" type=\"button\" aria-haspopup=\"true\" aria-expanded=\"false\">+ New</button>
</div>
<nav aria-label=\"drive\"><a href=\"#\" id=\"go-root\">My Drive</a><a href=\"#\" id=\"go-shared\">Shared files</a><a href=\"#\" id=\"go-trash\">Trash</a></nav>
<p id=\"drive-used\" class=\"hint\"></p>
</aside>
<section class=\"drive-main\" id=\"drive-main\" aria-label=\"files\">
<div class=\"drive-top\"><nav id=\"drive-crumbs\" aria-label=\"folder path\"></nav><input id=\"drive-search\" type=\"search\" placeholder=\"Search\" aria-label=\"search your files\"></div>
<p id=\"drive-status\" class=\"hint\" role=\"status\"></p>
<div id=\"drive-list\"></div>
</section>
</div>
<input id=\"drive-files\" type=\"file\" multiple hidden>
<input id=\"drive-folder\" type=\"file\" webkitdirectory hidden>
<dialog id=\"drive-dialog\" class=\"drive-dialog\"></dialog>
<script src=\"/drive.mjs\" type=\"module\"></script>";

async fn page(app: App, State(state): State<AppState>) -> Response {
    let Some(sess) = app.session.as_ref() else {
        return super::sign_in(&app.site, "/drive");
    };
    if !sess.js_enabled {
        return super::doc(
            "drive",
            "<h1>drive</h1><p class=\"note\">Drive decrypts your files in your browser, so it needs in-browser decryption on. Turn it on in <a href=\"/account\">account</a>, or use the <a href=\"/files\">plain files page</a>.</p>",
            StatusCode::OK,
            Some(sess),
            "",
        );
    }
    let (office, csp) = super::files::office_panel(&state, app.site.domain(), sess, true)
        .unwrap_or_else(|| (String::new(), crate::headers::PAGE_CSP.to_string()));
    let body = format!(
        "<h1 class=\"drive-title\">drive</h1>{unlock}{office}{SHELL}",
        unlock = super::unlock_panel(sess),
    );
    let mut response = super::doc("drive", &body, StatusCode::OK, Some(sess), "");
    if let Ok(v) = axum::http::HeaderValue::from_str(&csp) {
        response
            .headers_mut()
            .insert(header::CONTENT_SECURITY_POLICY, v);
    }
    response
}

#[derive(sqlx::FromRow)]
struct Folder {
    id: i64,
    parent_id: Option<i64>,
    name_ct: String,
    deleted_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct File {
    id: i64,
    folder_id: Option<i64>,
    name_ct: String,
    size: i64,
    uploaded_at: i64,
    deleted_at: Option<i64>,
}

async fn api_list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let db = state.db().await;
    let uid = sess.user_id.0;
    super::files::purge_expired(&state, &db, uid).await?;
    let folders: Vec<Folder> = sqlx::query_as(
        "SELECT id, parent_id, name_ct, deleted_at FROM drive_folders WHERE user_id = ? ORDER BY id",
    )
    .bind(uid)
    .fetch_all(&db)
    .await?;
    let files: Vec<File> = sqlx::query_as(
        "SELECT id, folder_id, name_ct, size, uploaded_at, deleted_at FROM user_files WHERE user_id = ? ORDER BY id",
    )
    .bind(uid)
    .fetch_all(&db)
    .await?;
    let folders: Vec<Value> = folders
        .iter()
        .map(|f| {
            j!({"id": f.id, "parent_id": f.parent_id, "name_ct": f.name_ct, "deleted_at": f.deleted_at})
        })
        .collect();
    let files: Vec<Value> = files
        .iter()
        .map(|f| {
            j!({"id": f.id, "folder_id": f.folder_id, "name_ct": f.name_ct, "size": f.size,
                "uploaded_at": f.uploaded_at, "deleted_at": f.deleted_at})
        })
        .collect();
    let body = j!({"folders": folders, "files": files, "used": used(&db, uid).await?,
                   "quota": quota(&state, sess)});
    Ok(json(StatusCode::OK, body.to_string()))
}

/// A live folder of this member's, or `None`.
pub(super) async fn live_folder(db: &SqlitePool, user_id: i64, id: i64) -> Result<bool, AppError> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM drive_folders WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(user_id)
    .fetch_optional(db)
    .await?
    .is_some())
}

/// The target folder of a request: `Ok(None)` is the root. An unknown one is a 404.
async fn target(
    db: &SqlitePool,
    user_id: i64,
    b: &Map<String, Value>,
    key: &str,
) -> Result<Result<Option<i64>, Response>, AppError> {
    match b.get(key) {
        None | Some(Value::Null) => Ok(Ok(None)),
        Some(_) => match num(b, key) {
            Some(id) if live_folder(db, user_id, id).await? => Ok(Ok(Some(id))),
            _ => Ok(Err(
                AppError::new(StatusCode::NOT_FOUND, "not found").into_response()
            )),
        },
    }
}

/// A folder or file name: base64url ciphertext of a sensible size.
pub(super) fn name_ok(s: &str) -> bool {
    (16..=4096).contains(&s.len()) && b64url_ok(s)
}

/// `kind`: `file` or `folder`.
pub(super) fn kind(b: &Map<String, Value>) -> Option<&str> {
    b.get("kind")
        .and_then(Value::as_str)
        .filter(|k| matches!(*k, "file" | "folder"))
}

pub(super) const KIND_MSG: &str = "kind: file or folder";
pub(super) const OK: &str = "{\"ok\":true}";

async fn api_create(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let uid = sess.user_id.0;
    let Some(name) = b
        .get("name_ct")
        .and_then(Value::as_str)
        .filter(|s| name_ok(s))
    else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, NAME_MSG).into_response());
    };
    let db = state.db().await;
    let parent = match target(&db, uid, &b, "parent_id").await? {
        Ok(p) => p,
        Err(r) => return Ok(r),
    };
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM drive_folders WHERE user_id = ?")
        .bind(uid)
        .fetch_one(&db)
        .await?;
    if count >= MAX_FOLDERS {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "too many folders").into_response());
    }
    let id =
        sqlx::query("INSERT INTO drive_folders (user_id, parent_id, name_ct) VALUES (?, ?, ?)")
            .bind(uid)
            .bind(parent)
            .bind(name)
            .execute(&db)
            .await?
            .last_insert_rowid();
    Ok(json(StatusCode::OK, format!("{{\"ok\":true,\"id\":{id}}}")))
}

async fn api_rename(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(name) = b
        .get("name_ct")
        .and_then(Value::as_str)
        .filter(|s| name_ok(s))
    else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, NAME_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let sql = if kind == "file" {
        "UPDATE user_files SET name_ct = ? WHERE id = ? AND user_id = ? AND deleted_at IS NULL"
    } else {
        "UPDATE drive_folders SET name_ct = ? WHERE id = ? AND user_id = ? AND deleted_at IS NULL"
    };
    let db = state.db().await;
    let done = sqlx::query(sql)
        .bind(name)
        .bind(id)
        .bind(sess.user_id.0)
        .execute(&db)
        .await?
        .rows_affected();
    if done == 0 {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    Ok(json(StatusCode::OK, OK.into()))
}

async fn api_move(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let uid = sess.user_id.0;
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let db = state.db().await;
    let dest = match target(&db, uid, &b, "folder_id").await? {
        Ok(d) => d,
        Err(r) => return Ok(r),
    };
    let sql = if kind == "file" {
        "UPDATE user_files SET folder_id = ? WHERE id = ? AND user_id = ? AND deleted_at IS NULL"
    } else {
        if !live_folder(&db, uid, id).await? {
            return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
        }
        // Walk up from the destination: reaching the folder itself would make a loop.
        if let Some(d) = dest {
            let inside: Option<i64> = sqlx::query_scalar(
                "WITH RECURSIVE up(id, parent_id) AS (
                   SELECT id, parent_id FROM drive_folders WHERE id = ?
                   UNION ALL
                   SELECT f.id, f.parent_id FROM drive_folders f JOIN up ON f.id = up.parent_id
                 ) SELECT 1 FROM up WHERE id = ?",
            )
            .bind(d)
            .bind(id)
            .fetch_optional(&db)
            .await?;
            if inside.is_some() {
                return Ok(AppError::new(
                    StatusCode::BAD_REQUEST,
                    "a folder can't move inside itself",
                )
                .into_response());
            }
        }
        "UPDATE drive_folders SET parent_id = ? WHERE id = ? AND user_id = ? AND deleted_at IS NULL"
    };
    let done = sqlx::query(sql)
        .bind(dest)
        .bind(id)
        .bind(uid)
        .execute(&db)
        .await?
        .rows_affected();
    if done == 0 {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    Ok(json(StatusCode::OK, OK.into()))
}

/// `t`: a folder of this member's and everything under it (binds: folder id, user id).
macro_rules! subtree {
    ($tail:literal) => {
        concat!(
            "WITH RECURSIVE t(id) AS (
               SELECT id FROM drive_folders WHERE id = ? AND user_id = ?
               UNION ALL
               SELECT f.id FROM drive_folders f JOIN t ON f.parent_id = t.id
             ) ",
            $tail
        )
    };
}

/// Trash a folder and everything live inside it, all with one timestamp, so restoring brings
/// back exactly what this trashed and not what was trashed earlier on its own.
async fn api_trash(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let uid = sess.user_id.0;
    let db = state.db().await;
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    if !live_folder(&db, uid, id).await? {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    let now: i64 = sqlx::query_scalar("SELECT unixepoch()")
        .fetch_one(&db)
        .await?;
    let mut tx = db.begin().await?;
    sqlx::query(subtree!(
        "UPDATE user_files SET deleted_at = ?
         WHERE deleted_at IS NULL AND folder_id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(uid)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(subtree!(
        "UPDATE drive_folders SET deleted_at = ?
         WHERE deleted_at IS NULL AND id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(uid)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(json(StatusCode::OK, OK.into()))
}

/// Restore a file or a folder. Something whose folder is gone or still in the trash comes back
/// to the root, where it can be found.
async fn api_restore(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let uid = sess.user_id.0;
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let db = state.db().await;
    if kind == "file" {
        let done = sqlx::query(
            "UPDATE user_files SET deleted_at = NULL, folder_id = (
               SELECT d.id FROM drive_folders d
               WHERE d.id = user_files.folder_id AND d.deleted_at IS NULL
             ) WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL",
        )
        .bind(id)
        .bind(uid)
        .execute(&db)
        .await?
        .rows_affected();
        if done == 0 {
            return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
        }
        return Ok(json(StatusCode::OK, OK.into()));
    }
    let when: Option<i64> = sqlx::query_scalar(
        "SELECT deleted_at FROM drive_folders WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL",
    )
    .bind(id)
    .bind(uid)
    .fetch_optional(&db)
    .await?;
    let Some(when) = when else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let mut tx = db.begin().await?;
    sqlx::query(subtree!(
        "UPDATE user_files SET deleted_at = NULL
         WHERE deleted_at = ? AND folder_id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(uid)
    .bind(when)
    .execute(&mut *tx)
    .await?;
    sqlx::query(subtree!(
        "UPDATE drive_folders SET deleted_at = NULL
         WHERE deleted_at = ? AND id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(uid)
    .bind(when)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE drive_folders SET parent_id = NULL WHERE id = ? AND parent_id IN
           (SELECT id FROM drive_folders WHERE deleted_at IS NOT NULL)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(json(StatusCode::OK, OK.into()))
}

/// Delete a trashed folder forever, with everything in it.
async fn api_purge(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let uid = sess.user_id.0;
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let db = state.db().await;
    let trashed: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM drive_folders WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL",
    )
    .bind(id)
    .bind(uid)
    .fetch_optional(&db)
    .await?;
    if trashed.is_none() {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    }
    let files: Vec<i64> = sqlx::query_scalar(subtree!(
        "SELECT id FROM user_files
         WHERE deleted_at IS NOT NULL AND folder_id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(uid)
    .fetch_all(&db)
    .await?;
    for file in files {
        purge_row(&state, &db, uid, file).await?;
    }
    // Children go with it (`ON DELETE CASCADE`).
    sqlx::query("DELETE FROM drive_folders WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(uid)
        .execute(&db)
        .await?;
    Ok(json(StatusCode::OK, OK.into()))
}
