//! Support tickets and reports, as an admin sees them (`docs/design/OPERATOR-BLIND.md`).
//!
//! **Covered until opened.** The queue and a ticket's page say what kind it is, whether it has an
//! answer, and, for a report, which pages and members its "where" points at, worked out by machine.
//! Nobody's words, name or contact are there. Closing it, or acting on what it names, needs none of
//! them. "Open it" shows them once, and first writes a row in `admin_log`, which the person who
//! wrote the ticket sees on their own page of it.
//!
//! An admin never gets a ticket's private link, which would open it with nothing written down:
//! these pages go by its number.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use sqlx::SqlitePool;

use super::admin_members::{admin, date, nav};
use super::support::{messages, minute};
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;

const STATUSES: [&str; 4] = ["open", "in_progress", "resolved", "closed"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/ticket/{id}", get(covered))
        .route("/admin/ticket/{id}/open", post(open))
        .route("/admin/ticket/{id}/reply", post(reply))
        .route("/admin/ticket/{id}/status", post(status))
        .route("/admin/ticket/{id}/hide", post(hide))
        .route("/admin/log", get(log))
}

/// Write down what an admin is about to see or do. If it can't be written, it doesn't happen.
pub(crate) async fn record(db: &SqlitePool, me: &Session, did: &str) -> Result<(), AppError> {
    sqlx::query("INSERT INTO admin_log (admin, did) VALUES (?, ?)")
        .bind(&me.handle)
        .bind(did)
        .execute(db)
        .await?;
    Ok(())
}

fn opened(id: i64) -> String {
    format!("opened ticket {id}")
}

/// The days an admin opened this ticket, for whoever wrote it.
pub(super) async fn opened_on(db: &SqlitePool, id: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT DISTINCT date(at, 'unixepoch') FROM admin_log WHERE did = ? ORDER BY 1",
    )
    .bind(opened(id))
    .fetch_all(db)
    .await
}

#[derive(sqlx::FromRow)]
struct Ticket {
    id: i64,
    member: bool,
    contact: String,
    subject: String,
    status: String,
    updated_at: i64,
    messages: i64,
    answered: bool,
}

/// `$rest` is the end of the query.
macro_rules! tickets {
    ($rest:literal) => {
        concat!(
            "SELECT id, user_id IS NOT NULL AS member, contact, subject, status, updated_at,
                    (SELECT COUNT(*) FROM ticket_messages m WHERE m.ticket_id = tickets.id) AS messages,
                    COALESCE((SELECT author = 'admin' FROM ticket_messages m
                               WHERE m.ticket_id = tickets.id ORDER BY m.id DESC LIMIT 1), 0) AS answered
               FROM tickets ",
            $rest
        )
    };
}

impl Ticket {
    async fn get(db: &SqlitePool, id: i64) -> Result<Ticket, AppError> {
        sqlx::query_as(tickets!("WHERE id = ?"))
            .bind(id)
            .fetch_optional(db)
            .await?
            .ok_or_else(AppError::not_found)
    }
}

/// What a ticket is, in n3xu5's words. A subject is shown only when it's one `/report` writes.
pub(super) fn kind(subject: &str) -> &str {
    if super::policy::is_report(subject) {
        subject
    } else {
        "support request"
    }
}

/// The queue on `/admin`.
pub(super) async fn queue(db: &SqlitePool) -> Result<String, AppError> {
    let rows: Vec<Ticket> = sqlx::query_as(tickets!(
        "WHERE status != 'closed' ORDER BY (status = 'open') DESC, updated_at DESC LIMIT 30"
    ))
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok("<p class=\"hint\">no open tickets.</p>".into());
    }
    let list: String = rows
        .iter()
        .map(|t| {
            format!(
                "<tr><td><a href=\"/admin/ticket/{id}\">#{id} {}</a></td><td>{}{}</td><td>{}</td></tr>",
                esc(kind(&t.subject)),
                esc(&t.status),
                if t.answered { ", answered" } else { "" },
                date(Some(t.updated_at)),
                id = t.id,
            )
        })
        .collect();
    Ok(format!(
        "<table><tr><th>ticket</th><th>status</th><th>last change</th></tr>{list}</table>"
    ))
}

/// The members and pages a report's "where" names, as `safety::named` has them.
async fn named(
    state: &AppState,
    db: &SqlitePool,
    t: &Ticket,
) -> Result<Vec<(i64, String, bool)>, AppError> {
    if !super::policy::is_report(&t.subject) {
        return Ok(Vec::new());
    }
    let first: Option<String> = sqlx::query_scalar(
        "SELECT body FROM ticket_messages WHERE ticket_id = ? ORDER BY id LIMIT 1",
    )
    .bind(t.id)
    .fetch_optional(db)
    .await?;
    let where_ = first
        .as_deref()
        .and_then(|b| b.split_once("where: "))
        .map_or("", |(_, w)| w.split("\n\n").next().unwrap_or(""));
    super::safety::named(state, db, where_).await
}

/// What a slug names, for an admin. Never a link.
pub(super) fn place(slug: &str) -> String {
    if slug.is_empty() {
        return "their front page".into();
    }
    slug.strip_prefix("site:").map_or_else(
        || format!("their page <code>/p/{}</code>", esc(slug)),
        |site| format!("their site #{}", esc(site)),
    )
}

/// What a report points at, and a way to hide it without looking.
async fn points_at(state: &AppState, db: &SqlitePool, t: &Ticket) -> Result<String, AppError> {
    if !super::policy::is_report(&t.subject) {
        return Ok(String::new());
    }
    let mut list = String::new();
    for (user, slug, by_address) in named(state, db, t).await? {
        let handle: String = sqlx::query_scalar("SELECT handle FROM users WHERE id = ?")
            .bind(user)
            .fetch_one(db)
            .await?;
        let what = if !by_address {
            "the member, not one page".to_string()
        } else if super::safety::held(db, user, &slug).await? {
            format!("{}. Held: nobody sees it", place(&slug))
        } else if super::safety::hidden(db, user, &slug).await? {
            format!("{}. Hidden: nobody sees it", place(&slug))
        } else {
            format!(
                "{} <form method=\"post\" action=\"/admin/ticket/{}/hide\" style=\"display:inline\"><button name=\"what\" value=\"{user}:{}\">hide it, without looking</button></form>",
                place(&slug),
                t.id,
                esc(&slug)
            )
        };
        list.push_str(&format!(
            "<li><strong>{}</strong>: {what}</li>",
            esc(&handle)
        ));
    }
    let list = if list.is_empty() {
        "<p>It points at nothing n3xu5 recognises here. Its words say more.</p>".into()
    } else {
        format!("<p>It points at:</p><ul>{list}</ul>")
    };
    Ok(
        list + "<p class=\"hint\">Deciding on reports about a member, signing them out or disabling them: <a href=\"/admin/members\">members</a>. What is held or hidden, and showing it again: <a href=\"/admin/safety\">safety</a>.</p>"
    )
}

/// Take down one page or site this report gives the address of. Nobody has to have looked.
async fn hide(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let db = state.db().await;
    let t = Ticket::get(&db, id).await?;
    let what = sent(&body, "what");
    let found = named(&state, &db, &t)
        .await?
        .into_iter()
        .find(|(user, slug, by_address)| *by_address && what == format!("{user}:{slug}"));
    let Some((user, slug, _)) = found else {
        return page(
            &state,
            &db,
            me,
            &t,
            &bad("this report doesn't name that"),
            None,
        )
        .await;
    };
    record(&db, me, &format!("hide {slug:?} of member {user}")).await?;
    sqlx::query("INSERT OR IGNORE INTO hidden_pages (user_id, slug) VALUES (?, ?)")
        .bind(user)
        .bind(&slug)
        .execute(&db)
        .await?;
    page(&state, &db, me, &t, &good("hidden"), None).await
}

/// A ticket's page. `words`: the messages, once opened.
async fn page(
    state: &AppState,
    db: &SqlitePool,
    me: &Session,
    t: &Ticket,
    note: &str,
    words: Option<String>,
) -> Result<Response, AppError> {
    let names = points_at(state, db, t).await?;
    let words = words.unwrap_or_else(|| {
        format!(
            "<form method=\"post\" action=\"/admin/ticket/{}/open\"><input type=\"submit\" value=\"open it →\"></form>
<p class=\"hint\">Opening shows what was written, by whom, and any contact they left, this once. That it was opened, and when, is written down, and whoever wrote it sees the day.</p>",
            t.id
        )
    });
    let options: String = STATUSES
        .iter()
        .map(|s| {
            let on = if *s == t.status { " selected" } else { "" };
            format!("<option{on}>{s}</option>")
        })
        .collect();
    let body = format!(
        "<h1>ticket #{id}</h1>
{nav}{note}
<p><strong>{kind}</strong>, from {from}. {n} message{s}, last change {when}. Status: <strong>{status}</strong>.</p>
{names}
{words}
<form method=\"post\" action=\"/admin/ticket/{id}/reply\">
  <label for=\"reply\">reply</label><textarea id=\"reply\" name=\"body\" required></textarea>
  <input type=\"submit\" value=\"send reply →\"></form>
<form method=\"post\" action=\"/admin/ticket/{id}/status\">
  <label for=\"status\">set status</label><select id=\"status\" name=\"status\">{options}</select>
  <input type=\"submit\" value=\"update →\"></form>",
        id = t.id,
        nav = nav(),
        kind = esc(kind(&t.subject)),
        from = if t.member { "a member" } else { "a guest" },
        n = t.messages,
        s = if t.messages == 1 { "" } else { "s" },
        when = date(Some(t.updated_at)),
        status = esc(&t.status),
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(me), ""))
}

async fn covered(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    let db = state.db().await;
    page(&state, &db, me, &Ticket::get(&db, id).await?, "", None).await
}

async fn open(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let db = state.db().await;
    let t = Ticket::get(&db, id).await?;
    record(&db, me, &opened(id)).await?;
    let mut words = format!("<h2>{}</h2>", esc(&t.subject));
    if !t.contact.is_empty() {
        words.push_str(&format!("<p>contact: {}</p>", esc(&t.contact)));
    }
    for m in messages(&db, id).await? {
        words.push_str(&format!(
            "<div class=\"panel\"><strong>{}</strong> · {}<br>{}</div>",
            esc(&m.author),
            minute(m.created_at),
            esc(&m.body).replace('\n', "<br>")
        ));
    }
    page(&state, &db, me, &t, "", Some(words)).await
}

/// The one field a form on the page sends.
fn sent(body: &Bytes, name: &str) -> String {
    crate::util::form_pairs(body)
        .into_iter()
        .find(|(k, _)| k == name)
        .map_or_else(String::new, |(_, v)| v)
}

async fn reply(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let db = state.db().await;
    let t = Ticket::get(&db, id).await?;
    let text = sent(&body, "body");
    if text.is_empty() {
        return page(&state, &db, me, &t, &bad("reply required"), None).await;
    }
    add_reply(&db, id, &text).await?;
    let t = Ticket::get(&db, id).await?;
    page(&state, &db, me, &t, &good("reply sent"), None).await
}

async fn status(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let db = state.db().await;
    let t = Ticket::get(&db, id).await?;
    let to = sent(&body, "status");
    if !is_status(&to) {
        return page(&state, &db, me, &t, &bad("invalid status"), None).await;
    }
    set_status(&db, id, &to).await?;
    let t = Ticket::get(&db, id).await?;
    page(&state, &db, me, &t, &good("status set"), None).await
}

fn good(m: &str) -> String {
    format!("<p class=\"ok\" role=\"status\">{m}</p>")
}

fn bad(m: &str) -> String {
    format!("<p class=\"err\" role=\"alert\">{m}</p>")
}

/// An admin's reply. Answering a resolved ticket opens it again.
pub(super) async fn add_reply(db: &SqlitePool, id: i64, body: &str) -> Result<(), AppError> {
    sqlx::query("INSERT INTO ticket_messages (ticket_id, author, body) VALUES (?, 'admin', ?)")
        .bind(id)
        .bind(body)
        .execute(db)
        .await?;
    sqlx::query(
        "UPDATE tickets SET updated_at = unixepoch(),
                status = CASE WHEN status = 'resolved' THEN 'open' ELSE status END WHERE id = ?",
    )
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub(super) fn is_status(s: &str) -> bool {
    STATUSES.contains(&s)
}

pub(super) async fn set_status(db: &SqlitePool, id: i64, status: &str) -> Result<(), AppError> {
    sqlx::query("UPDATE tickets SET status = ?, updated_at = unixepoch() WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// `/admin/log`: every admin can check the others.
async fn log(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    let rows: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT at, admin, did FROM admin_log ORDER BY id DESC LIMIT 500")
            .fetch_all(&state.db().await)
            .await?;
    let list: String = rows
        .iter()
        .map(|(at, who, did)| {
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                minute(*at),
                esc(who),
                esc(did)
            )
        })
        .collect();
    let body = format!(
        "<h1>what admins did</h1>
{}
<p class=\"hint\">Each ticket opened and each act on a member, newest first, kept for a year. Nothing here can be edited or removed from this site. Members are given by number.</p>
<table class=\"stack\"><tr><th>when (UTC)</th><th>admin</th><th>what</th></tr>{list}</table>",
        nav(),
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(me), ""))
}
