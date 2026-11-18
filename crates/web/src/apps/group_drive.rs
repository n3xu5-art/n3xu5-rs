//! `/api/groups/{id}/tree` and friends (`docs/design/DRIVE.md`): folders and Trash inside a shared
//! folder, the group side of `drive.rs`. Any member can organise; only the owner or a file's
//! uploader can delete forever. A non-member gets a 404 for all of it (`GROUPS.md` §2).

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bytes::Bytes;
use n3xu5_store::{Key, Namespace};
use serde_json::{Map, Value, json as j};
use sqlx::SqlitePool;

use super::App;
use super::groups::{gate, kind_ok, num, session};
use crate::error::AppError;
use crate::state::AppState;
use crate::util::json;

const MAX_FOLDERS: i64 = 20_000;
const THIRTY_DAYS: i64 = 2_592_000;
const NAME_MSG: &str = "name_ct (base64url IV||ciphertext) required";
const KIND_MSG: &str = "kind: file or folder";
const OK: &str = "{\"ok\":true}";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/groups/{id}/tree", get(api_tree))
        .route("/api/groups/{id}/folders", post(api_create))
        .route("/api/groups/{id}/rename", post(api_rename))
        .route("/api/groups/{id}/move", post(api_move))
        .route("/api/groups/{id}/trash", post(api_trash))
        .route("/api/groups/{id}/restore", post(api_restore))
        .route("/api/groups/{id}/purge", post(api_purge))
}

/// `t`: a folder of this group and everything under it (binds: folder id, group id).
macro_rules! subtree {
    ($tail:literal) => {
        concat!(
            "WITH RECURSIVE t(id) AS (
               SELECT id FROM drive_folders WHERE id = ? AND group_id = ?
               UNION ALL
               SELECT f.id FROM drive_folders f JOIN t ON f.parent_id = t.id
             ) ",
            $tail
        )
    };
}

macro_rules! try_r {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(r) => return Ok(*r),
        }
    };
}

fn not_found() -> Response {
    AppError::new(StatusCode::NOT_FOUND, "not found").into_response()
}

fn name_ok(s: &str) -> bool {
    (16..=4096).contains(&s.len()) && super::files::b64url_ok(s)
}

fn kind(b: &Map<String, Value>) -> Option<&str> {
    b.get("kind")
        .and_then(Value::as_str)
        .filter(|k| matches!(*k, "file" | "folder"))
}

async fn live_folder(db: &SqlitePool, gid: i64, id: i64) -> Result<bool, AppError> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM drive_folders WHERE id = ? AND group_id = ? AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(gid)
    .fetch_optional(db)
    .await?
    .is_some())
}

/// Used by an upload's `?folder=` too.
pub(super) async fn folder_of_group(db: &SqlitePool, gid: i64, id: i64) -> Result<bool, AppError> {
    live_folder(db, gid, id).await
}

async fn target(
    db: &SqlitePool,
    gid: i64,
    b: &Map<String, Value>,
    key: &str,
) -> Result<Result<Option<i64>, Response>, AppError> {
    match b.get(key) {
        None | Some(Value::Null) => Ok(Ok(None)),
        Some(_) => match num(b, key) {
            Some(id) if live_folder(db, gid, id).await? => Ok(Ok(Some(id))),
            _ => Ok(Err(not_found())),
        },
    }
}

async fn drop_file(state: &AppState, db: &SqlitePool, gid: i64, id: i64) -> Result<(), AppError> {
    let key: Option<String> =
        sqlx::query_scalar("SELECT r2_key FROM group_files WHERE id = ? AND group_id = ?")
            .bind(id)
            .bind(gid)
            .fetch_optional(db)
            .await?;
    sqlx::query("DELETE FROM group_files WHERE id = ? AND group_id = ?")
        .bind(id)
        .bind(gid)
        .execute(db)
        .await?;
    if let Some(Ok(k)) = key.as_deref().map(Key::parse) {
        let _ = state.store().await.delete(Namespace::Files, &k).await;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Folder {
    id: i64,
    parent_id: Option<i64>,
    key_version: Option<i64>,
    name_ct: String,
    deleted_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct File {
    id: i64,
    folder_id: Option<i64>,
    key_version: i64,
    name_version: Option<i64>,
    name_ct: String,
    size: i64,
    rev: i64,
    uploaded_by: Option<i64>,
    updated_by: Option<i64>,
    updated_at: i64,
    deleted_at: Option<i64>,
}

async fn api_tree(
    app: App,
    State(state): State<AppState>,
    Path(gid): Path<i64>,
) -> Result<Response, AppError> {
    let sess = try_r!(session(&app));
    let db = state.db().await;
    if kind_ok(&db, gid, sess.user_id.0, "shared").await?.is_none() {
        return Ok(not_found());
    }
    let expired: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM group_files WHERE group_id = ? AND deleted_at IS NOT NULL AND deleted_at < unixepoch() - ?",
    )
    .bind(gid)
    .bind(THIRTY_DAYS)
    .fetch_all(&db)
    .await?;
    for id in expired {
        drop_file(&state, &db, gid, id).await?;
    }
    sqlx::query(
        "DELETE FROM drive_folders WHERE group_id = ? AND deleted_at IS NOT NULL AND deleted_at < unixepoch() - ?",
    )
    .bind(gid)
    .bind(THIRTY_DAYS)
    .execute(&db)
    .await?;
    let folders: Vec<Folder> = sqlx::query_as(
        "SELECT id, parent_id, key_version, name_ct, deleted_at FROM drive_folders WHERE group_id = ? ORDER BY id",
    )
    .bind(gid)
    .fetch_all(&db)
    .await?;
    let files: Vec<File> = sqlx::query_as(
        "SELECT id, folder_id, key_version, name_version, name_ct, size, rev, uploaded_by, updated_by, updated_at, deleted_at
         FROM group_files WHERE group_id = ? ORDER BY id",
    )
    .bind(gid)
    .fetch_all(&db)
    .await?;
    let folders: Vec<Value> = folders
        .iter()
        .map(|f| {
            j!({"id": f.id, "parent_id": f.parent_id, "key_version": f.key_version,
                "name_ct": f.name_ct, "deleted_at": f.deleted_at})
        })
        .collect();
    let files: Vec<Value> = files
        .iter()
        .map(|f| {
            j!({"id": f.id, "folder_id": f.folder_id, "key_version": f.key_version,
                "name_version": f.name_version.unwrap_or(f.key_version),
                "name_ct": f.name_ct, "size": f.size, "rev": f.rev,
                "uploaded_by": f.uploaded_by, "updated_by": f.updated_by,
                "updated_at": f.updated_at, "deleted_at": f.deleted_at})
        })
        .collect();
    Ok(json(
        StatusCode::OK,
        j!({"folders": folders, "files": files}).to_string(),
    ))
}

async fn api_create(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    let Some((_, g)) = kind_ok(&db, gid, sess.user_id.0, "shared").await? else {
        return Ok(not_found());
    };
    let Some(name) = b
        .get("name_ct")
        .and_then(Value::as_str)
        .filter(|s| name_ok(s))
    else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, NAME_MSG).into_response());
    };
    if num(&b, "key_version") != Some(g.key_version) {
        return Ok(AppError::new(StatusCode::CONFLICT, "stale key_version").into_response());
    }
    let parent = match target(&db, gid, &b, "parent_id").await? {
        Ok(p) => p,
        Err(r) => return Ok(r),
    };
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM drive_folders WHERE group_id = ?")
        .bind(gid)
        .fetch_one(&db)
        .await?;
    if count >= MAX_FOLDERS {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "too many folders").into_response());
    }
    let id = sqlx::query(
        "INSERT INTO drive_folders (group_id, parent_id, key_version, name_ct) VALUES (?, ?, ?, ?)",
    )
    .bind(gid)
    .bind(parent)
    .bind(g.key_version)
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
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    let Some((_, g)) = kind_ok(&db, gid, sess.user_id.0, "shared").await? else {
        return Ok(not_found());
    };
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
    // A new name is always sealed with the current key; a file's body keeps its version.
    if num(&b, "key_version") != Some(g.key_version) {
        return Ok(AppError::new(StatusCode::CONFLICT, "stale key_version").into_response());
    }
    let Some(id) = num(&b, "id") else {
        return Ok(not_found());
    };
    let sql = if kind == "file" {
        "UPDATE group_files SET name_ct = ?, name_version = ? WHERE id = ? AND group_id = ? AND deleted_at IS NULL"
    } else {
        "UPDATE drive_folders SET name_ct = ?, key_version = ? WHERE id = ? AND group_id = ? AND deleted_at IS NULL"
    };
    let done = sqlx::query(sql)
        .bind(name)
        .bind(g.key_version)
        .bind(id)
        .bind(gid)
        .execute(&db)
        .await?
        .rows_affected();
    if done == 0 {
        return Ok(not_found());
    }
    Ok(json(StatusCode::OK, OK.into()))
}

async fn api_move(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    if kind_ok(&db, gid, sess.user_id.0, "shared").await?.is_none() {
        return Ok(not_found());
    }
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(not_found());
    };
    let dest = match target(&db, gid, &b, "folder_id").await? {
        Ok(d) => d,
        Err(r) => return Ok(r),
    };
    let sql = if kind == "file" {
        "UPDATE group_files SET folder_id = ? WHERE id = ? AND group_id = ? AND deleted_at IS NULL"
    } else {
        if !live_folder(&db, gid, id).await? {
            return Ok(not_found());
        }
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
        "UPDATE drive_folders SET parent_id = ? WHERE id = ? AND group_id = ? AND deleted_at IS NULL"
    };
    let done = sqlx::query(sql)
        .bind(dest)
        .bind(id)
        .bind(gid)
        .execute(&db)
        .await?
        .rows_affected();
    if done == 0 {
        return Ok(not_found());
    }
    Ok(json(StatusCode::OK, OK.into()))
}

async fn api_trash(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    if kind_ok(&db, gid, sess.user_id.0, "shared").await?.is_none() {
        return Ok(not_found());
    }
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(not_found());
    };
    let now: i64 = sqlx::query_scalar("SELECT unixepoch()")
        .fetch_one(&db)
        .await?;
    if kind == "file" {
        let done = sqlx::query(
            "UPDATE group_files SET deleted_at = ? WHERE id = ? AND group_id = ? AND deleted_at IS NULL",
        )
        .bind(now)
        .bind(id)
        .bind(gid)
        .execute(&db)
        .await?
        .rows_affected();
        if done == 0 {
            return Ok(not_found());
        }
        return Ok(json(StatusCode::OK, OK.into()));
    }
    if !live_folder(&db, gid, id).await? {
        return Ok(not_found());
    }
    let mut tx = db.begin().await?;
    sqlx::query(subtree!(
        "UPDATE group_files SET deleted_at = ?
         WHERE deleted_at IS NULL AND folder_id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(gid)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(subtree!(
        "UPDATE drive_folders SET deleted_at = ?
         WHERE deleted_at IS NULL AND id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(gid)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(json(StatusCode::OK, OK.into()))
}

async fn api_restore(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    if kind_ok(&db, gid, sess.user_id.0, "shared").await?.is_none() {
        return Ok(not_found());
    }
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(not_found());
    };
    if kind == "file" {
        let done = sqlx::query(
            "UPDATE group_files SET deleted_at = NULL, folder_id = (
               SELECT d.id FROM drive_folders d
               WHERE d.id = group_files.folder_id AND d.deleted_at IS NULL
             ) WHERE id = ? AND group_id = ? AND deleted_at IS NOT NULL",
        )
        .bind(id)
        .bind(gid)
        .execute(&db)
        .await?
        .rows_affected();
        if done == 0 {
            return Ok(not_found());
        }
        return Ok(json(StatusCode::OK, OK.into()));
    }
    let when: Option<i64> = sqlx::query_scalar(
        "SELECT deleted_at FROM drive_folders WHERE id = ? AND group_id = ? AND deleted_at IS NOT NULL",
    )
    .bind(id)
    .bind(gid)
    .fetch_optional(&db)
    .await?;
    let Some(when) = when else {
        return Ok(not_found());
    };
    let mut tx = db.begin().await?;
    sqlx::query(subtree!(
        "UPDATE group_files SET deleted_at = NULL
         WHERE deleted_at = ? AND folder_id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(gid)
    .bind(when)
    .execute(&mut *tx)
    .await?;
    sqlx::query(subtree!(
        "UPDATE drive_folders SET deleted_at = NULL
         WHERE deleted_at = ? AND id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(gid)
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

async fn api_purge(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(gid): Path<i64>,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let uid = sess.user_id.0;
    let db = state.db().await;
    let Some((role, _)) = kind_ok(&db, gid, uid, "shared").await? else {
        return Ok(not_found());
    };
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(not_found());
    };
    if kind == "file" {
        let row: Option<(Option<i64>,)> = sqlx::query_as(
            "SELECT uploaded_by FROM group_files WHERE id = ? AND group_id = ? AND deleted_at IS NOT NULL",
        )
        .bind(id)
        .bind(gid)
        .fetch_optional(&db)
        .await?;
        let Some((uploader,)) = row else {
            return Ok(not_found());
        };
        if role != "owner" && uploader != Some(uid) {
            return Ok(
                AppError::new(StatusCode::FORBIDDEN, "only the uploader or the owner")
                    .into_response(),
            );
        }
        drop_file(&state, &db, gid, id).await?;
        return Ok(json(StatusCode::OK, OK.into()));
    }
    let trashed: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM drive_folders WHERE id = ? AND group_id = ? AND deleted_at IS NOT NULL",
    )
    .bind(id)
    .bind(gid)
    .fetch_optional(&db)
    .await?;
    if trashed.is_none() {
        return Ok(not_found());
    }
    if role != "owner" {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "only the owner").into_response());
    }
    let files: Vec<i64> = sqlx::query_scalar(subtree!(
        "SELECT id FROM group_files
         WHERE deleted_at IS NOT NULL AND folder_id IN (SELECT id FROM t)"
    ))
    .bind(id)
    .bind(gid)
    .fetch_all(&db)
    .await?;
    for file in files {
        drop_file(&state, &db, gid, file).await?;
    }
    sqlx::query("DELETE FROM drive_folders WHERE id = ? AND group_id = ?")
        .bind(id)
        .bind(gid)
        .execute(&db)
        .await?;
    Ok(json(StatusCode::OK, OK.into()))
}
