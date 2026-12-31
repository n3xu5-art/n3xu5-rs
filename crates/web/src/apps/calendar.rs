//! `/cal`, the `.ics` feeds and `/api/cal/*` (RS-26), byte-identical to the reference's
//! `calWeb` (month grid, list, create, RSVP, feed-link regeneration), `eventICS` / `feedICS` /
//! `myFeedICS` and the JSON calendar API.
//!
//! Times are UTC epoch seconds, laid out with `super::jsdate` (JavaScript's `Date` rules,
//! including its month overflow, which recurrence expansion depends on). Who may see or change
//! what is `crate::access` (RS-145, D-57): a calendar's people hold a share on it (the crew, as
//! `crew:<project>` grants were, backfilled by migration 0038), and being an admin adds nothing
//! (docs/design/OPERATOR-BLIND.md §3), a public event has an `anyone` share. Changing who sees an
//! event goes through `access` too, from its share sheet (`super::share`) or the JSON API. The
//! reference-shaped output still shows the old columns until RS-145 step 6.
//!
//! Dynamic SQL here (`AssertSqlSafe`) only ever interpolates constants: [`EV_COLS`], `?`
//! placeholders, and column names from this file. Request values are always bound.
//!
//! The API returns `SELECT *` rows, so it goes through `super::rows` (column order, stored
//! types). `/cal/login` and `/cal/logout` are the IdP sign-in routes.
//!
//! This is the parity baseline, not the target. The rebuilt time model is in
//! `docs/design/TIME.md`. Note that `full-moon` and `new-moon` step a calendar month, exactly
//! as the reference does; no moon is computed.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use n3xu5_core::{policy::js_len, when, words};
use serde_json::{Map, Value};
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, Sqlite};

use super::jsdate;
use super::rows::{self, row_json, row_json_with, rows_json};
use super::{App, esc, sealed_cal};
use crate::access::{self, Binds, Caller, Kind, ObjectRef, Role as AccessRole};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;
use crate::util::json;

mod change;
mod radial;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/cal", any(web))
        .route("/cal/", any(web))
        .route("/cal/{*rest}", any(web))
        .route("/api/cal/events", get(api_events))
        .route(
            "/api/cal/event",
            get(api_event_get)
                .post(api_event_create)
                .put(api_event_update)
                .delete(api_event_delete),
        )
        .route("/api/cal/action", post(api_action))
        .route("/api/cal/projects", get(api_projects))
        .route("/api/cal/share", post(api_share))
        .route("/api/cal/unshare", post(api_unshare))
}

pub(super) const TYPES: [&str; 4] = ["task", "event", "quest", "ritual"];
pub(super) const RECURRENCES: [&str; 6] = [
    "daily",
    "weekly",
    "monthly",
    "yearly",
    "full-moon",
    "new-moon",
];
const MONTHS: [&str; 13] = [
    "", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

// ── shared rules ──────────────────────────────────────────────────────────────────────────

/// Every member's own calendar: a project of one, so events need nothing new. Its `crew` events
/// are only theirs, and admins don't get in by being crew everywhere.
fn personal(user_id: i64) -> String {
    format!("me:{user_id}")
}

/// The project row a personal event hangs from, made the first time it's needed.
pub(super) async fn ensure_personal(
    db: &SqlitePool,
    project: &str,
    sess: &Session,
) -> Result<(), AppError> {
    if project == personal(sess.user_id.0) {
        sqlx::query("INSERT OR IGNORE INTO projects (id, name) VALUES (?, ?)")
            .bind(project)
            .bind(format!("{}'s calendar", sess.handle))
            .execute(db)
            .await?;
    }
    Ok(())
}

// Event titles and locations are bounded (audit 2026-11-11 §3.8) by
// `limits.calendar.max_event_text_chars`; the description shares the guest-message limit,
// counted as RS-98 counts it (UTF-16 units, JS string length).

fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub(super) fn event_too_long(
    l: &crate::limits::Limits,
    title: &str,
    location: &str,
    descr: &str,
) -> Option<String> {
    let field = |name: &str, v: &str, max: usize| {
        (js_len(v) > max).then(|| {
            format!(
                "that {name} is too long ({} characters at most)",
                grouped(max)
            )
        })
    };
    let most = l.calendar.max_event_text_chars;
    field("title", title, most)
        .or_else(|| field("location", location, most))
        .or_else(|| field("description", descr, l.mail.guest_message_max_chars))
}

/// `userProjectIds`: the calendars the member may add to.
async fn project_ids(db: &SqlitePool, user_id: i64) -> Result<Vec<String>, AppError> {
    // Those shared with them to write (the crew), then their own.
    let sql = format!(
        "SELECT p.id FROM projects p WHERE p.id != 'me:' || ?1 AND {} >= 3 ORDER BY p.id",
        access::role_sql(Kind::Calendar)
    );
    let mut ids: Vec<String> = Binds::new(Caller::Member(user_id), now())
        .bind(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)))
        .fetch_all(db)
        .await?;
    ids.push(personal(user_id));
    Ok(ids)
}

/// `isProjectCrew`: may write to the calendar (its crew, or the owner of a personal one).
async fn is_crew(db: &SqlitePool, sess: Option<&Session>, project: &str) -> Result<bool, AppError> {
    let Some(s) = sess else { return Ok(false) };
    if project == personal(s.user_id.0) {
        // Their own, even before its row is made.
        return Ok(true);
    }
    Ok(access::can(
        db,
        Caller::of(Some(s)),
        &ObjectRef::Calendar(project.to_string()),
        AccessRole::Write,
        now(),
    )
    .await?)
}

/// `'evt-' + randToken().slice(0, 16) + '@n3xu5.art'`.
pub(super) fn new_uid() -> String {
    let t = crate::idp::new_token();
    format!("evt-{}@n3xu5.art", &t[..16])
}

fn now() -> i64 {
    crate::util::now_secs() as i64
}

fn pad(n: i64) -> String {
    format!("{n:02}")
}

/// `fmtWhen`, honouring the member's clock preference (RS-83): `HH:MM` with `clock_24h`, else
/// `h:MM am`/`h:MM pm` (12 am for midnight, 12 pm for noon, no leading zero on the hour).
/// RS-91 wraps it in a `<time data-unix>` so `static/js/datefmt.mjs` can restyle it.
fn fmt_when(secs: i64, clock_24h: bool, zone: &TimeZone) -> String {
    let at = Timestamp::from_second(secs).unwrap_or_default();
    let how = if clock_24h {
        "%Y-%m-%d %H:%M %Z"
    } else {
        "%Y-%m-%d %-I:%M %P %Z"
    };
    let text = at.to_zoned_datetime(zone.clone()).strftime(how).to_string();
    format!("<time data-unix=\"{secs}\">{text}</time>")
}

/// Whether the member has a live feed link (its `link` share; SHARING §4.2).
async fn has_feed(db: &SqlitePool, user_id: i64) -> Result<bool, AppError> {
    Ok(access::has_link(db, Kind::Feed, &user_id.to_string(), now()).await?)
}

/// A stored feed value that is already a hash: 64 lowercase hex. A link itself is 43 characters
/// of base64url (`idp::new_token`), so the two can't be mistaken for each other.
fn is_feed_hash(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Startup: replace every feed link still stored as it is with its SHA-256, so links already
/// pasted into calendar apps keep working and none stays readable in the database. Runs before
/// the first request and does nothing once every row is a hash.
pub async fn hash_feed_tokens(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, cal_token FROM users WHERE cal_token IS NOT NULL AND cal_token != ''",
    )
    .fetch_all(db)
    .await?;
    let mut n = 0;
    for (id, v) in rows.into_iter().filter(|(_, v)| !is_feed_hash(v)) {
        sqlx::query("UPDATE users SET cal_token = ? WHERE id = ? AND cal_token = ?")
            .bind(sha256_hex(&v))
            .bind(id)
            .bind(&v)
            .execute(db)
            .await?;
        n += 1;
    }
    Ok(n)
}

fn query_param(uri: &axum::http::Uri, key: &str) -> Option<String> {
    crate::util::query_pairs(uri)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

// ── events as the pages see them ──────────────────────────────────────────────────────────

#[derive(sqlx::FromRow, Clone)]
struct Ev {
    id: i64,
    project: String,
    title: String,
    descr: String,
    location: String,
    starts_at: i64,
    ends_at: Option<i64>,
    visibility: String,
    chat_url: String,
    uid: String,
    #[sqlx(rename = "type")]
    kind: String,
    recurrence: Option<String>,
}

const EV_COLS: &str = "id, project, title, descr, location, starts_at, ends_at, visibility, chat_url, uid, type, recurrence";

/// The times that `ev` is on in `[from, to]`, for somebody in `zone`: itself, or its repeats.
fn expand(ev: &Ev, from: i64, to: i64, zone: &TimeZone) -> Vec<Ev> {
    let ends = ev.ends_at.filter(|&e| e != 0);
    let lasts = ends.map_or(0, |e| e.saturating_sub(ev.starts_at).max(0));
    let rule = ev.recurrence.as_deref().unwrap_or("");
    when::starts((ev.starts_at, lasts), rule, (from, to), zone)
        .into_iter()
        .map(|at| Ev {
            starts_at: at,
            ends_at: ends.map(|_| at + lasts),
            ..ev.clone()
        })
        .collect()
}

/// The member's time zone: their setting, or what `datefmt.mjs` says of their browser (`tz`). UTC
/// without both. `true` if the page still asks the browser.
fn zone_of(uri: &axum::http::Uri, sess: &Session) -> (TimeZone, bool) {
    if let Ok(zone) = TimeZone::get(&sess.time_zone) {
        return (zone, false);
    }
    let said = query_param(uri, "tz").and_then(|z| TimeZone::get(&z).ok());
    (said.unwrap_or(TimeZone::UTC), true)
}

/// The same where no page asks: the member's setting, else UTC.
pub(crate) fn zone_set(sess: &Session) -> TimeZone {
    TimeZone::get(&sess.time_zone).unwrap_or(TimeZone::UTC)
}

/// Where the script looks if the page asks the browser for its time zone.
const ASK_ZONE: &str = "<span hidden data-ask-zone></span>";

/// The first moment of a day there.
fn day_starts(day: Date, zone: &TimeZone) -> i64 {
    when::seconds(day.to_datetime(Time::midnight()), zone).unwrap_or_default()
}

/// Who sees which events is `access` (RS-145): the owner, the calendar's people, shares on the
/// event. Every list and feed uses [`access::role_sql`] and a
/// single read [`may_see`], the same expression, so a list and a single read can't disagree
/// (D-57 finding 1).
async fn may_see(db: &SqlitePool, sess: Option<&Session>, id: i64) -> Result<bool, AppError> {
    Ok(access::can(
        db,
        Caller::of(sess),
        &ObjectRef::Event(id),
        AccessRole::Read,
        now(),
    )
    .await?)
}

/// The events `caller` may see, with extra conditions on `events` (bare `?`s) and their binds.
async fn visible(
    db: &SqlitePool,
    caller: Caller<'_>,
    cond: &str,
    binds: &[i64],
) -> Result<Vec<Ev>, AppError> {
    // The access expression uses `?1` to `?3`; the condition's own `?`s become `?4` on, since a
    // bare `?` after numbered ones isn't numbered the same way by SQLite and by sqlx.
    let mut n = 3;
    let cond: String = cond
        .chars()
        .map(|c| {
            if c == '?' {
                n += 1;
                format!("?{n}")
            } else {
                c.to_string()
            }
        })
        .collect();
    let sql = format!(
        "SELECT {EV_COLS} FROM events e WHERE {} >= 1 {cond} ORDER BY starts_at",
        access::role_sql(Kind::Event)
    );
    let mut q =
        Binds::new(caller, now()).bind_as(sqlx::query_as::<_, Ev>(sqlx::AssertSqlSafe(sql)));
    for b in binds {
        q = q.bind(b);
    }
    Ok(q.fetch_all(db).await?)
}

// ── the pages ─────────────────────────────────────────────────────────────────────────────

fn cal_page(body: &str, status: StatusCode, sess: Option<&Session>) -> Response {
    super::doc("calendar", body, status, sess, "")
}

/// The calendar page's own display form (RS-91): the same fields as `/settings`, posting there
/// and coming back to `/cal`.
fn display_form(sess: &Session) -> String {
    format!(
        "<details class=\"display-prefs\"><summary>display</summary>
<form method=\"post\" action=\"/settings\">
<input type=\"hidden\" name=\"return\" value=\"/cal\">
{}
<input type=\"submit\" value=\"save\">
</form></details>",
        super::settings::fields_html(&super::settings::DisplayPrefs::from_session(sess)),
    )
}

async fn web(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let path = uri.path();
    let db = state.db().await;
    let origin = state.origin(app.site.domain());
    if path.ends_with(".ics") {
        if path.starts_with("/cal/event/") {
            return event_ics(&db, app.session.as_ref(), path, &origin).await;
        }
        if path.starts_with("/cal/me/") {
            return my_feed_ics(&db, path, &origin).await;
        }
        if path.starts_with("/cal/") {
            return feed_ics(&db, path, &origin).await;
        }
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/cal"));
    };
    if method == Method::POST {
        let form = || -> std::collections::HashMap<String, String> {
            let mut f = std::collections::HashMap::new();
            for (k, v) in crate::util::form_pairs(&body) {
                f.insert(k, v);
            }
            f
        };
        match path {
            "/cal/event" => {
                return create(&db, &state.0.config.limits, sess, &headers, form()).await;
            }
            "/cal/action" => return action(&db, sess, &headers, form()).await,
            "/cal/change" => {
                return change::save(&db, &state.0.config.limits, sess, &headers, form()).await;
            }
            "/cal/delete" => return change::delete(&db, sess, &headers, form()).await,
            _ => {}
        }
    }
    if path == "/cal/change" {
        return change::page(&db, &uri, sess).await;
    }
    if query_param(&uri, "view").as_deref() == Some("list") {
        return list(&db, &uri, sess).await;
    }
    if query_param(&uri, "view").as_deref() == Some("radial") {
        return radial::page(&db, &uri, sess).await;
    }
    month(&db, &uri, sess).await
}

async fn month(
    db: &SqlitePool,
    uri: &axum::http::Uri,
    sess: &Session,
) -> Result<Response, AppError> {
    let (zone, ask) = zone_of(uri, sess);
    let today = when::civil(now(), &zone).unwrap_or_default().date();
    let int = |k: &str| query_param(uri, k).and_then(|v| v.trim().parse::<i16>().ok());
    // What is no month shows this one.
    let first = Date::new(
        int("y").unwrap_or(today.year()),
        int("m").map_or(today.month(), |m| i8::try_from(m).unwrap_or_default()),
        1,
    )
    .ok()
    .filter(|d| (1..=9998).contains(&d.year()))
    .unwrap_or(today.first_of_month());
    let (y, m) = (first.year(), i64::from(first.month()));
    // RS-83/RS-91: a week starts on any day (0 = Sunday); the grid always starts on the first
    // day of the week on or before the 1st.
    let weekday = i64::from(first.weekday().to_sunday_zero_offset());
    let offset = (weekday - sess.week_start).rem_euclid(7);
    let day = |n: i64| first.saturating_add((n - offset).days());
    let (grid_start, grid_end) = (day_starts(day(0), &zone), day_starts(day(42), &zone) - 1);
    let rows = visible(
        db,
        Caller::of(Some(sess)),
        "AND starts_at <= ?",
        &[grid_end],
    )
    .await?;
    let expanded: Vec<Ev> = rows
        .iter()
        .flat_map(|ev| expand(ev, grid_start, grid_end, &zone))
        .collect();
    let mut by_day: std::collections::HashMap<Date, Vec<&Ev>> = std::collections::HashMap::new();
    for ev in &expanded {
        if let Some(at) = when::civil(ev.starts_at, &zone) {
            by_day.entry(at.date()).or_default().push(ev);
        }
    }
    let mut grid = String::new();
    for i in 0..42 {
        let d = day(i);
        let mut cls = vec!["cd"];
        if d.month() != first.month() {
            cls.push("empty");
        }
        if d == today {
            cls.push("today");
        }
        let evts: String = by_day
            .get(&d)
            .map(|evs| {
                evs.iter()
                    .map(|ev| {
                        let recurring = ev.recurrence.as_deref().is_some_and(|r| !r.is_empty());
                        format!(
                            "<a class=\"de{}\" href=\"/cal/?view=list&y={}&m={}{}\" title=\"{t}\" data-at=\"{}\" dir=\"auto\">{t}</a>",
                            if ev.visibility == "public" { " pub" } else { "" },
                            // The day's own month: the grid also shows days of the months beside it.
                            d.year(),
                            d.month(),
                            if recurring { String::new() } else { format!("#e{}", ev.id) },
                            ev.starts_at,
                            t = esc(&ev.title),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        grid.push_str(&format!(
            "<div class=\"{}\"><div class=\"dn\" data-unix=\"{}\">{}</div>{evts}</div>",
            cls.join(" "),
            day_starts(d, &zone),
            d.day()
        ));
    }
    let (prev_m, prev_y) = if m == 1 { (12, y - 1) } else { (m - 1, y) };
    let (next_m, next_y) = if m == 12 { (1, y + 1) } else { (m + 1, y) };
    let name = |i: i64| {
        usize::try_from(i)
            .ok()
            .and_then(|i| MONTHS.get(i).copied())
            .unwrap_or("undefined")
    };
    let note = match query_param(uri, "msg").filter(|s| !s.is_empty()) {
        Some(msg) => format!("<p class=\"ok\">{}</p>", esc(&msg)),
        None => String::new(),
    };
    // RS-83/RS-91: the header follows the member's week start (0 = Sunday).
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let day_order: Vec<&str> = (0..7)
        .map(|i| DAYS[((sess.week_start as usize) + i) % 7])
        .collect();
    let header: String = day_order
        .iter()
        .map(|d| format!("<div class=\"ch\">{d}</div>"))
        .collect();
    let body = format!(
        "<style>.wrap{{max-width:980px}}</style><h1>calendar — {handle}</h1>
{note}
{sealed}<a class=\"cta add-event\" href=\"/cal/?view=list#new-event\">+ {new}</a>
<div class=\"view-toggle\"><a class=\"active\" href=\"/cal/?view=month&y={y}&m={m}\">month</a> <a href=\"/cal/?view=list\">list</a> <a href=\"/cal/?view=radial&z=month&y={y}&m={m}\">radial</a></div>
{FEED_HINT}
<div class=\"cal-nav\">
  <a href=\"/cal/?view=month&y={prev_y}&m={prev_m}\">← {prev_name} {prev_y}</a>
  <span class=\"cal-now\"><span class=\"month-label\">{month_name} {y}</span> <a href=\"/cal/?view=month\">{today}</a></span>
  <a href=\"/cal/?view=month&y={next_y}&m={next_m}\">{next_name} {next_y} →</a>
</div>
<div class=\"cal-grid\">
  {header}
  {grid}
</div>
{ask}
<p class=\"hint\">click an event to see details and RSVP · <a href=\"/cal/?view=list\">list view with full details →</a></p>
{display}",
        ask = if ask { ASK_ZONE } else { "" },
        new = words::NEW_EVENT,
        sealed = sealed_cal::in_month(db, sess, (day_starts(first, &zone), grid_end), &zone).await?,
        handle = esc(&sess.handle),
        prev_name = name(prev_m),
        month_name = radial::MONTH_NAMES_LONG[(m - 1) as usize],
        today = words::TODAY,
        next_name = name(next_m),
        display = display_form(sess),
    );
    Ok(cal_page(&body, StatusCode::OK, Some(sess)))
}

/// The line on the month and radial views that leads to the feed box. That box is only on the
/// list view, which phones never land on by themselves (hand test, 12-23).
const FEED_HINT: &str = "<p class=\"hint feed-hint\"><a href=\"/cal/?view=list#feed\">get these events in your phone or calendar app →</a></p>";

async fn list(
    db: &SqlitePool,
    uri: &axum::http::Uri,
    sess: &Session,
) -> Result<Response, AppError> {
    let mine = project_ids(db, sess.user_id.0).await?;
    let (zone, ask) = zone_of(uri, sess);
    let grid_y = query_param(uri, "y").and_then(|v| jsdate::parse_int(&v));
    let grid_m = query_param(uri, "m").and_then(|v| jsdate::parse_int(&v));
    let month = match (grid_y, grid_m) {
        (Some(y), Some(m)) => i16::try_from(y)
            .ok()
            .zip(i8::try_from(m).ok())
            .and_then(|(y, m)| Date::new(y, m, 1).ok()),
        _ => None,
    };
    let (from, to) = match month {
        Some(first) => {
            let next = first.saturating_add(1.month());
            (day_starts(first, &zone), day_starts(next, &zone) - 1)
        }
        None => (now() - 86_400, i64::MAX),
    };
    // One that repeats is as old as its first day, so the days alone don't say if it's on.
    let mut events = visible(
        db,
        Caller::of(Some(sess)),
        "AND starts_at <= ? AND (COALESCE(recurrence, '') != '' OR COALESCE(NULLIF(ends_at, 0), starts_at) >= ?)",
        &[to, from],
    )
    .await?
    .iter()
    .flat_map(|ev| {
        let mut on = expand(ev, from, to, &zone);
        // Without a month, the next time is enough.
        if month.is_none() {
            on.truncate(1);
        }
        on
    })
    .collect::<Vec<_>>();
    events.sort_by_key(|ev| ev.starts_at);
    let mut list = String::new();
    for ev in &events {
        let (a, d, g): (Option<i64>, Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT SUM(stance='approve') a, SUM(stance='disapprove') d, SUM(rsvp='going') g
               FROM event_actions WHERE event_id = ?",
        )
        .bind(ev.id)
        .fetch_one(db)
        .await?;
        let me: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT stance, rsvp FROM event_actions WHERE event_id = ? AND user_id = ?",
        )
        .bind(ev.id)
        .bind(sess.user_id.0)
        .fetch_optional(db)
        .await?;
        let (stance, rsvp) = me.unwrap_or_default();
        let act = |name: &str, val: &str, cur: Option<&str>| {
            format!(
                "<form method=\"post\" action=\"/cal/action\" style=\"display:inline\"><input type=\"hidden\" name=\"event_id\" value=\"{}\"><input type=\"hidden\" name=\"{name}\" value=\"{val}\"><input type=\"submit\" value=\"{}{}\"></form>",
                ev.id,
                match val {
                    "going" => words::GOING,
                    "maybe" => words::MAYBE,
                    "no" => words::NOT_GOING,
                    vote => vote,
                },
                if cur == Some(val) { " ✓" } else { "" }
            )
        };
        let (st, rs) = (stance.as_deref(), rsvp.as_deref());
        let ends = ev
            .ends_at
            .filter(|&e| e != 0)
            .map(|e| format!(" – {}", fmt_when(e, sess.clock_24h, &zone)))
            .unwrap_or_default();
        let location = if ev.location.is_empty() {
            String::new()
        } else {
            format!(" · {}", esc(&ev.location))
        };
        let descr = if ev.descr.is_empty() {
            String::new()
        } else {
            format!("<p>{}</p>", esc(&ev.descr))
        };
        let chat = if ev.chat_url.is_empty() {
            String::new()
        } else {
            format!("<a href=\"{}\">join chat →</a> · ", esc(&ev.chat_url))
        };
        list.push_str(&format!(
            "<div class=\"panel event-card\" id=\"e{id}\">
<div class=\"event-head\"><strong dir=\"auto\">{title}</strong> {seen_by}{change} <span class=\"hint\">{project}</span></div>
<span class=\"hint\">{when}{ends}{location}</span>
{descr}
<p class=\"tally\">👍 {a} · 👎 {d} · going {g}</p>
<div class=\"event-actions\">{s1} {s2}
   {r1} {r2} {r3}</div>
<p class=\"hint\">{chat}<a href=\"/cal/event/{id}.ics\">subscribe to this event (.ics) →</a></p>
</div>",
            id = ev.id,
            title = esc(&ev.title),
            seen_by = seen_by(db, sess, ev).await?,
            change = if mine.contains(&ev.project) {
                format!(
                    " <a href=\"/cal/change?id={}\" aria-label=\"{1} {2}\">{1}</a>",
                    ev.id,
                    words::CHANGE,
                    esc(&ev.title)
                )
            } else {
                String::new()
            },
            project = if ev.project.starts_with("me:") {
                "personal".to_string()
            } else {
                esc(&ev.project)
            },
            when = fmt_when(ev.starts_at, sess.clock_24h, &zone),
            a = a.unwrap_or(0),
            d = d.unwrap_or(0),
            g = g.unwrap_or(0),
            s1 = act("stance", "approve", st),
            s2 = act("stance", "disapprove", st),
            r1 = act("rsvp", "going", rs),
            r2 = act("rsvp", "maybe", rs),
            r3 = act("rsvp", "no", rs),
        ));
    }
    let own = personal(sess.user_id.0);
    let opts: String = mine
        .iter()
        .map(|p| {
            if *p == own {
                format!(
                    "<option value=\"{}\" selected>{}</option>",
                    esc(p),
                    words::JUST_ME
                )
            } else {
                format!("<option>{}</option>", esc(p))
            }
        })
        .collect();
    let create = format!(
        "<h2 id=\"new-event\">{new}</h2>
<form method=\"post\" action=\"/cal/event\">
  <label>calendar</label><select aria-label=\"calendar\" name=\"project\">{opts}</select>
{fields}
  <input type=\"submit\" value=\"create →\"></form>
<p class=\"hint\">Only you see it, or only the people on the calendar you choose. To share it, use <em>share</em> beside the event.</p>
<p class=\"hint\">Calendar events aren't end-to-end encrypted: they're stored as you type them.</p>
<p class=\"hint seal-hint\">Your own can be: <a href=\"/cal/sealed\">seal your calendar →</a></p>",
        new = words::NEW_EVENT,
        fields = change::fields(None),
    );
    let feeds: Vec<String> = mine
        .iter()
        .filter(|p| !p.starts_with("me:"))
        .map(|p| format!("<a href=\"/cal/{0}.ics\">{0}.ics</a>", esc(p)))
        .collect();
    let feeds = if feeds.is_empty() {
        String::new()
    } else {
        format!(
            "<p class=\"hint\">public-only feeds per project, safe to share: {}</p>",
            feeds.join(" · ")
        )
    };
    let subscribe = "<span id=\"feed\"></span><strong>see these events in your phone or calendar app:</strong>
<ol class=\"feed-steps\">
<li>Make a private feed link on the page below, then copy it (it's shown only once).</li>
<li><strong>Google Calendar</strong> (this covers Android): on a computer, open calendar.google.com, then
<em>Other calendars</em> → <em>+</em> → <em>From URL</em>, and paste. It shows up on your phone after that.</li>
<li><strong>iPhone</strong>: Settings → Calendar → Accounts → Add Account → Other → <em>Add Subscribed
Calendar</em>, and paste. <strong>Mac</strong>: Calendar → File → <em>New Calendar Subscription</em>.</li>
<li>Any other app: look for \"subscribe\" or \"add calendar from URL\".</li>
</ol>
The feed has every event you can see, not just public ones. Calendar apps refresh it on their own
schedule, often every few hours.<br>";
    let feed_note = format!(
        "{subscribe}
{}<a class=\"cta\" href=\"/share/feed/me\">your private feed links →</a>",
        if has_feed(db, sess.user_id.0).await? {
            "Your private feed is on. "
        } else {
            ""
        }
    );
    let note = match query_param(uri, "msg").filter(|s| !s.is_empty()) {
        Some(msg) => format!("<p class=\"ok\">{}</p>", esc(&msg)),
        None => String::new(),
    };
    // `gridY ? '&y='+gridY+'&m='+gridM : ''`, NaN included.
    let ym = match grid_y.filter(|&y| y != 0) {
        Some(y) => format!(
            "&y={y}&m={}",
            grid_m.map_or_else(|| "NaN".to_string(), |m| m.to_string())
        ),
        None => String::new(),
    };
    let list = if list.is_empty() {
        "<p class=\"hint\">no upcoming events.</p>".to_string()
    } else {
        list
    };
    let body = format!(
        "<h1>calendar — {handle}</h1>
{note}
{sealed}<a class=\"cta add-event\" href=\"/cal/?view=list#new-event\">+ new event</a>
<div class=\"view-toggle\"><a href=\"/cal/?view=month{ym}\">month</a> <a class=\"active\" href=\"/cal/?view=list{ym}\">list</a> <a href=\"/cal/?view=radial\">radial</a></div>
{list}
{create}
{ask}
<div class=\"note\">{feed_note}</div>
{feeds}
{display}",
        handle = esc(&sess.handle),
        sealed = sealed_cal::banner(db, sess).await?,
        ask = if ask { ASK_ZONE } else { "" },
        display = display_form(sess),
    );
    Ok(cal_page(&body, StatusCode::OK, Some(sess)))
}

/// Who can see an event, on its card. Whoever may change that gets the whole answer and the way to
/// its share sheet; anyone else only learns how they come to see it.
async fn seen_by(db: &SqlitePool, sess: &Session, ev: &Ev) -> Result<String, AppError> {
    let obj = ObjectRef::Event(ev.id);
    let role = access::role(db, Caller::of(Some(sess)), &obj, now()).await?;
    if role >= Some(AccessRole::Write) {
        let who = super::share::audience(
            &access::shares_on(db, &obj).await?,
            now(),
            &super::share::event_private(&ev.project),
        );
        return Ok(format!(
            "<span class=\"badge {}\">{}</span> <a href=\"/share/event/{}\">share</a>",
            if ev.visibility == "public" {
                "public"
            } else {
                "crew"
            },
            esc(&who),
            ev.id
        ));
    }
    Ok(if ev.visibility == "public" {
        "<span class=\"badge public\">public</span>".into()
    } else {
        "<span class=\"badge crew\">shared with you</span>".into()
    })
}

type Form = std::collections::HashMap<String, String>;

/// `calCreate`.
async fn create(
    db: &SqlitePool,
    limits: &crate::limits::Limits,
    sess: &Session,
    headers: &HeaderMap,
    f: Form,
) -> Result<Response, AppError> {
    if !origin_ok(headers) {
        return Ok(super::bad_origin("cal", None));
    }
    let get = |k: &str| f.get(k).map(String::as_str).unwrap_or("");
    if !is_crew(db, Some(sess), get("project")).await? {
        return Ok(cal_page(
            "<h1>calendar</h1><p class=\"err\">you are not crew on that project.</p><p><a href=\"/cal\">← back</a></p>",
            StatusCode::FORBIDDEN,
            None,
        ));
    }
    let starts = jsdate::parse(get("starts_at"));
    let (Some(starts), false) = (starts, get("title").is_empty()) else {
        return Ok(cal_page(
            "<h1>calendar</h1><p class=\"err\">title and start time required.</p><p><a href=\"/cal\">← back</a></p>",
            StatusCode::BAD_REQUEST,
            None,
        ));
    };
    if let Some(msg) = event_too_long(limits, get("title"), get("location"), get("descr")) {
        return Ok(cal_page(
            &format!(
                "<h1>calendar</h1><p class=\"err\">{}</p><p><a href=\"/cal\">← back</a></p>",
                esc(&msg)
            ),
            StatusCode::BAD_REQUEST,
            None,
        ));
    }
    // The page's form doesn't offer this: an event starts private and its share sheet opens it. The
    // reference's form does, and the parity scenarios post it to both servers.
    let public = get("visibility") == "public";
    if let Some(why) = sealed_cal::refused(db, sess, get("project"), public).await? {
        return Ok(cal_page(
            &format!(
                "<h1>calendar</h1><p class=\"err\">{why}.</p><p><a href=\"/cal/sealed\">your sealed calendar →</a></p>"
            ),
            StatusCode::CONFLICT,
            None,
        ));
    }
    let ends = jsdate::parse(get("ends_at")).map(|ms| ms.div_euclid(1000));
    ensure_personal(db, get("project"), sess).await?;
    let mut tx = db.begin().await?;
    let id = sqlx::query(
        "INSERT INTO events (project,title,descr,location,starts_at,ends_at,chat_url,uid,created_by,recurrence)
         VALUES (?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(get("project"))
    .bind(get("title"))
    .bind(get("descr"))
    .bind(get("location"))
    .bind(starts.div_euclid(1000))
    .bind(ends)
    .bind(get("chat_url"))
    .bind(new_uid())
    .bind(sess.user_id.0)
    .bind(RECURRENCES.iter().find(|r| **r == get("recurrence")))
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    if public {
        access::set_public(&mut tx, &ObjectRef::Event(id), true, sess.user_id.0).await?;
    }
    tx.commit().await?;
    Ok(super::redirect(&format!(
        "/cal/?msg={}",
        super::encode_uri_component("event created")
    )))
}

const UPSERT_ACTION: &str =
    "INSERT INTO event_actions (event_id,user_id,handle,stance,rsvp,updated_at)
     VALUES (?,?,?,?,?,unixepoch())
     ON CONFLICT(event_id,user_id) DO UPDATE SET
       stance = COALESCE(excluded.stance, event_actions.stance),
       rsvp   = COALESCE(excluded.rsvp,   event_actions.rsvp),
       updated_at = unixepoch()";

fn stance_of(v: &str) -> Option<&str> {
    ["approve", "disapprove"].contains(&v).then_some(v)
}

fn rsvp_of(v: &str) -> Option<&str> {
    ["going", "maybe", "no"].contains(&v).then_some(v)
}

/// `calAction`.
async fn action(
    db: &SqlitePool,
    sess: &Session,
    headers: &HeaderMap,
    f: Form,
) -> Result<Response, AppError> {
    if !origin_ok(headers) {
        return Ok(super::bad_origin("cal", None));
    }
    let get = |k: &str| f.get(k).map(String::as_str).unwrap_or("");
    let ev: Option<i64> = sqlx::query_scalar("SELECT id FROM events WHERE id = ?")
        .bind(get("event_id"))
        .fetch_optional(db)
        .await?;
    let Some(id) = ev else {
        return Ok(super::redirect("/cal"));
    };
    if !may_see(db, Some(sess), id).await? {
        return Ok(cal_page(
            "<h1>calendar</h1><p class=\"err\">forbidden.</p>",
            StatusCode::FORBIDDEN,
            None,
        ));
    }
    sqlx::query(UPSERT_ACTION)
        .bind(id)
        .bind(sess.user_id.0)
        .bind(&sess.handle)
        .bind(stance_of(get("stance")))
        .bind(rsvp_of(get("rsvp")))
        .execute(db)
        .await?;
    Ok(super::redirect(&format!("/cal#e{id}")))
}

// ── iCalendar ─────────────────────────────────────────────────────────────────────────────

/// `icsEsc`.
fn ics_esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace(['\n', '\r'], "\\n")
}

fn ics_parts(secs: i64) -> String {
    let p = jsdate::parts(secs);
    format!(
        "{}{}{}T{}{}{}",
        p.year,
        pad(p.month0 + 1),
        pad(p.day),
        pad(p.hour),
        pad(p.minute),
        pad(p.second)
    )
}

fn vevent(ev: &Ev, base: &str) -> String {
    let mut l = vec![
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}", ev.uid),
        format!("DTSTAMP:{}Z", ics_parts(now())),
        format!("DTSTART:{}", ics_parts(ev.starts_at)),
    ];
    if let Some(e) = ev.ends_at.filter(|&e| e != 0) {
        l.push(format!("DTEND:{}", ics_parts(e)));
    }
    l.push(format!("SUMMARY:{}", ics_esc(&ev.title)));
    if !ev.descr.is_empty() {
        l.push(format!("DESCRIPTION:{}", ics_esc(&ev.descr)));
    }
    if !ev.location.is_empty() {
        l.push(format!("LOCATION:{}", ics_esc(&ev.location)));
    }
    if !ev.kind.is_empty() {
        l.push(format!("CATEGORIES:{}", ics_esc(&ev.kind)));
    }
    l.push(format!("URL:{base}/cal"));
    l.push("END:VEVENT".into());
    l.join("\r\n")
}

fn vcalendar(vevents: &str, name: &str) -> String {
    let mut l = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".into(),
        "PRODID:-//n3xu5//calendar//EN".into(),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
    ];
    if !name.is_empty() {
        l.push(format!("X-WR-CALNAME:{}", ics_esc(name)));
    }
    l.push(vevents.to_string());
    l.push("END:VCALENDAR".into());
    l.join("\r\n")
}

fn ics(body: String, filename: Option<String>) -> Response {
    let mut r = (
        [(header::CONTENT_TYPE, "text/calendar; charset=utf-8")],
        body,
    )
        .into_response();
    if let Some(f) = filename
        && let Ok(v) = format!("attachment; filename=\"{f}\"").parse()
    {
        r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    r
}

/// `GET /cal/event/<id>.ics`: public events to anyone, others to whoever may see them
/// ([`may_see`]).
async fn event_ics(
    db: &SqlitePool,
    sess: Option<&Session>,
    path: &str,
    origin: &str,
) -> Result<Response, AppError> {
    let id = path
        .strip_prefix("/cal/event/")
        .and_then(|r| r.strip_suffix(".ics"))
        .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    let Some(id) = id else {
        return Ok(AppError::not_found().into_response());
    };
    let ev: Option<Ev> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EV_COLS} FROM events WHERE id = ?"
    )))
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(ev) = ev else {
        return Ok(AppError::not_found().into_response());
    };
    if !may_see(db, sess, ev.id).await? {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "forbidden").into_response());
    }
    Ok(one_ics(&ev, origin))
}

fn one_ics(ev: &Ev, origin: &str) -> Response {
    ics(
        vcalendar(&vevent(ev, origin), &ev.title),
        Some(format!("event-{}.ics", ev.id)),
    )
}

/// The event behind a link (`super::share`), for someone who may not be signed in: what it is and
/// when, never whose. `None` once its maker's account is closed. With `ics`, the calendar file.
pub(super) async fn by_link(
    db: &SqlitePool,
    id: i64,
    secret: &str,
    origin: &str,
    as_ics: bool,
) -> Result<Option<Response>, AppError> {
    let ev: Option<Ev> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EV_COLS} FROM events e
          WHERE id = ? AND EXISTS (SELECT 1 FROM users u WHERE u.id = e.created_by AND u.disabled = 0)"
    )))
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(ev) = ev else { return Ok(None) };
    if as_ics {
        return Ok(Some(one_ics(&ev, origin)));
    }
    let line = |v: &str| match v {
        "" => String::new(),
        v => format!("<p>{}</p>", esc(v)),
    };
    let ends = ev.ends_at.filter(|&e| e != 0).map_or(String::new(), |e| {
        format!(" – {}", fmt_when(e, true, &TimeZone::UTC))
    });
    let repeats = ev
        .recurrence
        .as_deref()
        .filter(|r| !r.is_empty())
        .map_or(String::new(), |r| format!(" · repeats {}", esc(r)));
    let body = format!(
        "<h1>{}</h1>
<p>{}{ends}{repeats}</p>
{}{}
<p><a class=\"cta\" href=\"/s/{secret}/event.ics\">add it to your calendar (.ics) →</a></p>
<p class=\"hint\">Someone sent you this with a private link. Anyone who has the link can see this page until it ends or they stop it.</p>",
        esc(&ev.title),
        fmt_when(ev.starts_at, true, &TimeZone::UTC),
        line(&ev.location),
        line(&ev.descr),
    );
    Ok(Some(super::doc("event", &body, StatusCode::OK, None, "")))
}

fn feed_name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `GET /cal/<project>.ics`: a project's public events.
async fn feed_ics(db: &SqlitePool, path: &str, origin: &str) -> Result<Response, AppError> {
    let Some(id) = path
        .strip_prefix("/cal/")
        .and_then(|r| r.strip_suffix(".ics"))
        .filter(|s| feed_name_ok(s))
    else {
        return Ok(AppError::not_found().into_response());
    };
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM projects WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?;
    let Some(name) = name else {
        return Ok(AppError::not_found().into_response());
    };
    // What anyone may read in this calendar.
    let sql = format!(
        "SELECT {EV_COLS} FROM events e WHERE {} >= 1 AND project = ?4 ORDER BY starts_at",
        access::role_sql(Kind::Event)
    );
    let rows: Vec<Ev> = Binds::new(Caller::Anonymous, now())
        .bind_as(sqlx::query_as::<_, Ev>(sqlx::AssertSqlSafe(sql)))
        .bind(id)
        .fetch_all(db)
        .await?;
    let v: Vec<String> = rows.iter().map(|e| vevent(e, origin)).collect();
    Ok(ics(vcalendar(&v.join("\r\n"), &name), None))
}

/// `GET /cal/me/<token>.ics`: everything the token's owner can see.
async fn my_feed_ics(db: &SqlitePool, path: &str, origin: &str) -> Result<Response, AppError> {
    let Some(token) = path
        .strip_prefix("/cal/me/")
        .and_then(|r| r.strip_suffix(".ics"))
        .filter(|s| feed_name_ok(s))
    else {
        return Ok(AppError::not_found().into_response());
    };
    // The feed's link share (SHARING §4.2): revoked or expired answers 404.
    let owner = access::link_target(db, Kind::Feed, &sha256_hex(token), now()).await?;
    let user: Option<(i64, String)> = match owner {
        Some(owner) => {
            sqlx::query_as("SELECT id, handle FROM users WHERE id = ? AND disabled = 0")
                .bind(owner)
                .fetch_optional(db)
                .await?
        }
        None => None,
    };
    let Some((id, handle)) = user else {
        return Ok(AppError::not_found().into_response());
    };
    // The feed serves what its owner may read (SHARING §4.2).
    let owner = Caller::Member(id);
    let rows = visible(db, owner, "", &[]).await?;
    let v: Vec<String> = rows.iter().map(|e| vevent(e, origin)).collect();
    let mut r = ics(
        vcalendar(&v.join("\r\n"), &format!("n3xu5 — {handle}")),
        Some(format!("n3xu5-{handle}.ics")),
    );
    super::site_hosts::draft_headers(r.headers_mut());
    Ok(r)
}

// ── the JSON API ──────────────────────────────────────────────────────────────────────────

pub(crate) type Body = Map<String, Value>;

/// The reference's `body(req)`: form fields when the request is a form, else the JSON object
/// (anything else reads as `{}`). POSTs only get here as JSON (`json_only`); `PUT` and `DELETE`
/// aren't gated, as in the reference.
fn body_of(headers: &HeaderMap, bytes: &Bytes) -> Body {
    let form = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.contains("application/x-www-form-urlencoded"));
    if form {
        crate::util::form_pairs(bytes)
            .into_iter()
            .map(|(k, v)| (k, Value::String(v)))
            .collect()
    } else {
        serde_json::from_slice(bytes).unwrap_or_default()
    }
}

use super::admin::{text, truthy};

/// `v || fallback`.
fn or<'a>(v: Option<&'a Value>, fallback: &'a Value) -> &'a Value {
    if truthy(v) {
        v.unwrap_or(fallback)
    } else {
        fallback
    }
}

pub(super) fn one_of<'a>(v: Option<&'a Value>, list: &[&str]) -> Option<&'a str> {
    match v {
        Some(Value::String(s)) if list.contains(&s.as_str()) => Some(s.as_str()),
        _ => None,
    }
}

/// `Date.parse(v)` (which reads `String(v)`).
fn date_of(v: Option<&Value>) -> Option<i64> {
    match v {
        None => None,
        Some(v) => jsdate::parse(&text(Some(v))),
    }
}

async fn select_event(db: &SqlitePool, id: Option<&Value>) -> Result<Option<SqliteRow>, AppError> {
    let q = rows::bind(sqlx::query("SELECT * FROM events WHERE id = ?"), id)
        .map_err(AppError::Internal)?;
    Ok(q.fetch_optional(db).await?)
}

fn col_i64(row: &SqliteRow, c: &str) -> Option<i64> {
    row.try_get::<Option<i64>, _>(c).ok().flatten()
}

fn col_str(row: &SqliteRow, c: &str) -> String {
    row.try_get::<Option<String>, _>(c)
        .ok()
        .flatten()
        .unwrap_or_default()
}

async fn api_events(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let db = state.db().await;
    let uid = sess.user_id.0;
    let since = now() - 86_400;
    // Everything the member may read from yesterday on (RS-145: one rule, `access`). Their
    // own first at a tie, as the reference's order (own, shared, then the calendars') gave.
    let sql = format!(
        "SELECT e.* FROM events e WHERE {} >= 1 AND e.starts_at >= ?4
          ORDER BY e.starts_at, e.created_by != ?1, e.id",
        access::role_sql(Kind::Event)
    );
    let all = Binds::new(Caller::of(Some(sess)), now())
        .bind_q(sqlx::query(sqlx::AssertSqlSafe(sql)))
        .bind(since)
        .fetch_all(&db)
        .await?;
    let rows: Vec<&SqliteRow> = all.iter().collect();
    // The caller's own answer to each, so a client shows it without asking per event (queue
    // row 53). Not in the reference's rows: the parity scenario normalizes it away.
    let answers: std::collections::HashMap<i64, String> = sqlx::query_as::<_, (i64, String)>(
        "SELECT event_id, rsvp FROM event_actions WHERE user_id = ? AND rsvp IS NOT NULL",
    )
    .bind(uid)
    .fetch_all(&db)
    .await?
    .into_iter()
    .collect();
    let items: Vec<String> = rows
        .into_iter()
        .map(|r| {
            let mine = col_i64(r, "id")
                .and_then(|id| answers.get(&id))
                .map_or_else(|| "null".to_string(), |a| rows::json_str(a));
            row_json_with(r, &[("my_rsvp", mine)])
        })
        .collect();
    Ok(json(StatusCode::OK, format!("[{}]", items.join(","))))
}

/// [`may_see`] for a row read with `SELECT *`. The requested event and each child go through
/// this same rule.
async fn event_visible(db: &SqlitePool, sess: &Session, ev: &SqliteRow) -> Result<bool, AppError> {
    may_see(db, Some(sess), col_i64(ev, "id").unwrap_or_default()).await
}

async fn api_event_get(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let Some(id) = query_param(&uri, "id").filter(|s| !s.is_empty()) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "id required").into_response());
    };
    event_get(&state.db().await, sess, &id).await
}

/// `GET /api/cal/event?id=` for `sess`, also `crate::mcp`'s `get_event`.
pub(crate) async fn event_get(
    db: &SqlitePool,
    sess: &Session,
    id: &str,
) -> Result<Response, AppError> {
    let db = db.clone();
    let Some(ev) = select_event(&db, Some(&Value::String(id.to_string()))).await? else {
        return Ok(AppError::not_found().into_response());
    };
    let ev_id = col_i64(&ev, "id").unwrap_or_default();
    if !event_visible(&db, sess, &ev).await? {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "forbidden").into_response());
    }
    let actions = sqlx::query("SELECT handle, stance, rsvp FROM event_actions WHERE event_id = ?")
        .bind(ev_id)
        .fetch_all(&db)
        .await?;
    let child_rows = sqlx::query("SELECT * FROM events WHERE parent_id = ? ORDER BY starts_at")
        .bind(ev_id)
        .fetch_all(&db)
        .await?;
    let mut children: Vec<SqliteRow> = Vec::with_capacity(child_rows.len());
    for child in child_rows {
        if event_visible(&db, sess, &child).await? {
            children.push(child);
        }
    }
    // Who else it's shared with is for whoever may change that; anyone else finds only themself.
    let whole = access::can(
        &db,
        Caller::of(Some(sess)),
        &ObjectRef::Event(ev_id),
        AccessRole::Manage,
        now(),
    )
    .await?;
    let shares = sqlx::query(
        "SELECT cs.*, u.handle FROM calendar_shares cs JOIN users u ON u.id = cs.shared_with
          WHERE cs.event_id = ? AND (? OR cs.shared_with = ?)",
    )
    .bind(ev_id)
    .bind(whole)
    .bind(sess.user_id.0)
    .fetch_all(&db)
    .await?;
    Ok(json(
        StatusCode::OK,
        row_json_with(
            &ev,
            &[
                ("actions", rows_json(&actions)),
                ("children", rows_json(&children)),
                ("shares", rows_json(&shares)),
            ],
        ),
    ))
}

async fn api_event_create(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b = body_of(&headers, &bytes);
    event_create(&state.db().await, &state.0.config.limits, sess, &b).await
}

/// `POST /api/cal/event`'s body for `sess`, also `crate::mcp`'s `create_event`.
pub(crate) async fn event_create(
    db: &SqlitePool,
    limits: &crate::limits::Limits,
    sess: &Session,
    b: &Body,
) -> Result<Response, AppError> {
    let f = |k: &str| b.get(k);
    if !truthy(f("project")) || !truthy(f("title")) || !truthy(f("starts_at")) {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            "project, title, starts_at required",
        )
        .into_response());
    }
    if let Some(msg) = event_too_long(
        limits,
        &text(f("title")),
        &text(f("location")),
        &text(f("descr")),
    ) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, msg.as_str()).into_response());
    }
    let db = db.clone();
    if !is_crew(&db, Some(sess), &text(f("project"))).await? {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "not project crew").into_response());
    }
    let public = one_of(f("visibility"), &["public"]).is_some();
    if let Some(why) = sealed_cal::refused(&db, sess, &text(f("project")), public).await? {
        return Ok(AppError::new(StatusCode::CONFLICT, why).into_response());
    }
    ensure_personal(&db, &text(f("project")), sess).await?;
    let Some(starts) = date_of(f("starts_at")) else {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "invalid starts_at").into_response());
    };
    let ends = truthy(f("ends_at"))
        .then(|| date_of(f("ends_at")))
        .flatten()
        .map(|ms| ms.div_euclid(1000));
    let kind = one_of(f("type"), &TYPES).unwrap_or("event");
    let empty = Value::String(String::new());
    let null = Value::Null;
    let mut q = sqlx::query(
        "INSERT INTO events (project,title,descr,location,starts_at,ends_at,chat_url,uid,created_by,
                             type,parent_id,duration_minutes,recurrence)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
    );
    let bind_err = |e: String| AppError::Internal(e);
    q = rows::bind(q, f("project")).map_err(bind_err)?;
    q = rows::bind(q, f("title")).map_err(bind_err)?;
    q = rows::bind(q, Some(or(f("descr"), &empty))).map_err(bind_err)?;
    q = rows::bind(q, Some(or(f("location"), &empty))).map_err(bind_err)?;
    q = q.bind(starts.div_euclid(1000)).bind(ends);
    q = rows::bind(q, Some(or(f("chat_url"), &empty))).map_err(bind_err)?;
    q = q.bind(new_uid()).bind(sess.user_id.0).bind(kind);
    q = rows::bind(q, Some(or(f("parent_id"), &null))).map_err(bind_err)?;
    q = rows::bind(q, Some(or(f("duration_minutes"), &null))).map_err(bind_err)?;
    q = q.bind(one_of(f("recurrence"), &RECURRENCES));
    let mut tx = db.begin().await?;
    let id = q.execute(&mut *tx).await?.last_insert_rowid();
    if public {
        access::set_public(&mut tx, &ObjectRef::Event(id), true, sess.user_id.0).await?;
    }
    tx.commit().await?;
    let ev = select_event(&db, Some(&Value::from(id))).await?;
    let ev = ev.as_ref().map_or_else(|| "null".into(), row_json);
    Ok(json(
        StatusCode::OK,
        format!("{{\"ok\":true,\"event\":{ev}}}"),
    ))
}

async fn api_event_update(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let b = body_of(&headers, &bytes);
    event_update(&state.db().await, &state.0.config.limits, sess, &b).await
}

/// `PUT /api/cal/event`'s body for `sess`, also `crate::mcp`'s `update_event`.
pub(crate) async fn event_update(
    db: &SqlitePool,
    limits: &crate::limits::Limits,
    sess: &Session,
    b: &Body,
) -> Result<Response, AppError> {
    let f = |k: &str| b.get(k);
    if !truthy(f("id")) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "id required").into_response());
    }
    let db = db.clone();
    let Some(ev) = select_event(&db, f("id")).await? else {
        return Ok(AppError::not_found().into_response());
    };
    if !is_crew(&db, Some(sess), &col_str(&ev, "project")).await? {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "not project crew").into_response());
    }
    // Each present key (`!== undefined`, so a JSON null counts) becomes a SET.
    if let Some(msg) = event_too_long(
        limits,
        &b.get("title").map_or_else(String::new, |v| text(Some(v))),
        &b.get("location")
            .map_or_else(String::new, |v| text(Some(v))),
        &b.get("descr").map_or_else(String::new, |v| text(Some(v))),
    ) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, msg.as_str()).into_response());
    }
    enum V<'a> {
        Raw(Option<&'a Value>),
        Int(Option<i64>),
        Str(Option<&'a str>),
    }
    let mut sets: Vec<(&str, V<'_>)> = Vec::new();
    let null = Value::Null;
    for k in ["title", "descr", "location"] {
        if b.contains_key(k) {
            sets.push((k, V::Raw(f(k))));
        }
    }
    if b.contains_key("starts_at") {
        let Some(s) = date_of(f("starts_at")) else {
            return Ok(AppError::new(StatusCode::BAD_REQUEST, "invalid starts_at").into_response());
        };
        sets.push(("starts_at", V::Int(Some(s.div_euclid(1000)))));
    }
    if b.contains_key("ends_at") {
        let e = if truthy(f("ends_at")) {
            date_of(f("ends_at"))
        } else {
            None
        };
        sets.push((
            "ends_at",
            V::Int(e.filter(|&ms| ms != 0).map(|ms| ms.div_euclid(1000))),
        ));
    }
    let mut public = None;
    if b.contains_key("visibility") {
        let v = one_of(f("visibility"), &["public"]).is_some();
        let project = col_str(&ev, "project");
        let still_open = v || col_str(&ev, "visibility") != "public";
        if let Some(why) = sealed_cal::refused(&db, sess, &project, still_open).await? {
            return Ok(AppError::new(StatusCode::CONFLICT, why).into_response());
        }
        public = Some(v);
    }
    if b.contains_key("chat_url") {
        sets.push(("chat_url", V::Raw(f("chat_url"))));
    }
    if let Some(t) = one_of(f("type"), &TYPES) {
        sets.push(("type", V::Str(Some(t))));
    }
    for k in ["parent_id", "duration_minutes"] {
        if b.contains_key(k) {
            sets.push((k, V::Raw(Some(or(f(k), &null)))));
        }
    }
    if b.contains_key("recurrence") {
        sets.push(("recurrence", V::Str(one_of(f("recurrence"), &RECURRENCES))));
    }
    if sets.is_empty() && public.is_none() {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "nothing to update").into_response());
    }
    let mut tx = db.begin().await?;
    if let (Some(on), Some(id)) = (public, col_i64(&ev, "id")) {
        access::set_public(&mut tx, &ObjectRef::Event(id), on, sess.user_id.0).await?;
    }
    if !sets.is_empty() {
        let sql = format!(
            "UPDATE events SET {} WHERE id = ?",
            sets.iter()
                .map(|(k, _)| format!("{k} = ?"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut q = sqlx::query::<Sqlite>(sqlx::AssertSqlSafe(sql));
        for (_, v) in &sets {
            q = match v {
                V::Raw(v) => rows::bind(q, *v).map_err(AppError::Internal)?,
                V::Int(i) => q.bind(*i),
                V::Str(s) => q.bind(*s),
            };
        }
        q = rows::bind(q, f("id")).map_err(AppError::Internal)?;
        q.execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let updated = select_event(&db, f("id")).await?;
    let updated = updated.as_ref().map_or_else(|| "null".into(), row_json);
    Ok(json(
        StatusCode::OK,
        format!("{{\"ok\":true,\"event\":{updated}}}"),
    ))
}

async fn api_event_delete(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let b = body_of(&headers, &bytes);
    event_delete(&state.db().await, sess, &b).await
}

/// `DELETE /api/cal/event`'s body for `sess`, also `crate::mcp`'s `delete_event`.
pub(crate) async fn event_delete(
    db: &SqlitePool,
    sess: &Session,
    b: &Body,
) -> Result<Response, AppError> {
    if !truthy(b.get("id")) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "id required").into_response());
    }
    let db = db.clone();
    let Some(ev) = select_event(&db, b.get("id")).await? else {
        return Ok(AppError::not_found().into_response());
    };
    if !is_crew(&db, Some(sess), &col_str(&ev, "project")).await? {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "not project crew").into_response());
    }
    rows::bind(sqlx::query("DELETE FROM events WHERE id = ?"), b.get("id"))
        .map_err(AppError::Internal)?
        .execute(&db)
        .await?;
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}

async fn api_action(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b = body_of(&headers, &bytes);
    if !truthy(b.get("event_id")) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "event_id required").into_response());
    }
    let db = state.db().await;
    let Some(ev) = select_event(&db, b.get("event_id")).await? else {
        return Ok(AppError::not_found().into_response());
    };
    if !event_visible(&db, sess, &ev).await? {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "forbidden").into_response());
    }
    let q =
        rows::bind(sqlx::query(UPSERT_ACTION), b.get("event_id")).map_err(AppError::Internal)?;
    q.bind(sess.user_id.0)
        .bind(&sess.handle)
        .bind(one_of(b.get("stance"), &["approve", "disapprove"]))
        .bind(one_of(b.get("rsvp"), &["going", "maybe", "no"]))
        .execute(&db)
        .await?;
    let actions = rows::bind(
        sqlx::query("SELECT handle, stance, rsvp FROM event_actions WHERE event_id = ?"),
        b.get("event_id"),
    )
    .map_err(AppError::Internal)?
    .fetch_all(&db)
    .await?;
    Ok(json(
        StatusCode::OK,
        format!("{{\"ok\":true,\"actions\":{}}}", rows_json(&actions)),
    ))
}

async fn api_projects(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let db = state.db().await;
    let mut out = Vec::new();
    for id in project_ids(&db, sess.user_id.0).await? {
        if let Some(p) = sqlx::query("SELECT * FROM projects WHERE id = ?")
            .bind(&id)
            .fetch_optional(&db)
            .await?
        {
            out.push(row_json(&p));
        }
    }
    Ok(json(StatusCode::OK, format!("[{}]", out.join(","))))
}

async fn api_share(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b = body_of(&headers, &bytes);
    if !truthy(b.get("event_id")) || !truthy(b.get("handle")) {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "event_id and handle required").into_response(),
        );
    }
    let db = state.db().await;
    let Some(ev) = select_event(&db, b.get("event_id")).await? else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "event not found").into_response());
    };
    if col_i64(&ev, "created_by") != Some(sess.user_id.0) {
        return Ok(
            AppError::new(StatusCode::FORBIDDEN, "only the owner can share").into_response(),
        );
    }
    let target = rows::bind(
        sqlx::query("SELECT id FROM users WHERE handle = ? AND unfinished = 0"),
        b.get("handle"),
    )
    .map_err(AppError::Internal)?
    .fetch_optional(&db)
    .await?;
    let Some(target) = target.and_then(|r| col_i64(&r, "id")) else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "user not found").into_response());
    };
    let obj = ObjectRef::Event(col_i64(&ev, "id").unwrap_or_default());
    let by = sess.user_id.0;
    let mut conn = db.acquire().await?;
    let to = access::Grantee::Person(target);
    if !access::grant(&mut conn, &obj, to, AccessRole::Read, by).await? {
        return Ok(json(
            StatusCode::OK,
            "{\"ok\":true,\"note\":\"already shared\"}".into(),
        ));
    }
    let handle = super::admin::raw(b.get("handle").unwrap_or(&Value::Null));
    Ok(json(
        StatusCode::OK,
        format!("{{\"ok\":true,\"shared_with\":{handle}}}"),
    ))
}

async fn api_unshare(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b = body_of(&headers, &bytes);
    if !truthy(b.get("event_id")) || !truthy(b.get("handle")) {
        return Ok(
            AppError::new(StatusCode::BAD_REQUEST, "event_id and handle required").into_response(),
        );
    }
    let db = state.db().await;
    let target = rows::bind(
        sqlx::query("SELECT id FROM users WHERE handle = ?"),
        b.get("handle"),
    )
    .map_err(AppError::Internal)?
    .fetch_optional(&db)
    .await?;
    let Some(target) = target.and_then(|r| col_i64(&r, "id")) else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "user not found").into_response());
    };
    // Not theirs, or not shared with them: nothing to stop, and the same answer.
    if let Some(ev) = select_event(&db, b.get("event_id")).await?
        && col_i64(&ev, "created_by") == Some(sess.user_id.0)
    {
        let obj = ObjectRef::Event(col_i64(&ev, "id").unwrap_or_default());
        for share in access::shares_on(&db, &obj).await? {
            if share.grantee == "person" && share.grantee_id == Some(target) {
                access::revoke(&mut *db.acquire().await?, &obj, &share).await?;
            }
        }
    }
    Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_adds_thousands_separators() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(200), "200");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(10_000), "10,000");
        assert_eq!(grouped(123_456_789), "123,456,789");
    }

    #[test]
    fn event_too_long_names_the_field_and_the_limit() {
        let short = "ok";
        let l = crate::limits::Limits::default();
        assert_eq!(
            event_too_long(&l, "a".repeat(200).as_str(), short, short),
            None
        );
        assert_eq!(
            event_too_long(&l, "a".repeat(201).as_str(), short, short).as_deref(),
            Some("that title is too long (200 characters at most)")
        );
        assert_eq!(
            event_too_long(&l, short, "a".repeat(201).as_str(), short).as_deref(),
            Some("that location is too long (200 characters at most)")
        );
        assert_eq!(
            event_too_long(
                &l,
                short,
                short,
                "a".repeat(l.mail.guest_message_max_chars + 1).as_str()
            )
            .as_deref(),
            Some("that description is too long (10,000 characters at most)")
        );
        // Lengths count like JavaScript's (UTF-16 units), as RS-98 did for /support.
        assert_eq!(
            event_too_long(&l, "🦀".repeat(101).as_str(), short, short).as_deref(),
            Some("that title is too long (200 characters at most)")
        );
        assert_eq!(
            event_too_long(&l, "🦀".repeat(100).as_str(), short, short),
            None
        );
    }

    fn ev(starts: i64, rule: &str) -> Ev {
        Ev {
            id: 1,
            project: "p".into(),
            title: "t".into(),
            descr: String::new(),
            location: String::new(),
            starts_at: starts,
            ends_at: None,
            visibility: "crew".into(),
            chat_url: String::new(),
            uid: "u".into(),
            kind: "event".into(),
            recurrence: Some(rule.into()),
        }
    }

    #[test]
    fn monthly_recurrence_overflows_like_set_utc_month() {
        let jan31 = jsdate::utc(2026, 0, 31, 10, 0, 0);
        let got: Vec<i64> = expand(
            &ev(jan31, "monthly"),
            jan31,
            jsdate::utc(2026, 4, 1, 0, 0, 0),
            &TimeZone::UTC,
        )
        .iter()
        .map(|e| e.starts_at)
        .collect();
        // Jan 31 → Mar 3 → Apr 3 (JS keeps the overflowed day).
        assert_eq!(
            got,
            vec![
                jan31,
                jsdate::utc(2026, 2, 3, 10, 0, 0),
                jsdate::utc(2026, 3, 3, 10, 0, 0)
            ]
        );
    }

    #[test]
    fn ics_escaping() {
        assert_eq!(ics_esc("a;b,c\\d\r\ne\nf"), "a\\;b\\,c\\\\d\\ne\\nf");
        assert_eq!(ics_esc("a\rATTENDEE:x"), "a\\nATTENDEE:x");
    }

    #[test]
    fn fmt_when_twelve_hour_clock() {
        let at = |h, mi| jsdate::utc(2026, 0, 1, h, mi, 0);
        let expect = |secs: i64, text: &str| format!("<time data-unix=\"{secs}\">{text}</time>");
        assert_eq!(
            fmt_when(at(0, 5), false, &TimeZone::UTC),
            expect(at(0, 5), "2026-01-01 12:05 am UTC")
        );
        assert_eq!(
            fmt_when(at(9, 30), false, &TimeZone::UTC),
            expect(at(9, 30), "2026-01-01 9:30 am UTC")
        );
        assert_eq!(
            fmt_when(at(12, 0), false, &TimeZone::UTC),
            expect(at(12, 0), "2026-01-01 12:00 pm UTC")
        );
        assert_eq!(
            fmt_when(at(23, 59), false, &TimeZone::UTC),
            expect(at(23, 59), "2026-01-01 11:59 pm UTC")
        );
        // The default 24-hour clock is unchanged.
        assert_eq!(
            fmt_when(at(9, 30), true, &TimeZone::UTC),
            expect(at(9, 30), "2026-01-01 09:30 UTC")
        );
        assert_eq!(
            fmt_when(at(0, 5), true, &TimeZone::UTC),
            expect(at(0, 5), "2026-01-01 00:05 UTC")
        );
    }
}

// ── for connectors (`crate::mcp`) ─────────────────────────────────────────────────────────

/// One occurrence of an event a member can see, as `crate::mcp` reports it: a recurring event
/// gives one per instance in the range, each with the series' `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Occurrence {
    pub id: i64,
    pub project: String,
    pub title: String,
    pub descr: String,
    pub location: String,
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    pub visibility: String,
    pub kind: String,
    pub recurrence: Option<String>,
    /// The member made it, or it's on their own calendar.
    pub mine: bool,
    /// The member's own RSVP (`going`, `maybe`, `no`), if any.
    pub rsvp: Option<String>,
}

#[derive(sqlx::FromRow)]
struct OccRow {
    #[sqlx(flatten)]
    ev: Ev,
    created_by: i64,
    rsvp: Option<String>,
}

/// The member's own calendar's project id (`me:<id>`), where a connector's new events go.
pub(crate) fn personal_project(sess: &Session) -> String {
    personal(sess.user_id.0)
}

/// Every occurrence `sess` can see that overlaps `[from, to]` (unix seconds), sorted by start:
/// what the month page shows (their projects' events and public ones), plus events they made
/// or that were shared with them. Recurring events are expanded as the pages expand them.
pub(crate) async fn occurrences(
    db: &SqlitePool,
    sess: &Session,
    from: i64,
    to: i64,
    zone: &TimeZone,
) -> Result<Vec<Occurrence>, AppError> {
    let uid = sess.user_id.0;
    let sql = format!(
        "SELECT e.id, e.project, e.title, e.descr, e.location, e.starts_at, e.ends_at, e.visibility,
                e.chat_url, e.uid, e.type, e.recurrence, e.created_by, ea.rsvp
           FROM events e
           LEFT JOIN event_actions ea ON ea.event_id = e.id AND ea.user_id = ?1
          WHERE {} >= 1
            AND e.starts_at <= ?4
            AND (COALESCE(e.recurrence, '') != ''
                 OR COALESCE(NULLIF(e.ends_at, 0), e.starts_at) >= ?5)
          ORDER BY e.starts_at",
        access::role_sql(Kind::Event)
    );
    let rows = Binds::new(Caller::of(Some(sess)), now())
        .bind_as(sqlx::query_as::<_, OccRow>(sqlx::AssertSqlSafe(sql)))
        .bind(to)
        .bind(from)
        .fetch_all(db)
        .await?;
    let me = personal(uid);
    let mut out = Vec::new();
    for r in rows {
        let is_mine = r.created_by == uid || r.ev.project == me;
        for ev in expand(&r.ev, from, to, zone) {
            out.push(Occurrence {
                id: ev.id,
                project: ev.project,
                title: ev.title,
                descr: ev.descr,
                location: ev.location,
                starts_at: ev.starts_at,
                ends_at: ev.ends_at.filter(|&e| e != 0),
                visibility: ev.visibility,
                kind: ev.kind,
                recurrence: ev.recurrence.filter(|x| !x.is_empty()),
                mine: is_mine,
                rsvp: r.rsvp.clone(),
            });
        }
    }
    out.sort_by_key(|o| (o.starts_at, o.id));
    Ok(out)
}

/// The calendars (projects) the member can add events to, as `(id, name)`: their own first
/// (named "Your calendar"), then the rest by id, as `/api/cal/projects` lists them.
pub(crate) async fn calendars(
    db: &SqlitePool,
    sess: &Session,
) -> Result<Vec<(String, String)>, AppError> {
    let own = personal_project(sess);
    let mut out = vec![(own.clone(), "Your calendar".to_string())];
    for id in project_ids(db, sess.user_id.0).await? {
        if id == own {
            continue;
        }
        let name: Option<String> = sqlx::query_scalar("SELECT name FROM projects WHERE id = ?")
            .bind(&id)
            .fetch_optional(db)
            .await?;
        if let Some(name) = name {
            out.push((id, name));
        }
    }
    Ok(out)
}
