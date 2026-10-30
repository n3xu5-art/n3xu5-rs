//! `/mail` and `/api/mail/*` (RS-33), byte-identical to the reference's `mailWeb` and the mail
//! JSON API. The server only ever holds ciphertext: each message is an OpenPGP message that
//! `email-gate` encrypted on arrival (in the hybrid phase it reaches n3xu5d over the signed
//! bridge, RS-41), with an encrypted `{from, subject, date}` in `enc_meta`. Reading happens in
//! the browser (`/mail.mjs`, with a pasted key or passphrase unlock) or off-line with `gpg`.
//!
//! This module is the **reading** half: the inbox (paging, unread filter, trash, sort, bulk
//! actions with undo), the `.gpg` download, the passphrase-unlock page, and the JSON list, object
//! and mark-read routes. Sending (`/mail/compose`, `/mail/send`, `/api/mail/preview|send`) is
//! in `mail_send`.

use std::collections::BTreeSet;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use base64::Engine as _;
use n3xu5_store::{Key, Namespace};
use serde_json::Value;
use sqlx::SqlitePool;

use super::js::to_fixed;
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mail", any(web))
        .route("/mail/", any(web))
        .route("/mail/{*rest}", any(web))
        .route("/api/mail/list", get(api_list))
        .route("/api/mail/obj", get(api_obj))
        .route("/api/mail/read", post(api_read))
}

const PAGE: i64 = 50;

fn page(title: &str, body: &str, status: StatusCode, sess: Option<&Session>) -> Response {
    super::doc(title, body, status, sess, "")
}

fn query(uri: &axum::http::Uri) -> Vec<(String, String)> {
    url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
        .into_owned()
        .collect()
}

fn get_param<'a>(q: &'a [(String, String)], k: &str) -> Option<&'a str> {
    q.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str())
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

/// `ksPanel`: passphrase unlock for enrolled members, else a pointer to enrolment.
pub(crate) fn ks_panel(sess: &Session) -> &'static str {
    if sess.data_pubkey.as_deref().is_none_or(str::is_empty) {
        return "<p class=\"hint\">Tired of pasting your key? <a href=\"/mail/keys\">Set up passphrase unlock</a> — paste it one more time, then never again.</p>";
    }
    "<div class=\"panel\" id=\"ks-panel\">
<label for=\"ks-pass\">unlock passphrase</label>
<input type=\"password\" id=\"ks-pass\" autocomplete=\"off\" placeholder=\"word-word-word-word-word-word\">
<button id=\"ks-go\" type=\"button\">unlock</button>
<span id=\"ks-status\" class=\"hint\" role=\"status\"></span>
</div>"
}

pub(crate) const LEGACY_OPEN: &str =
    "<details><summary class=\"hint\">read older messages — needs your PGP private key</summary>";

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
    body: Bytes,
) -> Result<Response, AppError> {
    let path = uri.path();
    if path == "/mail/dl" {
        return download(&state, app.session.as_ref(), &uri).await;
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/mail"));
    };
    let db = state.db().await;
    match path {
        "/mail/compose" | "/mail/send" => {
            return super::mail_send::web(&state, &app, sess, &uri, &method, &headers, &body).await;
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
    let fields: Vec<(String, String)> = url::form_urlencoded::parse(body).into_owned().collect();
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
    let q = query(uri);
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
    let Some(obj) = object(state, &key).await? else {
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
    let mut r = ([(header::CONTENT_TYPE, "application/octet-stream")], obj).into_response();
    if let Ok(v) = disposition.parse() {
        r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(r)
}

async fn object(state: &AppState, key: &str) -> Result<Option<Bytes>, AppError> {
    let Ok(k) = Key::parse(key) else {
        return Ok(None);
    };
    state
        .store()
        .await
        .get(Namespace::Mail, &k)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))
}

// ── /mail/keys ──────────────────────────────────────────────────────────────────────────

fn keys_page(sess: &Session) -> Response {
    let title = "passphrase unlock";
    if !sess.js_enabled {
        return page(title, "<h1>passphrase unlock</h1>
<p class=\"note\">This runs in your browser, so it needs in-browser decryption turned on. Enable it in <a href=\"/account\">account</a>, then come back.</p>", StatusCode::OK, Some(sess));
    }
    if sess.pgp_pubkey.as_deref().is_none_or(str::is_empty) {
        return page(
            title,
            "<h1>passphrase unlock</h1><p class=\"err\">you have no PGP public key on file — ask an admin.</p>",
            StatusCode::OK,
            Some(sess),
        );
    }
    let lede = if enrolled(sess) {
        "You already have passphrase unlock. Use this page to <strong>set a new passphrase</strong> if you forgot it — your data key is kept, so nothing becomes unreadable."
    } else {
        "Read mail and chat by typing a passphrase instead of pasting your PGP private key."
    };
    let body = format!("<h1>passphrase unlock</h1>
<p class=\"hint\">{lede}</p>
<div class=\"panel\" id=\"kk-panel\">
<h2>1. your new passphrase</h2>
<p><code id=\"kk-pass\" style=\"font-size:1.05rem\"></code> <button id=\"kk-new\" type=\"button\">different words</button></p>
<p class=\"hint\">Six random words (~77 bits). <strong>Write it down or put it in a password manager now.</strong> The server never sees it and cannot reset it. If you lose it you can set a new one here, but you will need your PGP key to do so.</p>
<label for=\"kk-confirm\">type it back to confirm</label>
<input id=\"kk-confirm\" autocomplete=\"off\" spellcheck=\"false\">
<h2>2. your PGP private key — this one last time</h2>
<label for=\"kk-key\">private key (armored, in memory only — never sent or stored)</label>
<textarea id=\"kk-key\" rows=\"4\" placeholder=\"-----BEGIN PGP PRIVATE KEY BLOCK-----
...
-----END PGP PRIVATE KEY BLOCK-----\"></textarea>
<label for=\"kk-keypass\">key passphrase (leave blank if it has none)</label>
<input type=\"password\" id=\"kk-keypass\" autocomplete=\"off\">
<button id=\"kk-go\" type=\"button\">set up passphrase unlock →</button>
<span id=\"kk-status\" class=\"hint\" role=\"status\"></span>
</div>
<p class=\"hint\">What this does: your browser opens your existing data key with the PGP key, wraps it a second time under your passphrase (Argon2id, 64 MiB — takes a second or two), and creates a mail/chat key stored encrypted under the data key. New messages are encrypted to <em>both</em> that key and your PGP key, so <code>gpg</code> and C2-Panel keep working. Messages from before this are encrypted only to your PGP key; reading those still needs it.</p>
<p class=\"hint\"><a href=\"/mail\">← inbox</a></p>
<script src=\"/keys.mjs\" type=\"module\"></script>");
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
    let q = query(uri);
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
           FROM mail_objects WHERE user_id = ? AND deleted_at IS NULL",
    )
    .bind(sess.user_id.0)
    .fetch_one(db)
    .await?;
    let trashed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) AS n FROM mail_objects WHERE user_id = ? AND deleted_at IS NOT NULL",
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
          WHERE user_id = ? AND deleted_at IS {}{}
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
            let em = m
                .enc_meta
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| base64::engine::general_purpose::STANDARD.encode(s.as_bytes()))
                .unwrap_or_default();
            format!(
                "<tr class=\"{}\" data-id=\"{id}\" data-enc=\"{em}\"><td class=\"chk\"><input type=\"checkbox\" name=\"id\" value=\"{id}\" aria-label=\"select message received {d}\"></td><td class=\"subj-col\">{d}</td><td>{} KB</td><td>{}</td><td><a href=\"/mail/dl?id={id}\">download .gpg →</a></td></tr>",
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
                    " · <form class=\"bare\" method=\"post\" action=\"/mail/act\" style=\"display:inline\"><input type=\"hidden\" name=\"action\" value=\"restore\">{}<button type=\"submit\">undo</button></form>",
                    undo.iter()
                        .map(|i| format!("<input type=\"hidden\" name=\"id\" value=\"{i}\">"))
                        .collect::<String>()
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
        .map(|l| format!("{} UTC", minute(l)))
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
        "<p class=\"hint\">trash is empty.</p>".into()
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
                "<button type=\"submit\" name=\"action\" value=\"restore\">restore selected</button>"
            } else {
                "<button type=\"submit\" name=\"action\" value=\"read\">mark read</button><button type=\"submit\" name=\"action\" value=\"unread\">mark unread</button><button type=\"submit\" name=\"action\" value=\"trash\">move to trash</button>"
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
            "{}{}<div class=\"panel\" id=\"pgp-panel\">
<label for=\"pgp-key\">your private key (armored, in-memory only — never sent or stored)</label>
<textarea id=\"pgp-key\" placeholder=\"-----BEGIN PGP PRIVATE KEY BLOCK-----
...
-----END PGP PRIVATE KEY BLOCK-----\" rows=\"4\"></textarea>
<label for=\"pgp-pass\">passphrase (leave blank if your key is not passphrase-protected)</label>
<input type=\"password\" id=\"pgp-pass\" autocomplete=\"off\" placeholder=\"key passphrase\">
<button id=\"pgp-load\" type=\"button\">decrypt inbox</button>
<span id=\"pgp-status\" class=\"hint\" role=\"status\"></span>
</div>{}
<div id=\"msg-read\" class=\"panel\" hidden tabindex=\"-1\"><h2 id=\"msg-subj\"></h2><p class=\"hint\" id=\"msg-meta\"></p><pre id=\"msg-body\" style=\"white-space:pre-wrap;word-break:break-word;max-height:60vh;overflow:auto\"></pre><div id=\"msg-md\" class=\"md-read\" hidden></div>
<div class=\"mail-tools\">
  <button type=\"button\" id=\"msg-back\">← back to list</button>
  <button type=\"button\" id=\"msg-fmt\" aria-pressed=\"false\">render Markdown</button>
  <form class=\"bare\" method=\"post\" action=\"/mail/compose\"><input type=\"hidden\" name=\"to\" id=\"rp-to\"><input type=\"hidden\" name=\"subject\" id=\"rp-subject\"><input type=\"hidden\" name=\"body\" id=\"rp-body\"><button type=\"submit\">reply →</button></form>
  <form class=\"bare\" method=\"post\" action=\"/mail/act\"><input type=\"hidden\" name=\"action\" value=\"unread\"><input type=\"hidden\" name=\"id\" class=\"rp-id\"><button type=\"submit\">mark unread</button></form>
  <form class=\"bare\" method=\"post\" action=\"/mail/act\"><input type=\"hidden\" name=\"action\" value=\"trash\"><input type=\"hidden\" name=\"id\" class=\"rp-id\"><button type=\"submit\">move to trash</button></form>
</div></div>
<p class=\"hint\">Your key stays in this tab's memory only — changing page, replying, or paging through the inbox means pasting it again.</p>",
            ks_panel(sess),
            if enrolled(sess) { LEGACY_OPEN } else { "" },
            if enrolled(sess) { "</details>" } else { "" },
        )
    } else {
        "<p class=\"hint\">Messages are encrypted to your key: download one and <code>gpg -d n3xu5-mail-&lt;id&gt;.gpg</code> locally. To read them here instead, turn on in-browser decryption in <a href=\"/account\">account</a>.</p>".into()
    };
    let table = if rows.is_empty() {
        String::new()
    } else {
        format!(
            "<form class=\"bare\" method=\"post\" action=\"/mail/act\">{tools}<table class=\"stack\"><tr><th scope=\"col\" aria-label=\"select\"></th><th scope=\"col\" class=\"subj-col\">received</th><th scope=\"col\">size</th><th scope=\"col\">status</th><th scope=\"col\">open</th></tr>{list}</table></form>{pager}"
        )
    };
    let body = format!(
        "<h1>webmail — {handle}</h1>
{flash}<p class=\"summary\">{summary}</p>
<a class=\"cta\" href=\"/mail/compose\">compose →</a>
<nav class=\"mail-tabs\" aria-label=\"mail views\">
  <a href=\"{l_inbox}\"{on_inbox}>inbox</a>
  <a href=\"{l_unread}\"{on_unread}>unread{unread_n}</a>
  <a href=\"{l_trash}\"{on_trash}>trash{trash_n}</a>
  <a href=\"{l_sort}\">sort: {sort_label}</a>
</nav>
{reader}
{empty}{table}
{script}",
        handle = esc(&sess.handle),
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
            "oldest first"
        } else {
            "newest first"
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

async fn api_list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let rows = sqlx::query(
        "SELECT id, enc_meta, size, received_at, read FROM mail_objects
          WHERE user_id = ? AND deleted_at IS NULL ORDER BY received_at DESC LIMIT 200",
    )
    .bind(sess.user_id.0)
    .fetch_all(&state.db().await)
    .await?;
    Ok((
        [(header::CONTENT_TYPE, "application/json")],
        super::rows::rows_json(&rows),
    )
        .into_response())
}

async fn api_obj(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let q = query(&uri);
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
        return Ok(AppError::new(StatusCode::NOT_FOUND, "not found").into_response());
    };
    let Some(obj) = object(&state, &key).await? else {
        return Ok(AppError::new(StatusCode::GONE, "object missing").into_response());
    };
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], obj).into_response())
}

async fn api_read(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if let Some(r) = super::json_only(&headers) {
        return Ok(r);
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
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
    Ok((
        [(header::CONTENT_TYPE, "application/json")],
        "{\"ok\":true}",
    )
        .into_response())
}
