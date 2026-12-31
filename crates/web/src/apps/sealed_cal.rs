//! `/cal/sealed`: a member's own calendar, encrypted in their browser (`/sealed-cal.mjs`,
//! docs/design/OPERATOR-BLIND.md §3). A choice, because of what it costs: no page without
//! JavaScript, no feed for other calendar apps, nothing for Claude's connector.
//!
//! While it's on, nothing private is stored in the open on their own calendar ([`refused`]). Events
//! that are public, or shared with someone, stay as they are, since others read them. Turning it
//! on or off moves events one at a time, each in one step, so a closed browser loses nothing and
//! the page carries on where it stopped. Someone who has lost their keys can still stop, and lose
//! what was sealed.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use n3xu5_core::words;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::rows::row_json;
use super::{App, calendar};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;

/// The longest range `/api/cal/sealed` lists of everything else.
const RANGE: i64 = 62 * 86_400;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/cal/sealed", get(page))
        .route("/sealed-cal.mjs", get(module))
        .route("/api/cal/sealed", get(all))
        .route("/api/cal/sealed/turn", post(turn))
        .route("/api/cal/sealed/put", post(put))
        .route("/api/cal/sealed/out", post(out))
}

/// Whether the member keeps their own calendar sealed.
pub(crate) async fn is_on(db: &SqlitePool, user: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sealed_calendars WHERE user_id = ?)")
        .bind(user)
        .fetch_one(db)
        .await
}

/// Why an event can't be stored in the open, if it can't: it would be private, on a sealed calendar.
pub(crate) async fn refused(
    db: &SqlitePool,
    sess: &Session,
    project: &str,
    public: bool,
) -> sqlx::Result<Option<&'static str>> {
    let theirs = project == calendar::personal_project(sess);
    Ok(
        (theirs && !public && is_on(db, sess.user_id.0).await?).then_some(
            "your own calendar is sealed: private events are added at /cal/sealed, in your browser",
        ),
    )
}

const SEALED: &str = "<p class=\"note\"><strong>Your private events are sealed, so they aren't on this page.</strong> <a href=\"/cal/sealed\">See everything together →</a></p>\n";

/// The line `/cal` shows while it's on, since what's sealed isn't on that page. An event that has
/// just stopped being shared is private and still in the open, until their browser seals it.
pub(super) async fn banner(db: &SqlitePool, sess: &Session) -> sqlx::Result<&'static str> {
    if !is_on(db, sess.user_id.0).await? {
        return Ok("");
    }
    let left: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 {OPEN})"
    )))
    .bind(sess.user_id.0)
    .fetch_one(db)
    .await?;
    Ok(if left {
        "<p class=\"err\"><strong>Not every private event of yours is sealed yet.</strong> <a href=\"/cal/sealed\">Open your sealed calendar to finish →</a></p>\n"
    } else {
        SEALED
    })
}

/// The same for the month, where the browser puts the sealed events in their days
/// (`/sealed-cal.mjs`): the first moment of the month, the last one that the page shows, the zone.
pub(super) async fn in_month(
    db: &SqlitePool,
    sess: &Session,
    (month, to): (i64, i64),
    zone: &jiff::tz::TimeZone,
) -> sqlx::Result<String> {
    let line = banner(db, sess).await?;
    if line.is_empty() || !sess.js_enabled {
        return Ok(line.to_string());
    }
    let line = if line == SEALED {
        format!("<noscript>{SEALED}</noscript>")
    } else {
        line.to_string()
    };
    Ok(format!(
        "{line}{}
<p id=\"cal-sealed\" role=\"status\" data-month=\"{month}\" data-to=\"{to}\" data-zone=\"{}\" hidden></p>
<script src=\"/sealed-cal.mjs\" type=\"module\"></script>\n",
        super::unlock_panel(sess),
        zone.iana_name().unwrap_or("UTC"),
    ))
}

async fn module() -> Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../static-pages/sealed-cal.mjs"),
    )
        .into_response()
}

async fn page(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/cal/sealed"));
    };
    let any: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sealed_calendars WHERE user_id = ?1)
             OR EXISTS (SELECT 1 FROM sealed_events WHERE user_id = ?1)",
    )
    .bind(sess.user_id.0)
    .fetch_one(&state.db().await)
    .await?;
    let l = &state.0.config.limits;
    let form = format!(
        "<form id=\"sc-form\" hidden>
<h2 id=\"sc-form-head\">{new}</h2>
<label for=\"sc-title\">{title}</label><input id=\"sc-title\" required maxlength=\"{short}\">
<label for=\"sc-starts\">{starts}</label><input id=\"sc-starts\" type=\"datetime-local\" required>
<label for=\"sc-ends\">{ends}</label><input id=\"sc-ends\" type=\"datetime-local\">
<label for=\"sc-location\">{location}</label><input id=\"sc-location\" maxlength=\"{short}\">
<label for=\"sc-descr\">{descr}</label><textarea id=\"sc-descr\" maxlength=\"{long}\"></textarea>
<label for=\"sc-chat\">chat link (optional)</label><input id=\"sc-chat\" type=\"url\" maxlength=\"2000\">
<label for=\"sc-repeats\">{repeats}</label><select id=\"sc-repeats\"><option value=\"\">no</option><option>daily</option><option>weekly</option><option>monthly</option><option>yearly</option></select>
<input type=\"submit\" value=\"save it, sealed →\"> <button type=\"button\" id=\"sc-cancel\">{cancel}</button></form>",
        short = l.calendar.max_event_text_chars,
        long = l.mail.guest_message_max_chars,
        new = words::NEW_EVENT,
        title = words::TITLE,
        starts = words::STARTS,
        ends = words::ENDS,
        location = words::LOCATION,
        descr = words::DESCRIPTION,
        repeats = words::REPEATS,
        cancel = words::CANCEL,
    );
    let body = format!(
        "<h1>your sealed calendar</h1>
<p><a href=\"/cal\">← calendar</a></p>
{unlock}
<noscript><p class=\"err\">A sealed calendar opens in your browser, which needs JavaScript for it.</p></noscript>
<p id=\"sc-state\" role=\"status\"></p>
<section id=\"sc-off\" hidden>
<p>Your own calendar is stored as you type it: whoever runs this server, or reads a backup of it, could read it. Sealed, each private event is encrypted in your browser, times and repeats included, and nobody else can open it.</p>
<p><strong>What you'd lose, for your private events:</strong></p>
<ul>
<li>they show only on this page and in the month of your calendar, with JavaScript on;</li>
<li>your phone's calendar app stops getting them through your feed link;</li>
<li>Claude can't see or add them, and may take you to be free when you aren't;</li>
<li>your own RSVP to them, and which quest or event a task belongs to, aren't kept;</li>
<li>if you lose your keys, your password and your recovery phrase, they're gone, as your files would be.</li>
</ul>
<p class=\"hint\">Events you made public or shared with someone stay as they are, since others read them. Backups made before this keep the old copies until they age out. You can turn it off again at any time.</p>
<button type=\"button\" id=\"sc-on-go\">seal my calendar →</button>
</section>
<section id=\"sc-on\" hidden>
<div class=\"view-toggle\"><button type=\"button\" id=\"sc-back\">←</button> <strong id=\"sc-month\"></strong> <button type=\"button\" id=\"sc-next\">→</button> <button type=\"button\" id=\"sc-new\">+ {new}</button></div>
<p class=\"hint\" id=\"sc-zone\"></p>
{form}
<div id=\"sc-list\"></div>
<details><summary>stop sealing it</summary><p>Your private events are stored as you typed them again, on the ordinary calendar and in your feed.</p><button type=\"button\" id=\"sc-off-go\">stop sealing →</button></details>
</section>
{lost}
<script src=\"/sealed-cal.mjs\" type=\"module\"></script>",
        new = words::NEW_EVENT,
        unlock = super::unlock_panel(sess),
        lost = if any {
            "<details><summary>lost your keys?</summary><p>If neither your password nor your recovery phrase opens them, nobody can read your sealed events, us included. You can delete them all and go back to the ordinary calendar.</p><button type=\"button\" id=\"sc-drop\">delete my sealed events and stop sealing →</button></details>"
        } else {
            ""
        },
    );
    Ok(super::doc(
        "calendar",
        &body,
        StatusCode::OK,
        Some(sess),
        "",
    ))
}

/// The member's private events still stored in the open: on their own calendar, not public and
/// shared with nobody (a link that ended opens nothing). `?1` is the member.
const OPEN: &str = "FROM events e WHERE e.project = 'me:' || ?1 AND e.created_by = ?1
      AND e.visibility != 'public'
      AND NOT EXISTS (SELECT 1 FROM shares s
                       WHERE s.object_kind = 'event' AND s.object_id = CAST(e.id AS TEXT)
                         AND (s.expires_at IS NULL OR s.expires_at > unixepoch()))";

fn said(body: impl Into<String>) -> Response {
    let mut r = crate::util::json(StatusCode::OK, body.into());
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    r
}

/// What the desktop app asks for: the time between, and the zone where its repeats keep their clock time.
#[derive(serde::Deserialize)]
struct Between {
    from: Option<i64>,
    to: Option<i64>,
    tz: Option<String>,
}

/// `GET /api/cal/sealed?from=&to=&tz=`: whether it's on, everything sealed, what's still in the open to
/// seal, and what else the member sees between the two times.
async fn all(
    app: App,
    State(state): State<AppState>,
    Query(q): Query<Between>,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "no session"));
    };
    let db = state.db().await;
    let uid = sess.user_id.0;
    let on = is_on(&db, uid).await?;
    let sealed: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, body FROM sealed_events WHERE user_id = ? ORDER BY id")
            .bind(uid)
            .fetch_all(&db)
            .await?;
    let open: Vec<Value> = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT e.* {OPEN}")))
        .bind(uid)
        .fetch_all(&db)
        .await?
        .iter()
        .map(|r| {
            let row = row_json(r);
            json!({ "seen": sha256_hex(&row), "event": serde_json::from_str::<Value>(&row).unwrap_or_default() })
        })
        .collect();
    let from = q.from.unwrap_or(0);
    let to = q.to.unwrap_or(0).clamp(from, from.saturating_add(RANGE));
    let zone = (q.tz.as_deref())
        .and_then(|z| jiff::tz::TimeZone::get(z).ok())
        .unwrap_or_else(|| calendar::zone_set(sess));
    // Sealed or not: the desktop app shows a whole month from this one answer.
    let still: std::collections::HashSet<i64> = open
        .iter()
        .filter_map(|o| o["event"]["id"].as_i64())
        .collect();
    let others: Vec<Value> = calendar::occurrences(&db, sess, from, to, &zone)
        .await?
        .into_iter()
        .filter(|o| !still.contains(&o.id))
        .map(|o| {
            json!({ "id": o.id, "title": o.title, "location": o.location, "descr": o.descr,
                    "starts_at": o.starts_at, "ends_at": o.ends_at,
                    "calendar": if o.project.starts_with("me:") { "" } else { o.project.as_str() },
                    "mine": o.mine, "repeats": o.recurrence.unwrap_or_default(), "my_rsvp": o.rsvp })
        })
        .collect();
    let sealed: Vec<Value> = sealed
        .iter()
        .map(|(id, body)| json!({ "id": id, "body": body }))
        .collect();
    Ok(said(
        json!({ "on": on, "sealed": sealed, "open": open, "others": others }).to_string(),
    ))
}

/// The opening of every change here: the member, their JSON, from this site.
fn asked<'a>(
    app: &'a App,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(&'a Session, Value), Box<Response>> {
    let sess = super::json_session(app, headers)?;
    if !origin_ok(headers) {
        return Err(Box::new(
            AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response(),
        ));
    }
    Ok((sess, serde_json::from_slice(body).unwrap_or_default()))
}

fn bad(msg: &str) -> AppError {
    AppError::new(StatusCode::BAD_REQUEST, msg)
}

/// Turn it on or off. Moving the events is `put` and `out`, one each. Off with `drop` needs no key,
/// and deletes what is sealed.
async fn turn(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = match asked(&app, &headers, &body) {
        Ok(v) => v,
        Err(r) => return Ok(*r),
    };
    let sql = match b["on"].as_bool() {
        Some(true) if sess.data_pubkey.as_deref().is_none_or(str::is_empty) => {
            return Err(bad("you have no encryption keys yet"));
        }
        Some(true) => "INSERT OR IGNORE INTO sealed_calendars (user_id) VALUES (?)",
        Some(false) => "DELETE FROM sealed_calendars WHERE user_id = ?",
        None => return Err(bad("on: true or false")),
    };
    let db = state.db().await;
    let mut tx = db.begin().await?;
    sqlx::query(sql)
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await?;
    if b["on"] == false && b["drop"] == true {
        sqlx::query("DELETE FROM sealed_events WHERE user_id = ?")
            .bind(sess.user_id.0)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(said("{\"ok\":true}"))
}

/// Keep a sealed event: a new one, `id` for one kept before, or `was` for one that was in the open
/// until now, which goes in the same step, unless it has changed since the browser read it.
async fn put(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = match asked(&app, &headers, &body) {
        Ok(v) => v,
        Err(r) => return Ok(*r),
    };
    let uid = sess.user_id.0;
    let sealed = b["body"].as_str().unwrap_or("");
    // 4 bytes a character of every text field, and room for the times, padding and encoding.
    let l = &state.0.config.limits;
    let most = (l.mail.guest_message_max_chars + 2 * l.calendar.max_event_text_chars) * 8 + 4096;
    if sealed.len() < 40 || sealed.len() > most || !super::files::b64url_ok(sealed) {
        return Err(bad("body: a sealed event"));
    }
    let db = state.db().await;
    let mut tx = db.begin().await?;
    // The write comes first, so this and turning it off can't cross.
    let id: Option<i64> = match b["id"].as_i64() {
        Some(id) => {
            sqlx::query_scalar(
                "UPDATE sealed_events SET body = ?3 WHERE id = ?1 AND user_id = ?2
                    AND EXISTS (SELECT 1 FROM sealed_calendars WHERE user_id = ?2) RETURNING id",
            )
            .bind(id)
            .bind(uid)
            .bind(sealed)
            .fetch_optional(&mut *tx)
            .await?
        }
        None => {
            sqlx::query_scalar(
                "INSERT INTO sealed_events (user_id, body)
                 SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM sealed_calendars WHERE user_id = ?1) RETURNING id",
            )
            .bind(uid)
            .bind(sealed)
            .fetch_optional(&mut *tx)
            .await?
        }
    };
    let Some(id) = id else {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "your calendar isn't sealed any more, or that event is gone: open the page again",
        ));
    };
    if let Some(was) = b["was"].as_object() {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT e.* {OPEN} AND e.id = ?2"
        )))
        .bind(uid)
        .bind(was.get("id").and_then(Value::as_i64))
        .fetch_optional(&mut *tx)
        .await?;
        let same = row.is_some_and(|r| {
            was.get("seen").and_then(Value::as_str) == Some(sha256_hex(&row_json(&r)).as_str())
        });
        if !same {
            // Dropping the transaction takes the sealed copy back too.
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "that event changed meanwhile: open the page again",
            ));
        }
        sqlx::query("DELETE FROM events WHERE id = ?")
            .bind(was.get("id").and_then(Value::as_i64))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(said(json!({ "ok": true, "id": id }).to_string()))
}

/// Take a sealed event out: gone, or with `event`, into the open again in the same step, once
/// sealing is off.
async fn out(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = match asked(&app, &headers, &body) {
        Ok(v) => v,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let uid = sess.user_id.0;
    let event = b["event"].as_object();
    if event.is_some() {
        calendar::ensure_personal(&db, &calendar::personal_project(sess), sess).await?;
    }
    let mut tx = db.begin().await?;
    // The row goes first, so two of these at once can't both bring it back.
    let gone = sqlx::query("DELETE FROM sealed_events WHERE id = ? AND user_id = ?")
        .bind(b["id"].as_i64())
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::not_found());
    }
    if let Some(e) = event {
        let text = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
        let l = &state.0.config.limits;
        if let Some(why) =
            calendar::event_too_long(l, text("title"), text("location"), text("descr"))
        {
            return Err(bad(&why));
        }
        let Some(starts) = e.get("starts_at").and_then(Value::as_i64) else {
            return Err(bad("an event needs a start"));
        };
        let stored = sqlx::query(
            "INSERT INTO events (project, title, descr, location, starts_at, ends_at, visibility, chat_url, uid,
                                 created_by, type, duration_minutes, recurrence)
             SELECT 'me:' || ?1, ?2, ?3, ?4, ?5, ?6, 'crew', ?7, ?8, ?1, ?9, ?10, ?11
              WHERE NOT EXISTS (SELECT 1 FROM sealed_calendars WHERE user_id = ?1)",
        )
        .bind(uid)
        .bind(text("title"))
        .bind(text("descr"))
        .bind(text("location"))
        .bind(starts)
        .bind(e.get("ends_at").and_then(Value::as_i64))
        .bind(text("chat_url"))
        .bind(calendar::new_uid())
        .bind(calendar::one_of(e.get("type"), &calendar::TYPES).unwrap_or("event"))
        .bind(e.get("duration_minutes").and_then(Value::as_i64))
        .bind(calendar::one_of(e.get("recurrence"), &calendar::RECURRENCES))
        .execute(&mut *tx)
        .await?;
        if stored.rows_affected() == 0 {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "your calendar is sealed: open the page again",
            ));
        }
    }
    tx.commit().await?;
    Ok(said("{\"ok\":true}"))
}
