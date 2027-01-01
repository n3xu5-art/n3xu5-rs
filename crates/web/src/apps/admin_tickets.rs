//! Support tickets and reports, as an admin sees them (`docs/design/OPERATOR-BLIND.md`).
//!
//! **Covered until opened.** The queue and a ticket's page say what kind it is, whether it has an
//! answer, and, for a report, which pages and members its "where" points at, worked out by machine.
//! Nobody's words, name or contact are there. Closing it, or acting on what it names, needs none of
//! them. "Open it" shows them once, and first writes a row in `admin_log`, and the person who
//! wrote the ticket sees the day on their own page of it.
//!
//! **A sealed ticket** (`crate::ticket_seal`) is opened by the admin's own key, in their browser
//! (`/tickets.mjs`): this server hands over what is sealed, after writing that down, and can't
//! read it. Answering one needs its key too, so that comes after opening it.
//!
//! An admin never gets a ticket's private link, which would open it with nothing written down:
//! these pages go by its number.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use n3xu5_core::policy::js_len;
use sqlx::SqlitePool;

use super::admin_members::{admin, date, nav};
use super::notices::{CHECK, NONE, RULES};
use super::support::{messages, minute};
use super::{App, esc};
use crate::access::{self, Caller, ObjectRef, Role};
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
        .route("/tickets.mjs", get(module))
        .route("/moderation", get(monthly))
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

/// The days an admin opened this ticket, for whoever wrote it.
pub(super) async fn opened_on(db: &SqlitePool, id: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT day FROM ticket_openings WHERE ticket_id = ? ORDER BY day")
        .bind(id)
        .fetch_all(db)
        .await
}

/// Keep what a new report points at. A page that isn't public names only its member: whoever sent
/// the report didn't read it there, and an admin mustn't learn from this that it exists.
pub(super) async fn keep_names(
    state: &AppState,
    db: &SqlitePool,
    ticket: i64,
    where_: &str,
) -> Result<(), AppError> {
    for (user, slug, _) in super::safety::named(state, db, where_).await? {
        let page = ObjectRef::Page {
            user,
            slug: slug.clone(),
        };
        let told = slug.starts_with("site:")
            || access::can(db, Caller::Anonymous, &page, Role::Read, access::now()).await?;
        sqlx::query(
            "INSERT OR IGNORE INTO report_names (ticket_id, user_id, slug) VALUES (?, ?, ?)",
        )
        .bind(ticket)
        .bind(user)
        .bind(if told { &slug } else { "*" })
        .execute(db)
        .await?;
    }
    // Addresses that only some people can open. They name the member too, and a file, whose number tells nothing.
    let mut others = super::safety::linked_pages(db, where_).await?;
    others.extend(super::intimate::shared_pages(db, where_).await?);
    for (user, slug) in others {
        sqlx::query(
            "INSERT OR IGNORE INTO report_names (ticket_id, user_id, slug) VALUES (?, ?, ?)",
        )
        .bind(ticket)
        .bind(user)
        .bind(if slug.starts_with("file:") {
            &slug
        } else {
            "*"
        })
        .execute(db)
        .await?;
    }
    Ok(())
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
    /// The ticket's key, to the admins; there when the ticket is sealed.
    key_admins: Option<String>,
    head: Option<String>,
}

/// `$rest` is the end of the query.
macro_rules! tickets {
    ($rest:literal) => {
        concat!(
            "SELECT id, user_id IS NOT NULL AS member, contact, subject, status, updated_at, key_admins, head,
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
    let waiting = super::intimate::waiting(db).await?;
    if rows.is_empty() {
        return Ok(waiting + "<p class=\"hint\">no open tickets.</p>");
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
        "{waiting}<table><tr><th>ticket</th><th>status</th><th>last change</th></tr>{list}</table>"
    ))
}

/// What a slug names, for an admin. Never a link.
pub(super) fn place(slug: &str) -> String {
    if slug.is_empty() {
        return "their front page".into();
    }
    if let Some(file) = slug.strip_prefix("file:") {
        return format!(
            "a file in their drive, #{}, as its links open it. It is encrypted",
            esc(file)
        );
    }
    slug.strip_prefix("site:").map_or_else(
        || format!("their page <code>/p/{}</code>", esc(slug)),
        |site| format!("their site #{}", esc(site)),
    )
}

/// A report about a child. The owner of what it names hears nothing: a notice could warn a person whom the police
/// must find first.
async fn is_child_report(db: &SqlitePool, t: &Ticket) -> Result<bool, AppError> {
    Ok(super::policy::kind_of(&t.subject) == Some("child-abuse")
        || sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM safety_events WHERE ticket_id = ?1)
                 OR EXISTS (SELECT 1 FROM intimate_reports WHERE ticket_id = ?1 AND quiet)",
        )
        .bind(t.id)
        .fetch_one(db)
        .await?)
}

/// What a report points at, and a way to hide it without looking.
async fn points_at(db: &SqlitePool, t: &Ticket) -> Result<String, AppError> {
    if !super::policy::is_report(&t.subject) {
        return Ok(String::new());
    }
    let named: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT n.user_id, n.slug, u.handle FROM report_names n JOIN users u ON u.id = n.user_id
          WHERE n.ticket_id = ? ORDER BY u.handle, n.slug",
    )
    .bind(t.id)
    .fetch_all(db)
    .await?;
    let child = is_child_report(db, t).await?;
    let rules = if child {
        "<span class=\"hint\">The owner gets no notice.</span>".to_string()
    } else {
        let rules: String = RULES
            .iter()
            .map(|(k, words)| format!("<option value=\"{k}\">{}</option>", esc(words)))
            .collect();
        format!(
            "<select name=\"rule\" aria-label=\"which rule: the owner reads this\"><option value=\"{CHECK}\">no rule yet: we look at the report</option>{rules}<option value=\"{NONE}\">send no notice: a child is possibly in it, a notice can put a person in danger, or the police asked for this</option></select>"
        )
    };
    let mut list = String::new();
    for (user, slug, handle) in named {
        let what = if slug == "*" {
            "the member, not one page".to_string()
        } else if let Some(name) = slug.strip_prefix("gone:") {
            match name.strip_prefix("file:") {
                Some(file) => format!("a file in their drive, #{}, which they deleted", esc(file)),
                None => format!("their site {}, which they deleted", esc(name)),
            }
        } else if super::safety::held(db, user, &slug).await? {
            format!("{}. Held: nobody sees it", place(&slug))
        } else {
            let by_hand: Option<String> =
                sqlx::query_scalar("SELECT rule FROM hidden_pages WHERE user_id = ? AND slug = ?")
                    .bind(user)
                    .bind(&slug)
                    .fetch_optional(db)
                    .await?;
            let form = |button: &str| {
                format!(
                    "<form method=\"post\" action=\"/admin/ticket/{}/hide\" style=\"display:inline\">{rules} <button name=\"what\" value=\"{user}:{}\">{button}</button></form>",
                    t.id,
                    esc(&slug)
                )
            };
            match by_hand {
                None if super::safety::hidden(db, user, &slug).await? => {
                    format!("{}. Hidden: nobody sees it", place(&slug))
                }
                None => format!("{} {}", place(&slug), form("hide it, without looking")),
                Some(rule) if rule == CHECK && !child => format!(
                    "{}. Hidden: nobody sees it. When you know the rule, tell the owner: {}",
                    place(&slug),
                    form("send the rule")
                ),
                Some(_) => format!("{}. Hidden: nobody sees it", place(&slug)),
            }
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
    let user: Option<i64> = sqlx::query_scalar(
        "SELECT user_id FROM report_names WHERE ticket_id = ? AND user_id || ':' || slug = ? AND slug != '*' AND slug NOT LIKE 'gone:%'",
    )
    .bind(id)
    .bind(&what)
    .fetch_optional(&db)
    .await?;
    let (Some(user), Some((_, slug))) = (user, what.split_once(':')) else {
        return page(&db, me, &t, &bad("this report doesn't name that"), None).await;
    };
    let again: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM hidden_pages WHERE user_id = ? AND slug = ?)",
    )
    .bind(user)
    .bind(slug)
    .fetch_one(&db)
    .await?;
    // Its number, not its name: a page's name is its owner's words.
    record(
        &db,
        me,
        &if again {
            format!("name the rule for a page of member {user}, ticket {id}")
        } else {
            format!("hide a page of member {user}, ticket {id}")
        },
    )
    .await?;
    let sent_rule = sent(&body, "rule");
    // What a quiet report names is quiet while the report is (`kept_quiet`). Here `none` would stay after it.
    let covered: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM child_reports WHERE ticket_id = ?1)
             OR EXISTS (SELECT 1 FROM intimate_reports WHERE ticket_id = ?1 AND quiet)",
    )
    .bind(id)
    .fetch_one(&db)
    .await?;
    let rule = if sent_rule == NONE || (!covered && is_child_report(&db, &t).await?) {
        NONE
    } else {
        RULES
            .iter()
            .find(|(k, _)| *k == sent_rule)
            .map_or(CHECK, |(k, _)| k)
    };
    sqlx::query(
        "INSERT INTO hidden_pages (user_id, slug, rule) VALUES (?, ?, ?)
         ON CONFLICT (user_id, slug) DO UPDATE SET rule = excluded.rule WHERE rule != 'none'",
    )
    .bind(user)
    .bind(slug)
    .bind(rule)
    .execute(&db)
    .await?;
    super::notices::tell_now(&state).await;
    page(&db, me, &t, &good("hidden"), None).await
}

/// A ticket's page. `words`: the messages, once opened.
async fn page(
    db: &SqlitePool,
    me: &Session,
    t: &Ticket,
    note: &str,
    words: Option<String>,
) -> Result<Response, AppError> {
    let names = super::intimate::panel(db, t.id).await? + &points_at(db, t).await?;
    let words = words.unwrap_or_else(|| {
        format!(
            "<form method=\"post\" action=\"/admin/ticket/{}/open\"><input type=\"submit\" value=\"open it →\"></form>
<p class=\"hint\">Opening shows what was written, by whom, and any contact they left, this once. It is written down that you did, and whoever wrote it sees the day.</p>",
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
{reply}
<form method=\"post\" action=\"/admin/ticket/{id}/status\">
  <label for=\"status\">set status</label><select id=\"status\" name=\"status\">{options}</select>
{result}  <input type=\"submit\" value=\"update →\"></form>",
        id = t.id,
        nav = nav(),
        reply = if t.key_admins.is_some() {
            "<p class=\"hint\">Sealed: this server can't read it. Your own key opens it in your browser, and answering it comes after opening it.</p>".to_string()
        } else {
            format!(
                "<form method=\"post\" action=\"/admin/ticket/{}/reply\">
  <label for=\"reply\">reply</label><textarea id=\"reply\" name=\"body\" required></textarea>
  <input type=\"submit\" value=\"send reply →\"></form>",
                t.id
            )
        },
        result = match super::policy::kind_of(&t.subject) {
            Some(kind) =>
                super::results::question(kind, super::results::given(db, t.id).await?.as_deref()),
            None => String::new(),
        },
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
    page(&db, me, &Ticket::get(&db, id).await?, "", None).await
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
    record(&db, me, &format!("open ticket {id}")).await?;
    sqlx::query("INSERT OR IGNORE INTO ticket_openings (ticket_id, day) VALUES (?, date('now'))")
        .bind(id)
        .execute(&db)
        .await?;
    if let Some(key) = &t.key_admins {
        let max = state.0.config.limits.mail.guest_message_max_chars;
        let words = sealed_words(&db, me, &t, key, max).await?;
        return page(&db, me, &t, "", Some(words)).await;
    }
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
    page(&db, me, &t, "", Some(words)).await
}

/// A sealed ticket as it's stored, for the admin's browser to open.
async fn sealed_words(
    db: &SqlitePool,
    me: &Session,
    t: &Ticket,
    key: &str,
    max: usize,
) -> Result<String, AppError> {
    let list: String = messages(db, t.id)
        .await?
        .iter()
        .map(|m| {
            format!(
                "<div class=\"panel\"><strong>{}</strong> · {}<br><span data-sealed=\"{}\">sealed</span></div>",
                esc(&m.author),
                minute(m.created_at),
                esc(&m.body)
            )
        })
        .collect();
    Ok(format!(
        "{unlock}
<div id=\"sealed-ticket\" data-key=\"{key}\" data-head=\"{head}\">
<p id=\"ticket-state\" role=\"status\">Waiting for your key.</p>
<noscript><p class=\"err\">Sealed tickets open in your browser, which needs JavaScript for it.</p></noscript>
<h2 id=\"ticket-subject\"></h2><p id=\"ticket-contact\"></p>
{list}
<form method=\"post\" action=\"/admin/ticket/{id}/reply\" id=\"ticket-reply\" hidden>
  <label for=\"reply\">reply</label><textarea id=\"reply\" required maxlength=\"{max}\"></textarea>
  <input type=\"hidden\" name=\"sealed\"><input type=\"submit\" value=\"send reply →\"></form>
<details><summary>open it with the spare key</summary>
{SPARE_FORM}</details>
</div>
<script src=\"/tickets.mjs\" type=\"module\"></script>",
        // Keys made now wouldn't open what is already sealed.
        unlock = if me.data_pubkey.as_deref().is_none_or(str::is_empty) {
            "<p class=\"hint\">You have no encryption keys yet. <a href=\"/mail/keys\">Your encryption</a> makes them, for tickets from then on.</p>"
                .to_string()
        } else {
            super::unlock_panel(me)
        },
        key = esc(key),
        head = esc(t.head.as_deref().unwrap_or("")),
        id = t.id,
    ))
}

/// Give the spare key: the file and the phrase that opens it. Neither leaves the browser.
pub(super) const SPARE_FORM: &str = "<form id=\"spare-open\"><label for=\"spare-file\">the spare key's file</label><input type=\"file\" id=\"spare-file\" accept=\".asc\" required>
<label for=\"spare-phrase\">its twelve words</label><input id=\"spare-phrase\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" required>
<input type=\"submit\" value=\"use it →\"> <span id=\"spare-state\" role=\"status\"></span></form>";

async fn module() -> Response {
    use axum::response::IntoResponse as _;
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "text/javascript; charset=utf-8",
        )],
        include_str!("../../static-pages/tickets.mjs"),
    )
        .into_response()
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
    let max = state.0.config.limits.mail.guest_message_max_chars;
    if t.key_admins.is_some() {
        let text = sent(&body, "sealed");
        if !crate::ticket_seal::looks_sealed(&text, max) {
            let note = bad("this ticket is sealed: open it, and answer it there");
            return page(&db, me, &t, &note, None).await;
        }
        add_reply(&db, id, &text).await?;
        let t = Ticket::get(&db, id).await?;
        return page(&db, me, &t, &good("reply sent"), None).await;
    }
    let text = sent(&body, "body");
    if text.trim().is_empty() {
        return page(&db, me, &t, &bad("reply required"), None).await;
    }
    if js_len(&text) > max {
        let note = super::support::too_long_note(&state);
        return page(&db, me, &t, &note, None).await;
    }
    add_reply(&db, id, &text).await?;
    let t = Ticket::get(&db, id).await?;
    page(&db, me, &t, &good("reply sent"), None).await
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
        return page(&db, me, &t, &bad("invalid status"), None).await;
    }
    if let Some(kind) = super::policy::kind_of(&t.subject) {
        let result = sent(&body, "result");
        if super::results::is_result(&result) {
            let about_a_child: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM child_reports WHERE ticket_id = ?)",
            )
            .bind(id)
            .fetch_one(&db)
            .await?;
            super::results::note(&db, id, kind, &result).await?;
            if about_a_child && matches!(result.as_str(), "mistake" | "false") {
                super::notices::no_longer_quiet(&db, id).await?;
            }
            super::notices::tell_now(&state).await;
        } else if ends(&to) && super::results::given(&db, id).await?.is_none() {
            let note = bad("say first if the report was true");
            return page(&db, me, &t, &note, None).await;
        }
    }
    set_status(&db, id, &to).await?;
    let t = Ticket::get(&db, id).await?;
    page(&db, me, &t, &good("status set"), None).await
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

/// Whether a ticket with this status is finished.
pub(super) fn ends(status: &str) -> bool {
    matches!(status, "resolved" | "closed")
}

pub(super) async fn set_status(db: &SqlitePool, id: i64, status: &str) -> Result<(), AppError> {
    sqlx::query("UPDATE tickets SET status = ?, updated_at = unixepoch() WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(db)
        .await?;
    // The panel's API does not ask for a result, so a report that it closes has none that we know.
    let subject: Option<String> = sqlx::query_scalar("SELECT subject FROM tickets WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?;
    if ends(status)
        && let Some(kind) = super::policy::kind_of(&subject.unwrap_or_default())
        && super::results::given(db, id).await?.is_none()
    {
        super::results::note(db, id, kind, "unknown").await?;
    }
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
<p class=\"hint\">Each ticket opened and each act on a member, newest first, kept for a year. Nothing here can be edited or removed from this site. Members are given by number. <a href=\"/moderation\">What everyone sees of it</a>.</p>
<table class=\"stack\"><tr><th>when (UTC)</th><th>admin</th><th>what</th></tr>{list}</table>",
        nav(),
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(me), ""))
}

/// `/moderation`: how often admins looked and hid, for anyone to read. From the log itself, so it
/// covers the whole months the log still holds since it began: eleven at most.
async fn monthly(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "WITH RECURSIVE m(month) AS (
           SELECT date('now', 'start of month', '-1 month')
            UNION ALL
           SELECT date(month, '-1 month') FROM m
            WHERE month > date('now', 'start of month', '-11 months')
         )
         SELECT strftime('%Y-%m', month),
                (SELECT COUNT(DISTINCT did) FROM admin_log
                  WHERE did LIKE 'open ticket %' AND date(at, 'unixepoch', 'start of month') = month),
                (SELECT COUNT(*) FROM admin_log
                  WHERE did LIKE 'hide a page %' AND date(at, 'unixepoch', 'start of month') = month)
           FROM m
          WHERE month >= (SELECT date(installed_on, 'start of month') FROM _sqlx_migrations WHERE version = 47)",
    )
    .fetch_all(&state.db().await)
    .await?;
    let list: String = rows
        .iter()
        .map(|(month, opened, hidden)| {
            format!("<tr><td>{month}</td><td>{opened}</td><td>{hidden}</td></tr>")
        })
        .collect();
    let table = if list.is_empty() {
        "<p>The first whole month isn't over yet.</p>".to_string()
    } else {
        format!(
            "<table class=\"stack\"><tr><th>month (UTC)</th><th>tickets and reports opened</th><th>pages and sites hidden</th></tr>{list}</table>"
        )
    };
    let body = format!(
        "<h1>moderation, counted</h1>
<p>Admins see that a ticket or report exists, not its words, until they open it. Each opening is written down first, and so is each page or site they hide after a report. This counts both, up to a year back.</p>
{table}
<p class=\"hint\">Not counted here: what the machine holds after a report of child abuse, which nobody looks at, and what it hides after a report of an intimate image. See <a href=\"/privacy\">privacy</a>.</p>"
    );
    Ok(super::doc(
        "moderation",
        &body,
        StatusCode::OK,
        app.session.as_ref(),
        "",
    ))
}
