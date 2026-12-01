//! The management portal (RS-32): the reference's `management-portal` worker, a private site
//! of static pages plus streamed media, now signed into through the IdP (Nova, 2026-10-30).
//!
//! **What changed from the reference:** the reference checked one hard-coded username and a
//! shared password with HTTP Basic auth on every request. Here the portal is a `persona`
//! tenant that is an OIDC relying party like every other app (`[tenant.portal]` plus `idp` and
//! `sso_client`). Access goes to members holding the configured grant (default
//! `portal:management`, issued from `/admin`), and to admins. So the member signs in at the
//! IdP with their own password and second factor, and access can be revoked per person.
//!
//! **What's the reference's:** `/media/<key>` streams from the store's `media` namespace with
//! the same byte-range rules (`bytes=a-b`, open-ended, suffix), the same headers and status
//! codes, and `?download` for an attachment. Everything else is a static file from the
//! configured directory: `/` is `index.html`, and a path without an extension also tries
//! `.html` (Cloudflare's asset handling). The store keeps no per-object metadata, so a media
//! object's `Content-Type` comes from its extension, and there's no `ETag`.
//!
//! The whole request is answered here (from `resolve`), except the sign-in routes
//! (`/portal/login`, `/portal/logout`, `/auth/callback`).

use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::extract::{FromRequestParts, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use n3xu5_core::Role;
use n3xu5_store::{Key, Namespace};

use crate::config::PortalConfig;
use crate::error::AppError;
use crate::rp::RpSite;
use crate::session::{Stage, lookup};
use crate::state::AppState;

/// Paths on a portal host that still go to the router: signing in and out.
pub fn routed(path: &str) -> bool {
    matches!(path, "/portal/login" | "/portal/logout" | "/auth/callback")
}

fn text(status: StatusCode, body: &'static str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain;charset=UTF-8")],
        body,
    )
        .into_response()
}

/// A content type by extension (the store and the asset directory keep no metadata).
fn content_type(path: &str) -> &'static str {
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

pub async fn serve(state: &AppState, portal: &PortalConfig, req: Request) -> Response {
    match serve_inner(state, portal, req).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

async fn serve_inner(
    state: &AppState,
    portal: &PortalConfig,
    req: Request,
) -> Result<Response, AppError> {
    let (mut parts, _body) = req.into_parts();
    let site = RpSite::from_request_parts(&mut parts, state).await?;
    let path = parts.uri.path().to_string();
    let db = state.db().await;
    let sess = lookup(&db, &parts.headers, &state.0.cookie_name, Stage::Full)
        .await
        .map_err(AppError::from)?;
    // Where the sign-in round trip and sign-out land.
    if path == "/portal" {
        return Ok(crate::apps::redirect("/"));
    }
    let Some(sess) = sess else {
        let signed_out = path == "/sso"
            && parts
                .uri
                .query()
                .is_some_and(|q| q.split('&').any(|p| p == "signed_out=1"));
        return Ok(crate::apps::sign_in_page(&site, "/portal", signed_out));
    };
    let allowed = sess.role == Role::Admin || {
        let g: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM grants WHERE user_id = ? AND scope = ?")
                .bind(sess.user_id.0)
                .bind(&portal.scope)
                .fetch_optional(&db)
                .await?;
        g.is_some()
    };
    if !allowed {
        return Ok(crate::apps::doc(
            "portal",
            "<h1>portal</h1><p class=\"err\">This account doesn't have access to this portal. Ask an admin for it.</p><p><a href=\"/portal/logout\">sign out</a></p>",
            StatusCode::FORBIDDEN,
            None,
            "",
        ));
    }
    if let Some(key) = path.strip_prefix("/media/") {
        let download = parts.uri.query().is_some_and(|q| {
            q.split('&')
                .any(|p| p == "download" || p.starts_with("download="))
        });
        return media(state, &parts.headers, key, download).await;
    }
    Ok(asset(&portal.assets, &path).await)
}

/// A static file: `/` → `index.html`; `x` → `x`, `x.html` or `x/index.html`.
async fn asset(root: &Path, path: &str) -> Response {
    let Some(rel) = safe_rel(path) else {
        return text(StatusCode::NOT_FOUND, "Not found");
    };
    let mut candidates = Vec::new();
    if rel.as_os_str().is_empty() || path.ends_with('/') {
        candidates.push(rel.join("index.html"));
    } else {
        candidates.push(rel.clone());
        if rel.extension().is_none() {
            candidates.push(rel.with_extension("html"));
            candidates.push(rel.join("index.html"));
        }
    }
    for c in candidates {
        let full = root.join(&c);
        if let Ok(bytes) = tokio::fs::read(&full).await {
            let ct = content_type(&c.to_string_lossy());
            return ([(header::CONTENT_TYPE, ct)], bytes).into_response();
        }
    }
    text(StatusCode::NOT_FOUND, "Not found")
}

/// The URL path as a relative path inside the asset directory, or `None` if it would leave it.
fn safe_rel(path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(path.trim_start_matches('/'))?;
    let p = Path::new(&decoded);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

pub(crate) fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?;
    (!s.contains('\0') && !s.contains('\\')).then_some(s)
}

/// `handleMedia`.
async fn media(
    state: &AppState,
    headers: &HeaderMap,
    key: &str,
    download: bool,
) -> Result<Response, AppError> {
    let not_found = || text(StatusCode::NOT_FOUND, "Not found");
    let Ok(k) = Key::parse(key) else {
        return Ok(not_found());
    };
    let store = state.store().await;
    let size = store
        .head(Namespace::Media, &k)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))?;
    let Some(size) = size else {
        return Ok(not_found());
    };
    let mut h = HeaderMap::new();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(key)),
    );
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    if download && let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{key}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) else {
        let (size, stream) = match store
            .get_stream(Namespace::Media, &k)
            .await
            .map_err(|e| AppError::Internal(format!("store: {e}")))?
        {
            Some(found) => found,
            // Deleted since the `head` above: a length with no body would be a broken response.
            None => return Ok(not_found()),
        };
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
        return Ok((StatusCode::OK, h, Body::from_stream(stream)).into_response());
    };
    let Some((start, end)) = parse_range(range, size) else {
        return Ok(text(StatusCode::RANGE_NOT_SATISFIABLE, "Invalid Range"));
    };
    let bytes = store
        .get_range(Namespace::Media, &k, start..end + 1)
        .await
        .map_err(|_| AppError::new(StatusCode::RANGE_NOT_SATISFIABLE, "Invalid Range"))?
        .unwrap_or_default();
    if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
        h.insert(header::CONTENT_RANGE, v);
    }
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(end + 1 - start));
    Ok((StatusCode::PARTIAL_CONTENT, h, bytes).into_response())
}

/// The reference's range rules: `^bytes=(\d*)-(\d*)$`; a missing start is a suffix of that
/// many bytes; a missing or too-large end is the last byte. `None` is `416 Invalid Range`
/// (the reference also passes some impossible ranges to R2, which then errors; those are
/// refused here).
pub(crate) fn parse_range(h: &str, size: u64) -> Option<(u64, u64)> {
    let spec = h.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
    if !digits(a) || !digits(b) || (a.is_empty() && b.is_empty()) || size == 0 {
        return None;
    }
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (size.saturating_sub(n), size - 1)
    } else {
        let start: u64 = a.parse().ok()?;
        let end = match b.parse::<u64>() {
            Ok(e) if e < size => e,
            _ => size - 1,
        };
        (start, end)
    };
    (start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=900-5000", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-5000", 1000), Some((0, 999)));
        assert_eq!(parse_range("bytes=0-1,5-6", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=2000-", 1000), None);
    }

    #[test]
    fn paths_stay_inside() {
        assert_eq!(safe_rel("/a/b.html"), Some(PathBuf::from("a/b.html")));
        assert_eq!(safe_rel("/"), Some(PathBuf::new()));
        assert_eq!(safe_rel("/../etc/passwd"), None);
        assert_eq!(safe_rel("/a/%2e%2e/%2e%2e/x"), None);
        assert_eq!(safe_rel("/a%00b"), None);
    }
}
