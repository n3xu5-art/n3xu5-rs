//! `/files` and `/api/files*` (RS-27): each member's encrypted file storage, byte-identical to
//! the reference's `fileWeb` / `filePage` and the files API. The server stores exactly what
//! it's sent: a file is `IV || AES-GCM ciphertext` under the member's user data key, and its
//! name travels as base64url ciphertext in `?name=`. Nothing here can read either.
//!
//! **An addition:** `POST /api/files?replace=<id>` stores a new ciphertext for one of the
//! member's own files, which is how an office app's Save lands (RS-70). Adding `&if=<version>`
//! makes it conditional (`DRIVE-ADAPTER.md` §5): if someone saved since that version, nothing
//! changes and the answer is 409 with the current one. A file's version is a hash of its object
//! key, which is new on every save, so it needs no column of its own.
//!
//! **Another one:** `&key=<sealed key>` says that the name and the body are sealed with a key of the
//! file's own, which a link to it needs (SHARING.md §4.3). Without it, the member's data key seals them,
//! so an app that does not know of such keys still saves correctly; the file's links then end.
//!
//! **One deliberate fix:** the reference's own upload never worked. Its browser module
//! (`files.mjs`) POSTs the raw ciphertext with no `Content-Type`, and the API's JSON-only gate
//! refused that with `415 json only`; only a body mislabelled `application/json` got through.
//! Here `POST /api/files` also takes no `Content-Type` or `application/octet-stream`, from this
//! site's own Origin, so the served `files.mjs` stays byte-identical. The CSRF defence is
//! unchanged: the session cookie is `SameSite=Strict`, so a cross-site request carries no
//! session.

use axum::Router;
use axum::body::Body;
use axum::extract::{OriginalUri, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use bytes::Bytes;
use n3xu5_store::{Key, Namespace};
use serde_json::Value;
use sqlx::SqlitePool;

use super::drive_tree::{Owner, live_folder, still_there};
use super::uploads::{Kind, UploadSlot, declared_len, keep, over_quota, stream_to_store, too_big};
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;
use crate::util::json;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/files", any(web))
        .route("/files/", any(web))
        .route("/files/{*rest}", any(web))
        .route("/api/files", get(api_list).post(api_upload))
        .route("/api/files/dl", get(api_download))
        .route("/api/files/del", post(api_delete))
        .route("/api/files/trash", get(api_trash))
        .route("/api/files/restore", post(api_restore))
        .route("/api/files/purge", post(api_purge))
        .route("/office.mjs", get(office_module))
}

// Per upload (`limits.files.max_upload_bytes`), and live files per member or per group
// (`limits.files.max_files`), are the operator's.

/// The member's own quota, else `[files] default_quota`.
pub(super) fn quota(state: &AppState, sess: &Session) -> i64 {
    sess.files_quota
        .filter(|&q| q > 0)
        .unwrap_or(state.0.config.files.default_quota)
}

/// What each version's file row counts against the host's quota (MEMBER-SITES.md §7, RS-137),
/// so the database can't grow for free.
const SITE_FILE_ROW_BYTES: i64 = 256;

/// Everything a member's one quota counts (D-47): their own files (the trash included), the
/// files of the groups they own (GROUPS.md §2), and the blobs and readers' uploads of the sites
/// they host (MEMBER-SITES.md §7). Every quota check and every "used" figure reads this, so the
/// quota stays one number.
pub(super) async fn used(db: &SqlitePool, owner_id: i64) -> Result<i64, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE((SELECT SUM(size) FROM user_files WHERE user_id = ?1), 0)
              + COALESCE((SELECT SUM(gf.size) FROM group_files gf
                          JOIN groups g ON g.id = gf.group_id
                          WHERE g.owner_id = ?1), 0)
              + COALESCE((SELECT SUM(b.size) FROM site_blobs b
                          JOIN sites s ON s.id = b.site_id
                          WHERE s.host_user = ?1), 0)
              + COALESCE((SELECT SUM(u.size) FROM site_uploads u
                          JOIN sites s ON s.id = u.site_id
                          WHERE s.host_user = ?1), 0)
              + COALESCE((SELECT SUM(LENGTH(CAST(n.body AS BLOB))) FROM site_notes n
                          JOIN sites s ON s.id = n.site_id
                          WHERE s.host_user = ?1), 0)
              + COALESCE((SELECT COUNT(*) * ?2 FROM site_files f
                          JOIN site_versions v ON v.id = f.version_id
                          JOIN sites s ON s.id = v.site_id
                          WHERE s.host_user = ?1), 0)",
    )
    .bind(owner_id)
    .bind(SITE_FILE_ROW_BYTES)
    .fetch_one(db)
    .await?)
}

/// Once a UTC day, add what each member who pays for storage has stored to their month
/// (STORAGE.md §7). They pay if a donation gave them the storage they still have. Returns how many
/// were measured.
pub async fn measure(db: &SqlitePool) -> Result<usize, AppError> {
    let paying: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE files_quota > 0
            AND id IN (SELECT user_id FROM upgrades WHERE kind = 'donation' AND storage_bytes > 0)
            AND id NOT IN (SELECT user_id FROM storage_usage WHERE day = date('now'))",
    )
    .fetch_all(db)
    .await?;
    for &id in &paying {
        sqlx::query(
            "INSERT INTO storage_usage (user_id, month, bytes, day)
             VALUES (?, strftime('%Y-%m', 'now'), ?, date('now'))
             ON CONFLICT DO UPDATE SET bytes = bytes + excluded.bytes, days = days + 1, day = excluded.day
              WHERE day != excluded.day",
        )
        .bind(id)
        .bind(used(db, id).await?)
        .execute(db)
        .await?;
    }
    Ok(paying.len())
}

/// A paying member's months, the latest first: the month, the average stored, the days measured.
pub(super) async fn measured(
    db: &SqlitePool,
    id: i64,
) -> Result<Vec<(String, i64, i64)>, AppError> {
    Ok(sqlx::query_as(
        "SELECT month, bytes / days, days FROM storage_usage WHERE user_id = ? ORDER BY month DESC",
    )
    .bind(id)
    .fetch_all(db)
    .await?)
}

/// Those months as a line each page can show, or nothing.
pub(super) fn months(rows: &[(String, i64, i64)]) -> String {
    rows.iter()
        .map(|(month, average, days)| {
            let s = if *days == 1 { "" } else { "s" };
            format!(
                "{month}: {} over {days} day{s}",
                super::admin_members::gib(*average)
            )
        })
        .collect::<Vec<_>>()
        .join("<br>")
}

#[derive(sqlx::FromRow)]
struct FileRow {
    id: i64,
    name_ct: String,
    size: i64,
    uploaded_at: i64,
    key_ct: Option<String>,
}

#[derive(sqlx::FromRow)]
struct TrashRow {
    id: i64,
    name_ct: String,
    size: i64,
    uploaded_at: i64,
    deleted_at: i64,
    key_ct: Option<String>,
}

/// A file's version for conditional saves: 16 bytes of SHA-256 over its object key, base64url.
/// Every upload and replace writes a new key, so it changes on every save, and it doesn't
/// reveal where the object is stored.
pub(super) fn version(r2_key: &str) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(r2_key.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&digest[..16])
}

/// A file's own key as the lists have it: only for a file that has one, so the other rows stay as the
/// reference has them.
fn own_key(key_ct: Option<&str>) -> String {
    key_ct.map_or(String::new(), |k| {
        format!(",\"key_ct\":{}", super::rows::json_str(k))
    })
}

fn stale(current: &str) -> Response {
    json(
        StatusCode::CONFLICT,
        format!("{{\"error\":\"stale version\",\"version\":\"{current}\"}}"),
    )
}

async fn rows(db: &SqlitePool, user_id: i64) -> Result<Vec<FileRow>, AppError> {
    Ok(sqlx::query_as(
        "SELECT id, name_ct, size, uploaded_at, key_ct FROM user_files WHERE user_id = ? AND deleted_at IS NULL ORDER BY id DESC LIMIT 500",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?)
}

async fn trash_rows(db: &SqlitePool, user_id: i64) -> Result<Vec<TrashRow>, AppError> {
    Ok(sqlx::query_as(
        "SELECT id, name_ct, size, uploaded_at, deleted_at, key_ct FROM user_files WHERE user_id = ? AND deleted_at IS NOT NULL ORDER BY deleted_at DESC LIMIT 500",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?)
}

/// Deleting a file moves it to the trash (RS-82): `Some("not found")` if no live row matched,
/// else `None`. The stored object stays until the trash is purged or expires.
async fn delete_row(
    _state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    id: Option<&Value>,
) -> Result<Option<&'static str>, AppError> {
    let res = super::rows::bind(
        sqlx::query(
            "UPDATE user_files SET deleted_at = unixepoch() WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
        ),
        id,
    )
    .map_err(AppError::Internal)?
    .bind(user_id)
    .execute(db)
    .await?;
    Ok((res.rows_affected() == 0).then_some("not found"))
}

/// For a statement that changes or deletes a file: no report holds it at that moment (CP-11). `$user` and
/// `$file` are its parameters.
macro_rules! not_held {
    ($user:literal, $file:literal) => {
        concat!(
            "NOT EXISTS (SELECT 1 FROM content_holds WHERE user_id = ",
            $user,
            " AND slug IN ('file:' || ",
            $file,
            ", '*') AND lifted_at IS NULL)"
        )
    };
}
pub(super) use not_held;

/// A file that a report holds stays as it is (CP-11): the answer that says so, or `None`.
pub(super) async fn kept_as_it_is(
    db: &SqlitePool,
    user_id: i64,
    id: i64,
) -> Result<Option<Response>, AppError> {
    let held = super::safety::held(db, user_id, &super::safety::file_hold_slug(id)).await?;
    Ok(held.then(|| {
        AppError::new(
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            super::share::STUCK,
        )
        .into_response()
    }))
}

/// Remove one row and its stored object (the old hard delete, used by the trash purge). One that a report
/// holds stays.
pub(super) async fn purge_row(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    id: i64,
) -> Result<(), AppError> {
    let row = sqlx::query("SELECT r2_key FROM user_files WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    let Some(row) = row else {
        return Ok(());
    };
    let key: String = sqlx::Row::try_get(&row, "r2_key")?;
    let gone = sqlx::query(concat!(
        "DELETE FROM user_files WHERE id = ?1 AND user_id = ?2 AND r2_key = ?3 AND ",
        not_held!("?2", "?1")
    ))
    .bind(id)
    .bind(user_id)
    .bind(&key)
    .execute(db)
    .await?
    .rows_affected();
    if gone == 0 {
        return Ok(());
    }
    // `env.FILES.delete(key).catch(() => {})`: a missing object isn't an error.
    if let Ok(k) = Key::parse(&key) {
        let _ = state.store().await.delete(Namespace::Files, &k).await;
    }
    Ok(())
}

/// Purge this member's trash that is older than 30 days. Called from the page and the list, so
/// no background job is needed.
pub(super) async fn purge_expired(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
) -> Result<(), AppError> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM user_files WHERE user_id = ? AND deleted_at IS NOT NULL AND deleted_at < unixepoch() - 30 * 86400",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    for id in ids {
        purge_row(state, db, user_id, id).await?;
    }
    sqlx::query(
        "DELETE FROM drive_folders WHERE user_id = ? AND deleted_at IS NOT NULL AND deleted_at < unixepoch() - 2592000",
    )
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Purge every row in this member's trash; returns how many.
async fn purge_all(state: &AppState, db: &SqlitePool, user_id: i64) -> Result<usize, AppError> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM user_files WHERE user_id = ? AND deleted_at IS NOT NULL",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    let n = ids.len();
    for id in ids {
        purge_row(state, db, user_id, id).await?;
    }
    sqlx::query("DELETE FROM drive_folders WHERE user_id = ? AND deleted_at IS NOT NULL")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(n)
}

// ── the API ───────────────────────────────────────────────────────────────────────────────

async fn api_list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let db = state.db().await;
    purge_expired(&state, &db, sess.user_id.0).await?;
    let files: Vec<String> = rows(&db, sess.user_id.0)
        .await?
        .iter()
        .map(|f| {
            format!(
                "{{\"id\":{},\"name_ct\":{},\"size\":{},\"uploaded_at\":{}{}}}",
                f.id,
                super::rows::json_str(&f.name_ct),
                f.size,
                f.uploaded_at,
                own_key(f.key_ct.as_deref())
            )
        })
        .collect();
    Ok(json(
        StatusCode::OK,
        format!(
            "{{\"quota\":{},\"used\":{},\"files\":[{}]}}",
            quota(&state, sess),
            used(&db, sess.user_id.0).await?,
            files.join(",")
        ),
    ))
}

/// The upload's own gate (see the module docs): JSON as the reference allowed, or the raw
/// ciphertext its client actually sends, from this site.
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

/// `b64urlDecode` succeeds: base64(url) characters, and not one stray character past a group.
pub(super) fn b64url_ok(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'/'))
        && s.len() % 4 != 1
}

async fn api_upload(
    app: App,
    State(state): State<AppState>,
    req: Request,
) -> Result<Response, AppError> {
    if let Some(r) = upload_refused(req.headers()) {
        return Ok(r);
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let query: Vec<(String, String)> = crate::util::query_pairs(req.uri());
    let param = |k: &str| {
        query
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    };
    let name = param("name").unwrap_or_default();
    // `?replace=<id>`: a new ciphertext for one of the member's own files (an office app's
    // Save, RS-70). Not in the reference, which could only add files.
    let replace = param("replace");
    // `&if=<version>`: only replace if nobody saved since (DRIVE-ADAPTER.md §5).
    let expected = param("if");
    if expected.is_some() && replace.is_none() {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "if needs replace").into_response());
    }
    // `&key=<sealed key>`: the file has a key of its own. To give it a different one, say which version
    // that is for, so that two devices cannot each give it one.
    let key_ct = param("key");
    if key_ct
        .as_deref()
        .is_some_and(|k| !super::file_links::sealed_key_ok(k))
        || (key_ct.is_some() && replace.is_some() && expected.is_none())
    {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "key, or its if, is wrong").into_response(),
        );
    }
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
    // Refuse on the declared length, before reading the body (RS-111, D-47).
    let max_upload = state.0.config.limits.files.max_upload_bytes;
    let Some(declared) = declared_len(req.headers(), req.body()).filter(|n| *n <= max_upload)
    else {
        return Ok(too_big(&state));
    };
    let db = state.db().await;
    let uid = sess.user_id.0;
    // One upload at a time per member (RS-111, D-47), from before the row it replaces is read:
    // two that read the same one would each delete the same old object, and one new one would stay.
    let slot = UploadSlot::take(&state, Kind::Quota, uid)?;
    let replaced: Option<(i64, String, i64)> = match &replace {
        None => None,
        Some(id) => {
            let row: Option<(i64, String, i64)> = sqlx::query_as(
                "SELECT id, r2_key, size FROM user_files WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
            )
            .bind(id)
            .bind(uid)
            .fetch_optional(&db)
            .await?;
            let Some(row) = row else {
                return Ok(AppError::not_found().into_response());
            };
            // Refuse a stale save before reading its body.
            let current = version(&row.1);
            if expected.as_deref().is_some_and(|v| v != current) {
                return Ok(stale(&current));
            }
            if let Some(r) = kept_as_it_is(&db, uid, row.0).await? {
                return Ok(r);
            }
            Some(row)
        }
    };
    // `?folder=<id>`: Drive uploads into the folder on screen (DRIVE.md).
    let folder = match param("folder").map(|f| f.parse::<i64>()) {
        None => None,
        Some(Ok(id)) if live_folder(&db, Owner::Member(uid), id).await? => Some(id),
        Some(_) => return Ok(AppError::not_found().into_response()),
    };
    let freed = replaced.as_ref().map_or(0, |(_, _, size)| *size);
    if over_quota(used(&db, uid).await?, freed, declared, quota(&state, sess)) {
        return Ok(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded").into_response());
    }
    let room = crate::disk::reserve(&state, declared)?;
    // A member's live-file cap; a replacement isn't a new file (RS-111, D-47).
    if replaced.is_none() {
        let live: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM user_files WHERE user_id = ? AND deleted_at IS NULL",
        )
        .bind(uid)
        .fetch_one(&db)
        .await?;
        let most = state.0.config.limits.files.max_files;
        if live >= most {
            return Ok(AppError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("file limit reached ({})", crate::util::thousands(most)),
            )
            .into_response());
        }
    }
    let key = n3xu5_store::keys::file(uid);
    let ns = Namespace::Files;
    let up = stream_to_store(&state, ns, &key, req.into_body(), declared, room, |_| {}).await?;
    let Some(up) = up.filter(|up| up.written() >= 16) else {
        return Ok(too_big(&state));
    };
    // Keep the check after reading too: the real length is what's stored (RS-111).
    if over_quota(
        used(&db, uid).await?,
        freed,
        up.written(),
        quota(&state, sess),
    ) {
        return Ok(AppError::new(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded").into_response());
    }
    let r2_key = key.as_str().to_string();
    if let Some((id, old_key, _)) = replaced {
        let new = version(&r2_key);
        let store = state.store().await;
        let kept = keep(&state, ns, &key, up, slot, async move |db, size| {
            // With `if=`, the row must still point at the object the version was made from. One
            // upload at a time per member already keeps two saves apart; this also covers the
            // file being trashed or purged while the body streamed in.
            // And a report that holds the file can come in that time too.
            let done = sqlx::query(concat!(
                "UPDATE user_files SET r2_key = ?1, name_ct = ?2, size = ?3, uploaded_at = unixepoch(), key_ct = ?8
                 WHERE id = ?4 AND user_id = ?5 AND deleted_at IS NULL AND (?6 = 0 OR r2_key = ?7) AND ",
                not_held!("?5", "?4")
            ))
            .bind(&r2_key)
            .bind(&name)
            .bind(size)
            .bind(id)
            .bind(uid)
            .bind(i64::from(expected.is_some()))
            .bind(&old_key)
            .bind(&key_ct)
            .execute(&db)
            .await?
            .rows_affected();
            // The row now points at the new object; the old one goes (a missing one isn't an error).
            if done > 0
                && let Ok(k) = Key::parse(&old_key)
            {
                let _ = store.delete(ns, &k).await;
            }
            Ok((done > 0).then_some(()))
        })
        .await?;
        if kept.is_some() {
            return Ok(json(
                StatusCode::OK,
                format!("{{\"ok\":true,\"id\":{id},\"replaced\":true,\"version\":\"{new}\"}}"),
            ));
        }
        if let Some(r) = kept_as_it_is(&db, uid, id).await? {
            return Ok(r);
        }
        let now: Option<String> = sqlx::query_scalar(
            "SELECT r2_key FROM user_files WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
        )
        .bind(id)
        .bind(uid)
        .fetch_optional(&db)
        .await?;
        return Ok(match now {
            Some(k) => stale(&version(&k)),
            None => AppError::not_found().into_response(),
        });
    }
    let id = keep(&state, ns, &key, up, slot, async move |db, size| {
        // A big file takes a while: if its folder went meanwhile, it lands beside it.
        let folder = still_there(&db, Owner::Member(uid), folder).await?;
        let row = sqlx::query(
            "INSERT INTO user_files (user_id, r2_key, name_ct, size, uploaded_at, folder_id, key_ct) VALUES (?, ?, ?, ?, unixepoch(), ?, ?)",
        )
        .bind(uid)
        .bind(&r2_key)
        .bind(&name)
        .bind(size)
        .bind(folder)
        .bind(&key_ct)
        .execute(&db)
        .await?;
        Ok(Some(row.last_insert_rowid()))
    })
    .await?
    .unwrap_or_default();
    Ok(json(StatusCode::OK, format!("{{\"ok\":true,\"id\":{id}}}")))
}

async fn api_download(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let id = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "id")
        .map(|(_, v)| Value::String(v));
    let db = state.db().await;
    let row = super::rows::bind(
        sqlx::query(
            "SELECT r2_key FROM user_files WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
        ),
        id.as_ref(),
    )
    .map_err(AppError::Internal)?
    .bind(sess.user_id.0)
    .fetch_optional(&db)
    .await?;
    let Some(row) = row else {
        return Ok(AppError::not_found().into_response());
    };
    let key: String = sqlx::Row::try_get(&row, "r2_key")?;
    send_object(&state, &key).await
}

/// A stored file's ciphertext, streamed, as a download.
pub(super) async fn send_object(state: &AppState, r2_key: &str) -> Result<Response, AppError> {
    let Some((size, stream)) = crate::remote_files::open(state, r2_key).await? else {
        return Ok(AppError::new(StatusCode::GONE, "object missing").into_response());
    };
    let mut r = Response::new(Body::from_stream(stream));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment"),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    Ok(r)
}

async fn api_delete(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b: serde_json::Map<String, Value> = serde_json::from_slice(&body).unwrap_or_default();
    let db = state.db().await;
    Ok(
        match delete_row(&state, &db, sess.user_id.0, b.get("id")).await? {
            Some(e) => AppError::new(StatusCode::NOT_FOUND, e).into_response(),
            None => json(StatusCode::OK, "{\"ok\":true}".into()),
        },
    )
}

async fn api_trash(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let db = state.db().await;
    let files: Vec<String> = trash_rows(&db, sess.user_id.0)
        .await?
        .iter()
        .map(|f| {
            format!(
                "{{\"id\":{},\"name_ct\":{},\"size\":{},\"uploaded_at\":{},\"deleted_at\":{}{}}}",
                f.id,
                super::rows::json_str(&f.name_ct),
                f.size,
                f.uploaded_at,
                f.deleted_at,
                own_key(f.key_ct.as_deref())
            )
        })
        .collect();
    Ok(json(
        StatusCode::OK,
        format!("{{\"files\":[{}]}}", files.join(",")),
    ))
}

async fn api_restore(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b: serde_json::Map<String, Value> = serde_json::from_slice(&body).unwrap_or_default();
    let db = state.db().await;
    let res = super::rows::bind(
        sqlx::query(
            "UPDATE user_files SET deleted_at = NULL WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL",
        ),
        b.get("id"),
    )
    .map_err(AppError::Internal)?
    .bind(sess.user_id.0)
    .execute(&db)
    .await?;
    Ok(if res.rows_affected() == 0 {
        AppError::not_found().into_response()
    } else {
        json(StatusCode::OK, "{\"ok\":true}".into())
    })
}

async fn api_purge(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b: serde_json::Map<String, Value> = serde_json::from_slice(&body).unwrap_or_default();
    let db = state.db().await;
    let uid = sess.user_id.0;
    let purged = if matches!(b.get("all"), Some(Value::Bool(true))) {
        purge_all(&state, &db, uid).await?
    } else {
        let row = super::rows::bind(
            sqlx::query(
                "SELECT id FROM user_files WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL",
            ),
            b.get("id"),
        )
        .map_err(AppError::Internal)?
        .bind(uid)
        .fetch_optional(&db)
        .await?;
        match row {
            Some(row) => {
                let id: i64 = sqlx::Row::try_get(&row, "id")?;
                if let Some(r) = kept_as_it_is(&db, uid, id).await? {
                    return Ok(r);
                }
                purge_row(&state, &db, uid, id).await?;
                1
            }
            None => 0,
        }
    };
    Ok(json(
        StatusCode::OK,
        format!("{{\"ok\":true,\"purged\":{purged}}}"),
    ))
}

// ── the page ──────────────────────────────────────────────────────────────────────────────

/// `fmt`: MB to one decimal from 1 MiB up, else whole KB (never under 1).
pub(super) fn fmt_size(n: i64) -> String {
    if n >= 1_048_576 {
        format!("{} MB", super::js::to_fixed(n as f64 / 1_048_576.0, 1))
    } else {
        format!("{} KB", ((n as f64 / 1024.0).round() as i64).max(1))
    }
}

/// With JS on: the shared unlock prompt (D-27), the upload panel, and the files module.
fn js_panel(sess: &Session) -> String {
    format!(
        "{}
<div class=\"panel\" id=\"files-upload\">
<label for=\"files-input\">add a file</label><input type=\"file\" id=\"files-input\" multiple>
<button id=\"files-upload-go\" type=\"button\">encrypt &amp; upload →</button>
<span id=\"files-upload-status\" class=\"hint\"></span>
</div>
<script src=\"/files.mjs\" type=\"module\"></script>",
        super::unlock_panel(sess)
    )
}

const NO_JS_NOTE: &str = "<p class=\"note\">Uploading and inline reading need JavaScript (it encrypts in your browser with your user data key — never on the server). With it off, this page shows ciphertext only: download a file and decrypt it off-line with your own tooling (<code>openssl enc -d -aes-256-gcm -K &lt;udk hex&gt; -iv &lt;first 12 bytes of the file as hex&gt; -in file.bin</code>). Files are encrypted with your user data key, which you set up (with JavaScript on) at <a href=\"/mail/keys\">set up encryption</a>.</p>";

fn file_page(
    state: &AppState,
    site: &str,
    sess: &Session,
    msg: &str,
    rows: &[FileRow],
    trash: &[TrashRow],
) -> Response {
    let total: i64 = rows.iter().map(|r| r.size).sum();
    let list = if rows.is_empty() {
        "<p class=\"hint\">no files yet.</p>".to_string()
    } else {
        let body: String = rows
            .iter()
            .map(|r| {
                let d = super::jsdate::parts(r.uploaded_at);
                format!(
                    "<tr>
<td>#{id}</td><td>{size}</td><td>{y:04}-{m:02}-{day:02}</td>
<td><a href=\"/api/files/dl?id={id}\">download</a> · <form method=\"post\" action=\"/files/del\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><input type=\"submit\" value=\"delete\"></form></td>
</tr>",
                    id = r.id,
                    size = fmt_size(r.size),
                    y = d.year,
                    m = d.month0 + 1,
                    day = d.day,
                )
            })
            .collect();
        format!(
            "<table>
<thead><tr><th>file</th><th>size (ciphertext)</th><th>uploaded</th><th></th></tr></thead>
<tbody>{body}</tbody></table>"
        )
    };
    let trash_list = if trash.is_empty() {
        String::new()
    } else {
        let body: String = trash
            .iter()
            .map(|r| {
                let d = super::jsdate::parts(r.deleted_at);
                format!(
                    "<tr>
<td>#{id}</td><td>{size}</td><td>{y:04}-{m:02}-{day:02}</td>
<td><form method=\"post\" action=\"/files/trash/restore\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><input type=\"submit\" value=\"restore\"></form> · <form method=\"post\" action=\"/files/trash/purge\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><input type=\"submit\" value=\"delete forever\"></form></td>
</tr>",
                    id = r.id,
                    size = fmt_size(r.size),
                    y = d.year,
                    m = d.month0 + 1,
                    day = d.day,
                )
            })
            .collect();
        let held: i64 = trash.iter().map(|r| r.size).sum();
        format!(
            "
<div id=\"files-trash\"><h2>trash</h2>
<p class=\"hint\">{held} in the trash still counts toward your quota. Files here are deleted for good 30 days after you deleted them.</p>
<table>
<thead><tr><th>file</th><th>size (ciphertext)</th><th>deleted</th><th></th></tr></thead>
<tbody>{body}</tbody></table>
<form method=\"post\" action=\"/files/trash/purge\" style=\"display:inline\"><input type=\"hidden\" name=\"all\" value=\"1\"><input type=\"submit\" value=\"empty trash\"></form></div>",
            held = fmt_size(held)
        )
    };
    let note = if msg.is_empty() {
        String::new()
    } else {
        format!("<p class=\"ok\">{}</p>", esc(msg))
    };
    let body = format!(
        "<h1><em>n3xu5</em> // files</h1>
<p class=\"sub\" id=\"files-summary\">{used} of {quota} used — everything is encrypted with your user data key in the browser; the server stores only ciphertext.</p>
{note}
{js}
<h2>files</h2>
<div id=\"files-list\">{list}</div>{trash}",
        used = fmt_size(total),
        quota = fmt_size(quota(state, sess)),
        js = if sess.js_enabled { js_panel(sess) } else { NO_JS_NOTE.to_string() },
        trash = trash_list,
    );
    // Office documents (RS-70): with JS on and an office host for this site, add the editor
    // panel, and let this page frame that host.
    let Some((panel, csp)) = office_panel(state, site, sess, false) else {
        return super::doc("files", &body, StatusCode::OK, Some(sess), "");
    };
    let body = body.replacen(
        "<script src=\"/files.mjs\" type=\"module\"></script>",
        &format!("<script src=\"/files.mjs\" type=\"module\"></script>\n{panel}"),
        1,
    );
    let mut r = super::doc("files", &body, StatusCode::OK, Some(sess), "");
    if let Ok(v) = axum::http::HeaderValue::from_str(&csp) {
        r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    }
    r
}

/// The office editor panel for this site, and the CSP that lets a page frame its host, when the
/// site has one and the member decrypts in the browser. `shared`: the page brings its own files
/// (private spaces), so the panel lists none of the member's.
pub(super) fn office_panel(
    state: &AppState,
    site: &str,
    sess: &Session,
    shared: bool,
) -> Option<(String, String)> {
    let (_, cfg) = state
        .0
        .office_of
        .iter()
        .find(|(coop, _)| coop.as_str() == site)
        .and_then(|(_, office)| state.0.offices.get(office).map(|o| (office, o)))
        .filter(|(_, o)| sess.js_enabled && !o.apps.is_empty())?;
    let apps: Vec<String> = cfg
        .apps
        .iter()
        .map(|(name, a)| format!("{name}/{}", a.version))
        .collect();
    let shared = if shared { " data-shared=\"true\"" } else { "" };
    Some((
        format!(
            "<div class=\"panel\" id=\"office\" data-office=\"{}\" data-apps=\"{}\" data-author=\"{}\"{shared}></div>
<script src=\"/office.mjs\" type=\"module\"></script>",
            esc(&cfg.origin),
            esc(&apps.join(" ")),
            esc(&sess.handle)
        ),
        format!("{}; frame-src {}", crate::headers::PAGE_CSP, cfg.origin),
    ))
}

/// The office editor script for the files page (`crate::office`, RS-70).
async fn office_module() -> Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../static-pages/office.mjs"),
    )
        .into_response()
}

async fn web(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/files"));
    };
    let db = state.db().await;
    purge_expired(&state, &db, sess.user_id.0).await?;
    if method == Method::POST && uri.path() == "/files/del" {
        if !origin_ok(&headers) {
            return Ok(super::bad_origin("files", None));
        }
        let id = crate::util::form_pairs(&body)
            .into_iter()
            .find(|(k, _)| k == "id")
            .map(|(_, v)| Value::String(v));
        let bad = delete_row(&state, &db, sess.user_id.0, id.as_ref()).await?;
        let msg = bad.map_or_else(|| "deleted.".to_string(), |e| format!("error: {e}"));
        // The delete form's response is the reference's page, byte for byte (RS-82).
        return Ok(file_page(
            &state,
            app.site.domain(),
            sess,
            &msg,
            &rows(&db, sess.user_id.0).await?,
            &[],
        ));
    }
    if method == Method::POST && matches!(uri.path(), "/files/trash/restore" | "/files/trash/purge")
    {
        if !origin_ok(&headers) {
            return Ok(super::bad_origin("files", None));
        }
        let form: Vec<(String, String)> = crate::util::form_pairs(&body);
        let param = |k: &str| {
            form.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        if uri.path() == "/files/trash/restore" {
            let id = param("id").map(|v| Value::String(v.to_string()));
            super::rows::bind(
                sqlx::query(
                    "UPDATE user_files SET deleted_at = NULL WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL",
                ),
                id.as_ref(),
            )
            .map_err(AppError::Internal)?
            .bind(sess.user_id.0)
            .execute(&db)
            .await?;
        } else if param("all") == Some("1") {
            purge_all(&state, &db, sess.user_id.0).await?;
        } else if let Some(id) = param("id").map(|v| Value::String(v.to_string())) {
            let row = super::rows::bind(
                sqlx::query(
                    "SELECT id FROM user_files WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL",
                ),
                Some(&id),
            )
            .map_err(AppError::Internal)?
            .bind(sess.user_id.0)
            .fetch_optional(&db)
            .await?;
            if let Some(row) = row {
                let id: i64 = sqlx::Row::try_get(&row, "id")?;
                purge_row(&state, &db, sess.user_id.0, id).await?;
            }
        }
        return Ok(super::redirect("/files"));
    }
    let msg = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "msg")
        .map(|(_, v)| v)
        .unwrap_or_default();
    Ok(file_page(
        &state,
        app.site.domain(),
        sess,
        &msg,
        &rows(&db, sess.user_id.0).await?,
        &trash_rows(&db, sess.user_id.0).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_like_the_reference() {
        assert_eq!(fmt_size(0), "1 KB");
        assert_eq!(fmt_size(1536), "2 KB");
        assert_eq!(fmt_size(1_048_576), "1.0 MB");
        assert_eq!(fmt_size(10_737_418_240), "10240.0 MB");
    }
}
