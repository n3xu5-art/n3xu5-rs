//! `/mail` and `/api/mail/*` (RS-33), byte-identical to the reference's `mailWeb` and the mail
//! JSON API. The server only ever holds ciphertext: each message is an OpenPGP message that
//! `email-gate` encrypted on arrival (in the hybrid phase it reaches n3xu5d over the signed
//! bridge, RS-41), with an encrypted `{from, subject, date}` in `enc_meta`. Reading happens in
//! the browser (`/mail.mjs`, after the shared passphrase unlock, D-27) or off-line with `gpg`.
//!
//! This module is the **reading** half: the inbox (paging, unread filter, trash, sort, bulk
//! actions with undo), the `.gpg` download, the passphrase-unlock page, and the JSON list, object
//! and mark-read routes. Sending (`/mail/compose`, `/mail/send`, `/api/mail/preview|send`) is
//! in `mail_send`.

use std::collections::BTreeSet;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use base64::Engine as _;
use n3xu5_core::words;
use n3xu5_store::{Key, Namespace};
use serde_json::Value;
use sqlx::SqlitePool;

use super::js::to_fixed;
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;
use crate::util::json;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mail", any(web))
        .route("/mail/", any(web))
        .route("/mail/{*rest}", any(web))
        .route("/api/mail/list", get(api_list))
        .route("/api/mail/obj", get(api_obj))
        .route("/api/mail/read", post(api_read))
        .route("/api/mail/attachments", get(api_attachments))
}

const PAGE: i64 = 50;
/// One posted form without attachments: a letter's text comes back this way to be sent.
pub(super) const FORM_MAX: usize = 8 * 1024 * 1024;

fn page(title: &str, body: &str, status: StatusCode, sess: Option<&Session>) -> Response {
    super::doc(title, body, status, sess, "")
}

fn get_param<'a>(q: &'a [(String, String)], k: &str) -> Option<&'a str> {
    q.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str())
}

/// A time that `datefmt.mjs` shows as the member chose; UTC without scripts. `short` is for a list.
fn time(t: i64, short: bool) -> String {
    let short = if short { " data-short" } else { "" };
    format!("<time data-unix=\"{t}\"{short}>{} UTC</time>", minute(t))
}

/// `new Date(t * 1000).toISOString().slice(0, 16).replace('T', ' ')`.
pub(crate) fn minute(t: i64) -> String {
    let p = super::jsdate::parts(t);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        p.year,
        p.month0 + 1,
        p.day,
        p.hour,
        p.minute
    )
}

/// Encoded the way `URLSearchParams#toString` does (`application/x-www-form-urlencoded`).
fn form_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

// ── shared panels (also the reference's chat page, which isn't ported) ─────────────────

fn enrolled(sess: &Session) -> bool {
    sess.data_pubkey.as_deref().is_some_and(|k| !k.is_empty())
}

// ── the router ──────────────────────────────────────────────────────────────────────────

async fn web(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, AppError> {
    let path = uri.path();
    if path == "/mail/dl" {
        return download(&state, app.session.as_ref(), &uri).await;
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/mail"));
    };
    let db = state.db().await;
    if path == "/mail/compose" {
        return super::mail_send::compose(&state, &app, sess, &uri, &method, &headers, body).await;
    }
    let body = axum::body::to_bytes(body, FORM_MAX)
        .await
        .map_err(|_| crate::incoming::Stop::TooLong)?;
    match path {
        "/mail/send" => {
            let site = app.site.domain();
            return super::mail_send::send(&state, &db, sess, site, &method, &headers, &body).await;
        }
        "/mail/act" => return act(&db, sess, &method, &headers, &body).await,
        "/mail/keys" => return Ok(keys_page(sess)),
        "/mail" | "/mail/" => {}
        _ => {
            return Ok(page(
                "webmail",
                "<h1>not found</h1><p class=\"err\">no such mail page.</p><p><a href=\"/mail\">← inbox</a></p>",
                StatusCode::NOT_FOUND,
                Some(sess),
            ));
        }
    }
    inbox(&state, &db, sess, &uri, app.site.domain()).await
}

// ── /mail/act ───────────────────────────────────────────────────────────────────────────

/// `MAIL_ACTIONS`: (SQL to set, flash wording).
fn action(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "read" => ("read = 1", "marked read"),
        "unread" => ("read = 0", "marked unread"),
        "trash" => ("deleted_at = unixepoch()", "moved to trash"),
        "restore" => ("deleted_at = NULL", "restored to inbox"),
        _ => return None,
    })
}

async fn act(
    db: &SqlitePool,
    sess: &Session,
    method: &Method,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<Response, AppError> {
    if method != Method::POST {
        return Ok(super::redirect("/mail"));
    }
    if !origin_ok(headers) {
        return Ok(page(
            "webmail",
            "<p class=\"err\">bad origin</p>",
            StatusCode::FORBIDDEN,
            Some(sess),
        ));
    }
    let fields: Vec<(String, String)> = crate::util::form_pairs(body);
    let first = |k: &str| {
        fields
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    };
    let base = if first("view") == Some("trash") {
        "/mail?view=trash&"
    } else {
        "/mail?"
    };
    // `parseInt` each id, keep integers, first occurrence wins, at most 200.
    let mut seen = BTreeSet::new();
    let ids: Vec<i64> = fields
        .iter()
        .filter(|(k, _)| k == "id")
        .filter_map(|(_, v)| super::jsdate::parse_int(v))
        .filter(|id| seen.insert(*id))
        .take(200)
        .collect();
    let flash = |m: &str| super::redirect(&format!("{base}msg={}", super::encode_uri_component(m)));
    let Some((set, done)) = action(first("action").unwrap_or("")) else {
        return Ok(flash("unknown action"));
    };
    if ids.is_empty() {
        return Ok(flash("select at least one message first"));
    }
    // `set` is one of four constants above; the ids are bound.
    let sql = format!(
        "UPDATE mail_objects SET {set} WHERE user_id = ? AND id IN ({})",
        vec!["?"; ids.len()].join(",")
    );
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(sess.user_id.0);
    for id in &ids {
        q = q.bind(id);
    }
    let n = q.execute(db).await?.rows_affected();
    let tail = if set.starts_with("deleted_at = unixepoch") {
        format!(
            "&undo={}",
            ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        )
    } else {
        String::new()
    };
    let msg = format!("{n} message{} {done}", if n == 1 { "" } else { "s" });
    Ok(super::redirect(&format!(
        "{base}msg={}{tail}",
        super::encode_uri_component(&msg)
    )))
}

// ── /mail/dl ────────────────────────────────────────────────────────────────────────────

async fn download(
    state: &AppState,
    sess: Option<&Session>,
    uri: &axum::http::Uri,
) -> Result<Response, AppError> {
    let Some(sess) = sess else {
        return Ok(super::redirect("/mail"));
    };
    let q = crate::util::query_pairs(uri);
    let id = get_param(&q, "id").unwrap_or("").to_string();
    let db = state.db().await;
    let key: Option<String> =
        sqlx::query_scalar("SELECT r2_key FROM mail_objects WHERE id = ? AND user_id = ?")
            .bind(&id)
            .bind(sess.user_id.0)
            .fetch_optional(&db)
            .await?;
    let Some(key) = key else {
        return Ok(page(
            "webmail",
            "<h1>mail</h1><p class=\"err\">not found</p><p><a href=\"/mail\">← inbox</a></p>",
            StatusCode::NOT_FOUND,
            Some(sess),
        ));
    };
    let Some((size, stream)) = object(state, &key).await? else {
        return Ok(page(
            "webmail",
            "<h1>mail</h1><p class=\"err\">object missing</p><p><a href=\"/mail\">← inbox</a></p>",
            StatusCode::GONE,
            Some(sess),
        ));
    };
    sqlx::query("UPDATE mail_objects SET read = 1 WHERE id = ? AND user_id = ?")
        .bind(&id)
        .bind(sess.user_id.0)
        .execute(&db)
        .await?;
    let disposition = format!("attachment; filename=n3xu5-mail-{}.gpg", esc(&id));
    let mut r = Response::new(Body::from_stream(stream));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    if let Ok(v) = disposition.parse() {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(r)
}

async fn object(
    state: &AppState,
    key: &str,
) -> Result<Option<(u64, n3xu5_store::ChunkStream)>, AppError> {
    let Ok(k) = Key::parse(key) else {
        return Ok(None);
    };
    state
        .store()
        .await
        .get_stream(Namespace::Mail, &k)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))
}

// ── /mail/keys ──────────────────────────────────────────────────────────────────────────

/// D-27, D-32: the opt-in side of encryption. Keys are made and kept for the member without
/// asking (`/unlock.mjs`); this page is for choosing more: a recovery phrase, their own
/// passphrase, or taking the keys off this browser.
fn keys_page(sess: &Session) -> Response {
    let title = "your encryption";
    if !sess.js_enabled {
        return page(title, "<h1>your encryption</h1>
<p class=\"note\">This runs in your browser, so it needs in-browser decryption turned on. Enable it in <a href=\"/account\">account</a>, then come back.</p>", StatusCode::OK, Some(sess));
    }
    let main = if enrolled(sess) {
        "<div class=\"panel\" id=\"kk-manage\">
<h2>choose more</h2>
<p class=\"hint\">None of this is needed: your mail and files are already encrypted. Your files and mail stay readable whichever you choose.</p>
<button id=\"kk-new-recovery\" type=\"button\">new recovery phrase</button>
<button id=\"kk-new-pass\" type=\"button\">my own passphrase</button>
<button id=\"kk-stop-password\" type=\"button\" hidden>stop using my password for this</button>
<button id=\"kk-forget\" type=\"button\" hidden>remove keys from this browser</button>
<div id=\"kk-use-password\" hidden><label for=\"kk-password\">let your password open your keys on a new device</label>
<input type=\"password\" id=\"kk-password\" autocomplete=\"current-password\">
<button id=\"kk-use-password-go\" type=\"button\">use my password</button></div>
<span id=\"kk-manage-status\" class=\"hint\" role=\"status\"></span>
</div>
<div class=\"panel\" id=\"recover\">
<h2>forgot your passphrase?</h2>
<label for=\"kk-recovery\">your recovery phrase (twelve words)</label>
<input id=\"kk-recovery\" autocomplete=\"off\" spellcheck=\"false\">
<button id=\"kk-recover\" type=\"button\">use it to set a new passphrase →</button>
<span id=\"kk-recover-status\" class=\"hint\" role=\"status\"></span>
</div>"
    } else {
        ""
    };
    let body = format!("<h1>your encryption</h1>
<p class=\"hint\">Your files and mail are encrypted in this browser. The server stores the key only locked, and never sees it or your recovery phrase. By default your password can unlock it on a new device. Your browser never sends your password to us, but we serve the code that handles it, so someone running our server could change that code to capture it. For keys only you can open, save a recovery phrase here, then stop using your password for this.</p>
{unlock}
{main}
<p class=\"hint\"><strong>If you lose this browser's keys and your password no longer opens them and you have no recovery phrase, your files and mail can't be opened by anyone</strong>, including the co-op's admins. They can help you back into your account, but not your encrypted data.</p>
<p class=\"hint\"><a href=\"/mail\">← inbox</a> · <a href=\"/files\">files</a></p>
<script src=\"/keys.mjs\" type=\"module\"></script>", unlock = super::unlock_panel(sess));
    page(title, &body, StatusCode::OK, Some(sess))
}

// ── the inbox ───────────────────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    size: i64,
    received_at: i64,
    read: i64,
    enc_meta: Option<String>,
}

async fn inbox(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    uri: &axum::http::Uri,
    site: &str,
) -> Result<Response, AppError> {
    let q = crate::util::query_pairs(uri);
    let p = |k: &str| get_param(&q, k);
    let trash = p("view") == Some("trash");
    let oldest = p("sort") == Some("oldest");
    let unread_only = !trash && p("filter") == Some("unread");
    let requested = p("page")
        .and_then(super::jsdate::parse_int)
        .filter(|&n| n != 0)
        .unwrap_or(1)
        .max(1);
    let (total, unread, bytes, last): (i64, i64, i64, Option<i64>) = sqlx::query_as(
        "SELECT COUNT(*) AS total, COALESCE(SUM(CASE WHEN read = 0 THEN 1 ELSE 0 END), 0) AS unread,
                COALESCE(SUM(size), 0) AS bytes, MAX(received_at) AS last
           FROM mail_objects WHERE user_id = ? AND deleted_at IS NULL AND parent_id IS NULL",
    )
    .bind(sess.user_id.0)
    .fetch_one(db)
    .await?;
    let trashed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) AS n FROM mail_objects
          WHERE user_id = ? AND deleted_at IS NOT NULL AND parent_id IS NULL",
    )
    .bind(sess.user_id.0)
    .fetch_one(db)
    .await?;
    let matching = if trash {
        trashed
    } else if unread_only {
        unread
    } else {
        total
    };
    let pages = ((matching + PAGE - 1) / PAGE).max(1);
    let cur = requested.min(pages);
    let dir = if oldest { "ASC" } else { "DESC" };
    // Only constants are interpolated; the user, limit and offset are bound.
    let sql = format!(
        "SELECT id, size, received_at, read, enc_meta FROM mail_objects
          WHERE user_id = ? AND parent_id IS NULL AND deleted_at IS {}{}
          ORDER BY received_at {dir}, id {dir} LIMIT ? OFFSET ?",
        if trash { "NOT NULL" } else { "NULL" },
        if unread_only { " AND read = 0" } else { "" }
    );
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(sess.user_id.0)
        .bind(PAGE)
        .bind((cur - 1) * PAGE)
        .fetch_all(db)
        .await?;

    // `link(o)`: the current view, sort, filter and page, with overrides, `&` escaped.
    let page_s = |n: i64| if n > 1 { n.to_string() } else { String::new() };
    let link =
        |view: Option<&str>, sort: Option<&str>, filter: Option<&str>, pg: Option<String>| {
            let parts = [
                (
                    "view",
                    view.map(str::to_string)
                        .unwrap_or_else(|| if trash { "trash".into() } else { String::new() }),
                ),
                (
                    "sort",
                    sort.map(str::to_string).unwrap_or_else(|| {
                        if oldest {
                            "oldest".into()
                        } else {
                            String::new()
                        }
                    }),
                ),
                (
                    "filter",
                    filter.map(str::to_string).unwrap_or_else(|| {
                        if unread_only {
                            "unread".into()
                        } else {
                            String::new()
                        }
                    }),
                ),
                ("page", pg.unwrap_or_else(|| page_s(cur))),
            ];
            let qs: Vec<String> = parts
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| format!("{k}={}", form_encode(v)))
                .collect();
            if qs.is_empty() {
                "/mail".to_string()
            } else {
                format!("/mail?{}", qs.join("&amp;"))
            }
        };

    let list: String = rows
        .iter()
        .map(|m| {
            let d = format!("{} UTC", minute(m.received_at));
            let at = time(m.received_at, true);
            let em = m
                .enc_meta
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| base64::engine::general_purpose::STANDARD.encode(s.as_bytes()))
                .unwrap_or_default();
            format!(
                "<tr class=\"{}\" data-id=\"{id}\" data-enc=\"{em}\"><td class=\"chk\"><input type=\"checkbox\" name=\"id\" value=\"{id}\" aria-label=\"select message received {d}\"></td><td class=\"subj-col\">an encrypted message, {} KB</td><td>{at}</td><td>{}</td><td><a href=\"/mail/dl?id={id}\">download .gpg →</a></td></tr>",
                if m.read != 0 { "" } else { "unread" },
                to_fixed(m.size as f64 / 1024.0, 1),
                if m.read != 0 { "" } else { "<span class=\"ok\">new</span>" },
                id = m.id,
            )
        })
        .collect();

    let msg = p("msg").filter(|s| !s.is_empty());
    let undo: Vec<i64> = p("undo")
        .unwrap_or("")
        .split(',')
        .filter_map(super::jsdate::parse_int)
        .take(200)
        .collect();
    let flash = match msg {
        None => String::new(),
        Some(m) => {
            let undo_form = if undo.is_empty() {
                String::new()
            } else {
                format!(
                    " · <form class=\"bare\" method=\"post\" action=\"/mail/act\" style=\"display:inline\"><input type=\"hidden\" name=\"action\" value=\"restore\">{}<button type=\"submit\">{}</button></form>",
                    undo.iter()
                        .map(|i| format!("<input type=\"hidden\" name=\"id\" value=\"{i}\">"))
                        .collect::<String>(),
                    words::UNDO
                )
            };
            format!(
                "<div class=\"ok\" role=\"status\">{}{undo_form}</div>",
                esc(m)
            )
        }
    };
    let kb = if bytes as f64 / 1024.0 >= 1024.0 {
        format!("{} MB", to_fixed(bytes as f64 / 1_048_576.0, 1))
    } else {
        format!("{} KB", to_fixed(bytes as f64 / 1024.0, 0))
    };
    let last = last
        .filter(|&l| l != 0)
        .map(|l| time(l, false))
        .unwrap_or_default();
    let plural = |n: i64| if n == 1 { "" } else { "s" };
    let summary = if trash {
        format!("{trashed} message{} in trash", plural(trashed))
    } else {
        format!(
            "{total} message{}{}{}{}",
            plural(total),
            if unread != 0 {
                format!(" · {unread} unread")
            } else {
                String::new()
            },
            if total != 0 {
                format!(" · {kb}")
            } else {
                String::new()
            },
            if last.is_empty() {
                String::new()
            } else {
                format!(" · last received {last}")
            },
        )
    };
    let empty = if !rows.is_empty() {
        String::new()
    } else if trash {
        format!("<p class=\"hint\">{}</p>", words::TRASH_IS_EMPTY)
    } else if unread_only {
        format!(
            "<p class=\"hint\">no unread messages. <a href=\"{}\">show all</a></p>",
            link(None, None, Some(""), Some(String::new()))
        )
    } else {
        let idn = super::mail_send::sender_identity(state, db, sess, site).await?;
        format!(
            "<p class=\"hint\">inbox empty{}.</p>",
            idn.map(|i| format!(
                " — mail sent to <code>{}</code> lands here, encrypted to your key",
                esc(&i.from)
            ))
            .unwrap_or_default()
        )
    };
    let tools = if rows.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"mail-tools\"><input type=\"hidden\" name=\"view\" value=\"{}\">{}</div>",
            if trash { "trash" } else { "" },
            if trash {
                format!(
                    "<button type=\"submit\" name=\"action\" value=\"restore\">{}</button>",
                    words::RESTORE
                )
            } else {
                format!(
                    "<button type=\"submit\" name=\"action\" value=\"read\">{}</button><button type=\"submit\" name=\"action\" value=\"unread\">{}</button><button type=\"submit\" name=\"action\" value=\"trash\">{}</button>",
                    words::MARK_READ,
                    words::MARK_UNREAD,
                    words::MOVE_TO_TRASH
                )
            }
        )
    };
    let pager = if pages > 1 {
        format!(
            "<nav class=\"pager\" aria-label=\"pages\"><span>{}</span><span>page {cur} of {pages}</span><span>{}</span></nav>",
            if cur > 1 {
                format!(
                    "<a href=\"{}\">← newer</a>",
                    link(None, None, None, Some(page_s(cur - 1)))
                )
            } else {
                String::new()
            },
            if cur < pages {
                format!(
                    "<a href=\"{}\">older →</a>",
                    link(None, None, None, Some((cur + 1).to_string()))
                )
            } else {
                String::new()
            },
        )
    } else {
        String::new()
    };
    let on = |b: bool| if b { " class=\"on\"" } else { "" };
    let js = sess.js_enabled;
    let reader = if js {
        format!(
            "<p id=\"msg-none\" class=\"hint\">{none}</p>
<div id=\"msg-read\" class=\"panel\" hidden tabindex=\"-1\"><h2 id=\"msg-subj\" dir=\"auto\"></h2><p class=\"hint\" id=\"msg-meta\"></p><pre id=\"msg-body\" dir=\"auto\"></pre><div id=\"msg-md\" class=\"md-read\" dir=\"auto\" hidden></div>
<div class=\"mail-tools\">
  <button type=\"button\" id=\"msg-back\">← back to list</button>
  <form class=\"bare\" method=\"post\" action=\"/mail/compose\"><input type=\"hidden\" name=\"to\" id=\"rp-to\"><input type=\"hidden\" name=\"subject\" id=\"rp-subject\"><input type=\"hidden\" name=\"body\" id=\"rp-body\"><button type=\"submit\">{reply}</button></form>
  <form class=\"bare\" method=\"post\" action=\"/mail/act\"><input type=\"hidden\" name=\"action\" value=\"unread\"><input type=\"hidden\" name=\"id\" class=\"rp-id\"><button type=\"submit\">{unread}</button></form>
  <form class=\"bare\" method=\"post\" action=\"/mail/act\"><input type=\"hidden\" name=\"action\" value=\"trash\"><input type=\"hidden\" name=\"id\" class=\"rp-id\"><button type=\"submit\">{trash}</button></form>
  <button type=\"button\" id=\"msg-fmt\" aria-pressed=\"false\">{markdown}</button>
</div></div>",
            none = words::CHOOSE_A_MESSAGE,
            markdown = words::RENDER_MARKDOWN,
            reply = words::REPLY,
            unread = words::MARK_UNREAD,
            trash = words::MOVE_TO_TRASH,
        )
    } else {
        "<p class=\"hint\">Messages are encrypted to your key: download one and <code>gpg -d n3xu5-mail-&lt;id&gt;.gpg</code> locally. To read them here instead, turn on in-browser decryption in <a href=\"/account\">account</a>.</p>".into()
    };
    let table = if rows.is_empty() {
        String::new()
    } else {
        format!(
            "<form class=\"bare\" method=\"post\" action=\"/mail/act\">{tools}<table class=\"stack\"><tr><th scope=\"col\" aria-label=\"select\"></th><th scope=\"col\" class=\"subj-col\">message</th><th scope=\"col\">received</th><th scope=\"col\">status</th><th scope=\"col\">open</th></tr>{list}</table></form>{pager}"
        )
    };
    let body = format!(
        "<h1>webmail — {handle}</h1>
{flash}<p class=\"summary\">{summary}</p>
<a class=\"cta\" href=\"/mail/compose\">{compose}</a>
<nav class=\"mail-tabs\" aria-label=\"mail views\">
  <a href=\"{l_inbox}\"{on_inbox}>{inbox}</a>
  <a href=\"{l_unread}\"{on_unread}>{w_unread}{unread_n}</a>
  <a href=\"{l_trash}\"{on_trash}>{w_trash}{trash_n}</a>
  <a href=\"{l_sort}\">{sort_label}</a>
</nav>
{unlock}
<div id=\"mail\"><div id=\"mail-list\">{search}{empty}{table}</div>
<div id=\"mail-read\">{reader}</div></div>
{script}",
        unlock = if js {
            super::unlock_panel(sess)
        } else {
            String::new()
        },
        handle = esc(&sess.handle),
        compose = words::COMPOSE,
        inbox = words::INBOX,
        w_unread = words::UNREAD,
        w_trash = words::TRASH,
        l_inbox = link(Some(""), None, Some(""), Some(String::new())),
        on_inbox = on(!trash && !unread_only),
        l_unread = link(Some(""), None, Some("unread"), Some(String::new())),
        on_unread = on(unread_only),
        unread_n = if unread != 0 {
            format!(" ({unread})")
        } else {
            String::new()
        },
        l_trash = link(Some("trash"), None, Some(""), Some(String::new())),
        on_trash = on(trash),
        trash_n = if trashed != 0 {
            format!(" ({trashed})")
        } else {
            String::new()
        },
        l_sort = link(
            None,
            Some(if oldest { "" } else { "oldest" }),
            None,
            Some(String::new())
        ),
        sort_label = if oldest {
            words::OLDEST_FIRST
        } else {
            words::NEWEST_FIRST
        },
        search = if js && !rows.is_empty() {
            "<div id=\"mail-find\" data-trash=\"{t}\" data-unread=\"{u}\" hidden><input type=\"search\" id=\"mail-search\" aria-label=\"{s}\" placeholder=\"{s}\"><p class=\"hint\" id=\"mail-found\" role=\"status\"></p><button type=\"button\" id=\"mail-older\" hidden>{older}</button></div>"
                .replace("{t}", if trash { "1" } else { "" })
                .replace("{u}", if unread_only { "1" } else { "" })
                .replace("{s}", words::SEARCH_MAIL)
                .replace("{older}", words::LOOK_AT_OLDER)
        } else {
            String::new()
        },
        script = if js {
            "<script src=\"/mail.mjs\" type=\"module\"></script>"
        } else {
            ""
        },
    );
    Ok(page("webmail", &body, StatusCode::OK, Some(sess)))
}

// ── the JSON API ────────────────────────────────────────────────────────────────────────

/// A message's attachments: `[{id, enc_meta, size}]`, each fetched like a message from
/// `/api/mail/obj`. `enc_meta` is an armored message holding `{"name","type"}`.
async fn api_attachments(
    app: App,
    State(state): State<AppState>,
    uri: axum::http::Uri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let q = crate::util::query_pairs(&uri);
    let Some(id) = q
        .iter()
        .find(|(k, _)| k == "id")
        .and_then(|(_, v)| v.parse::<i64>().ok())
    else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "id required").into_response());
    };
    let rows = sqlx::query(
        "SELECT id, enc_meta, size FROM mail_objects
          WHERE user_id = ? AND parent_id = ? ORDER BY id",
    )
    .bind(sess.user_id.0)
    .bind(id)
    .fetch_all(&state.db().await)
    .await?;
    Ok(json(StatusCode::OK, super::rows::rows_json(&rows)))
}

/// The 200 newest letters. For more than the reference gave: `before=<id>` lists the 200 that come
/// after that one, and `view=trash` the trash, whose rows say when each went there.
async fn api_list(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let q = crate::util::query_pairs(&uri);
    let (more, which) = match get_param(&q, "view") {
        Some("trash") => (", deleted_at", "NOT NULL"),
        _ => ("", "NULL"),
    };
    let before = get_param(&q, "before").and_then(|b| b.parse::<i64>().ok());
    // Only constants are interpolated.
    let sql = format!(
        "SELECT id, enc_meta, size, received_at, read{more} FROM mail_objects
          WHERE user_id = ?1 AND deleted_at IS {which} AND parent_id IS NULL
            AND (?2 IS NULL OR (received_at, id) <
                 (SELECT received_at, id FROM mail_objects WHERE id = ?2 AND user_id = ?1))
          ORDER BY received_at DESC, id DESC LIMIT 200"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(sess.user_id.0)
        .bind(before)
        .fetch_all(&state.db().await)
        .await?;
    Ok(json(StatusCode::OK, super::rows::rows_json(&rows)))
}

async fn api_obj(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let q = crate::util::query_pairs(&uri);
    let Some(id) = get_param(&q, "id").filter(|s| !s.is_empty()) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "id required").into_response());
    };
    let key: Option<String> =
        sqlx::query_scalar("SELECT r2_key FROM mail_objects WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(sess.user_id.0)
            .fetch_optional(&state.db().await)
            .await?;
    let Some(key) = key else {
        return Ok(AppError::not_found().into_response());
    };
    let Some((size, stream)) = object(&state, &key).await? else {
        return Ok(AppError::new(StatusCode::GONE, "object missing").into_response());
    };
    let mut r = Response::new(Body::from_stream(stream));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    Ok(r)
}

async fn api_read(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b: serde_json::Map<String, Value> = serde_json::from_slice(&body).unwrap_or_default();
    if !super::admin::truthy(b.get("id")) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "id required").into_response());
    }
    super::rows::bind(
        sqlx::query("UPDATE mail_objects SET read = 1 WHERE id = ? AND user_id = ?"),
        b.get("id"),
    )
    .map_err(AppError::Internal)?
    .bind(sess.user_id.0)
    .execute(&state.db().await)
    .await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".to_string()))
}
