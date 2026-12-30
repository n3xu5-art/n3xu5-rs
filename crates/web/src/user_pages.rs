//! Public pages (RS-32): the reference's `n3xu5-pages` worker (each member's site at
//! `<handle>.<coop domain>`, up to three project pages at `/p/<slug>`) and `n3xu5-home` (the
//! co-op's landing page at `/` on the apex). Both are read-only, public and cookie-free.
//! Content is written through the account page and `/api/account/page`, stored in the
//! `pages` namespace.
//!
//! A host one label under a `coop` tenant with `user_pages = true` is a member's site. The
//! whole request is answered here (from `resolve`), as the separate worker answered it, so any
//! other path gets that worker's plain-text 404.
//!
//! Markdown is the reference's own small subset (headings, bold and italic, inline code,
//! links, lists, paragraphs), ported with JavaScript's regex semantics: `\s` is JS whitespace,
//! `\d` is ASCII, and `.` stops at `\r` as well as `\n`. HTML pages are served as stored and
//! may run scripts, inside [`member_csp`]'s sandbox (Nova, 2026-10-30: optimise for freedom).

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use n3xu5_store::{Key, Namespace};
use sqlx::SqlitePool;

use crate::access::{self, Caller, Kind, ObjectRef, Role};
use crate::apps::esc;
use crate::error::AppError;
use crate::fonts::FONT_CSS;
use crate::ratelimit::Bucket;
use crate::state::AppState;

/// The co-op landing page, from `n3xu5-home/src/index.js`; `home()` adds the font stylesheet.
pub const HOME: &str = include_str!("../static-pages/home.html");

/// The landing page has one inline stylesheet, no scripts, no images, no fonts from elsewhere.
const HOME_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; font-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

pub fn home() -> Response {
    let mut r = html(HOME.replacen("</style>", &format!("{FONT_CSS}</style>"), 1));
    r.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(HOME_CSP),
    );
    r.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    r
}

/// What a member's page may do. **Scripts run** (unless `[pages] scripts = false`), with
/// storage, forms, popups, pointer lock and downloads, because these are members' own sites
/// (games, toys, art). The sandbox withholds only what reaches past the page:
/// - **No unprompted navigation.** The page can't send a visitor elsewhere without a click
///   (no drive-by redirect to a phishing page).
/// - **No reach into the apps.** That's not this header but the rest of n3xu5: session cookies
///   are `__Host-` (a page can't plant one, `crate::cookies`), host-only and `SameSite=Strict`;
///   app forms check `Origin`; the APIs are JSON-only with no CORS, so a page's script can't
///   read an app's response; app pages refuse framing.
///
/// Members who want none of this can run their own instance.
pub fn member_csp(scripts: bool) -> String {
    let sandbox = "sandbox allow-scripts allow-same-origin allow-forms allow-popups \
                   allow-popups-to-escape-sandbox allow-modals allow-pointer-lock allow-downloads \
                   allow-orientation-lock allow-presentation allow-top-navigation-by-user-activation";
    if scripts {
        sandbox.to_string()
    } else {
        format!("{sandbox}; script-src 'none'")
    }
}

fn member_page(body: String, scripts: bool) -> Response {
    let mut r = html(body);
    if let Ok(v) = HeaderValue::from_str(&member_csp(scripts)) {
        r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    }
    r
}

fn html(body: String) -> Response {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=UTF-8"),
        )],
        body,
    )
        .into_response()
}

/// A Workers `new Response('…', { status: 404 })`.
fn text_404(msg: &'static str) -> Response {
    (
        StatusCode::NOT_FOUND,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain;charset=UTF-8"),
        )],
        msg,
    )
        .into_response()
}

/// `renderMarkdown` (D-42: the renderer lives in `n3xu5_core::markdown`). This shim keeps the
/// reference's site-path link rules for member pages and `/learn`.
pub fn render_markdown(src: &str) -> String {
    n3xu5_core::markdown::render(src, n3xu5_core::markdown::Links::Page)
}

fn shell(title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>
<html lang=\"en\">
<head>
<meta charset=\"UTF-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">
<meta name=\"referrer\" content=\"no-referrer\">
<meta name=\"color-scheme\" content=\"dark\">
<title>{}</title>
<style>
  *,*::before,*::after{{box-sizing:border-box;margin:0;padding:0}}
  :root{{--ink:#14110F;--bone:#F2F2F2;--verdigris:#0AA64D;--amethyst:#643B8C;--lift:#B491DC;--bronze:#7A6C5D;--bronze-text:#938372;--border:rgba(100,59,140,.45)}}
  body{{background:var(--ink);color:var(--bone);font-family:var(--font-body);font-size:1.05rem;line-height:1.6;padding:0 1rem}}
  .wrap{{max-width:680px;margin:0 auto;padding:3rem 0 6rem}}
  a{{color:var(--verdigris)}} a:focus-visible{{outline:2px solid var(--verdigris)}}
  h1,h2,h3,h4,h5,h6{{margin:1.4rem 0 .6rem;color:var(--lift)}}
  p{{margin:.8rem 0}} ul,ol{{margin:.8rem 0 .8rem 1.4rem}}
  code{{background:rgba(100,59,140,.15);padding:.1rem .3rem;border-radius:3px}}
  footer{{border-top:1px solid var(--border);margin-top:3rem;padding-top:1rem;font-size:.85rem;color:var(--bronze-text)}}
{FONT_CSS}</style>
</head>
<body><div class=\"wrap\">{body}
<footer>hosted on <a href=\"https://n3xu5.art\">n3xu5</a> — a co-op. <a href=\"https://n3xu5.art/report\">report a problem</a></footer>
</div></body></html>",
        esc(title)
    )
}

/// A member's site: `host` is `<handle>.<parent>`.
pub async fn serve(state: &AppState, handle_label: &str, path: &str, ip: &str) -> Response {
    // `/s/<secret>`: a page behind a link (SHARING.md §4.1). On the member's own origin, because the
    // page may run scripts.
    let secret = path
        .strip_prefix("/s/")
        .map(|s| s.strip_suffix('/').unwrap_or(s));
    if secret.is_some() && !state.limiters().await.allow(Bucket::SiteRead, ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::CONTENT_TYPE, "text/plain;charset=UTF-8")],
            "Too many requests. Please slow down and try again in a minute.",
        )
            .into_response();
    }
    let mut r = serve_inner(state, handle_label, path, secret)
        .await
        .unwrap_or_else(IntoResponse::into_response);
    if secret.is_some() {
        crate::apps::site_hosts::draft_headers(r.headers_mut());
    }
    r
}

/// A page's slug from its path on the member's origin, or `None` for a path no page has.
fn slug_of(path: &str) -> Option<String> {
    if path == "/" || path.is_empty() {
        return Some(String::new());
    }
    let rest = path.strip_prefix("/p/")?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let ok = (1..=32).contains(&rest.len())
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then(|| rest.to_lowercase())
}

async fn serve_inner(
    state: &AppState,
    handle_label: &str,
    path: &str,
    secret: Option<&str>,
) -> Result<Response, AppError> {
    let handle = handle_label.to_lowercase();
    let db = state.db().await;
    let user: Option<i64> =
        sqlx::query_scalar("SELECT id FROM users WHERE handle = ? COLLATE NOCASE AND disabled = 0")
            .bind(&handle)
            .fetch_optional(&db)
            .await?;
    let Some(user_id) = user else {
        return Ok(text_404("no such page"));
    };
    // This origin carries no session (above): the reader is anyone, or whoever holds the link.
    let hash = secret.map(crate::session::sha256_hex);
    let (slug, reader) = match &hash {
        Some(hash) => {
            let page = access::link_target(&db, Kind::Page, hash, access::now()).await?;
            let own = format!("{user_id}:");
            match page.as_deref().and_then(|p| p.strip_prefix(&own)) {
                Some(slug) => (slug.to_string(), Caller::Link(hash)),
                None => return Ok(text_404("not found")),
            }
        }
        None => match slug_of(path) {
            Some(slug) => (slug, Caller::Anonymous),
            None => return Ok(text_404("not found")),
        },
    };
    Ok(match read(state, &db, user_id, &slug, reader).await? {
        Read::Page(p) => {
            let title = match (p.title.as_str(), slug.as_str()) {
                ("", "") => handle,
                ("", slug) => format!("{handle} — {slug}"),
                (title, _) => title.to_string(),
            };
            member_page(p.document(&title), state.0.config.pages.scripts)
        }
        // CP-11: held while a report is dealt with; kept unchanged, not served.
        Read::Unavailable => (
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "This page is unavailable while a report about it is dealt with.",
        )
            .into_response(),
        Read::No if secret.is_some() => text_404("not found"),
        Read::No => text_404("not found — this page has not been published yet"),
    })
}

/// A stored page: its source, and whether that is HTML (else Markdown).
pub struct Page {
    pub title: String,
    pub body: String,
    pub raw_html: bool,
}

/// What a reader gets when they ask for a page.
pub enum Read {
    Page(Page),
    /// Held or hidden after a report (CP-11): nobody reads it.
    Unavailable,
    /// There's no such page, or not for this reader. They can't tell which.
    No,
}

/// The one way a page is read, whoever asks and on whichever origin: `access` first (RS-145), so
/// that only someone who may read it learns of a report's hold.
pub async fn read(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    slug: &str,
    reader: Caller<'_>,
) -> Result<Read, AppError> {
    let page = ObjectRef::Page {
        user: user_id,
        slug: slug.to_string(),
    };
    if !access::can(db, reader, &page, Role::Read, access::now()).await? {
        return Ok(Read::No);
    }
    if crate::apps::safety::held(db, user_id, slug).await?
        || crate::apps::safety::hidden(db, user_id, slug).await?
    {
        return Ok(Read::Unavailable);
    }
    Ok(match stored(state, db, user_id, slug).await? {
        Some(p) if p.raw_html && crate::apps::intimate::shows_removed(db, &p.body).await? => {
            Read::Unavailable
        }
        Some(p) => Read::Page(p),
        None => Read::No,
    })
}

/// A page's HTML as it's stored, for the machine that looks for images in it. `None` for Markdown,
/// which can hold none.
pub(crate) async fn source(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    slug: &str,
) -> Result<Option<String>, AppError> {
    let page = stored(state, db, user_id, slug).await?;
    Ok(page.filter(|p| p.raw_html).map(|p| p.body))
}

/// Whether a page is not served because it has a copy of a removed image in it, for its owner.
pub(crate) async fn shows_removed(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    slug: &str,
) -> Result<bool, AppError> {
    use crate::apps::intimate;
    if !intimate::any_removed(db).await? {
        return Ok(false);
    }
    Ok(match source(state, db, user_id, slug).await? {
        Some(html) => intimate::shows_removed(db, &html).await?,
        None => false,
    })
}

/// A page from the store. Nothing here asks who reads it: that's [`read`].
async fn stored(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
    slug: &str,
) -> Result<Option<Page>, AppError> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT title, r2_key, format FROM user_pages WHERE user_id = ? AND slug = ?",
    )
    .bind(user_id)
    .bind(slug)
    .fetch_optional(db)
    .await?;
    let Some((title, key, format)) = row else {
        return Ok(None);
    };
    let Ok(key) = Key::parse(&key) else {
        return Ok(None);
    };
    let obj = state
        .store()
        .await
        .get(Namespace::Pages, &key)
        .await
        .ok()
        .flatten();
    Ok(obj.map(|o| Page {
        title,
        body: String::from_utf8_lossy(&o).into_owned(),
        raw_html: format == "html",
    }))
}

impl Page {
    /// The whole document, for the member's own origin or a sandboxed frame.
    pub fn document(&self, title: &str) -> String {
        let body = if self.raw_html {
            self.body.clone()
        } else {
            format!("<h1>{}</h1>\n{}", esc(title), render_markdown(&self.body))
        };
        shell(title, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_page_body_goes_through_the_renderer() {
        let body = render_markdown("# hi\n\n[a](/x)");
        assert!(body.contains("<h1>hi</h1>"), "{body}");
        assert!(body.contains("<a href=\"/x\""), "{body}");
    }
}
