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
use serde_json::{Value, json as j};
use sqlx::SqlitePool;

use super::App;
use super::drive::{KIND_MSG, NAME_MSG, OK, kind, moved, name_ok};
use super::drive_tree::{self as tree, Owner, target};
use super::groups::{gate, kind_ok, num, session};
use crate::error::AppError;
use crate::state::AppState;
use crate::util::json;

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

fn not_found() -> Response {
    AppError::not_found().into_response()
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
    .bind(state.0.config.limits.retention.group_trash_days.saturating_mul(86_400))
    .fetch_all(&db)
    .await?;
    for id in expired {
        drop_file(&state, &db, gid, id).await?;
    }
    sqlx::query(
        "DELETE FROM drive_folders WHERE group_id = ? AND deleted_at IS NOT NULL AND deleted_at < unixepoch() - ?",
    )
    .bind(gid)
    .bind(state.0.config.limits.retention.group_trash_days.saturating_mul(86_400))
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
    let Some(parent) = target(&db, Owner::Group(gid), &b, "parent_id").await? else {
        return Ok(not_found());
    };
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM drive_folders WHERE group_id = ?")
        .bind(gid)
        .fetch_one(&db)
        .await?;
    if count >= state.0.config.limits.files.max_folders {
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
    let g = Owner::Group(gid);
    let Some(dest) = target(&db, g, &b, "folder_id").await? else {
        return Ok(not_found());
    };
    moved(tree::move_item(&db, g, kind == "file", id, dest).await?)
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
    if !tree::trash_folder(&db, Owner::Group(gid), id, now).await? {
        return Ok(not_found());
    }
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
    if !tree::restore(&db, Owner::Group(gid), kind == "file", id).await? {
        return Ok(not_found());
    }
    Ok(json(StatusCode::OK, OK.into()))
}

/// Delete forever: a file by its uploader or the group's owner, a folder by the owner only.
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
    let g = Owner::Group(gid);
    if !tree::trashed_folder(&db, g, id).await? {
        return Ok(not_found());
    }
    if role != "owner" {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "only the owner").into_response());
    }
    for file in tree::trashed_files_under(&db, g, id).await? {
        drop_file(&state, &db, gid, file).await?;
    }
    tree::delete_folder(&db, g, id).await?;
    Ok(json(StatusCode::OK, OK.into()))
}
