//! The publishing API (MEMBER-SITES.md §5.1, RS-121): what WebCraft calls, with a site token
//! (`crate::site_token::SiteToken`, one site, read on every request) on the co-op origin.
//!
//! - A draft is a manifest first (`POST drafts`), then only the blobs the site doesn't hold
//!   (`PUT blobs/{sha256}`), then `finish`, which makes its link and shows the secret once.
//! - **`golive` only asks.** It records a pending request and mails the owners. Nothing in this
//!   file changes which version a site serves: only the approval page's `POST` does (§9, RS-123),
//!   behind a person's fresh sign-in. A test reads this file's text to keep it so.
//! - Deleting is rows only (the `site_gone` triggers and `purge::sweep_sites` remove objects).
//! - Every reply that carries a secret says `Cache-Control: no-store`.

use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Extension, OriginalUri, Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use bytes::Bytes;
use n3xu5_core::sites::{Limits, Manifest, ManifestFile};
use n3xu5_store::{Key, Namespace};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use crate::Tenant;
use crate::config::TenantKind;
use crate::error::AppError;
use crate::mailer::Message;
use crate::session::sha256_hex;
use crate::site_token::{Role, SiteToken};
use crate::state::AppState;
use crate::util::json as json_response;

/// Versions per page.
const VERSIONS_PAGE: i64 = 100;
/// Notes per page.
const NOTES_PAGE: i64 = 50;
// The operator's (`limits.sites`): a manifest's size; how long an unfinished draft counts
// before it's dropped when a new one is made; the most versions one site holds, whatever their
// state (RS-137, MEMBER-SITES.md §7; never deleted automatically: an owner deletes old ones on
// the site's page); and how long a pending go-live request lasts before it reads as expired.
const HOUR: i64 = 3600;
const DAY: i64 = 86_400;

pub fn routes(limits: &crate::limits::Limits) -> Router<AppState> {
    Router::new()
        .route("/api/sites/{id}", get(info))
        .route(
            "/api/sites/{id}/drafts",
            post(new_draft).layer(DefaultBodyLimit::max(limits.sites.max_manifest_bytes)),
        )
        .route("/api/sites/{id}/blobs/{sha256}", put(put_blob))
        .route("/api/sites/{id}/drafts/{v}/finish", post(finish))
        .route("/api/sites/{id}/drafts/{v}/link", post(relink))
        .route("/api/sites/{id}/drafts/{v}/close", post(close))
        .route("/api/sites/{id}/versions", get(versions))
        .route("/api/sites/{id}/versions/{v}/files", get(version_files))
        .route(
            "/api/sites/{id}/golive",
            post(golive).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/api/sites/{id}/golive/{r}", get(golive_state))
        .route("/api/sites/{id}/notes", get(notes))
        .route("/api/sites/{id}/uploads/{key}", get(upload))
        .route("/api/sites/{id}/notes/{n}/done", post(note_done))
}

// ── small helpers ────────────────────────────────────────────────────────────────────────

fn reply(status: StatusCode, v: &Value) -> Response {
    json_response(status, v.to_string())
}

fn refuse(status: StatusCode, text: &str) -> AppError {
    AppError::new(status, text)
}

/// A reply whose body carries a secret.
fn no_store(mut r: Response) -> Response {
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// The routes live on the co-op origin only; the tenant's domain is the host of every address
/// this module builds (nothing here names a domain).
fn coop(t: &Tenant) -> Result<&str, AppError> {
    if t.kind == TenantKind::Coop {
        Ok(t.domain.as_str())
    } else {
        Err(AppError::not_found())
    }
}

/// A number in a path, or a plain 404.
fn num(s: &str) -> Result<i64, AppError> {
    s.parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(AppError::not_found)
}

fn now() -> i64 {
    i64::try_from(crate::util::now_secs()).unwrap_or(i64::MAX)
}

/// 64 lowercase hex digits.
fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn hex_to_bytes(s: &str) -> Option<[u8; 32]> {
    if !is_sha256(s) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, pair) in s.as_bytes().chunks(2).enumerate() {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out[i] = u8::try_from(hi * 16 + lo).ok()?;
    }
    Some(out)
}

pub(super) fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 16 random bytes as 26 characters of lowercase RFC 4648 base32 without padding (128 bits, one
/// DNS label), from the OS RNG that sessions use.
pub(super) fn new_secret() -> String {
    let mut buf = [0u8; 16];
    getrandom::getrandom(&mut buf).expect("OS RNG unavailable");
    base32_lower(&buf)
}

fn base32_lower(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let (mut acc, mut bits) = (0u32, 0u32);
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

struct SiteRow {
    name: String,
    host_user: i64,
    host_handle: String,
    live_version: Option<i64>,
}

async fn site_row(db: &SqlitePool, site_id: i64) -> Result<SiteRow, AppError> {
    let row: Option<(String, i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT s.name, s.host_user, u.handle, s.live_version
           FROM sites s JOIN users u ON u.id = s.host_user WHERE s.id = ?",
    )
    .bind(site_id)
    .fetch_optional(db)
    .await?;
    let (name, host_user, host_handle, live_version) = row.ok_or_else(AppError::not_found)?;
    Ok(SiteRow {
        name,
        host_user,
        host_handle,
        live_version,
    })
}

fn limits_of(state: &AppState) -> Limits {
    let c = &state.0.config.sites;
    Limits {
        max_files: c.max_files,
        max_file: c.max_file_bytes,
    }
}

/// How many distinct blobs of this version (both layers) the site doesn't hold yet. `live_only`
/// asks about the layer that goes live alone.
async fn missing_count(
    db: &SqlitePool,
    site_id: i64,
    version: i64,
    live_only: bool,
) -> Result<i64, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(DISTINCT f.sha256) FROM site_files f
          WHERE f.version_id = ?1 AND (?3 = 0 OR f.layer = 'live')
            AND NOT EXISTS (SELECT 1 FROM site_blobs b WHERE b.site_id = ?2 AND b.sha256 = f.sha256)",
    )
    .bind(version)
    .bind(site_id)
    .bind(i64::from(live_only))
    .fetch_one(db)
    .await?)
}

/// A version of this site: its state and whether it has ever been live.
async fn version_of(
    db: &SqlitePool,
    site_id: i64,
    v: i64,
) -> Result<(String, Option<i64>), AppError> {
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT state, live_from FROM site_versions WHERE id = ? AND site_id = ?")
            .bind(v)
            .bind(site_id)
            .fetch_optional(db)
            .await?;
    row.ok_or_else(AppError::not_found)
}

// ── GET /api/sites/{id} ──────────────────────────────────────────────────────────────────

async fn info(
    token: SiteToken,
    Extension(t): Extension<Tenant>,
    State(state): State<AppState>,
) -> Result<Response, AppError> {
    let domain = coop(&t)?;
    let db = state.db().await;
    let site = site_row(&db, token.site_id).await?;
    let used = super::files::used(&db, site.host_user).await?;
    let quota = super::groups::quota_of(&db, &state, site.host_user).await?;
    let c = &state.0.config.sites;
    Ok(reply(
        StatusCode::OK,
        &json!({
            "id": token.site_id,
            "name": site.name,
            "host": site.host_handle,
            "address": format!("{}/", state.own_origin(&format!("{}.{}.{domain}", site.name, site.host_handle))),
            "role": match token.role { Role::Owner => "owner", Role::Editor => "editor" },
            "limits": {
                "max_file_bytes": c.max_file_bytes,
                "max_files": c.max_files,
                "open_drafts": c.open_drafts,
                "draft_link_days": c.draft_link_days,
            },
            "quota": { "used": used, "total": quota, "left": (quota - used).max(0) },
            "can": ["draft", "promote", "versions", "restore", "notes"],
        }),
    ))
}

// ── POST /api/sites/{id}/drafts ──────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct FileIn {
    path: String,
    sha256: String,
    size: u64,
}

#[derive(Deserialize)]
struct DraftIn {
    #[serde(default)]
    label: String,
    files: Vec<FileIn>,
    #[serde(default)]
    review: Option<Vec<FileIn>>,
}

fn manifest_of(list: &[FileIn]) -> Result<Manifest, AppError> {
    let mut files = Vec::with_capacity(list.len());
    for f in list {
        let sha256 = hex_to_bytes(&f.sha256).ok_or_else(|| {
            refuse(
                StatusCode::BAD_REQUEST,
                &format!("This hash isn't 64 lowercase hex digits: {}", f.path),
            )
        })?;
        files.push(ManifestFile {
            path: f.path.clone(),
            sha256,
            size: f.size,
        });
    }
    Ok(Manifest { files })
}

async fn new_draft(
    token: SiteToken,
    Extension(t): Extension<Tenant>,
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Response, AppError> {
    coop(&t)?;
    let bad = |m: &str| refuse(StatusCode::BAD_REQUEST, m);
    let input: DraftIn = serde_json::from_slice(&body).map_err(|_| {
        bad("The body must be {\"label\", \"files\": [{path, sha256, size}], \"review\"?}")
    })?;
    if input.label.chars().count() > 200 {
        return Err(bad("The label is at most 200 characters."));
    }
    if input.label.chars().any(char::is_control) {
        return Err(bad("The label can't hold control characters."));
    }
    let limits = limits_of(&state);
    let live = manifest_of(&input.files)?;
    live.check(limits).map_err(|e| bad(&e.to_string()))?;
    let review = match &input.review {
        Some(list) => manifest_of(list)?,
        None => Manifest::default(),
    };
    review.check(limits).map_err(|e| bad(&e.to_string()))?;

    // Distinct blobs over both layers, each with one size, in the order first named.
    let mut blobs: Vec<(String, u64)> = Vec::new();
    for f in input.files.iter().chain(input.review.iter().flatten()) {
        match blobs.iter().find(|(h, _)| *h == f.sha256) {
            Some((_, size)) if *size != f.size => {
                return Err(bad(&format!(
                    "This hash is listed with two different sizes: {}",
                    f.path
                )));
            }
            Some(_) => {}
            None => blobs.push((f.sha256.clone(), f.size)),
        }
    }

    let db = state.db().await;
    let site = site_row(&db, token.site_id).await?;
    let mut missing: Vec<String> = Vec::new();
    let mut new_bytes: i64 = 0;
    for (hash, size) in &blobs {
        let held: Option<i64> =
            sqlx::query_scalar("SELECT size FROM site_blobs WHERE site_id = ? AND sha256 = ?")
                .bind(token.site_id)
                .bind(hash)
                .fetch_optional(&db)
                .await?;
        match held {
            Some(held) if u64::try_from(held).ok() != Some(*size) => {
                return Err(bad("This hash is already held with a different size."));
            }
            Some(_) => {}
            None => {
                missing.push(hash.clone());
                new_bytes = new_bytes.saturating_add(i64::try_from(*size).unwrap_or(i64::MAX));
            }
        }
    }
    // The quota is the host's one number (D-47); only blobs the site doesn't hold count.
    let used = super::files::used(&db, site.host_user).await?;
    let quota = super::groups::quota_of(&db, &state, site.host_user).await?;
    if used.saturating_add(new_bytes) > quota {
        return Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded"));
    }

    // Every write passes the disk guard (§7).
    if let Some(full) = crate::disk::refuse(&state, u64::try_from(new_bytes).unwrap_or(0)) {
        return Ok(full);
    }

    let mut tx = db.begin().await?;
    // An open draft a day old stops counting and is dropped (rows only).
    sqlx::query(
        "DELETE FROM site_versions WHERE site_id = ? AND state = 'open' AND made_at < unixepoch() - ?",
    )
    .bind(token.site_id)
    .bind(state.0.config.limits.sites.open_draft_hours.saturating_mul(HOUR))
    .execute(&mut *tx)
    .await?;
    let open: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM site_versions WHERE site_id = ? AND state = 'open'",
    )
    .bind(token.site_id)
    .fetch_one(&mut *tx)
    .await?;
    if open >= state.0.config.sites.open_drafts {
        return Err(refuse(
            StatusCode::TOO_MANY_REQUESTS,
            &format!(
                "This site has too many unfinished drafts. Finish or close one, or wait {} hours.",
                state.0.config.limits.sites.open_draft_hours
            ),
        ));
    }
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_versions WHERE site_id = ?")
        .bind(token.site_id)
        .fetch_one(&mut *tx)
        .await?;
    let most = state.0.config.limits.sites.max_versions;
    if total >= most {
        return Err(refuse(
            StatusCode::CONFLICT,
            &format!("This site has {most} versions: delete some old ones on its page first"),
        ));
    }
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO site_versions (site_id, label, state, made_by) VALUES (?, ?, 'open', ?)
         RETURNING id",
    )
    .bind(token.site_id)
    .bind(&input.label)
    .bind(token.user_id.0)
    .fetch_one(&mut *tx)
    .await?;
    for (layer, list) in [
        ("live", &input.files[..]),
        ("review", input.review.as_deref().unwrap_or(&[])),
    ] {
        for f in list {
            sqlx::query(
                "INSERT INTO site_files (version_id, layer, path, sha256, size) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(version)
            .bind(layer)
            .bind(&f.path)
            .bind(&f.sha256)
            .bind(i64::try_from(f.size).unwrap_or(i64::MAX))
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(reply(
        StatusCode::OK,
        &json!({ "version": version, "missing": missing }),
    ))
}

// ── PUT /api/sites/{id}/blobs/{sha256} ───────────────────────────────────────────────────

async fn put_blob(
    token: SiteToken,
    Extension(t): Extension<Tenant>,
    State(state): State<AppState>,
    Path((_, sha256)): Path<(String, String)>,
    req: Request,
) -> Result<Response, AppError> {
    coop(&t)?;
    if !is_sha256(&sha256) {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "The hash must be 64 lowercase hex digits.",
        ));
    }
    let db = state.db().await;
    // Only a blob some open draft of this site names, at the size that draft declared.
    let wanted: Option<i64> = sqlx::query_scalar(
        "SELECT f.size FROM site_files f JOIN site_versions v ON v.id = f.version_id
          WHERE v.site_id = ? AND v.state = 'open' AND f.sha256 = ? LIMIT 1",
    )
    .bind(token.site_id)
    .bind(&sha256)
    .fetch_optional(&db)
    .await?;
    let Some(size) = wanted else {
        return Err(refuse(
            StatusCode::NOT_FOUND,
            "No open draft of this site names that blob.",
        ));
    };
    // Refuse on the declared length, before reading the body (RS-111, D-47).
    let Some(declared) = super::files::declared_len(&req) else {
        return Err(refuse(
            StatusCode::LENGTH_REQUIRED,
            "Send the blob with its Content-Length.",
        ));
    };
    if i64::try_from(declared).ok() != Some(size) {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "That isn't the size the draft declared for this blob.",
        ));
    }
    let site = site_row(&db, token.site_id).await?;
    if super::files::used(&db, site.host_user).await? + size
        > super::groups::quota_of(&db, &state, site.host_user).await?
    {
        return Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded"));
    }
    // One upload at a time per quota owner, and at most four uploads streaming in at once (RS-111, D-47).
    let Some(_slot) = super::files::UploadSlot::take(&state, site.host_user) else {
        return Err(refuse(
            StatusCode::TOO_MANY_REQUESTS,
            "one upload at a time, please",
        ));
    };
    // Already held: nothing to write. Checked with the slot taken, so two uploads of one blob
    // can't both write it.
    let held: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM site_blobs WHERE site_id = ? AND sha256 = ?")
            .bind(token.site_id)
            .bind(&sha256)
            .fetch_optional(&db)
            .await?;
    if held.is_some() {
        return Ok(reply(StatusCode::OK, &json!({ "ok": true, "held": true })));
    }
    if let Some(full) = crate::disk::refuse(&state, declared as u64) {
        return Ok(full);
    }
    let _permit = state
        .0
        .upload_bodies
        .acquire()
        .await
        .map_err(|e| AppError::Internal(format!("upload gate: {e}")))?;
    let key = n3xu5_store::keys::site_blob(token.site_id, &sha256)?;
    let mut hash = Sha256::new();
    let read = super::files::stream_to_store(
        &state,
        Namespace::Sites,
        &key,
        req.into_body(),
        declared,
        |piece| hash.update(piece),
    )
    .await?;
    let super::files::Streamed::Read(up) = read else {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "The body is longer than declared.",
        ));
    };
    if up.written() != declared as u64 {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "The body is shorter than declared.",
        ));
    }
    // The hash is checked before the object is made, so a mismatch keeps nothing.
    if to_hex(&hash.finalize()) != sha256 {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "The bytes don't match the hash. Nothing was kept.",
        ));
    }
    super::files::finish(up).await?;
    let store = state.store().await;
    let row = sqlx::query(
        "INSERT INTO site_blobs (site_id, sha256, size, store_key) VALUES (?, ?, ?, ?)",
    )
    .bind(token.site_id)
    .bind(&sha256)
    .bind(size)
    .bind(key.as_str())
    .execute(&db)
    .await;
    if let Err(e) = row {
        // No row names the object, so nothing would ever sweep it: delete it now.
        let _ = store.delete(Namespace::Sites, &key).await;
        return Err(e.into());
    }
    Ok(reply(StatusCode::OK, &json!({ "ok": true })))
}

// ── drafts/{v}: finish, link, close ──────────────────────────────────────────────────────

pub(super) fn draft_url(state: &AppState, secret: &str, domain: &str) -> String {
    format!(
        "{}/",
        state.own_origin(&format!("{secret}.drafts.{domain}"))
    )
}

async fn finish(
    token: SiteToken,
    Extension(t): Extension<Tenant>,
    State(state): State<AppState>,
    Path((_, v)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let domain = coop(&t)?;
    let v = num(&v)?;
    let db = state.db().await;
    let (vstate, _) = version_of(&db, token.site_id, v).await?;
    if vstate != "open" {
        return Err(refuse(
            StatusCode::CONFLICT,
            "This draft is already finished. Ask for a new link instead.",
        ));
    }
    let missing = missing_count(&db, token.site_id, v, false).await?;
    if missing > 0 {
        return Err(refuse(
            StatusCode::CONFLICT,
            &format!("{missing} blob(s) still need uploading."),
        ));
    }
    let secret = new_secret();
    let hash = sha256_hex(&secret);
    let expires = now() + state.0.config.sites.draft_link_days * 86_400;
    let mut tx = db.begin().await?;
    let done = sqlx::query(
        "UPDATE site_versions SET state = 'draft', secret_hash = ?3, expires_at = ?4,
                files = (SELECT COUNT(*) FROM site_files WHERE version_id = ?1 AND layer = 'live'),
                bytes = (SELECT COALESCE(SUM(size), 0) FROM site_files
                          WHERE version_id = ?1 AND layer = 'live')
          WHERE id = ?1 AND site_id = ?2 AND state = 'open'",
    )
    .bind(v)
    .bind(token.site_id)
    .bind(&hash)
    .bind(expires)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(refuse(
            StatusCode::CONFLICT,
            "This draft was just finished.",
        ));
    }
    crate::access::link_made_by(&mut tx, &hash, token.user_id.0).await?;
    tx.commit().await?;
    Ok(no_store(reply(
        StatusCode::OK,
        &json!({ "url": draft_url(&state, &secret, domain), "expires": expires }),
    )))
}

async fn relink(
    token: SiteToken,
    Extension(t): Extension<Tenant>,
    State(state): State<AppState>,
    Path((_, v)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let domain = coop(&t)?;
    let v = num(&v)?;
    let db = state.db().await;
    let (vstate, _) = version_of(&db, token.site_id, v).await?;
    if vstate != "draft" {
        return Err(refuse(
            StatusCode::CONFLICT,
            "Only a finished draft with a link can have a new one.",
        ));
    }
    let secret = new_secret();
    let hash = sha256_hex(&secret);
    let expires = now() + state.0.config.sites.draft_link_days * 86_400;
    let mut tx = db.begin().await?;
    sqlx::query(
        "UPDATE site_versions SET secret_hash = ?, expires_at = ? WHERE id = ? AND site_id = ?",
    )
    .bind(&hash)
    .bind(expires)
    .bind(v)
    .bind(token.site_id)
    .execute(&mut *tx)
    .await?;
    crate::access::link_made_by(&mut tx, &hash, token.user_id.0).await?;
    tx.commit().await?;
    Ok(no_store(reply(
        StatusCode::OK,
        &json!({ "url": draft_url(&state, &secret, domain), "expires": expires }),
    )))
}

async fn close(
    token: SiteToken,
    Extension(t): Extension<Tenant>,
    State(state): State<AppState>,
    Path((_, v)): Path<(String, String)>,
) -> Result<Response, AppError> {
    coop(&t)?;
    let v = num(&v)?;
    let db = state.db().await;
    version_of(&db, token.site_id, v).await?;
    sqlx::query(
        "UPDATE site_versions SET state = 'closed', secret_hash = NULL WHERE id = ? AND site_id = ?",
    )
    .bind(v)
    .bind(token.site_id)
    .execute(&db)
    .await?;
    Ok(reply(StatusCode::OK, &json!({ "ok": true })))
}

// ── versions ─────────────────────────────────────────────────────────────────────────────

async fn versions(
    token: SiteToken,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let before = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "before")
        .map(|(_, v)| num(&v))
        .transpose()?
        .unwrap_or(i64::MAX);
    let db = state.db().await;
    let live = site_row(&db, token.site_id).await?.live_version;
    type Row = (
        i64,
        String,
        String,
        Option<String>,
        i64,
        i64,
        i64,
        Option<i64>,
        Option<i64>,
    );
    let mut rows: Vec<Row> = sqlx::query_as(
        "SELECT v.id, v.label, v.state, u.handle, v.made_at, v.files, v.bytes, v.live_from, v.live_until
           FROM site_versions v LEFT JOIN users u ON u.id = v.made_by
          WHERE v.site_id = ? AND v.id < ? ORDER BY v.id DESC LIMIT ?",
    )
    .bind(token.site_id)
    .bind(before)
    .bind(VERSIONS_PAGE + 1)
    .fetch_all(&db)
    .await?;
    let more = rows.len() as i64 > VERSIONS_PAGE;
    rows.truncate(VERSIONS_PAGE as usize);
    let list: Vec<Value> = rows
        .into_iter()
        .map(
            |(id, label, vstate, by, made_at, files, bytes, live_from, live_until)| {
                let kind = if live == Some(id) {
                    "live"
                } else if live_from.is_some() {
                    "past"
                } else {
                    "draft"
                };
                json!({
                    "version": id, "kind": kind, "state": vstate, "label": label, "made_by": by,
                    "made_at": made_at, "files": files, "bytes": bytes,
                    "live_from": live_from, "live_until": live_until,
                })
            },
        )
        .collect();
    Ok(reply(
        StatusCode::OK,
        &json!({ "versions": list, "more": more }),
    ))
}

/// The live layer only: the review layer is never listed here (§6).
async fn version_files(
    token: SiteToken,
    State(state): State<AppState>,
    Path((_, v)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let v = num(&v)?;
    let db = state.db().await;
    version_of(&db, token.site_id, v).await?;
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT path, sha256, size FROM site_files WHERE version_id = ? AND layer = 'live' ORDER BY path",
    )
    .bind(v)
    .fetch_all(&db)
    .await?;
    let files: Vec<Value> = rows
        .into_iter()
        .map(|(path, sha256, size)| json!({ "path": path, "sha256": sha256, "size": size }))
        .collect();
    Ok(reply(
        StatusCode::OK,
        &json!({ "version": v, "files": files }),
    ))
}

// ── golive ───────────────────────────────────────────────────────────────────────────────

// A site can ask to go live once per `limits.sites.golive_cooldown_secs` (the owners' mail is
// the cost of asking).

#[derive(Deserialize)]
struct GoliveIn {
    version: i64,
}

/// Asks for a version to go live. Only records the request and tells the owners; the approval
/// page (§9) is the one place a site's live version moves.
async fn golive(
    token: SiteToken,
    Extension(t): Extension<Tenant>,
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Response, AppError> {
    let domain = coop(&t)?;
    let input: GoliveIn = serde_json::from_slice(&body).map_err(|_| {
        refuse(
            StatusCode::BAD_REQUEST,
            "The body must be {\"version\": n}.",
        )
    })?;
    let db = state.db().await;
    let site = site_row(&db, token.site_id).await?;
    let (vstate, live_from) = version_of(&db, token.site_id, input.version).await?;
    if site.live_version == Some(input.version) {
        return Err(refuse(
            StatusCode::CONFLICT,
            "That version is already live.",
        ));
    }
    // A finished draft (promote) or one that has been live before (restore).
    if vstate != "draft" && live_from.is_none() {
        return Err(refuse(
            StatusCode::CONFLICT,
            "Only a finished draft or a past version can go live.",
        ));
    }
    if missing_count(&db, token.site_id, input.version, true).await? > 0 {
        return Err(refuse(
            StatusCode::CONFLICT,
            "That version still has files to upload.",
        ));
    }
    let last: Option<i64> =
        sqlx::query_scalar("SELECT MAX(asked_at) FROM site_golive WHERE site_id = ?")
            .bind(token.site_id)
            .fetch_one(&db)
            .await?;
    let cooldown = state.0.config.limits.sites.golive_cooldown_secs;
    if last.is_some_and(|at| now() - at < cooldown) {
        let wait = if cooldown >= 120 {
            format!("{} minutes", (cooldown + 59) / 60)
        } else {
            format!("{cooldown} seconds")
        };
        return Err(refuse(
            StatusCode::TOO_MANY_REQUESTS,
            &format!("This site asked to go live a moment ago. Wait {wait} and ask again."),
        ));
    }
    let mut tx = db.begin().await?;
    sqlx::query(
        "UPDATE site_golive SET state = 'superseded' WHERE site_id = ? AND state = 'pending'",
    )
    .bind(token.site_id)
    .execute(&mut *tx)
    .await?;
    let request: i64 = sqlx::query_scalar(
        "INSERT INTO site_golive (site_id, version_id, asked_by) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(token.site_id)
    .bind(input.version)
    .bind(token.user_id.0)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    let approve = format!(
        "{}/sites/{}/approve/{request}",
        state.origin(domain),
        token.site_id
    );
    if state
        .limiters()
        .await
        .allow(crate::ratelimit::Bucket::SendSite, "site")
    {
        mail_owners(&state, &db, token, &site.name, input.version, &approve).await;
    } else {
        tracing::warn!("go-live mail: the site's send limit is reached");
    }
    Ok(reply(
        StatusCode::OK,
        &json!({ "request": request, "approve": approve }),
    ))
}

/// Where to tell a member something about a site: their own n3xu5 address when mail reaches
/// n3xu5d (the bridge is on), else the outside address of their confirmed email sign-in factor,
/// else nowhere (they see it on their `/sites` page). RS-122's doorbell mail uses this too.
pub(crate) async fn member_address(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    handle: &str,
) -> Result<Option<String>, AppError> {
    if let Some(domain) = crate::mail_bridge::email_domain(state) {
        return Ok(Some(format!("{handle}@{domain}")));
    }
    crate::recover::outside_address(state, db, user_id).await
}

/// Tell every owner: who asked, which site, which version, and where to approve. Nothing of the
/// site's content. A mail that can't go doesn't undo the request (the owners see it on their
/// `/sites` page too).
async fn mail_owners(
    state: &AppState,
    db: &SqlitePool,
    token: SiteToken,
    site: &str,
    version: i64,
    approve: &str,
) {
    let asker: Option<String> = sqlx::query_scalar("SELECT handle FROM users WHERE id = ?")
        .bind(token.user_id.0)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    let owners: Vec<(i64, String)> = sqlx::query_as(
        "SELECT u.id, u.handle FROM site_people p JOIN users u ON u.id = p.user_id
          WHERE p.site_id = ? AND p.role = 'owner' AND p.accepted_at IS NOT NULL AND u.disabled = 0",
    )
    .bind(token.site_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let asker = asker.unwrap_or_else(|| "someone".into());
    for (id, handle) in owners {
        let to = match member_address(state, db, id, &handle).await {
            Ok(Some(to)) => to,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(error = ?e, "go-live mail: no address");
                continue;
            }
        };
        let sent = state
            .0
            .mailer
            .send(Message {
                to,
                subject: format!("{asker} asks to make {site} live"),
                text: format!(
                    "{asker} asked to make version {version} of {site} live.\n\n\
                     Nothing changes until you approve it. To look at it and decide:\n{approve}\n\n\
                     If you weren't expecting this, you don't have to do anything."
                ),
                ..Message::default()
            })
            .await;
        if let Err(e) = sent {
            tracing::warn!(error = %e, "go-live mail not sent");
        }
    }
}

async fn golive_state(
    token: SiteToken,
    State(state): State<AppState>,
    Path((_, r)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let r = num(&r)?;
    let db = state.db().await;
    let row: Option<(i64, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT version_id, state, asked_at, decided_at FROM site_golive WHERE id = ? AND site_id = ?",
    )
    .bind(r)
    .bind(token.site_id)
    .fetch_optional(&db)
    .await?;
    let (version, mut st, asked_at, decided_at) = row.ok_or_else(AppError::not_found)?;
    if st == "pending"
        && asked_at
            < now()
                - state
                    .0
                    .config
                    .limits
                    .sites
                    .golive_expires_days
                    .saturating_mul(DAY)
    {
        st = "expired".into();
    }
    Ok(reply(
        StatusCode::OK,
        &json!({
            "request": r, "version": version, "state": st,
            "asked_at": asked_at, "decided_at": decided_at,
        }),
    ))
}

// ── notes and uploads ────────────────────────────────────────────────────────────────────

async fn notes(
    token: SiteToken,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let since = match crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "since")
    {
        Some((_, v)) => v
            .parse::<i64>()
            .ok()
            .filter(|n| *n >= 0)
            .ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "since must be a note number."))?,
        None => 0,
    };
    let db = state.db().await;
    let mut rows: Vec<(i64, i64, i64, Option<i64>, String)> = sqlx::query_as(
        "SELECT id, version_id, received_at, done_at, body FROM site_notes
          WHERE site_id = ? AND id > ? ORDER BY id LIMIT ?",
    )
    .bind(token.site_id)
    .bind(since)
    .bind(NOTES_PAGE + 1)
    .fetch_all(&db)
    .await?;
    let more = rows.len() as i64 > NOTES_PAGE;
    rows.truncate(NOTES_PAGE as usize);
    let list: Vec<Value> = rows
        .into_iter()
        .map(|(id, version, received_at, done_at, body)| {
            // The body as received, as JSON (stored text that isn't JSON would be a bug in the
            // intake; it shows as a string rather than failing the page).
            let body = serde_json::from_str::<Value>(&body).unwrap_or(Value::String(body));
            json!({
                "id": id, "version": version, "received_at": received_at,
                "done_at": done_at, "body": body,
            })
        })
        .collect();
    Ok(reply(
        StatusCode::OK,
        &json!({ "notes": list, "more": more }),
    ))
}

async fn upload(
    token: SiteToken,
    State(state): State<AppState>,
    Path((_, key)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let db = state.db().await;
    let store_key: Option<String> =
        sqlx::query_scalar("SELECT store_key FROM site_uploads WHERE site_id = ? AND key = ?")
            .bind(token.site_id)
            .bind(&key)
            .fetch_optional(&db)
            .await?;
    let Some(store_key) = store_key else {
        return Err(AppError::not_found());
    };
    let obj = match Key::parse(&store_key) {
        Ok(k) => state.store().await.get_stream(Namespace::Sites, &k).await?,
        Err(_) => None,
    };
    let Some((size, stream)) = obj else {
        return Err(refuse(StatusCode::GONE, "object missing"));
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
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    Ok(r.into_response())
}

async fn note_done(
    token: SiteToken,
    State(state): State<AppState>,
    Path((_, n)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let n = num(&n)?;
    let done = sqlx::query(
        "UPDATE site_notes SET done_at = COALESCE(done_at, unixepoch()) WHERE id = ? AND site_id = ?",
    )
    .bind(n)
    .bind(token.site_id)
    .execute(&state.db().await)
    .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::not_found());
    }
    Ok(reply(StatusCode::OK, &json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_is_rfc4648_lowercase_without_padding() {
        assert_eq!(base32_lower(b""), "");
        assert_eq!(base32_lower(b"f"), "my");
        assert_eq!(base32_lower(b"ab"), "mfra");
        assert_eq!(base32_lower(b"foobar"), "mzxw6ytboi");
        let s = new_secret();
        assert_eq!(s.len(), 26);
        assert!(
            s.bytes()
                .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
        );
    }

    #[test]
    fn hashes_round_trip() {
        let h = "0f".repeat(32);
        assert_eq!(to_hex(&hex_to_bytes(&h).unwrap()), h);
        assert!(hex_to_bytes(&"0F".repeat(32)).is_none());
        assert!(hex_to_bytes("abc").is_none());
    }
}
