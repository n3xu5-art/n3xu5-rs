//! `/support`: tickets anyone can open, signed in or not (RS-28). A bug report shouldn't need an
//! account, so guests get a private token URL to come back to; nothing else identifies them.
//! Byte-identical to the reference's `ticketForm` / `ticketSubmit` / `ticketThreadPage` /
//! `ticketThread`. These pages never show the app nav (the reference passes no session).

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use n3xu5_core::Role;
use n3xu5_core::policy::js_len;
use sqlx::SqlitePool;

use super::{App, esc};
use crate::ClientIp;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::Bucket;
use crate::state::AppState;
use crate::util::is_form;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/support", any(submit))
        .route("/support/t/{*rest}", any(thread))
}

fn doc(title: &str, body: &str, status: StatusCode) -> Response {
    super::doc(title, body, status, None, "")
}

fn form(body: &[u8]) -> BTreeMap<String, String> {
    crate::util::form_pairs(body).into_iter().collect()
}

/// `ticketForm(f, note)`.
/// The note shown when a message is over the operator's guest-message limit.
pub(crate) fn too_long_note(state: &AppState) -> String {
    format!(
        "<p class=\"err\">that message is too long ({} characters at most)</p>",
        crate::util::thousands(state.0.config.limits.mail.guest_message_max_chars)
    )
}

fn ticket_form(f: &BTreeMap<String, String>, note: &str) -> Response {
    let v = |k: &str| esc(f.get(k).map_or("", String::as_str));
    doc(
        "support",
        &format!(
            "<h1>support</h1>
{note}
<form method=\"post\" action=\"/support\">
  <label>subject</label><input aria-label=\"subject\" name=\"subject\" required value=\"{}\">
  <label>what's going on</label><textarea aria-label=\"what's going on\" name=\"body\" required>{}</textarea>
  <label>contact (optional — Signal, an email, whatever you check)</label><input aria-label=\"contact (optional — Signal, an email, whatever you check)\" name=\"contact\" value=\"{}\">
  <input type=\"submit\" value=\"submit →\"></form>
<p class=\"hint\">Already have a ticket link? Just open it — it's your own private thread, no login needed.</p>",
            v("subject"),
            v("body"),
            v("contact")
        ),
        StatusCode::OK,
    )
}

async fn submit(
    app: App,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let empty = BTreeMap::new();
    if method == Method::GET {
        return Ok(ticket_form(&empty, ""));
    }
    if method != Method::POST {
        return Ok((
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, POST")],
            "method not allowed",
        )
            .into_response());
    }
    if !origin_ok(&headers) {
        return Ok(ticket_form(&empty, "<p class=\"err\">bad origin</p>"));
    }
    if !state.limiters().await.allow(Bucket::Msg, &ip) {
        return Ok(ticket_form(&empty, "<p class=\"err\">slow down.</p>"));
    }
    if !is_form(&headers) {
        return Err(AppError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "send this as a form",
        ));
    }
    let f = form(&body);
    let field = |k: &str| f.get(k).map_or("", String::as_str);
    if field("subject").is_empty() || field("body").is_empty() {
        return Ok(ticket_form(
            &f,
            "<p class=\"err\">subject and description required</p>",
        ));
    }
    if ["subject", "body", "contact"]
        .iter()
        .any(|k| js_len(field(k)) > state.0.config.limits.mail.guest_message_max_chars)
    {
        return Ok(ticket_form(&f, &too_long_note(&state)));
    }
    let token = crate::idp::new_token();
    let db = state.db().await;
    let ticket_id: i64 = sqlx::query_scalar(
        "INSERT INTO tickets (token, user_id, contact, subject) VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(&token)
    .bind(app.session.as_ref().map(|s| s.user_id.0))
    .bind(field("contact"))
    .bind(field("subject"))
    .fetch_one(&db)
    .await?;
    sqlx::query("INSERT INTO ticket_messages (ticket_id, author, body) VALUES (?, ?, ?)")
        .bind(ticket_id)
        .bind(app.session.as_ref().map_or("guest", |s| s.handle.as_str()))
        .bind(field("body"))
        .execute(&db)
        .await?;
    let origin = state.origin(app.site.domain());
    Ok(doc(
        "support — submitted",
        &format!(
            "<h1>submitted ✓</h1>
<p class=\"ok\">Bookmark this link — it's the only way back to this thread if you're not logged in:</p>
<p><a href=\"/support/t/{token}\">{}/support/t/{token}</a></p>
<p><a href=\"/support\">submit another</a></p>",
            esc(&origin)
        ),
        StatusCode::OK,
    ))
}

#[derive(sqlx::FromRow)]
struct Ticket {
    id: i64,
    token: String,
    subject: String,
    status: String,
}

#[derive(sqlx::FromRow)]
struct Message {
    author: String,
    body: String,
    created_at: i64,
}

/// `new Date(t * 1000).toISOString().slice(0, 16).replace('T', ' ')`.
fn minute(t: i64) -> String {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60
    )
}

async fn messages(db: &SqlitePool, ticket_id: i64) -> sqlx::Result<Vec<Message>> {
    sqlx::query_as(
        "SELECT author, body, created_at FROM ticket_messages WHERE ticket_id = ? ORDER BY created_at",
    )
    .bind(ticket_id)
    .fetch_all(db)
    .await
}

/// `ticketThreadPage(ticket, messages, isAdmin, note)`.
fn thread_page(ticket: &Ticket, msgs: &[Message], is_admin: bool, note: &str) -> Response {
    let list: String = msgs
        .iter()
        .map(|m| {
            format!(
                "<div class=\"panel\"><strong>{}</strong> · {}<br>{}</div>",
                esc(&m.author),
                minute(m.created_at),
                esc(&m.body).replace('\n', "<br>")
            )
        })
        .collect();
    let admin = if is_admin {
        let opt = |s: &str| {
            format!(
                "<option{}>{s}</option>",
                if ticket.status == s { " selected" } else { "" }
            )
        };
        format!(
            "<h2>admin</h2>
<form method=\"post\" action=\"/support/t/{}/status\">
  <label>set status</label><select aria-label=\"set status\" name=\"status\">
    {}
    {}
    {}
    {}
  </select>
  <input type=\"submit\" value=\"update →\"></form>",
            ticket.token,
            opt("open"),
            opt("in_progress"),
            opt("resolved"),
            opt("closed")
        )
    } else {
        String::new()
    };
    doc(
        &format!("support — {}", ticket.subject),
        &format!(
            "<h1>{}</h1>
<p class=\"hint\">status: <strong>{}</strong></p>
{note}
{list}
<form method=\"post\" action=\"/support/t/{}/reply\">
  <label>reply</label><textarea aria-label=\"reply\" name=\"body\" required></textarea>
  <input type=\"submit\" value=\"send reply →\"></form>
{admin}",
            esc(&ticket.subject),
            esc(&ticket.status),
            ticket.token
        ),
        StatusCode::OK,
    )
}

async fn thread(
    app: App,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let path = uri.path();
    // `url.pathname.split('/')[3] || ''`
    let token = path.split('/').nth(3).unwrap_or("");
    let db = state.db().await;
    let ticket: Option<Ticket> =
        sqlx::query_as("SELECT id, token, subject, status FROM tickets WHERE token = ?")
            .bind(token)
            .fetch_optional(&db)
            .await?;
    let Some(ticket) = ticket else {
        return Ok(doc(
            "support",
            "<h1>support</h1><p class=\"err\">no such ticket.</p>",
            StatusCode::NOT_FOUND,
        ));
    };
    let is_admin = app.session.as_ref().is_some_and(|s| s.role == Role::Admin);
    if method == Method::POST && path.ends_with("/reply") {
        if !origin_ok(&headers) {
            return Ok(doc(
                "support",
                "<p class=\"err\">bad origin</p>",
                StatusCode::FORBIDDEN,
            ));
        }
        if !state.limiters().await.allow(Bucket::Msg, &ip) {
            let msgs = messages(&db, ticket.id).await?;
            return Ok(thread_page(
                &ticket,
                &msgs,
                is_admin,
                "<p class=\"err\">slow down.</p>",
            ));
        }
        if !is_form(&headers) {
            return Err(AppError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "send this as a form",
            ));
        }
        let f = form(&body);
        let text = f.get("body").map_or("", String::as_str);
        if text.is_empty() {
            let msgs = messages(&db, ticket.id).await?;
            return Ok(thread_page(
                &ticket,
                &msgs,
                is_admin,
                "<p class=\"err\">reply required</p>",
            ));
        }
        if js_len(text) > state.0.config.limits.mail.guest_message_max_chars {
            let msgs = messages(&db, ticket.id).await?;
            return Ok(thread_page(
                &ticket,
                &msgs,
                is_admin,
                &too_long_note(&state),
            ));
        }
        let author = if is_admin {
            "admin"
        } else {
            app.session.as_ref().map_or("guest", |s| s.handle.as_str())
        };
        sqlx::query("INSERT INTO ticket_messages (ticket_id, author, body) VALUES (?, ?, ?)")
            .bind(ticket.id)
            .bind(author)
            .bind(text)
            .execute(&db)
            .await?;
        sqlx::query(
            "UPDATE tickets SET updated_at = unixepoch(),
                    status = CASE WHEN status = 'resolved' THEN 'open' ELSE status END
              WHERE id = ?",
        )
        .bind(ticket.id)
        .execute(&db)
        .await?;
    }
    if method == Method::POST && path.ends_with("/status") {
        if !is_admin {
            return Ok(doc(
                "support",
                "<p class=\"err\">admin only</p>",
                StatusCode::FORBIDDEN,
            ));
        }
        if !origin_ok(&headers) {
            return Ok(doc(
                "support",
                "<p class=\"err\">bad origin</p>",
                StatusCode::FORBIDDEN,
            ));
        }
        if !is_form(&headers) {
            return Err(AppError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "send this as a form",
            ));
        }
        let f = form(&body);
        let status = f.get("status").map_or("", String::as_str);
        if matches!(status, "open" | "in_progress" | "resolved" | "closed") {
            sqlx::query("UPDATE tickets SET status = ?, updated_at = unixepoch() WHERE id = ?")
                .bind(status)
                .bind(ticket.id)
                .execute(&db)
                .await?;
        }
    }
    let fresh: Ticket =
        sqlx::query_as("SELECT id, token, subject, status FROM tickets WHERE id = ?")
            .bind(ticket.id)
            .fetch_one(&db)
            .await?;
    let msgs = messages(&db, ticket.id).await?;
    Ok(thread_page(&fresh, &msgs, is_admin, ""))
}

#[cfg(test)]
mod tests {
    use super::minute;

    #[test]
    fn minute_matches_to_iso_string() {
        assert_eq!(minute(0), "1970-01-01 00:00");
        assert_eq!(minute(1_761_782_399), "2025-10-29 23:59");
        assert_eq!(minute(951_782_400), "2000-02-29 00:00");
    }
}
