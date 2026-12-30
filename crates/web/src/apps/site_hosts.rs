//! The hosts member sites are served on (MEMBER-SITES.md §2, §5.2, §6, §8; RS-122), and
//! `/tls/ask` for Caddy's on-demand certificates.
//!
//! Under a coop tenant with `user_pages = true`:
//! - `<name>.<handle>.<tenant>` is a **live site**: the site's `live_version`, files layer only;
//! - `<secret>.drafts.<tenant>` is a **draft**: the version whose `secret_hash` is the SHA-256 of
//!   the secret label, with its review layer looked in first. Anything wrong with the secret is
//!   a plain 404 that never says whether the draft existed.
//!
//! Both are read-only and **cookie-free**: nothing here reads `Cookie` or writes `Set-Cookie`.
//! The draft host also takes two writes from anyone with the link, a reviewer's file and a
//! review-notes snapshot (§8). They answer to the draft's own `Origin`, ignore `X-Review-Key`
//! (the gate word is theater, §2), and are limited per client IP and per draft.
//!
//! Nothing under `/_n3xu5/` is ever served from a version's files.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use n3xu5_core::Domain;
use n3xu5_core::sites::{
    Found, Lookup, Manifest, ManifestFile, NOTE_MAX_BYTES, SitePath, check_note, content_type,
    lookup,
};
use n3xu5_store::{Key, Namespace};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::error::AppError;
use crate::mailer::Message;
use crate::ratelimit::Bucket;
use crate::session::sha256_hex;
use crate::state::AppState;

// Review-note snapshots one draft takes, and bytes of reviewers' uploads (which also count
// against the host's quota), are the operator's: `limits.sites.notes_per_draft` and
// `upload_bytes_per_draft` (§8 gave the defaults).
/// The longest `name` of an upload, as `site_uploads.name` allows.
const MAX_UPLOAD_NAME: usize = 255;
/// The one version of the review-notes format this server knows (`n3xu5_core::sites`).
const KNOWN_NOTE_VERSIONS: &[u64] = &[1];

/// What a host under a member-pages tenant names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteHost {
    /// `<name>.<handle>.<tenant>`.
    Live { name: String, handle: String },
    /// `<secret>.drafts.<tenant>`; `coop` is the tenant.
    Draft { secret: String, coop: String },
}

/// Is `domain` two labels under a `user_pages` tenant? (One label is a member's page, which
/// `user_pages::serve` answers.)
pub fn site_host(state: &AppState, domain: &Domain) -> Option<SiteHost> {
    let (first, rest) = domain.as_str().split_once('.')?;
    let (second, parent) = rest.split_once('.')?;
    let parent_domain = Domain::parse(parent).ok()?;
    if !state.0.user_pages.contains(&parent_domain) {
        return None;
    }
    Some(if second == "drafts" {
        SiteHost::Draft {
            secret: first.to_string(),
            coop: parent.to_string(),
        }
    } else {
        SiteHost::Live {
            name: first.to_string(),
            handle: second.to_string(),
        }
    })
}

/// The parts of a request that serving reads (a `Request` itself isn't `Sync`, so it can't be
/// borrowed across an await).
struct Head {
    method: Method,
    uri: Uri,
    headers: HeaderMap,
}

/// Answer a whole request on a site host. `domain` is the host as parsed, `ip` the client's.
pub async fn serve(
    state: &AppState,
    host: SiteHost,
    domain: &Domain,
    ip: &str,
    req: Request,
) -> Response {
    let (draft, result) = match host {
        SiteHost::Live { name, handle } => {
            // A page load fetches many files, so the budget is generous; it is here so one
            // client can't make the server work for ever (audit 2026-12-02 §3.2, RS-136).
            if !state.limiters().await.allow(Bucket::SiteRead, ip) {
                return too_many();
            }
            let head = Head {
                method: req.method().clone(),
                uri: req.uri().clone(),
                headers: req.headers().clone(),
            };
            (false, serve_live(state, &name, &handle, &head).await)
        }
        SiteHost::Draft { secret, coop } => (
            true,
            serve_draft(state, &secret, &coop, domain.as_str(), ip, req).await,
        ),
    };
    let mut response = result.unwrap_or_else(IntoResponse::into_response);
    if draft {
        draft_headers(response.headers_mut());
    }
    response
}

/// What goes on everything reached through a link (SHARING.md §4.1): not kept, not indexed, and the
/// address, which is the key, not passed on.
pub(crate) fn draft_headers(h: &mut HeaderMap) {
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    h.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
}

fn text(status: StatusCode, msg: &'static str) -> Response {
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain;charset=UTF-8"),
        )],
        msg,
    )
        .into_response()
}

/// 429 for a client over its live-site budget (`RL_SITE_READ`).
fn too_many() -> Response {
    let mut r = text(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many requests. Please slow down and try again in a minute.",
    );
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
    r
}

fn not_found() -> Response {
    text(StatusCode::NOT_FOUND, "not found")
}

/// CP-11: held while a report is dealt with; kept unchanged, not served (as member pages).
fn held() -> Response {
    text(
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
        "This site is unavailable while a report about it is dealt with.",
    )
}

fn now() -> i64 {
    i64::try_from(crate::util::now_secs()).unwrap_or(i64::MAX)
}

fn reply(status: StatusCode, v: &Value) -> Response {
    let mut r = (status, axum::Json(v)).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn refuse(status: StatusCode, msg: &str) -> AppError {
    AppError::new(status, msg)
}

fn method_not_allowed(allow: &'static str) -> Response {
    let mut r = text(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
    r.headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static(allow));
    r
}

// ── the live host ────────────────────────────────────────────────────────────────────────

async fn serve_live(
    state: &AppState,
    name: &str,
    handle: &str,
    head: &Head,
) -> Result<Response, AppError> {
    if !matches!(head.method, Method::GET | Method::HEAD) {
        return Ok(method_not_allowed("GET, HEAD"));
    }
    let db = state.db().await;
    // The version's own row comes in the same query: it keys the manifest cache (below).
    #[allow(clippy::type_complexity)]
    let site: Option<(i64, Option<i64>, Option<i64>, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT s.id, s.live_version, v.live_from, v.files, v.bytes
               FROM sites s JOIN users u ON u.id = s.host_user
               LEFT JOIN site_versions v ON v.id = s.live_version AND v.site_id = s.id
              WHERE u.handle = ? COLLATE NOCASE AND u.disabled = 0 AND s.name = ?",
    )
    .bind(handle)
    .bind(name)
    .fetch_optional(&db)
    .await?;
    let Some((site_id, live, live_from, files, bytes)) = site else {
        return Ok(not_found());
    };
    if super::safety::site_held(&db, site_id).await?
        || super::safety::site_hidden(&db, site_id).await?
    {
        return Ok(held());
    }
    let Some(version) = live else {
        return Ok(not_found());
    };
    let key = CacheKey {
        site: site_id,
        version,
        live_from,
        files: files.unwrap_or(0),
        bytes: bytes.unwrap_or(0),
    };
    serve_files(state, &db, site_id, version, Some(key), head).await
}

// ── the draft host ───────────────────────────────────────────────────────────────────────

/// A draft whose link works: the version, its site and the site's host.
struct Draft {
    version: i64,
    site_id: i64,
    host_user: i64,
    label: String,
    site_name: String,
    /// The link lets its holder leave notes, not only look.
    notes: bool,
}

/// The version behind a draft secret, or `None` for anything wrong with it: unknown, closed,
/// expired or malformed. The caller can't tell which.
async fn draft_of(db: &SqlitePool, secret: &str) -> Result<Option<Draft>, AppError> {
    // 26 characters of base32 (§2): anything else can't be a secret, so skip the lookup.
    if secret.len() != 26
        || !secret
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7'))
    {
        return Ok(None);
    }
    // The draft's link share (RS-145): live only while the draft is open and unexpired.
    let hash = sha256_hex(secret);
    let target =
        crate::access::link_target(db, crate::access::Kind::SiteVersion, &hash, now()).await?;
    let Some(version) = target.and_then(|v| v.parse::<i64>().ok()) else {
        return Ok(None);
    };
    let notes = crate::access::can(
        db,
        crate::access::Caller::Link(&hash),
        &crate::access::ObjectRef::SiteVersion(version),
        crate::access::Role::Comment,
        now(),
    )
    .await?;
    let row: Option<(i64, i64, i64, String, String)> = sqlx::query_as(
        "SELECT v.id, v.site_id, s.host_user, v.label, s.name
           FROM site_versions v
           JOIN sites s ON s.id = v.site_id
           JOIN users u ON u.id = s.host_user
          WHERE v.id = ? AND v.state = 'draft' AND u.disabled = 0",
    )
    .bind(version)
    .fetch_optional(db)
    .await?;
    Ok(
        row.map(|(version, site_id, host_user, label, site_name)| Draft {
            version,
            site_id,
            host_user,
            label,
            site_name,
            notes,
        }),
    )
}

async fn serve_draft(
    state: &AppState,
    secret: &str,
    coop: &str,
    host: &str,
    ip: &str,
    req: Request,
) -> Result<Response, AppError> {
    let db = state.db().await;
    let Some(draft) = draft_of(&db, secret).await? else {
        return Ok(not_found());
    };
    if super::safety::site_held(&db, draft.site_id).await?
        || super::safety::site_hidden(&db, draft.site_id).await?
    {
        return Ok(held());
    }
    let path = req.uri().path().to_string();
    let reserved = path == "/_n3xu5" || path.starts_with("/_n3xu5/");
    match (req.method().clone(), path.as_str()) {
        (Method::PUT, "/_n3xu5/uploads") | (Method::POST, "/_n3xu5/notes") if !draft.notes => {
            Err(refuse(
                StatusCode::FORBIDDEN,
                "This link is only for looking. Ask whoever sent it for one that can leave notes.",
            ))
        }
        (Method::PUT, "/_n3xu5/uploads") => intake_upload(state, &db, &draft, host, ip, req).await,
        (Method::POST, "/_n3xu5/notes") => {
            intake_note(state, &db, &draft, coop, host, ip, req).await
        }
        (_, "/_n3xu5/uploads") => Ok(method_not_allowed("PUT")),
        (_, "/_n3xu5/notes") => Ok(method_not_allowed("POST")),
        // Nothing under `/_n3xu5/` comes from the files.
        _ if reserved => Ok(not_found()),
        (Method::GET | Method::HEAD, _) => {
            let head = Head {
                method: req.method().clone(),
                uri: req.uri().clone(),
                headers: req.headers().clone(),
            };
            serve_files(state, &db, draft.site_id, draft.version, None, &head).await
        }
        _ => Ok(method_not_allowed("GET, HEAD")),
    }
}

// ── serving files ────────────────────────────────────────────────────────────────────────

/// One layer of a version: the manifest `lookup` wants, and each entry's hash as hex.
pub struct Layer {
    manifest: Manifest,
    hex: Vec<String>,
}

/// What a cached manifest is filed under. It is read from the database on every request (the
/// site row and the version row come with the lookup of the site itself), so a different live
/// version, a version put back (`live_from` moves), or a version id reused after a delete
/// (`site`, `files`, `bytes` differ) is a different key and is seen at once: no writer has to
/// remember to drop anything. A version's files are written once, in the transaction that
/// makes it, and never change after (`sites::new_draft`), so a key names one manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey {
    site: i64,
    version: i64,
    live_from: Option<i64>,
    files: i64,
    bytes: i64,
}

// How many versions' manifests, and file entries in all of them, the cache holds is the
// operator's (`limits.sites.cache_entries` and `cache_files`; RS-136), so many big sites can't
// hold gigabytes.

/// Live sites' manifests by version: bounded, least recently used out first.
pub struct SiteCache {
    max_entries: usize,
    max_files: usize,
    inner: Mutex<CacheInner>,
}

#[derive(Default)]
struct CacheInner {
    tick: u64,
    files: usize,
    map: HashMap<CacheKey, (u64, Arc<Layer>)>,
}

impl Default for SiteCache {
    fn default() -> Self {
        let l = crate::limits::SiteLimits::default();
        SiteCache::new(l.cache_entries, l.cache_files)
    }
}

impl SiteCache {
    pub fn new(max_entries: usize, max_files: usize) -> SiteCache {
        SiteCache {
            max_entries,
            max_files,
            inner: Mutex::new(CacheInner::default()),
        }
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, CacheInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn get(&self, key: &CacheKey) -> Option<Arc<Layer>> {
        let mut c = self.inner();
        c.tick += 1;
        let tick = c.tick;
        let (used, layer) = c.map.get_mut(key)?;
        *used = tick;
        Some(layer.clone())
    }

    fn put(&self, key: CacheKey, layer: Arc<Layer>) {
        let weight = layer.manifest.files.len();
        if weight > self.max_files {
            return;
        }
        let mut c = self.inner();
        // An older entry for the same version (put back since) is dead weight.
        let stale: Vec<CacheKey> = c
            .map
            .keys()
            .filter(|k| k.site == key.site && k.version == key.version && **k != key)
            .copied()
            .collect();
        for k in stale {
            if let Some((_, l)) = c.map.remove(&k) {
                c.files -= l.manifest.files.len();
            }
        }
        c.tick += 1;
        let tick = c.tick;
        if let Some((_, old)) = c.map.insert(key, (tick, layer)) {
            c.files -= old.manifest.files.len();
        }
        c.files += weight;
        while c.map.len() > self.max_entries || c.files > self.max_files {
            let Some(oldest) = c.map.iter().min_by_key(|(_, (t, _))| *t).map(|(k, _)| *k) else {
                break;
            };
            if let Some((_, l)) = c.map.remove(&oldest) {
                c.files -= l.manifest.files.len();
            }
        }
    }

    /// How many manifests are held (for tests and the bound).
    pub fn len(&self) -> usize {
        self.inner().map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

async fn layers(
    db: &SqlitePool,
    version: i64,
    with_review: bool,
) -> Result<(Layer, Layer), AppError> {
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT layer, path, sha256, size FROM site_files
          WHERE version_id = ? AND (layer = 'live' OR ?) ORDER BY path",
    )
    .bind(version)
    .bind(with_review)
    .fetch_all(db)
    .await?;
    let mut files = Layer {
        manifest: Manifest { files: Vec::new() },
        hex: Vec::new(),
    };
    let mut review = Layer {
        manifest: Manifest { files: Vec::new() },
        hex: Vec::new(),
    };
    for (layer, path, sha, size) in rows {
        let (Some(bytes), Ok(size)) = (super::sites::hex_to_bytes(&sha), u64::try_from(size))
        else {
            continue;
        };
        let into = if layer == "review" {
            &mut review
        } else {
            &mut files
        };
        into.manifest.files.push(ManifestFile {
            path,
            sha256: bytes,
            size,
        });
        into.hex.push(sha);
    }
    Ok((files, review))
}

/// Serve `req`'s path from a version (§6).
async fn serve_files(
    state: &AppState,
    db: &SqlitePool,
    site_id: i64,
    version: i64,
    cache: Option<CacheKey>,
    head: &Head,
) -> Result<Response, AppError> {
    // `Some` is the live host (cached, files layer only); `None` is a draft.
    let draft = cache.is_none();
    // Reserved for the draft host's own routes, and never in a version's files.
    let raw_path = head.uri.path();
    if raw_path == "/_n3xu5" || raw_path.starts_with("/_n3xu5/") {
        return Ok(not_found());
    }
    let Some(path) = crate::portal::percent_decode(raw_path) else {
        return Ok(not_found());
    };
    let (files, review) = match cache {
        Some(key) => {
            let cached = state.site_cache().await;
            let files = match cached.get(&key) {
                Some(l) => l,
                None => {
                    let (l, _) = layers(db, version, false).await?;
                    let l = Arc::new(l);
                    cached.put(key, l.clone());
                    l
                }
            };
            (
                files,
                Layer {
                    manifest: Manifest { files: Vec::new() },
                    hex: Vec::new(),
                },
            )
        }
        None => {
            let (files, review) = layers(db, version, true).await?;
            (Arc::new(files), review)
        }
    };
    let found = match lookup(&files.manifest, draft.then_some(&review.manifest), &path) {
        Lookup::Redirect(to) => {
            let mut location = encode_path(&to);
            if let Some(q) = head.uri.query() {
                location.push('?');
                location.push_str(q);
            }
            let Ok(location) = HeaderValue::from_str(&location) else {
                return Ok(not_found());
            };
            let mut r = text(StatusCode::PERMANENT_REDIRECT, "");
            r.headers_mut().insert(header::LOCATION, location);
            return Ok(r);
        }
        Lookup::File(found) => (found, StatusCode::OK),
        Lookup::NotFound404(Some(found)) => (found, StatusCode::NOT_FOUND),
        Lookup::NotFound404(None) => return Ok(not_found()),
    };
    let (found, status) = found;
    let (entry_path, hex) = match found {
        Found::Review(i) => (&review.manifest.files[i].path, &review.hex[i]),
        Found::Files(i) => (&files.manifest.files[i].path, &files.hex[i]),
    };
    let ct = SitePath::parse(entry_path)
        .ok()
        .and_then(|p| content_type(&p))
        .unwrap_or("application/octet-stream");
    let store_key: Option<String> =
        sqlx::query_scalar("SELECT store_key FROM site_blobs WHERE site_id = ? AND sha256 = ?")
            .bind(site_id)
            .bind(hex)
            .fetch_optional(db)
            .await?;
    let store = state.store().await;
    let Some(key) = store_key.and_then(|k| Key::parse(&k).ok()) else {
        tracing::warn!(site_id, version, "a site file has no blob row");
        return Ok(not_found());
    };
    let size = store
        .head(Namespace::Sites, &key)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))?;
    let Some(size) = size else {
        tracing::warn!(site_id, version, "a site file's object is missing");
        return Ok(not_found());
    };

    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(v) = HeaderValue::from_str(&format!("\"{hex}\"")) {
        h.insert(header::ETAG, v);
    }
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if !draft {
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=60"),
        );
    }
    if (ct == "text/html" || ct == "image/svg+xml")
        && let Ok(v) =
            HeaderValue::from_str(&crate::user_pages::member_csp(state.0.config.pages.scripts))
    {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    let head_only = head.method == Method::HEAD;

    // A range applies to a file that exists, not to the 404 page.
    let range = (status == StatusCode::OK)
        .then(|| head.headers.get(header::RANGE))
        .flatten()
        .and_then(|v| v.to_str().ok());
    let Some(range) = range else {
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
        if head_only {
            return Ok((status, h, Body::empty()).into_response());
        }
        let Some((_, stream)) = store
            .get_stream(Namespace::Sites, &key)
            .await
            .map_err(|e| AppError::Internal(format!("store: {e}")))?
        else {
            // Swept since the `head` above: a length with no body would be a broken response.
            return Ok(not_found());
        };
        return Ok((status, h, Body::from_stream(stream)).into_response());
    };
    let Some((start, end)) = crate::portal::parse_range(range, size) else {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}")) {
            h.insert(header::CONTENT_RANGE, v);
        }
        let mut r = text(StatusCode::RANGE_NOT_SATISFIABLE, "Invalid Range");
        for (k, v) in &h {
            if k == header::CONTENT_RANGE || k == header::CACHE_CONTROL {
                r.headers_mut().insert(k, v.clone());
            }
        }
        return Ok(r);
    };
    if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
        h.insert(header::CONTENT_RANGE, v);
    }
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(end + 1 - start));
    if head_only {
        return Ok((StatusCode::PARTIAL_CONTENT, h, Body::empty()).into_response());
    }
    let bytes = store
        .get_range(Namespace::Sites, &key, start..end + 1)
        .await
        .map_err(|_| AppError::new(StatusCode::RANGE_NOT_SATISFIABLE, "Invalid Range"))?
        .unwrap_or_default();
    Ok((StatusCode::PARTIAL_CONTENT, h, bytes).into_response())
}

/// A decoded path as a `Location`: every byte outside the unreserved set and `/` as `%XX`.
fn encode_path(path: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

// ── the draft host's intake (§5.2, §8) ───────────────────────────────────────────────────

/// What both writes check first: `Origin` is the draft's own origin (a page on another site
/// can't post into someone's draft), then the per-IP `RL_MSG` bucket. `X-Review-Key` is never
/// read, and no cookie is.
async fn gate(state: &AppState, headers: &HeaderMap, host: &str, ip: &str) -> Result<(), AppError> {
    let own = state.own_origin(host);
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if origin != Some(own.as_str()) {
        return Err(refuse(StatusCode::FORBIDDEN, "wrong origin"));
    }
    if !state.limiters().await.allow(Bucket::Msg, ip) {
        return Err(refuse(StatusCode::TOO_MANY_REQUESTS, "slow down, please"));
    }
    Ok(())
}

/// 192 random bits as 48 hex digits: the key a reader's upload is named by.
fn new_upload_key() -> String {
    let mut buf = [0u8; 24];
    getrandom::getrandom(&mut buf).expect("OS RNG unavailable");
    super::sites::to_hex(&buf)
}

async fn intake_upload(
    state: &AppState,
    db: &SqlitePool,
    draft: &Draft,
    host: &str,
    ip: &str,
    req: Request,
) -> Result<Response, AppError> {
    gate(state, req.headers(), host, ip).await?;
    let (mut name, mut note) = (None, None);
    for (k, v) in crate::util::query_pairs(req.uri()) {
        match k.as_str() {
            "name" => name = Some(v),
            "note" => note = Some(v),
            _ => {}
        }
    }
    let name = name.unwrap_or_default();
    if name.is_empty() || name.len() > MAX_UPLOAD_NAME || name.chars().any(char::is_control) {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "name must be 1 to 255 bytes, with no control characters.",
        ));
    }
    // `site_uploads` has no column for the note: the snapshot that names the key carries the
    // reviewer's words. It is checked here and not kept.
    if note.is_some_and(|n| n.chars().count() > state.0.config.limits.sites.max_upload_note_chars) {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            &format!(
                "note must be {} characters at most.",
                state.0.config.limits.sites.max_upload_note_chars
            ),
        ));
    }
    // Refuse on the declared length, before reading the body (RS-111, D-47).
    let Some(declared) = super::files::declared_len(&req) else {
        return Err(refuse(
            StatusCode::LENGTH_REQUIRED,
            "Send the file with its Content-Length.",
        ));
    };
    // The body is held in memory until its row is written, so one file is never more than a
    // site file may be (`[sites] max_file_bytes`), whatever the draft's total allows.
    if declared as u64 > state.0.config.sites.max_file_bytes {
        return Err(refuse(
            StatusCode::PAYLOAD_TOO_LARGE,
            "That file is larger than a site allows.",
        ));
    }
    let size = i64::try_from(declared).unwrap_or(i64::MAX);
    // One upload at a time per quota owner, taken before the sums are read so two can't both
    // pass them (RS-111, D-47).
    let Some(_slot) = super::files::UploadSlot::take(state, draft.host_user) else {
        return Err(refuse(
            StatusCode::TOO_MANY_REQUESTS,
            "one upload at a time, please",
        ));
    };
    let held: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(size), 0) FROM site_uploads WHERE version_id = ?")
            .bind(draft.version)
            .fetch_one(db)
            .await?;
    if held.saturating_add(size) > state.0.config.limits.sites.upload_bytes_per_draft {
        return Err(refuse(
            StatusCode::PAYLOAD_TOO_LARGE,
            "this draft can't take more files",
        ));
    }
    if super::files::used(db, draft.host_user)
        .await?
        .saturating_add(size)
        > super::groups::quota_of(db, state, draft.host_user).await?
    {
        return Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded"));
    }
    if let Some(full) = crate::disk::refuse(state, declared as u64) {
        return Ok(full);
    }
    let _permit = state
        .0
        .upload_bodies
        .acquire()
        .await
        .map_err(|e| AppError::Internal(format!("upload gate: {e}")))?;
    let store_key = n3xu5_store::keys::site_upload(draft.site_id);
    let read = super::files::stream_to_store(
        state,
        Namespace::Sites,
        &store_key,
        req.into_body(),
        declared,
        |_| {},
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
    super::files::finish(up).await?;
    let store = state.store().await;
    let key = new_upload_key();
    let row = sqlx::query(
        "INSERT INTO site_uploads (site_id, version_id, key, name, size, store_key)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(draft.site_id)
    .bind(draft.version)
    .bind(&key)
    .bind(&name)
    .bind(size)
    .bind(store_key.as_str())
    .execute(db)
    .await;
    if let Err(e) = row {
        // No row names the object, so nothing would ever sweep it: delete it now.
        let _ = store.delete(Namespace::Sites, &store_key).await;
        return Err(e.into());
    }
    Ok(reply(StatusCode::OK, &json!({ "key": key })))
}

async fn intake_note(
    state: &AppState,
    db: &SqlitePool,
    draft: &Draft,
    coop: &str,
    host: &str,
    ip: &str,
    req: Request,
) -> Result<Response, AppError> {
    gate(state, req.headers(), host, ip).await?;
    if super::files::declared_len(&req).is_some_and(|n| n > NOTE_MAX_BYTES) {
        return Err(refuse(
            StatusCode::PAYLOAD_TOO_LARGE,
            "The notes are too large (256 KiB at most).",
        ));
    }
    let Ok(body) = axum::body::to_bytes(req.into_body(), NOTE_MAX_BYTES).await else {
        return Err(refuse(
            StatusCode::PAYLOAD_TOO_LARGE,
            "The notes are too large (256 KiB at most).",
        ));
    };
    let keys = check_note(&body, KNOWN_NOTE_VERSIONS)
        .map_err(|e| refuse(StatusCode::BAD_REQUEST, &e.to_string()))?;
    let text = String::from_utf8(body.to_vec())
        .map_err(|_| refuse(StatusCode::BAD_REQUEST, "The notes aren't valid JSON."))?;

    if let Some(full) = crate::disk::refuse(state, body.len() as u64) {
        return Ok(full);
    }
    if super::files::used(db, draft.host_user)
        .await?
        .saturating_add(body.len() as i64)
        > super::groups::quota_of(db, state, draft.host_user).await?
    {
        return Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "quota exceeded"));
    }

    // One transaction: the snapshot and the claim on every upload it names, or nothing.
    let mut tx = db.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO site_notes (site_id, version_id, body)
         SELECT ?1, ?2, ?3 WHERE (SELECT COUNT(*) FROM site_notes WHERE version_id = ?2) < ?4",
    )
    .bind(draft.site_id)
    .bind(draft.version)
    .bind(&text)
    .bind(state.0.config.limits.sites.notes_per_draft)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(refuse(
            StatusCode::PAYLOAD_TOO_LARGE,
            "this draft can't take more notes",
        ));
    }
    let note_id = inserted.last_insert_rowid();
    for key in &keys {
        let claimed = sqlx::query(
            "UPDATE site_uploads SET note_id = ?
              WHERE key = ? AND site_id = ? AND version_id = ? AND note_id IS NULL",
        )
        .bind(note_id)
        .bind(key)
        .bind(draft.site_id)
        .bind(draft.version)
        .execute(&mut *tx)
        .await?;
        if claimed.rows_affected() != 1 {
            // Dropping `tx` rolls the snapshot back: nothing stored.
            return Err(refuse(
                StatusCode::BAD_REQUEST,
                "The notes name a file this draft doesn't hold, or one another note already used.",
            ));
        }
    }
    tx.commit().await?;
    doorbell(state, db, draft, coop).await;
    Ok(reply(StatusCode::OK, &json!({ "ok": true })))
}

/// Tell everyone accepted on the site that notes came (§8). The mail says which site and which
/// draft (its label, which an editor wrote) and links to the site's page; **nothing of the notes
/// goes in it**. It goes through the mailer within the site's own `RL_DOORBELL` budget (D-54),
/// outside `RL_SEND_SITE` and the members' shares. One that can't go doesn't undo the notes.
async fn doorbell(state: &AppState, db: &SqlitePool, draft: &Draft, coop: &str) {
    let people: Vec<(i64, String)> = sqlx::query_as(
        "SELECT u.id, u.handle FROM site_people p JOIN users u ON u.id = p.user_id
          WHERE p.site_id = ? AND p.accepted_at IS NOT NULL AND u.disabled = 0",
    )
    .bind(draft.site_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let from = if draft.label.is_empty() {
        format!("version {}", draft.version)
    } else {
        draft.label.clone()
    };
    for (id, handle) in people {
        let to = match super::sites::member_address(state, db, id, &handle).await {
            Ok(Some(to)) => to,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(error = ?e, "notes mail: no address");
                continue;
            }
        };
        // Its own budget per site (D-54): not counted against `SendSite`, so a busy site can't
        // use up the members' share, and members' mail can't silence the doorbell.
        if !state
            .limiters()
            .await
            .allow(Bucket::Doorbell, &draft.site_id.to_string())
        {
            tracing::warn!("notes mail: the site's doorbell budget is used up");
            return;
        }
        let sent = state
            .0
            .mailer
            .send(Message {
                to,
                subject: format!("New notes on {}", draft.site_name),
                text: format!(
                    "New notes on {}, from {from}.\n\nRead them here:\nhttps://{coop}/sites/{}\n",
                    draft.site_name, draft.site_id
                ),
                ..Message::default()
            })
            .await;
        if let Err(e) = sent {
            tracing::warn!(error = %e, "notes mail not sent");
        }
    }
}

// ── /tls/ask ─────────────────────────────────────────────────────────────────────────────

/// Is this `Host` header a loopback address, with or without a port?
fn loopback_host(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let name = if let Some(inner) = host.strip_prefix('[') {
        inner.split_once(']').map_or("", |(n, _)| n)
    } else {
        match host.rsplit_once(':') {
            Some((n, port)) if port.bytes().all(|b| b.is_ascii_digit()) => n,
            _ => host.as_str(),
        }
    };
    matches!(name, "127.0.0.1" | "::1" | "localhost")
}

/// Caddy's on-demand TLS question (`GET /tls/ask?domain=<name>`, §2). Caddy asks from the box:
/// over loopback, or over the private container network by the name in `[sites] tls_ask_hosts`
/// (`n3xu5d:8080`, a `Host` no public request carries, since Caddy has no site of that name and
/// gets no certificate for one). Any other `Host` is a plain 404. Yes (200) is for a
/// live site's host with a live version that isn't held; draft hosts are under the wildcard
/// certificate and never asked about, so they are a 404 like everything else.
pub async fn tls_ask(state: &AppState, headers: &HeaderMap, uri: &Uri) -> Response {
    let from_the_box = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| {
            loopback_host(h)
                || state
                    .0
                    .config
                    .sites
                    .tls_ask_hosts
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(h.trim()))
        });
    if !from_the_box {
        return not_found();
    }
    let domain = crate::util::query_pairs(uri)
        .into_iter()
        .find(|(k, _)| k == "domain")
        .and_then(|(_, v)| Domain::parse(v.trim()).ok());
    let Some(SiteHost::Live { name, handle }) = domain.and_then(|d| site_host(state, &d)) else {
        return not_found();
    };
    match crate::media::asks_for(state, &name, &handle).await {
        Ok(true) => return text(StatusCode::OK, "ok"),
        Ok(false) => {}
        Err(e) => return e.into_response(),
    }
    match live_and_free(state, &name, &handle).await {
        Ok(true) => text(StatusCode::OK, "ok"),
        Ok(false) => not_found(),
        Err(e) => e.into_response(),
    }
}

async fn live_and_free(state: &AppState, name: &str, handle: &str) -> Result<bool, AppError> {
    let db = state.db().await;
    let site: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT s.id, s.live_version FROM sites s JOIN users u ON u.id = s.host_user
          WHERE u.handle = ? COLLATE NOCASE AND u.disabled = 0 AND s.name = ?",
    )
    .bind(handle)
    .bind(name)
    .fetch_optional(&db)
    .await?;
    let Some((site_id, Some(_))) = site else {
        return Ok(false);
    };
    Ok(!super::safety::site_held(&db, site_id).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(site: i64, version: i64, live_from: Option<i64>) -> CacheKey {
        CacheKey {
            site,
            version,
            live_from,
            files: 1,
            bytes: 1,
        }
    }

    fn layer(n: usize) -> Arc<Layer> {
        Arc::new(Layer {
            manifest: Manifest {
                files: (0..n)
                    .map(|i| ManifestFile {
                        path: format!("/{i}"),
                        sha256: [0; 32],
                        size: 1,
                    })
                    .collect(),
            },
            hex: vec![String::new(); n],
        })
    }

    #[test]
    fn the_manifest_cache_is_bounded_least_recently_used_first() {
        let c = SiteCache::new(3, 10);
        for v in 1..=3 {
            c.put(key(1, v, None), layer(1));
        }
        assert!(c.get(&key(1, 1, None)).is_some(), "touch 1");
        c.put(key(1, 4, None), layer(1));
        assert_eq!(c.len(), 3);
        assert!(c.get(&key(1, 2, None)).is_none(), "2 was the oldest");
        assert!(c.get(&key(1, 1, None)).is_some());
        // The file count bounds it too: a big one pushes the rest out, a huge one isn't kept.
        c.put(key(1, 5, None), layer(9));
        assert!(c.get(&key(1, 5, None)).is_some());
        assert!(c.len() <= 2);
        c.put(key(1, 6, None), layer(11));
        assert!(c.get(&key(1, 6, None)).is_none());
        // A version put back replaces its older entry.
        let c = SiteCache::new(3, 10);
        c.put(key(1, 1, Some(1)), layer(1));
        c.put(key(1, 1, Some(2)), layer(1));
        assert_eq!(c.len(), 1);
        assert!(c.get(&key(1, 1, Some(1))).is_none());
    }

    #[test]
    fn loopback_hosts() {
        for h in [
            "127.0.0.1",
            "127.0.0.1:8080",
            "localhost",
            "LOCALHOST:2019",
            "[::1]",
            "[::1]:9",
        ] {
            assert!(loopback_host(h), "{h}");
        }
        for h in [
            "",
            "n3xu5.art",
            "127.0.0.1.evil.example",
            "127.0.0.2",
            "::1",
            "[::2]",
            "localhost.example:80",
        ] {
            assert!(!loopback_host(h), "{h}");
        }
    }

    #[test]
    fn locations_are_percent_encoded() {
        assert_eq!(encode_path("/a b/é/"), "/a%20b/%C3%A9/");
        assert_eq!(encode_path("/docs/"), "/docs/");
    }
}
