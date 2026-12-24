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

use crate::apps::esc;
use crate::fonts::FONT_CSS;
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
<footer>hosted on <a href=\"https://n3xu5.art\">n3xu5</a> — a co-op.</footer>
</div></body></html>",
        esc(title)
    )
}

/// A member's site: `host` is `<handle>.<parent>`.
pub async fn serve(state: &AppState, handle_label: &str, path: &str) -> Response {
    match serve_inner(state, handle_label, path).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

async fn serve_inner(
    state: &AppState,
    handle_label: &str,
    path: &str,
) -> Result<Response, crate::error::AppError> {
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
    let slug = if path == "/" || path.is_empty() {
        String::new()
    } else {
        let rest = path.strip_prefix("/p/").unwrap_or("");
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let ok = path.starts_with("/p/")
            && (1..=32).contains(&rest.len())
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !ok {
            return Ok(text_404("not found"));
        }
        rest.to_lowercase()
    };
    if crate::apps::safety::held(&db, user_id, &slug).await?
        || crate::apps::safety::hidden(&db, user_id, &slug).await?
    {
        // CP-11: held while a report is dealt with; kept unchanged, not served.
        return Ok((
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "This page is unavailable while a report about it is dealt with.",
        )
            .into_response());
    }
    // Who may read it is `access` (RS-145). This origin carries no session (above), so the
    // reader is anyone: a page is served when it is public.
    let page_ref = crate::access::ObjectRef::Page {
        user: user_id,
        slug: slug.clone(),
    };
    let readable = crate::access::can(
        &db,
        crate::access::Caller::Anonymous,
        &page_ref,
        crate::access::Role::Read,
        crate::access::now(),
    )
    .await?;
    let page: Option<(String, String, String)> = if readable {
        sqlx::query_as(
            "SELECT title, r2_key, format FROM user_pages WHERE user_id = ? AND slug = ?",
        )
        .bind(user_id)
        .bind(&slug)
        .fetch_optional(&db)
        .await?
    } else {
        None
    };
    let Some((title, key, format)) = page else {
        return Ok(text_404("not found — this page has not been published yet"));
    };
    let obj = match Key::parse(&key) {
        Ok(k) => state
            .store()
            .await
            .get(Namespace::Pages, &k)
            .await
            .ok()
            .flatten(),
        Err(_) => None,
    };
    let Some(obj) = obj else {
        return Ok(text_404("not found"));
    };
    let raw = String::from_utf8_lossy(&obj);
    let title = if title.is_empty() {
        if slug.is_empty() {
            handle.clone()
        } else {
            format!("{handle} — {slug}")
        }
    } else {
        title
    };
    let body = if format == "html" {
        raw.into_owned()
    } else {
        format!("<h1>{}</h1>\n{}", esc(&title), render_markdown(&raw))
    };
    Ok(member_page(
        shell(&title, &body),
        state.0.config.pages.scripts,
    ))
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
