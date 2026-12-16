//! The office origin (RS-70, D-23, `docs/design/OFFICE.md`): ArtCraft's pinned web apps,
//! served on a host of their own so a large third-party WebAssembly app never shares an origin
//! with a member's session, the co-op's APIs or the unlocked user data key.
//!
//! - `/<app>/<version>/…`: the files `scripts/fetch-office.sh` verified and unpacked from the
//!   app's release, listed in `MANIFEST.json`. They get a strict CSP: the app's own files and
//!   WebAssembly, the inline loader scripts by hash (computed here at startup), and no
//!   connections anywhere but this origin, which serves nothing else. Caching follows the
//!   builds' `HOSTING.md` (hashed files immutable, `index.html` revalidated).
//! - `/relay.html` and `/relay.js`: our relay between the co-op page and the app's
//!   same-origin `postMessage` bridge. The co-op origin is fixed by config.
//! - `/host/<app>.js`: a script of ours that an app's own page loads first, for the few apps
//!   that have one ([`HOST_SCRIPTS`]; MailCraft's names the member's JMAP account, JMAP.md §4).
//! - Anything else: 404. No cookies are ever set here.
//!
//! Configured as `[[tenant]] kind = "office"` with `parent = "<coop domain>"` and optionally
//! `assets` (default `static/office`). Like a member's site, the whole request is answered here
//! (from `resolve`).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const RELAY_JS: &str = include_str!("../static-pages/relay.js");

/// The apps whose page gets a script of ours, first in its `<head>`, and where on the co-op that
/// page may connect besides this origin. Code, not config (JMAP.md §4, §6): one entry. The
/// script is served at `/host/<app>.js`.
const HOST_SCRIPTS: [HostScript; 1] = [HostScript {
    app: "mailcraft",
    js: include_str!("../static-pages/mailcraft-host.js"),
    connect: crate::jmap::session::JMAP_PREFIX,
}];

struct HostScript {
    app: &'static str,
    js: &'static str,
    /// A path on the co-op origin, ending in `/`: the page may connect there (CSP `connect-src`),
    /// and its `n3xu5-jmap` meta names the session resource under it.
    connect: &'static str,
}

fn host_script(app: &str) -> Option<&'static HostScript> {
    HOST_SCRIPTS.iter().find(|h| h.app == app)
}

/// One pinned app, ready to serve.
#[derive(Debug, Clone)]
pub struct App {
    pub version: String,
    dir: PathBuf,
    csp: String,
}

/// An office host.
#[derive(Debug, Clone)]
pub struct OfficeSite {
    /// The co-op site allowed to frame the relay and talk to it, e.g. `https://n3xu5.art`.
    pub parent_origin: String,
    /// This host's own origin as browsers see it, e.g. `https://office.n3xu5.art`.
    pub origin: String,
    pub apps: BTreeMap<String, App>,
}

#[derive(Deserialize)]
struct Manifest {
    apps: BTreeMap<String, ManifestApp>,
}

#[derive(Deserialize)]
struct ManifestApp {
    version: String,
}

/// `'sha256-…'` for each inline `<script>` body in the page (Trunk's module loader).
fn inline_script_hashes(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        let after = &rest[start..];
        let Some(open_end) = after.find('>') else {
            break;
        };
        let tag = &after[..open_end];
        let body_start = open_end + 1;
        let Some(close) = after[body_start..].find("</script>") else {
            break;
        };
        let body = &after[body_start..body_start + close];
        if !tag.contains(" src=") && !body.trim().is_empty() {
            let digest = Sha256::digest(body.as_bytes());
            out.push(format!(
                "'sha256-{}'",
                base64::engine::general_purpose::STANDARD.encode(digest)
            ));
        }
        rest = &after[body_start + close..];
    }
    out
}

/// `connect`: a path on the co-op the app may also connect to (its host script's), else none.
fn app_csp(parent_origin: &str, hashes: &[String], connect: Option<&str>) -> String {
    let connect = connect.map_or(String::new(), |p| format!(" {parent_origin}{p}"));
    format!(
        "default-src 'none'; script-src 'self' 'wasm-unsafe-eval' {}; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'{connect}; worker-src 'self' blob:; \
         frame-ancestors 'self' {parent_origin}; base-uri 'none'; form-action 'none'",
        hashes.join(" ")
    )
}

/// `index.html` with the host script first in its `<head>`, after a meta naming the co-op's JMAP
/// session (from config, never the request). Both are same-origin or not scripts, so the CSP's
/// inline-script hashes, computed from the file as fetched, still hold.
fn with_host_script(html: &str, host: &HostScript, parent_origin: &str) -> String {
    let insert = format!(
        "\n<meta name=\"n3xu5-jmap\" content=\"{}{}session\">\n<script src=\"/host/{}.js\"></script>",
        crate::apps::esc(parent_origin),
        host.connect,
        host.app
    );
    let lower = html.to_ascii_lowercase();
    // After `<head …>`; failing that, before anything else (a browser puts both in the head).
    let at = lower
        .find("<head")
        .filter(|&i| {
            matches!(
                lower.as_bytes().get(i + 5),
                Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')
            )
        })
        .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
        .unwrap_or(0);
    let mut out = String::with_capacity(html.len() + insert.len());
    out.push_str(&html[..at]);
    out.push_str(&insert);
    out.push_str(&html[at..]);
    out
}

impl OfficeSite {
    /// Load the pinned apps under `assets` for a co-op at `parent_domain`.
    pub fn load(
        assets: &Path,
        parent_origin: String,
        origin: String,
    ) -> Result<OfficeSite, String> {
        let manifest_path = assets.join("MANIFEST.json");
        let manifest: Manifest = match std::fs::read(&manifest_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("{}: {e}", manifest_path.display()))?,
            // Nothing fetched yet: the host answers, with no apps.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Manifest {
                apps: BTreeMap::new(),
            },
            Err(e) => return Err(format!("{}: {e}", manifest_path.display())),
        };
        let mut apps = BTreeMap::new();
        for (name, m) in manifest.apps {
            let dir = assets.join(&name).join(&m.version);
            let index = std::fs::read_to_string(dir.join("index.html"))
                .map_err(|e| format!("{name} {}: {e} (run scripts/fetch-office.sh)", m.version))?;
            let csp = app_csp(
                &parent_origin,
                &inline_script_hashes(&index),
                host_script(&name).map(|h| h.connect),
            );
            apps.insert(
                name,
                App {
                    version: m.version,
                    dir,
                    csp,
                },
            );
        }
        Ok(OfficeSite {
            parent_origin,
            origin,
            apps,
        })
    }

    fn relay_html(&self) -> String {
        format!(
            "<!DOCTYPE html>
<html lang=\"en\">
<head>
<meta charset=\"utf-8\">
<meta name=\"n3xu5-parent\" content=\"{}\">
<title>office</title>
<style>html,body{{margin:0;height:100%;overflow:hidden}}iframe{{border:0;width:100%;height:100%;display:block}}</style>
</head>
<body>
<script src=\"/relay.js\"></script>
</body>
</html>
",
            crate::apps::esc(&self.parent_origin)
        )
    }

    fn relay_csp(&self) -> String {
        format!(
            "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; frame-src 'self'; \
             frame-ancestors {}; base-uri 'none'; form-action 'none'",
            self.parent_origin
        )
    }
}

fn content_type(path: &str) -> &'static str {
    match path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("ico") => "image/x-icon",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/plain;charset=UTF-8")],
        "not found",
    )
        .into_response()
}

fn with_headers(body: impl IntoResponse, ct: &str, csp: &str, cache: &str) -> Response {
    let mut r = body.into_response();
    let h: &mut HeaderMap = r.headers_mut();
    for (k, v) in [
        (header::CONTENT_TYPE, ct),
        (header::CONTENT_SECURITY_POLICY, csp),
        (header::CACHE_CONTROL, cache),
    ] {
        if let Ok(v) = HeaderValue::from_str(v) {
            h.insert(k, v);
        }
    }
    // Who may frame these pages is the CSP's `frame-ancestors` (the relay: the co-op origin; the
    // app: the relay and the co-op). Browsers that support it ignore X-Frame-Options; SAMEORIGIN
    // replaces the instance-wide DENY so the app, framed by the same-origin relay, still loads
    // anywhere it isn't.
    h.insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("SAMEORIGIN"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    r
}

/// A path inside an app directory, or `None` if it would leave it.
fn safe_join(dir: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = dir.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

pub async fn serve(site: &OfficeSite, req: Request) -> Response {
    let path = req.uri().path();
    match path {
        "/relay.html" => {
            return with_headers(
                site.relay_html(),
                "text/html; charset=utf-8",
                &site.relay_csp(),
                "no-cache",
            );
        }
        "/relay.js" => {
            return with_headers(
                RELAY_JS,
                "text/javascript; charset=utf-8",
                "default-src 'none'",
                "no-cache",
            );
        }
        _ => {}
    }
    if let Some(name) = path
        .strip_prefix("/host/")
        .and_then(|p| p.strip_suffix(".js"))
    {
        return match host_script(name).filter(|h| site.apps.contains_key(h.app)) {
            Some(h) => with_headers(
                h.js,
                "text/javascript; charset=utf-8",
                "default-src 'none'",
                "no-cache",
            ),
            None => not_found(),
        };
    }
    let mut parts = path.trim_start_matches('/').splitn(3, '/');
    let (Some(name), Some(version), rest) = (parts.next(), parts.next(), parts.next()) else {
        return not_found();
    };
    let Some(app) = site.apps.get(name).filter(|a| a.version == version) else {
        return not_found();
    };
    let rel = match rest {
        None | Some("") => "index.html",
        Some(r) => r,
    };
    // Percent-encoded paths aren't needed by the builds (hashed ASCII names), so they 404.
    if rel.contains('%') || rel.starts_with('.') || rel.contains("/.") {
        return not_found();
    }
    let Some(file) = safe_join(&app.dir, rel) else {
        return not_found();
    };
    let Ok(bytes) = tokio::fs::read(&file).await else {
        return not_found();
    };
    let bytes = match host_script(name) {
        Some(h) if rel == "index.html" => match String::from_utf8(bytes) {
            Ok(html) => with_host_script(&html, h, &site.parent_origin).into_bytes(),
            // Not text: served as fetched, and the app opens without the host script.
            Err(e) => e.into_bytes(),
        },
        _ => bytes,
    };
    let cache = if rel.ends_with(".html") {
        "no-cache"
    } else {
        "public, max-age=31536000, immutable"
    };
    with_headers(bytes, content_type(rel), &app.csp, cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_loader_scripts_are_hashed_and_external_ones_skipped() {
        let html = "<script type=\"module\">\nimport init from './a.js';\n</script><script src=\"x.js\"></script>";
        let h = inline_script_hashes(html);
        assert_eq!(h.len(), 1);
        let want = base64::engine::general_purpose::STANDARD
            .encode(Sha256::digest(b"\nimport init from './a.js';\n"));
        assert_eq!(h[0], format!("'sha256-{want}'"));
    }

    #[test]
    fn the_host_script_goes_first_in_the_head_and_names_the_session_from_config() {
        let h = host_script("mailcraft").unwrap();
        let want = "\n<meta name=\"n3xu5-jmap\" content=\"https://n3xu5.art/jmap/session\">\n<script src=\"/host/mailcraft.js\"></script>";
        let page = "<!DOCTYPE html><html><HEAD lang=x><script type=module>x</script></head></html>";
        let out = with_host_script(page, h, "https://n3xu5.art");
        assert_eq!(
            out,
            format!(
                "<!DOCTYPE html><html><HEAD lang=x>{want}<script type=module>x</script></head></html>"
            )
        );
        assert_eq!(
            inline_script_hashes(&out),
            inline_script_hashes(page),
            "the loader hashes don't move"
        );
        // `<header>` isn't `<head>`; with no head at all, the insert leads the file.
        let out = with_host_script("<header>x</header>", h, "https://n3xu5.art");
        assert_eq!(out, format!("{want}<header>x</header>"));
        assert_eq!(host_script("wordcraft").map(|h| h.app), None);
        assert_eq!(
            format!("{}session", h.connect),
            crate::jmap::session::SESSION_PATH,
            "the meta names the real session resource"
        );
    }

    #[test]
    fn only_an_app_with_a_host_script_may_connect_to_the_coop() {
        let mail = app_csp("https://n3xu5.art", &[], Some("/jmap/"));
        assert!(
            mail.contains("connect-src 'self' https://n3xu5.art/jmap/;"),
            "{mail}"
        );
        let other = app_csp("https://n3xu5.art", &[], None);
        assert!(other.contains("connect-src 'self';"), "{other}");
    }

    #[test]
    fn paths_stay_inside_the_app() {
        let d = Path::new("/srv/app");
        assert_eq!(
            safe_join(d, "a/b.js"),
            Some(PathBuf::from("/srv/app/a/b.js"))
        );
        assert_eq!(safe_join(d, "../etc/passwd"), None);
        assert_eq!(safe_join(d, "/etc/passwd"), None);
    }
}
