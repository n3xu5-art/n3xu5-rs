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
use n3xu5_core::words;
use serde_json::{Map, Value, json as j};

use super::App;
use super::drive_tree::{self as tree, Owner, target};
use super::files::{b64url_ok, purge_row, quota, used};
use super::groups::{gate, num};
use crate::error::AppError;
use crate::state::AppState;
use crate::util::json;

// More folders than anyone needs (`limits.files.max_folders`); it only stops a script filling
// the table.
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

const SHELL: &str = "<noscript><style>#drive{display:none}</style></noscript><div class=\"drive\" id=\"drive\">
<aside class=\"drive-side\">
<div class=\"drive-new\"><button id=\"new-btn\" type=\"button\" aria-haspopup=\"true\" aria-expanded=\"false\">{new}</button>
</div>
<nav aria-label=\"drive\"><a href=\"#\" id=\"go-root\">{mine}</a><a href=\"#\" id=\"go-shared\">{shared}</a><a href=\"#\" id=\"go-trash\">{trash}</a></nav>
<p id=\"drive-used\" class=\"hint\"></p>
</aside>
<section class=\"drive-main\" id=\"drive-main\" aria-label=\"files\">
<div class=\"drive-top\"><nav id=\"drive-crumbs\" aria-label=\"folder path\"></nav><input id=\"drive-search\" type=\"search\" aria-label=\"search your files\"></div>
<p id=\"drive-status\" class=\"hint\" role=\"status\"></p>
<div id=\"drive-list\"></div>
</section>
</div>
<input id=\"drive-files\" type=\"file\" multiple hidden>
<input id=\"drive-folder\" type=\"file\" webkitdirectory hidden>
<dialog id=\"drive-dialog\" class=\"drive-dialog\"></dialog>";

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
        "<style>.wrap{{max-width:980px}}</style><h1 class=\"drive-title\">drive</h1>{unlock}{office}{shell}
<script src=\"/drive.mjs\" type=\"module\" id=\"drive-module\" data-max-upload=\"{most}\"></script>",
        unlock = super::unlock_panel(sess),
        shell = SHELL
            .replace("{new}", words::NEW)
            .replace("{mine}", words::MY_DRIVE)
            .replace("{shared}", words::SHARED_FILES)
            .replace("{trash}", words::TRASH),
        most = state.0.config.limits.files.max_upload_bytes,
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
    /// The file's own key, if it has one (SHARING.md §4.3).
    key_ct: Option<String>,
    /// Only for `version`; never sent.
    r2_key: String,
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
        "SELECT id, folder_id, name_ct, size, uploaded_at, deleted_at, key_ct, r2_key FROM user_files WHERE user_id = ? ORDER BY id",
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
    let linked: std::collections::HashSet<i64> =
        crate::access::file_links(&db, uid, crate::access::now())
            .await?
            .iter()
            .map(|l| l.file)
            .collect();
    let files: Vec<Value> = files
        .iter()
        .map(|f| {
            j!({"id": f.id, "folder_id": f.folder_id, "name_ct": f.name_ct, "size": f.size,
                "uploaded_at": f.uploaded_at, "deleted_at": f.deleted_at,
                "key_ct": f.key_ct, "linked": linked.contains(&f.id),
                "version": super::files::version(&f.r2_key)})
        })
        .collect();
    let body = j!({"folders": folders, "files": files, "used": used(&db, uid).await?,
                   "quota": quota(&state, sess)});
    Ok(json(StatusCode::OK, body.to_string()))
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
    let Some(parent) = target(&db, Owner::Member(uid), &b, "parent_id").await? else {
        return Ok(AppError::not_found().into_response());
    };
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM drive_folders WHERE user_id = ?")
        .bind(uid)
        .fetch_one(&db)
        .await?;
    if count >= state.0.config.limits.files.max_folders {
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

/// A file got its own key, or lost it, after this app read the list.
const OTHER_KEY: &str =
    "This file has a link now, or its link ended. Load Drive again, or rename it on the website.";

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
        return Ok(AppError::not_found().into_response());
    };
    let db = state.db().await;
    let uid = sess.user_id.0;
    let done = if kind == "file" {
        if let Some(r) = super::files::kept_as_it_is(&db, uid, id).await? {
            return Ok(r);
        }
        // The key that seals the new name: the file's own, or none for the data key. An app that does not
        // know of such keys must not seal a name that then opens nowhere.
        let key = b.get("key_ct").and_then(Value::as_str);
        let now: Option<Option<String>> = sqlx::query_scalar(
            "SELECT key_ct FROM user_files WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
        )
        .bind(id)
        .bind(uid)
        .fetch_optional(&db)
        .await?;
        if now.is_some_and(|k| k.as_deref() != key) {
            return Ok(AppError::new(StatusCode::CONFLICT, OTHER_KEY).into_response());
        }
        sqlx::query(concat!(
            "UPDATE user_files SET name_ct = ?1 WHERE id = ?2 AND user_id = ?3 AND deleted_at IS NULL AND key_ct IS ?4 AND ",
            super::files::not_held!("?3", "?2")
        ))
        .bind(name)
        .bind(id)
        .bind(uid)
        .bind(key)
    } else {
        sqlx::query(
            "UPDATE drive_folders SET name_ct = ? WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
        )
        .bind(name)
        .bind(id)
        .bind(uid)
    }
    .execute(&db)
    .await?
    .rows_affected();
    if done == 0 {
        return Ok(AppError::not_found().into_response());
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
    let me = Owner::Member(sess.user_id.0);
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::not_found().into_response());
    };
    let db = state.db().await;
    let Some(dest) = target(&db, me, &b, "folder_id").await? else {
        return Ok(AppError::not_found().into_response());
    };
    moved(tree::move_item(&db, me, kind == "file", id, dest).await?)
}

/// The answer to a move, for both drives.
pub(super) fn moved(m: tree::Moved) -> Result<Response, AppError> {
    Ok(match m {
        tree::Moved::Done => json(StatusCode::OK, OK.into()),
        tree::Moved::NotFound => AppError::not_found().into_response(),
        tree::Moved::Loop => {
            AppError::new(StatusCode::BAD_REQUEST, "a folder can't move inside itself")
                .into_response()
        }
    })
}

/// Trash a folder and everything live inside it (a file alone goes through `/api/files`).
async fn api_trash(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let me = Owner::Member(sess.user_id.0);
    let db = state.db().await;
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::not_found().into_response());
    };
    let now: i64 = sqlx::query_scalar("SELECT unixepoch()")
        .fetch_one(&db)
        .await?;
    if !tree::trash_folder(&db, me, id, now).await? {
        return Ok(AppError::not_found().into_response());
    }
    Ok(json(StatusCode::OK, OK.into()))
}

/// Restore a file or a folder.
async fn api_restore(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let Some(kind) = kind(&b) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, KIND_MSG).into_response());
    };
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::not_found().into_response());
    };
    let db = state.db().await;
    let me = Owner::Member(sess.user_id.0);
    if !tree::restore(&db, me, kind == "file", id).await? {
        return Ok(AppError::not_found().into_response());
    }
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
    let me = Owner::Member(uid);
    let Some(id) = num(&b, "id") else {
        return Ok(AppError::not_found().into_response());
    };
    let db = state.db().await;
    if !tree::trashed_folder(&db, me, id).await? {
        return Ok(AppError::not_found().into_response());
    }
    for file in tree::trashed_files_under(&db, me, id).await? {
        purge_row(&state, &db, uid, file).await?;
    }
    tree::delete_folder(&db, me, id).await?;
    Ok(json(StatusCode::OK, OK.into()))
}
