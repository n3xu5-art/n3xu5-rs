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

use std::sync::LazyLock;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use n3xu5_store::{Key, Namespace};
use regex::{Captures, Regex};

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

/// JavaScript's `\s` (and what `String#trim` strips).
const JS_WS: &str =
    "\\t\\n\\x0B\\x0C\\r \\u00A0\\u1680\\u2000-\\u200A\\u2028\\u2029\\u202F\\u205F\\u3000\\uFEFF";

fn js_trim(s: &str) -> &str {
    let ws = |c: char| {
        matches!(
            c,
            '\t' | '\n'
                | '\u{0B}'
                | '\u{0C}'
                | '\r'
                | ' '
                | '\u{A0}'
                | '\u{1680}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
        ) || ('\u{2000}'..='\u{200A}').contains(&c)
    };
    s.trim_matches(ws)
}

fn re(p: &str) -> Regex {
    Regex::new(
        &p.replace("\\s", &format!("[{JS_WS}]"))
            .replace("(.*)", "([^\\n\\r\\u2028\\u2029]*)"),
    )
    .expect("static regex")
}

static CODE: LazyLock<Regex> = LazyLock::new(|| re(r"`([^`]+)`"));
static STRONG: LazyLock<Regex> = LazyLock::new(|| re(r"\*\*([^*]+)\*\*"));
static EM: LazyLock<Regex> = LazyLock::new(|| re(r"\*([^*]+)\*"));
static LINK: LazyLock<Regex> = LazyLock::new(|| re(r"\[([^\]]+)\]\(([^)]+)\)"));
static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^(#{1,6})\s+(.*)$"));
static UL: LazyLock<Regex> = LazyLock::new(|| re(r"^[-*]\s+(.*)$"));
static OL: LazyLock<Regex> = LazyLock::new(|| re(r"^[0-9]+\.\s+(.*)$"));

fn inline(s: &str) -> String {
    let t = esc(s);
    let t = CODE.replace_all(&t, "<code>$1</code>");
    let t = STRONG.replace_all(&t, "<strong>$1</strong>");
    let t = EM.replace_all(&t, "<em>$1</em>");
    LINK.replace_all(&t, |c: &Captures<'_>| {
        let (text, href) = (&c[1], &c[2]);
        let safe = href
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
            || href
                .get(..8)
                .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
            || href.starts_with('/')
            || href.starts_with('#');
        // The reference escapes the (already escaped) href again.
        if safe {
            format!("<a href=\"{}\">{text}</a>", esc(href))
        } else {
            text.to_string()
        }
    })
    .into_owned()
}

/// `renderMarkdown`.
pub fn render_markdown(src: &str) -> String {
    let src = src.replace("\r\n", "\n");
    let mut out: Vec<String> = Vec::new();
    let mut list: Option<&str> = None;
    let mut para: Vec<&str> = Vec::new();
    let flush = |para: &mut Vec<&str>, out: &mut Vec<String>| {
        if !para.is_empty() {
            out.push(format!("<p>{}</p>", inline(&para.join(" "))));
            para.clear();
        }
    };
    let close = |list: &mut Option<&str>, out: &mut Vec<String>| {
        if let Some(tag) = list.take() {
            out.push(format!("</{tag}>"));
        }
    };
    for line in src.split('\n') {
        if let Some(h) = HEADING.captures(line) {
            flush(&mut para, &mut out);
            close(&mut list, &mut out);
            let n = h[1].len();
            out.push(format!("<h{n}>{}</h{n}>", inline(&h[2])));
            continue;
        }
        for (rx, tag) in [(&*UL, "ul"), (&*OL, "ol")] {
            if let Some(m) = rx.captures(line) {
                flush(&mut para, &mut out);
                if list != Some(tag) {
                    close(&mut list, &mut out);
                    out.push(format!("<{tag}>"));
                    list = Some(tag);
                }
                out.push(format!("<li>{}</li>", inline(&m[1])));
                break;
            }
        }
        if UL.is_match(line) || OL.is_match(line) {
            continue;
        }
        if js_trim(line).is_empty() {
            flush(&mut para, &mut out);
            close(&mut list, &mut out);
            continue;
        }
        para.push(js_trim(line));
    }
    flush(&mut para, &mut out);
    close(&mut list, &mut out);
    out.join("\n")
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
    if crate::apps::safety::held(&db, user_id, &slug).await? {
        // CP-11: held while a report is dealt with; kept unchanged, not served.
        return Ok((
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "This page is unavailable while a report about it is dealt with.",
        )
            .into_response());
    }
    let page: Option<(String, String, String)> = sqlx::query_as(
        "SELECT title, r2_key, format FROM user_pages WHERE user_id = ? AND slug = ? AND published = 1",
    )
    .bind(user_id)
    .bind(&slug)
    .fetch_optional(&db)
    .await?;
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

    /// (input, the reference's `renderMarkdown` under node)
    #[test]
    fn markdown_matches_the_reference() {
        let cases: &[(&str, &str)] = &[
            (
                "# Hi *there*\n\npara one\nstill one with **bold** and `co<de>`\n\n- a\n- [b](https://x.example/?a=1&b=2)\n1. one\n2. [bad](javascript:alert(1))\n\n## end",
                "<h1>Hi <em>there</em></h1>\n<p>para one still one with <strong>bold</strong> and <code>co&lt;de&gt;</code></p>\n<ul>\n<li>a</li>\n<li><a href=\"https://x.example/?a=1&amp;amp;b=2\">b</a></li>\n</ul>\n<ol>\n<li>one</li>\n<li>bad)</li>\n</ol>\n<h2>end</h2>",
            ),
            ("# a\rb", "<p># a\rb</p>"),
            (
                "  * x  \n\t3.  y\n\u{a0}\ntext\u{2028}more",
                "<p>* x 3.  y</p>\n<p>text\u{2028}more</p>",
            ),
            ("**a *b* c**", "<p>*<em>a </em>b<em> c</em>*</p>"),
            (
                "[x](HTTP://Y) [z](//w) [q](#h)",
                "<p><a href=\"HTTP://Y\">x</a> <a href=\"//w\">z</a> <a href=\"#h\">q</a></p>",
            ),
        ];
        for (md, want) in cases {
            assert_eq!(render_markdown(md), *want, "{md:?}");
        }
    }
}
