//! `/board`: the reference's plaintext BB-style forum, plus the older PGP-encrypted crew board at
//! `/board/crew` and the JSON API the C2-Panel board module uses (RS-30).
//!
//! Pages are built as strings and go through the shared `htmlDoc` shell (`super::doc`), exactly as
//! the reference does. `renderPost` is ported step for step: it escapes first, then reintroduces a
//! small fixed set of tags, so member text can never contribute markup. Signed-out members are
//! sent to the IdP (a deliberate divergence, RS-22g); the API answers the reference's JSON 403.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use n3xu5_core::Role;
use n3xu5_pgp::{Cert, Format, Payload};
use regex::Regex;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use super::App;
use crate::error::AppError;
use crate::idp::{now_secs, origin_ok};
use crate::session::Session;
use crate::state::AppState;
use crate::util::is_form;

const THREADS_PER_PAGE: i64 = 30;
const POSTS_PER_PAGE: i64 = 20;
/// What a member who reached `limits.board.posts_per_day` is told. The limit counts group posts,
/// forum threads and forum replies together over a rolling day (D-48); the board's crew posts
/// aren't counted.
pub(crate) fn posts_per_day_msg(l: &crate::limits::BoardLimits) -> String {
    format!(
        "you've posted {} times today; the limit resets over the next day",
        crate::util::thousands(l.posts_per_day)
    )
}

fn message_required(l: &crate::limits::BoardLimits) -> String {
    format!(
        "message required (max {} characters)",
        crate::util::thousands(l.max_post_chars)
    )
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/board/list", get(api_list))
        .route("/api/board/post", post(api_post))
        .route("/api/board/obj", get(api_obj))
        .route("/board", any(forum))
        .route("/board/", any(forum))
        .route("/board/{*rest}", any(forum))
}

// ── shared helpers ───────────────────────────────────────────────────────────────────────

fn role_rank(role: &str) -> u8 {
    match role {
        "user" => 1,
        "crew" => 2,
        "admin" => 3,
        _ => 0,
    }
}

/// The reference's `escHtml` (the same as `super::esc`), applied once and reused.
fn esc(s: &str) -> String {
    super::esc(s)
}

fn parse_pairs(bytes: &[u8]) -> BTreeMap<String, String> {
    crate::util::form_pairs(bytes).into_iter().collect()
}

/// What the Workers `req.formData()` accepts: `formData` is called for every board POST.
fn query_map(uri: &Uri) -> BTreeMap<String, String> {
    crate::util::query_pairs(uri).into_iter().collect()
}

/// The reference's `page(body, status)`: the forum's max-width style plus the shared shell.
fn board_page(sess: &Session, body: &str, status: StatusCode) -> Response {
    let styled = format!("<style>.wrap{{max-width:900px}}</style>{body}");
    super::doc("board", &styled, status, Some(sess), "")
}

fn fail(sess: &Session, msg: &str, back: &str, status: StatusCode) -> Response {
    board_page(
        sess,
        &format!(
            "<h1>board</h1><p class=\"err\">{}</p><p><a href=\"{back}\">← back</a></p>",
            esc(msg)
        ),
        status,
    )
}

fn vault_page(body: &str, status: StatusCode, sess: Option<&Session>) -> Response {
    super::doc("board", body, status, sess, "")
}

/// JS `parseInt(value, 10)`, for `?page=` and `?quote=`.
fn parse_int(value: Option<&String>) -> i64 {
    let s = value.map_or("", String::as_str).trim_start();
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return 0;
    }
    sign * digits.parse::<i64>().unwrap_or(i64::MAX)
}

/// JS string length: UTF-16 code units.
fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS `s.slice(0, n)`, lossily for a split surrogate pair (as the response encoder would be).
fn js_truncate(s: &str, n: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    if units.len() <= n {
        s.to_string()
    } else {
        String::from_utf16_lossy(&units[..n])
    }
}

// ── timestamps ──────────────────────────────────────────────────────────────────────────

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The reference's `new Date(t*1000).toISOString().slice(0,16).replace('T',' ')`.
fn fmt_ts_plain(t: i64) -> String {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm) = (secs / 3600, (secs % 3600) / 60);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
}

/// The reference's `fmtTs`: the same minute plus ` UTC`.
fn fmt_ts(t: i64) -> String {
    format!("{} UTC", fmt_ts_plain(t))
}

// ── renderPost ──────────────────────────────────────────────────────────────────────────

static CODE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[code\]([\s\S]*?)\[/code\]").expect("static"));
static URL_EQ_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\[url=(https?://[^\s\]"<>]+)\]([\s\S]*?)\[/url\]"#).expect("static")
});
static URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\[url\](https?://[^\s\]"<>]+)\[/url\]"#).expect("static"));
static ANCHOR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<a [^>]*>.*?</a>").expect("static"));
static BARE_URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(^|[\s(>])(https?://[^\s<\[\]]+)").expect("static"));
static CODE_SENTINEL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x00(\d+)\x00").expect("static"));

fn normalize_newlines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// The reference's `[quote…]` pass: one match at a time, at most six rounds. Rust regex has no
/// negative lookahead, so a candidate whose inner text contains `[quote` is skipped.
fn replace_first_quote(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find("[quote") {
        let start = from + rel;
        let after = start + "[quote".len();
        let (who, open_end) = if lower.as_bytes().get(after) == Some(&b'=') {
            let who_start = after + 1;
            let mut end = who_start;
            let mut ok = false;
            while end < lower.len() && end - who_start < 40 {
                match lower.as_bytes()[end] {
                    b']' => {
                        ok = true;
                        break;
                    }
                    b'\n' => break,
                    _ => end += 1,
                }
            }
            if !ok || end == who_start {
                from = start + 1;
                continue;
            }
            (&s[who_start..end], end + 1)
        } else if lower.as_bytes().get(after) == Some(&b']') {
            ("", after + 1)
        } else {
            from = start + 1;
            continue;
        };
        let inner_start = open_end;
        let rest = &lower[inner_start..];
        let Some(close_rel) = rest.find("[/quote]") else {
            from = start + 1;
            continue;
        };
        let inner_end = inner_start + close_rel;
        if lower[inner_start..inner_end].contains("[quote") {
            from = start + 1;
            continue;
        }
        let inner = &s[inner_start..inner_end];
        let inner = inner.trim_start_matches('\n').trim_end_matches('\n');
        let prefix = if who.is_empty() {
            String::new()
        } else {
            format!("<strong>{who} wrote:</strong><br>")
        };
        let end = inner_end + "[/quote]".len();
        return Some(format!(
            "{}<blockquote class=\"bb-quote\">{prefix}{inner}</blockquote>{}",
            &s[..start],
            &s[end..]
        ));
    }
    None
}

fn trim_url_tail(u: &str) -> &str {
    let mut end = u.len();
    loop {
        let rest = &u[..end];
        if let Some(r) = rest
            .strip_suffix("&quot;")
            .or_else(|| rest.strip_suffix("&#39;"))
        {
            end -= rest.len() - r.len();
            continue;
        }
        match rest.chars().next_back() {
            Some(c) if ".,;:!?)".contains(c) => end -= c.len_utf8(),
            _ => break,
        }
    }
    &u[..end]
}

/// The reference's bare-URL pass, applied only outside anchors we already produced.
fn link_bare_urls(seg: &str) -> String {
    BARE_URL_RE
        .replace_all(seg, |caps: &regex::Captures| {
            let pre = &caps[1];
            let u = &caps[2];
            let t = trim_url_tail(u);
            format!(
                "{pre}<a href=\"{t}\" rel=\"nofollow noopener noreferrer\">{t}</a>{}",
                &u[t.len()..]
            )
        })
        .into_owned()
}

fn render_post(raw: &str) -> String {
    let mut s = normalize_newlines(&esc(raw));
    let mut codes: Vec<String> = Vec::new();
    s = CODE_RE
        .replace_all(&s, |caps: &regex::Captures| {
            let code = caps[1].strip_prefix('\n').unwrap_or(&caps[1]);
            codes.push(code.to_string());
            format!("\u{0}{}\u{0}", codes.len() - 1)
        })
        .into_owned();
    s = URL_EQ_RE
        .replace_all(
            &s,
            "<a href=\"$1\" rel=\"nofollow noopener noreferrer\">$2</a>",
        )
        .into_owned();
    s = URL_RE
        .replace_all(
            &s,
            "<a href=\"$1\" rel=\"nofollow noopener noreferrer\">$1</a>",
        )
        .into_owned();
    for (tag, el) in [("b", "strong"), ("i", "em"), ("u", "u"), ("s", "s")] {
        let re = Regex::new(&format!(
            r"(?is)\[{0}\]([\s\S]*?)\[/{0}\]",
            regex::escape(tag)
        ))
        .expect("static");
        s = re.replace_all(&s, format!("<{el}>$1</{el}>")).into_owned();
    }
    for _ in 0..6 {
        let Some(next) = replace_first_quote(&s) else {
            break;
        };
        s = next;
    }
    // Split around generated anchors; only the gaps get bare-URL linking.
    let mut linked = String::with_capacity(s.len());
    let mut last = 0;
    for m in ANCHOR_RE.find_iter(&s) {
        linked.push_str(&link_bare_urls(&s[last..m.start()]));
        linked.push_str(m.as_str());
        last = m.end();
    }
    linked.push_str(&link_bare_urls(&s[last..]));
    s = linked;
    s = s.replace('\n', "<br>");
    CODE_SENTINEL_RE
        .replace_all(&s, |caps: &regex::Captures| {
            let n: usize = caps[1].parse().unwrap_or(usize::MAX);
            match codes.get(n) {
                Some(code) => format!("<pre class=\"bb-code\">{code}</pre>"),
                None => String::new(),
            }
        })
        .into_owned()
}

// ── paging ──────────────────────────────────────────────────────────────────────────────

struct Paging {
    page: i64,
    pages: i64,
    offset: i64,
}

fn forum_paging(uri: &Uri, total: i64, per: i64) -> Paging {
    let pages = (total + per - 1).max(1).div_euclid(per).max(1);
    let raw = parse_int(query_map(uri).get("page"));
    let page = raw.clamp(1, pages);
    Paging {
        page,
        pages,
        offset: (page - 1) * per,
    }
}

fn forum_pager(base: &str, page: i64, pages: i64) -> String {
    if pages < 2 {
        return String::new();
    }
    let link = |n: i64| {
        format!(
            "{base}{}page={n}",
            if base.contains('?') { "&amp;" } else { "?" }
        )
    };
    format!(
        "<nav class=\"pager\" aria-label=\"pages\"><span>{}</span><span>page {page} of {pages}</span><span>{}</span></nav>",
        if page > 1 {
            format!("<a href=\"{}\">← newer</a>", link(page - 1))
        } else {
            String::new()
        },
        if page < pages {
            format!("<a href=\"{}\">older →</a>", link(page + 1))
        } else {
            String::new()
        }
    )
}

// ── row types ───────────────────────────────────────────────────────────────────────────

#[derive(FromRow)]
struct IndexRow {
    id: i64,
    category: String,
    title: String,
    descr: String,
    read_role: String,
    threads: i64,
    posts: i64,
    last_id: Option<i64>,
    last_title: Option<String>,
    last_by: Option<String>,
    last_at: Option<i64>,
}

#[derive(FromRow)]
struct ForumRow {
    id: i64,
    title: String,
    descr: String,
    read_role: String,
    post_role: String,
}

#[derive(FromRow)]
struct ThreadRow {
    id: i64,
    forum_id: i64,
    title: String,
    author_handle: String,
    created_at: i64,
    last_post_at: i64,
    last_post_handle: String,
    reply_count: i64,
    pinned: i64,
    locked: i64,
}

#[derive(FromRow)]
struct PostRow {
    id: i64,
    author_id: Option<i64>,
    author_handle: String,
    body: String,
    created_at: i64,
    edited_at: Option<i64>,
    deleted_at: Option<i64>,
    author_role: Option<String>,
}

#[derive(FromRow)]
struct ThreadBrief {
    id: i64,
    title: String,
    forum_id: i64,
}

#[derive(FromRow)]
struct PostOwner {
    id: i64,
    thread_id: i64,
    author_id: Option<i64>,
    author_handle: String,
    body: String,
    forum_id: i64,
}

#[derive(FromRow)]
struct QuoteRow {
    author_handle: String,
    body: String,
}

#[derive(Serialize, FromRow)]
struct BoardItem {
    id: i64,
    author_handle: String,
    created_at: i64,
}

#[derive(FromRow)]
struct KeyRow {
    pgp_pubkey: Option<String>,
    data_pubkey: Option<String>,
}

#[derive(FromRow)]
struct BodyCt {
    body_ct: String,
}

async fn forum_row(db: &SqlitePool, id: i64) -> sqlx::Result<Option<ForumRow>> {
    sqlx::query_as("SELECT id, title, descr, read_role, post_role FROM forum_forums WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

async fn board_list(db: &SqlitePool, limit: i64) -> sqlx::Result<Vec<BoardItem>> {
    sqlx::query_as("SELECT id, author_handle, created_at FROM board_posts ORDER BY id DESC LIMIT ?")
        .bind(limit)
        .fetch_all(db)
        .await
}

enum Posted {
    Ok,
    Error(String),
}

async fn all_crew_certs(db: &SqlitePool, now: i64) -> sqlx::Result<Vec<Cert>> {
    let rows: Vec<KeyRow> = sqlx::query_as(
        "SELECT pgp_pubkey, data_pubkey FROM users
          WHERE role IN ('crew','admin') AND pgp_pubkey IS NOT NULL AND disabled = 0",
    )
    .fetch_all(db)
    .await?;
    let mut out = Vec::new();
    for row in rows {
        for armored in [row.pgp_pubkey, row.data_pubkey].into_iter().flatten() {
            if let Ok(cert) = Cert::from_armored(&armored)
                && cert.encryption_key_id(now).is_ok()
            {
                out.push(cert);
            }
        }
    }
    Ok(out)
}

async fn board_post(
    db: &SqlitePool,
    l: &crate::limits::BoardLimits,
    sess: &Session,
    text: &str,
) -> Result<Posted, AppError> {
    if text.is_empty() || js_len(text) > l.max_post_chars {
        return Ok(Posted::Error(message_required(l)));
    }
    let ct = if text.contains("-----BEGIN PGP MESSAGE-----") {
        text.to_string()
    } else {
        let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
        let certs = all_crew_certs(db, now).await?;
        if certs.is_empty() {
            return Ok(Posted::Error("no crew keys on file to encrypt to".into()));
        }
        let refs: Vec<&Cert> = certs.iter().collect();
        let bytes = n3xu5_pgp::encrypt(&refs, Payload::Text(text), Format::Armored, now)
            .map_err(|e| AppError::Internal(format!("board encrypt: {e}")))?;
        String::from_utf8(bytes).map_err(|e| AppError::Internal(format!("board armor: {e}")))?
    };
    sqlx::query("INSERT INTO board_posts (author_id, author_handle, body_ct) VALUES (?, ?, ?)")
        .bind(sess.user_id.0)
        .bind(&sess.handle)
        .bind(ct)
        .execute(db)
        .await?;
    Ok(Posted::Ok)
}

// ── forumWeb ────────────────────────────────────────────────────────────────────────────

async fn forum(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let path = uri.path();
    if path == "/board/dl" {
        return vault_dl(&state, &app, &uri, &headers).await;
    }
    if path == "/board/crew" {
        return vault_crew(&state, &app, &uri, method, &headers, &body).await;
    }

    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/board"));
    };
    let is_post = method == Method::POST;
    let is_admin = sess.role == Role::Admin;
    let q = query_map(&uri);
    let note = match q.get("msg") {
        Some(msg) => format!("<p class=\"ok\" role=\"status\">{}</p>", esc(msg)),
        None => String::new(),
    };
    if is_post && !origin_ok(&headers) {
        return Ok(fail(&sess, "bad origin", "/board", StatusCode::FORBIDDEN));
    }
    if is_post && !is_form(&headers) {
        // The reference calls `req.formData()` on every POST and the Workers runtime throws
        // when there's no form Content-Type, which the top-level catch turns into a 500.
        return Err(AppError::Internal(
            "board form POST without a form content type".into(),
        ));
    }
    let f: BTreeMap<String, String> = if is_post {
        parse_pairs(&body)
    } else {
        BTreeMap::new()
    };
    let field = |k: &str| f.get(k).map_or("", String::as_str);
    let db = state.db().await;

    if path == "/board" || path == "/board/" {
        let rows: Vec<IndexRow> = sqlx::query_as(
            "SELECT f.*,
               (SELECT COUNT(*) FROM forum_threads t WHERE t.forum_id = f.id AND t.deleted_at IS NULL) AS threads,
               (SELECT COUNT(*) FROM forum_posts po JOIN forum_threads t ON t.id = po.thread_id WHERE t.forum_id = f.id AND t.deleted_at IS NULL AND po.deleted_at IS NULL) AS posts,
               (SELECT t.id FROM forum_threads t WHERE t.forum_id = f.id AND t.deleted_at IS NULL ORDER BY t.last_post_at DESC LIMIT 1) AS last_id,
               (SELECT t.title FROM forum_threads t WHERE t.forum_id = f.id AND t.deleted_at IS NULL ORDER BY t.last_post_at DESC LIMIT 1) AS last_title,
               (SELECT t.last_post_handle FROM forum_threads t WHERE t.forum_id = f.id AND t.deleted_at IS NULL ORDER BY t.last_post_at DESC LIMIT 1) AS last_by,
               (SELECT t.last_post_at FROM forum_threads t WHERE t.forum_id = f.id AND t.deleted_at IS NULL ORDER BY t.last_post_at DESC LIMIT 1) AS last_at
             FROM forum_forums f ORDER BY f.category, f.sort, f.id",
        )
        .fetch_all(&db)
        .await?;
        let rank = role_rank(sess.role.as_str());
        let visible: Vec<&IndexRow> = rows
            .iter()
            .filter(|r| rank >= role_rank(&r.read_role))
            .collect();
        let mut cats: Vec<&str> = Vec::new();
        for r in &visible {
            if !cats.contains(&r.category.as_str()) {
                cats.push(&r.category);
            }
        }
        let mut body = String::new();
        for c in cats {
            body.push_str(&format!(
                "<h2>{}</h2>\n<table class=\"stack\"><tr><th scope=\"col\">forum</th><th scope=\"col\">threads</th><th scope=\"col\">posts</th><th scope=\"col\">last post</th></tr>",
                esc(c)
            ));
            for r in visible.iter().filter(|r| r.category == c) {
                let last = match r.last_id {
                    Some(id) => {
                        let raw_title = r.last_title.as_deref().unwrap_or("");
                        let shown = if js_len(raw_title) > 36 {
                            format!("{}…", js_truncate(raw_title, 35))
                        } else {
                            raw_title.to_string()
                        };
                        format!(
                            "<a href=\"/board/t/{id}\">{}</a><div class=\"hint\">{} · {}</div>",
                            esc(&shown),
                            esc(r.last_by.as_deref().unwrap_or("")),
                            fmt_ts(r.last_at.unwrap_or(0))
                        )
                    }
                    None => "<span class=\"hint\">—</span>".to_string(),
                };
                body.push_str(&format!(
                    "<tr><td><a href=\"/board/f/{}\"><strong>{}</strong></a>{}</td><td>{}</td><td>{}</td><td>{last}</td></tr>",
                    r.id,
                    esc(&r.title),
                    if r.descr.is_empty() {
                        String::new()
                    } else {
                        format!("<div class=\"hint\">{}</div>", esc(&r.descr))
                    },
                    r.threads,
                    r.posts
                ));
            }
            body.push_str("</table>");
        }
        let crew_link = if sess.role.is_crew() {
            "<a href=\"/board/crew\">Encrypted crew board (PGP) →</a>"
        } else {
            ""
        };
        let admin = if is_admin { ADMIN_FORM } else { "" };
        let forums = if body.is_empty() {
            "<p class=\"hint\">no forums yet.</p>".to_string()
        } else {
            body
        };
        let page = format!(
            "<h1>board — {}</h1>{note}\n<p class=\"hint\">Open discussion — posts here are <strong>not encrypted</strong>; the operator can read them. {crew_link}</p>\n{forums}{admin}",
            esc(&sess.handle)
        );
        return Ok(board_page(&sess, &page, StatusCode::OK));
    }

    if is_post && path == "/board/forum" {
        if !is_admin {
            return Ok(fail(&sess, "admins only", "/board", StatusCode::FORBIDDEN));
        }
        let (category, title) = (field("category"), field("title"));
        if category.is_empty() || title.is_empty() {
            return Ok(fail(
                &sess,
                "category and title required",
                "/board",
                StatusCode::BAD_REQUEST,
            ));
        }
        let role = |v: &str| match v {
            "user" | "crew" | "admin" => v.to_string(),
            _ => "user".to_string(),
        };
        sqlx::query(
            "INSERT INTO forum_forums (category, title, descr, sort, read_role, post_role) VALUES (?, ?, ?, 0, ?, ?)",
        )
        .bind(js_truncate(category, 40))
        .bind(js_truncate(title, 60))
        .bind(js_truncate(field("descr"), 160))
        .bind(role(field("read_role")))
        .bind(role(field("post_role")))
        .execute(&db)
        .await?;
        return Ok(super::redirect(&format!(
            "/board?msg={}",
            super::encode_uri_component("forum created")
        )));
    }

    if let Some(id) = path_param(path, "/board/f/") {
        return forum_view(&state, &sess, &uri, is_post, id, &f, &note).await;
    }
    if let Some(id) = path_param(path, "/board/t/") {
        return thread_root(&state, &sess, &uri, is_post, id, &f, &note).await;
    }
    if let Some(rest) = path.strip_prefix("/board/t/")
        && let Some(id) = rest.strip_suffix("/mod").and_then(parse_id)
        && is_post
    {
        if !is_admin {
            return Ok(fail(&sess, "admins only", "/board", StatusCode::FORBIDDEN));
        }
        let action = field("action");
        let (col, value) = match action {
            "pin" => ("pinned", 1),
            "unpin" => ("pinned", 0),
            "lock" => ("locked", 1),
            "unlock" => ("locked", 0),
            _ => {
                return Ok(fail(
                    &sess,
                    "unknown action",
                    &format!("/board/t/{id}"),
                    StatusCode::BAD_REQUEST,
                ));
            }
        };
        if col == "pinned" {
            sqlx::query("UPDATE forum_threads SET pinned = ? WHERE id = ?")
                .bind(value)
                .bind(id)
                .execute(&db)
                .await?;
        } else {
            sqlx::query("UPDATE forum_threads SET locked = ? WHERE id = ?")
                .bind(value)
                .bind(id)
                .execute(&db)
                .await?;
        }
        let word = match action {
            "pin" => "pinned",
            "unpin" => "unpinned",
            "lock" => "locked",
            _ => "unlocked",
        };
        return Ok(super::redirect(&format!(
            "/board/t/{id}?msg={}",
            super::encode_uri_component(&format!("thread {word}"))
        )));
    }
    if let Some(id) = path
        .strip_prefix("/board/t/")
        .and_then(|r| r.strip_suffix("/delete"))
        .and_then(parse_id)
    {
        if !is_admin {
            return Ok(fail(&sess, "admins only", "/board", StatusCode::FORBIDDEN));
        }
        let th: Option<ThreadBrief> = sqlx::query_as(
            "SELECT id, title, forum_id FROM forum_threads WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(&db)
        .await?;
        let Some(th) = th else {
            return Ok(fail(
                &sess,
                "no such thread",
                "/board",
                StatusCode::NOT_FOUND,
            ));
        };
        if is_post {
            sqlx::query("UPDATE forum_threads SET deleted_at = unixepoch() WHERE id = ?")
                .bind(th.id)
                .execute(&db)
                .await?;
            return Ok(super::redirect(&format!(
                "/board/f/{}?msg={}",
                th.forum_id,
                super::encode_uri_component("thread deleted")
            )));
        }
        let page = format!(
            "<h1>delete thread?</h1><p>“{}” and all its replies will disappear from the forum (soft delete — an admin can restore it from the database).</p>\n<form method=\"post\" action=\"/board/t/{}/delete\"><input type=\"submit\" value=\"delete thread\"></form><p class=\"hint\"><a href=\"/board/t/{}\">cancel</a></p>",
            esc(&th.title),
            th.id,
            th.id
        );
        return Ok(board_page(&sess, &page, StatusCode::OK));
    }
    if let Some(rest) = path.strip_prefix("/board/p/")
        && let Some((id, action)) = rest.split_once('/')
        && let Some(id) = parse_id(id)
        && (action == "edit" || action == "delete")
    {
        return post_action(
            &db,
            &state.0.config.limits.board,
            &sess,
            is_post,
            id,
            action,
            &f,
        )
        .await;
    }

    Ok(fail(&sess, "no such page", "/board", StatusCode::NOT_FOUND))
}

fn parse_id(s: &str) -> Option<i64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn path_param(path: &str, prefix: &str) -> Option<i64> {
    path.strip_prefix(prefix).and_then(parse_id)
}

async fn forum_view(
    state: &AppState,
    sess: &Session,
    uri: &Uri,
    is_post: bool,
    id: i64,
    f: &BTreeMap<String, String>,
    note: &str,
) -> Result<Response, AppError> {
    let db = &state.db().await;
    let Some(forum) = forum_row(db, id).await? else {
        return Ok(fail(sess, "no such forum", "/board", StatusCode::NOT_FOUND));
    };
    let rank = role_rank(sess.role.as_str());
    if rank < role_rank(&forum.read_role) {
        return Ok(fail(sess, "no such forum", "/board", StatusCode::NOT_FOUND));
    }
    let can_post = rank >= role_rank(&forum.post_role);
    if is_post {
        if !can_post {
            return Ok(fail(
                sess,
                "you cannot post in this forum",
                &format!("/board/f/{}", forum.id),
                StatusCode::FORBIDDEN,
            ));
        }
        let title = f.get("title").map_or("", String::as_str).trim();
        let text = f.get("body").map_or("", String::as_str).trim();
        let l = &state.0.config.limits.board;
        if title.is_empty() || js_len(title) > l.max_title_chars {
            return Ok(fail(
                sess,
                &format!(
                    "title required (max {} characters)",
                    crate::util::thousands(l.max_title_chars)
                ),
                &format!("/board/f/{}", forum.id),
                StatusCode::BAD_REQUEST,
            ));
        }
        if text.is_empty() || js_len(text) > state.0.config.limits.board.max_post_chars {
            return Ok(fail(
                sess,
                &message_required(&state.0.config.limits.board),
                &format!("/board/f/{}", forum.id),
                StatusCode::BAD_REQUEST,
            ));
        }
        if throttled(db, sess.user_id.0).await? {
            return Ok(fail(
                sess,
                "slow down — wait a few seconds between posts",
                &format!("/board/f/{}", forum.id),
                StatusCode::TOO_MANY_REQUESTS,
            ));
        }
        if posts_today(db, sess.user_id.0).await? >= state.0.config.limits.board.posts_per_day {
            return Ok(fail(
                sess,
                &posts_per_day_msg(&state.0.config.limits.board),
                &format!("/board/f/{}", forum.id),
                StatusCode::TOO_MANY_REQUESTS,
            ));
        }
        if let Some(full) = crate::disk::refuse(state, text.len() as u64) {
            return Ok(full);
        }
        let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
        let tid: i64 = sqlx::query_scalar(
            "INSERT INTO forum_threads (forum_id, title, author_id, author_handle, created_at, last_post_at, last_post_handle) VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(forum.id)
        .bind(title)
        .bind(sess.user_id.0)
        .bind(&sess.handle)
        .bind(now)
        .bind(now)
        .bind(&sess.handle)
        .fetch_one(db)
        .await?;
        sqlx::query(
            "INSERT INTO forum_posts (thread_id, author_id, author_handle, body, created_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(tid)
        .bind(sess.user_id.0)
        .bind(&sess.handle)
        .bind(text)
        .bind(now)
        .execute(db)
        .await?;
        return Ok(super::redirect(&format!("/board/t/{tid}")));
    }
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM forum_threads WHERE forum_id = ? AND deleted_at IS NULL",
    )
    .bind(forum.id)
    .fetch_one(db)
    .await?;
    let pg = forum_paging(uri, total, THREADS_PER_PAGE);
    let threads: Vec<ThreadRow> = sqlx::query_as(
        "SELECT id, forum_id, title, author_handle, created_at, last_post_at, last_post_handle, reply_count, pinned, locked FROM forum_threads WHERE forum_id = ? AND deleted_at IS NULL ORDER BY pinned DESC, last_post_at DESC LIMIT ? OFFSET ?",
    )
    .bind(forum.id)
    .bind(THREADS_PER_PAGE)
    .bind(pg.offset)
    .fetch_all(db)
    .await?;
    let list = threads
        .iter()
        .map(|t| {
            format!(
                "<tr><td>{}{}<a href=\"/board/t/{}\"><strong>{}</strong></a><div class=\"hint\">by {} · {}</div></td><td>{}</td><td>{}<div class=\"hint\">{}</div></td></tr>",
                if t.pinned != 0 { "📌 " } else { "" },
                if t.locked != 0 { "🔒 " } else { "" },
                t.id,
                esc(&t.title),
                esc(&t.author_handle),
                fmt_ts(t.created_at),
                t.reply_count,
                esc(&t.last_post_handle),
                fmt_ts(t.last_post_at)
            )
        })
        .collect::<String>();
    let content = if total > 0 {
        format!(
            "<table class=\"stack\"><tr><th scope=\"col\">thread</th><th scope=\"col\">replies</th><th scope=\"col\">last post</th></tr>{list}</table>{}",
            forum_pager(&format!("/board/f/{}", forum.id), pg.page, pg.pages)
        )
    } else {
        "<p class=\"hint\">no threads yet.</p>".to_string()
    };
    let form = if can_post {
        format!(
            "<h2>new thread</h2><form method=\"post\" action=\"/board/f/{}\">\n<label for=\"nt-title\">title</label><input id=\"nt-title\" name=\"title\" required maxlength=\"120\">\n<label for=\"nt-body\">message</label><textarea id=\"nt-body\" name=\"body\" class=\"compose\" required></textarea>\n<p class=\"hint\">Formatting: [b]bold[/b] [i]italic[/i] [u]underline[/u] [code]code[/code] [quote]quote[/quote] [url=https://…]link[/url]</p>\n<input type=\"submit\" value=\"post thread →\"></form>",
            forum.id
        )
    } else {
        "<p class=\"hint\">you can read this forum but not post in it.</p>".to_string()
    };
    let page = format!(
        "<h1>{}</h1><p class=\"hint\"><a href=\"/board\">← all forums</a>{}</p>{note}\n{content}\n{form}",
        esc(&forum.title),
        if forum.descr.is_empty() {
            String::new()
        } else {
            format!(" · {}", esc(&forum.descr))
        }
    );
    Ok(board_page(sess, &page, StatusCode::OK))
}

async fn thread_root(
    state: &AppState,
    sess: &Session,
    uri: &Uri,
    is_post: bool,
    id: i64,
    f: &BTreeMap<String, String>,
    note: &str,
) -> Result<Response, AppError> {
    let db = &state.db().await;
    let th: Option<ThreadRow> = sqlx::query_as(
        "SELECT id, forum_id, title, author_handle, created_at, last_post_at, last_post_handle, reply_count, pinned, locked FROM forum_threads WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(th) = th else {
        return Ok(fail(
            sess,
            "no such thread",
            "/board",
            StatusCode::NOT_FOUND,
        ));
    };
    let Some(forum) = forum_row(db, th.forum_id).await? else {
        return Ok(fail(
            sess,
            "no such thread",
            "/board",
            StatusCode::NOT_FOUND,
        ));
    };
    let rank = role_rank(sess.role.as_str());
    if rank < role_rank(&forum.read_role) {
        return Ok(fail(
            sess,
            "no such thread",
            "/board",
            StatusCode::NOT_FOUND,
        ));
    }
    let is_admin = sess.role == Role::Admin;
    let can_post = rank >= role_rank(&forum.post_role) && (th.locked == 0 || is_admin);
    if is_post {
        if !can_post {
            let msg = if th.locked != 0 {
                "this thread is locked"
            } else {
                "you cannot post in this forum"
            };
            return Ok(fail(
                sess,
                msg,
                &format!("/board/t/{}", th.id),
                StatusCode::FORBIDDEN,
            ));
        }
        let text = f.get("body").map_or("", String::as_str).trim();
        if text.is_empty() || js_len(text) > state.0.config.limits.board.max_post_chars {
            return Ok(fail(
                sess,
                &message_required(&state.0.config.limits.board),
                &format!("/board/t/{}", th.id),
                StatusCode::BAD_REQUEST,
            ));
        }
        if throttled(db, sess.user_id.0).await? {
            return Ok(fail(
                sess,
                "slow down — wait a few seconds between posts",
                &format!("/board/t/{}", th.id),
                StatusCode::TOO_MANY_REQUESTS,
            ));
        }
        if posts_today(db, sess.user_id.0).await? >= state.0.config.limits.board.posts_per_day {
            return Ok(fail(
                sess,
                &posts_per_day_msg(&state.0.config.limits.board),
                &format!("/board/t/{}", th.id),
                StatusCode::TOO_MANY_REQUESTS,
            ));
        }
        if let Some(full) = crate::disk::refuse(state, text.len() as u64) {
            return Ok(full);
        }
        let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
        let pid: i64 = sqlx::query_scalar(
            "INSERT INTO forum_posts (thread_id, author_id, author_handle, body, created_at) VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(th.id)
        .bind(sess.user_id.0)
        .bind(&sess.handle)
        .bind(text)
        .bind(now)
        .fetch_one(db)
        .await?;
        sqlx::query(
            "UPDATE forum_threads SET reply_count = reply_count + 1, last_post_at = ?, last_post_handle = ? WHERE id = ?",
        )
        .bind(now)
        .bind(&sess.handle)
        .bind(th.id)
        .execute(db)
        .await?;
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM forum_posts WHERE thread_id = ?")
            .bind(th.id)
            .fetch_one(db)
            .await?;
        let last = ((total + POSTS_PER_PAGE - 1).max(1) / POSTS_PER_PAGE).max(1);
        return Ok(super::redirect(&format!(
            "/board/t/{}?page={last}#p{pid}",
            th.id
        )));
    }
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM forum_posts WHERE thread_id = ?")
        .bind(th.id)
        .fetch_one(db)
        .await?;
    let pg = forum_paging(uri, total, POSTS_PER_PAGE);
    let posts: Vec<PostRow> = sqlx::query_as(
        "SELECT po.id, po.author_id, po.author_handle, po.body, po.created_at, po.edited_at, po.deleted_at, u.role AS author_role
           FROM forum_posts po LEFT JOIN users u ON u.id = po.author_id
          WHERE po.thread_id = ? ORDER BY po.id LIMIT ? OFFSET ?",
    )
    .bind(th.id)
    .bind(POSTS_PER_PAGE)
    .bind(pg.offset)
    .fetch_all(db)
    .await?;
    let q = parse_int(query_map(uri).get("quote"));
    let mut prefill = String::new();
    if q != 0
        && let Some(qp) = sqlx::query_as::<_, QuoteRow>(
            "SELECT author_handle, body FROM forum_posts WHERE id = ? AND thread_id = ? AND deleted_at IS NULL",
        )
        .bind(q)
        .bind(th.id)
        .fetch_optional(db)
        .await?
    {
        let who: String = qp
            .author_handle
            .chars()
            .filter(|c| *c != ']' && *c != '\n')
            .collect();
        prefill = format!("[quote={who}]{}[/quote]\n\n", qp.body);
    }
    let mut html = String::new();
    for po in &posts {
        let mine = po.author_id == Some(sess.user_id.0);
        let deleted = po.deleted_at.is_some();
        let acts = if deleted {
            String::new()
        } else {
            let quote = if can_post {
                format!(
                    "<a href=\"/board/t/{}?page={}&amp;quote={}#reply\">quote</a>",
                    th.id, pg.page, po.id
                )
            } else {
                String::new()
            };
            let edit = if mine || is_admin {
                format!(
                    " · <a href=\"/board/p/{}/edit\">edit</a> · <a href=\"/board/p/{}/delete\">delete</a>",
                    po.id, po.id
                )
            } else {
                String::new()
            };
            format!("<div class=\"acts\">{quote}{edit}</div>")
        };
        let msg = if deleted {
            "<span class=\"hint\">[post deleted]</span>".to_string()
        } else {
            render_post(&po.body)
        };
        let edited = match (po.edited_at, deleted) {
            (Some(at), false) => format!("<div class=\"hint\">edited {}</div>", fmt_ts(at)),
            _ => String::new(),
        };
        html.push_str(&format!(
            "<div class=\"post\" id=\"p{}\"><div class=\"who\"><strong>{}</strong><div class=\"hint\">{}</div><div class=\"hint\">{}</div></div><div class=\"msg\">{msg}{edited}{acts}</div></div>",
            po.id,
            esc(&po.author_handle),
            esc(po.author_role.as_deref().unwrap_or("")),
            fmt_ts(po.created_at)
        ));
    }
    let mod_form = if is_admin {
        format!(
            "<form method=\"post\" action=\"/board/t/{}/mod\" class=\"bare mail-tools\">\n<button name=\"action\" value=\"{}\">{}</button>\n<button name=\"action\" value=\"{}\">{}</button>\n<a href=\"/board/t/{}/delete\">delete thread</a></form>",
            th.id,
            if th.pinned != 0 { "unpin" } else { "pin" },
            if th.pinned != 0 { "unpin" } else { "pin" },
            if th.locked != 0 { "unlock" } else { "lock" },
            if th.locked != 0 { "unlock" } else { "lock" },
            th.id
        )
    } else {
        String::new()
    };
    let pager = forum_pager(&format!("/board/t/{}", th.id), pg.page, pg.pages);
    let reply = if can_post {
        format!(
            "<h2 id=\"reply\">reply</h2><form method=\"post\" action=\"/board/t/{}\">\n<label for=\"r-body\">message</label><textarea id=\"r-body\" name=\"body\" class=\"compose\" required>{}</textarea>\n<p class=\"hint\">[b] [i] [u] [code] [quote] [url=https://…] are supported.</p>\n<input type=\"submit\" value=\"post reply →\"></form>",
            th.id,
            esc(&prefill)
        )
    } else {
        format!(
            "<p class=\"hint\">{}</p>",
            if th.locked != 0 {
                "this thread is locked."
            } else {
                "you can read this forum but not post in it."
            }
        )
    };
    let page = format!(
        "<h1>{}{}{}</h1>\n<p class=\"hint\"><a href=\"/board\">forums</a> › <a href=\"/board/f/{}\">{}</a></p>{note}{mod_form}\n{pager}{html}{pager}\n{reply}",
        if th.pinned != 0 { "📌 " } else { "" },
        if th.locked != 0 { "🔒 " } else { "" },
        esc(&th.title),
        forum.id,
        esc(&forum.title)
    );
    Ok(board_page(sess, &page, StatusCode::OK))
}

async fn post_action(
    db: &SqlitePool,
    l: &crate::limits::BoardLimits,
    sess: &Session,
    is_post: bool,
    id: i64,
    action: &str,
    f: &BTreeMap<String, String>,
) -> Result<Response, AppError> {
    let po: Option<PostOwner> = sqlx::query_as(
        "SELECT po.id, po.thread_id, po.author_id, po.author_handle, po.body, t.forum_id
           FROM forum_posts po JOIN forum_threads t ON t.id = po.thread_id
          WHERE po.id = ? AND po.deleted_at IS NULL AND t.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(po) = po else {
        return Ok(fail(sess, "no such post", "/board", StatusCode::NOT_FOUND));
    };
    let Some(forum) = forum_row(db, po.forum_id).await? else {
        return Ok(fail(sess, "no such post", "/board", StatusCode::NOT_FOUND));
    };
    if role_rank(sess.role.as_str()) < role_rank(&forum.read_role) {
        return Ok(fail(sess, "no such post", "/board", StatusCode::NOT_FOUND));
    }
    let is_admin = sess.role == Role::Admin;
    if po.author_id != Some(sess.user_id.0) && !is_admin {
        return Ok(fail(
            sess,
            "you can only change your own posts",
            &format!("/board/t/{}", po.thread_id),
            StatusCode::FORBIDDEN,
        ));
    }
    let back = format!("/board/t/{}#p{}", po.thread_id, po.id);
    if action == "edit" {
        if is_post {
            let text = f.get("body").map_or("", String::as_str).trim();
            if text.is_empty() || js_len(text) > l.max_post_chars {
                return Ok(fail(
                    sess,
                    &message_required(l),
                    &format!("/board/p/{}/edit", po.id),
                    StatusCode::BAD_REQUEST,
                ));
            }
            sqlx::query("UPDATE forum_posts SET body = ?, edited_at = unixepoch() WHERE id = ?")
                .bind(text)
                .bind(po.id)
                .execute(db)
                .await?;
            return Ok(super::redirect(&back));
        }
        let page = format!(
            "<h1>edit post</h1><form method=\"post\" action=\"/board/p/{}/edit\"><label for=\"e-body\">message</label><textarea id=\"e-body\" name=\"body\" class=\"compose\" required>{}</textarea><input type=\"submit\" value=\"save →\"></form><p class=\"hint\"><a href=\"{back}\">cancel</a></p>",
            po.id,
            esc(&po.body)
        );
        return Ok(board_page(sess, &page, StatusCode::OK));
    }
    if is_post {
        sqlx::query("UPDATE forum_posts SET deleted_at = unixepoch() WHERE id = ?")
            .bind(po.id)
            .execute(db)
            .await?;
        let base = back.split('#').next().unwrap_or(&back);
        return Ok(super::redirect(&format!(
            "{base}?msg={}",
            super::encode_uri_component("post deleted")
        )));
    }
    let page = format!(
        "<h1>delete post?</h1><div class=\"post\"><div class=\"who\"><strong>{}</strong></div><div class=\"msg\">{}</div></div>\n<form method=\"post\" action=\"/board/p/{}/delete\"><input type=\"submit\" value=\"delete post\"></form><p class=\"hint\"><a href=\"{back}\">cancel</a></p>",
        esc(&po.author_handle),
        render_post(&po.body),
        po.id
    );
    Ok(board_page(sess, &page, StatusCode::OK))
}

/// This member's posts in the last day, in groups and the forum (D-48). A new thread counts once:
/// its opening post is a `forum_posts` row.
pub(crate) async fn posts_today(db: &SqlitePool, user_id: i64) -> sqlx::Result<i64> {
    let since = i64::try_from(now_secs()).unwrap_or(i64::MAX) - 86_400;
    sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM group_posts WHERE author_id = ?1 AND created_at > ?2)
              + (SELECT COUNT(*) FROM forum_posts WHERE author_id = ?1 AND created_at > ?2)",
    )
    .bind(user_id)
    .bind(since)
    .fetch_one(db)
    .await
}

async fn throttled(db: &SqlitePool, user_id: i64) -> sqlx::Result<bool> {
    let last: Option<i64> =
        sqlx::query_scalar("SELECT MAX(created_at) FROM forum_posts WHERE author_id = ?")
            .bind(user_id)
            .fetch_one(db)
            .await?;
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    Ok(last.is_some_and(|t| now - t < 4))
}

// ── boardVault ──────────────────────────────────────────────────────────────────────────

async fn vault_dl(
    state: &AppState,
    app: &App,
    uri: &Uri,
    _headers: &HeaderMap,
) -> Result<Response, AppError> {
    let Some(sess) = &app.session else {
        return Ok(super::sign_in(&app.site, "/board"));
    };
    if !sess.role.is_crew() {
        return Ok(vault_page(
            "<h1>board</h1><p class=\"err\">crew only</p>",
            StatusCode::FORBIDDEN,
            None,
        ));
    }
    let id = query_map(uri).get("id").cloned().unwrap_or_default();
    let row: Option<BodyCt> = sqlx::query_as("SELECT body_ct FROM board_posts WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db().await)
        .await?;
    let Some(row) = row else {
        return Ok(vault_page(
            "<h1>board</h1><p class=\"err\">not found</p>",
            StatusCode::NOT_FOUND,
            None,
        ));
    };
    let disposition = format!("attachment; filename=board-{}.asc", esc(&id));
    Ok((
        StatusCode::OK,
        [
            (
                axum::http::header::CONTENT_TYPE,
                axum::http::HeaderValue::from_static("application/octet-stream"),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                axum::http::HeaderValue::from_str(&disposition)
                    .map_err(|_| AppError::Internal("bad disposition".into()))?,
            ),
        ],
        row.body_ct,
    )
        .into_response())
}

async fn vault_crew(
    state: &AppState,
    app: &App,
    uri: &Uri,
    method: Method,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = &app.session else {
        return Ok(super::sign_in(&app.site, "/board"));
    };
    if !sess.role.is_crew() {
        return Ok(vault_page(
            "<h1>board</h1><p class=\"err\">crew only.</p> <a href=\"/board/logout\">logout</a>",
            StatusCode::FORBIDDEN,
            None,
        ));
    }
    let db = state.db().await;
    if method == Method::POST && uri.path() == "/board/crew" {
        if !origin_ok(headers) {
            return Ok(vault_page(
                "<p class=\"err\">bad origin</p>",
                StatusCode::FORBIDDEN,
                None,
            ));
        }
        if !is_form(headers) {
            return Err(AppError::Internal(
                "board form POST without a form content type".into(),
            ));
        }
        let f = parse_pairs(body);
        let text = f.get("body").map_or("", String::as_str);
        match board_post(&db, &state.0.config.limits.board, sess, text).await? {
            Posted::Error(error) => {
                return Ok(vault_page(
                    &format!(
                        "<h1>board</h1><p class=\"err\">{}</p><p><a href=\"/board/crew\">← back</a></p>",
                        esc(&error)
                    ),
                    StatusCode::OK,
                    None,
                ));
            }
            Posted::Ok => return Ok(super::redirect("/board/crew")),
        }
    }
    let posts = board_list(&db, 100).await?;
    let list = posts
        .iter()
        .map(|p| {
            format!(
                "<tr><td>{}</td><td><strong>{}</strong></td><td><a href=\"/board/dl?id={}\">read .asc →</a></td></tr>",
                fmt_ts_plain(p.created_at),
                esc(&p.author_handle),
                p.id
            )
        })
        .collect::<String>();
    let table = if posts.is_empty() {
        "<p style=\"color:var(--dim)\">no posts yet.</p>".to_string()
    } else {
        format!("<table><tr><th>time</th><th>author</th><th></th></tr>{list}</table>")
    };
    let page = format!(
        "<h1>encrypted crew board — {}</h1>\n<p class=\"hint\"><a href=\"/board\">← forum</a> · Encrypted to every crew key; download a post and <code>gpg -d board-&lt;id&gt;.asc</code> to read.</p>\n<form method=\"post\" action=\"/board/crew\"><label>new post</label><textarea aria-label=\"new post\" name=\"body\" required placeholder=\"plaintext (server encrypts to all crew), or paste a PGP block you encrypted yourself\"></textarea><input type=\"submit\" value=\"post →\"></form>\n{table}",
        esc(&sess.handle)
    );
    Ok(super::doc(
        "crew board",
        &page,
        StatusCode::OK,
        Some(sess),
        "",
    ))
}

// ── JSON API ────────────────────────────────────────────────────────────────────────────

fn api_forbidden() -> Response {
    AppError::new(StatusCode::FORBIDDEN, "crew only").into_response()
}

async fn api_list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(api_forbidden());
    };
    if !sess.role.is_crew() {
        return Ok(api_forbidden());
    }
    let items = board_list(&state.db().await, 100).await?;
    Ok(Json(items).into_response())
}

async fn api_post(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    // The reference checks the content type before anything else, signed in or not.
    if let Some(refused) = super::json_only(&headers) {
        return Ok(refused);
    }
    let Some(sess) = app.session else {
        return Ok(api_forbidden());
    };
    if !sess.role.is_crew() {
        return Ok(api_forbidden());
    }
    let text = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("body").and_then(|b| b.as_str()).map(str::to_string))
        .unwrap_or_default();
    match board_post(
        &state.db().await,
        &state.0.config.limits.board,
        &sess,
        &text,
    )
    .await?
    {
        Posted::Error(error) => Ok(AppError::new(StatusCode::BAD_REQUEST, error).into_response()),
        Posted::Ok => Ok(Json(serde_json::json!({ "ok": true })).into_response()),
    }
}

async fn api_obj(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(api_forbidden());
    };
    if !sess.role.is_crew() {
        return Ok(api_forbidden());
    }
    let id = query_map(&uri).get("id").cloned().unwrap_or_default();
    let row: Option<BodyCt> = sqlx::query_as("SELECT body_ct FROM board_posts WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db().await)
        .await?;
    let Some(row) = row else {
        return Ok(AppError::not_found().into_response());
    };
    Ok((
        StatusCode::OK,
        [(
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/octet-stream"),
        )],
        row.body_ct,
    )
        .into_response())
}

const ADMIN_FORM: &str = "<h2>add a forum</h2>
<form method=\"post\" action=\"/board/forum\">
<label for=\"nf-cat\">category</label><input id=\"nf-cat\" name=\"category\" required maxlength=\"40\" placeholder=\"Community\">
<label for=\"nf-title\">title</label><input id=\"nf-title\" name=\"title\" required maxlength=\"60\">
<label for=\"nf-descr\">description</label><input id=\"nf-descr\" name=\"descr\" maxlength=\"160\">
<label for=\"nf-read\">who can read</label><select id=\"nf-read\" name=\"read_role\"><option value=\"user\">any signed-in member</option><option value=\"crew\">crew</option><option value=\"admin\">admins</option></select>
<label for=\"nf-post\">who can post</label><select id=\"nf-post\" name=\"post_role\"><option value=\"user\">any signed-in member</option><option value=\"crew\">crew</option><option value=\"admin\">admins</option></select>
<input type=\"submit\" value=\"create forum →\"></form>";
