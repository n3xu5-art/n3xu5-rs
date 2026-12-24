//! `/cal`, the `.ics` feeds and `/api/cal/*` (RS-26), byte-identical to the reference's
//! `calWeb` (month grid, list, create, RSVP, feed-link regeneration), `eventICS` / `feedICS` /
//! `myFeedICS` and the JSON calendar API.
//!
//! Times are UTC epoch seconds, laid out with `super::jsdate` (JavaScript's `Date` rules,
//! including its month overflow, which recurrence expansion depends on). "Crew" is per
//! project: a `crew:<project>` grant at any level, and admins are crew everywhere. Crew events
//! are visible to that project's crew; public ones to every member, and in the feeds.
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
use n3xu5_core::Role;
use n3xu5_core::policy::js_len;
use serde_json::{Map, Value};
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, Sqlite};

use super::jsdate::{self, Parts};
use super::rows::{self, row_json, row_json_with, rows_json};
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;
use crate::util::json;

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

const TYPES: [&str; 4] = ["task", "event", "quest", "ritual"];
const RECURRENCES: [&str; 6] = [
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
async fn ensure_personal(db: &SqlitePool, project: &str, sess: &Session) -> Result<(), AppError> {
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

fn event_too_long(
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

/// `userProjectIds`: every project for an admin, else the ones with a `crew:` grant, plus the
/// member's own calendar.
async fn project_ids(db: &SqlitePool, user_id: i64, role: Role) -> Result<Vec<String>, AppError> {
    let mut ids: Vec<String> = if role == Role::Admin {
        sqlx::query_scalar("SELECT id FROM projects WHERE id NOT LIKE 'me:%' ORDER BY id")
            .fetch_all(db)
            .await?
    } else {
        sqlx::query_scalar(
            "SELECT substr(scope, 6) AS id FROM grants WHERE user_id = ? AND scope LIKE 'crew:%' ORDER BY scope",
        )
        .bind(user_id)
        .fetch_all(db)
        .await?
    };
    ids.push(personal(user_id));
    Ok(ids)
}

/// `isProjectCrew`.
async fn is_crew(db: &SqlitePool, sess: Option<&Session>, project: &str) -> Result<bool, AppError> {
    let Some(s) = sess else { return Ok(false) };
    if project.starts_with("me:") {
        return Ok(project == personal(s.user_id.0));
    }
    if s.role == Role::Admin {
        return Ok(true);
    }
    let g: Option<i64> = sqlx::query_scalar("SELECT 1 FROM grants WHERE user_id = ? AND scope = ?")
        .bind(s.user_id.0)
        .bind(format!("crew:{project}"))
        .fetch_optional(db)
        .await?;
    Ok(g.is_some())
}

/// `project IN (…)` as the reference writes it: `IN ('')` for nobody's projects.
fn in_list(ids: &[String]) -> String {
    if ids.is_empty() {
        "''".into()
    } else {
        vec!["?"; ids.len()].join(",")
    }
}

/// `'evt-' + randToken().slice(0, 16) + '@n3xu5.art'`.
fn new_uid() -> String {
    let t = crate::idp::new_token();
    format!("evt-{}@n3xu5.art", &t[..16])
}

fn now() -> i64 {
    crate::util::now_secs() as i64
}

fn pad(n: i64) -> String {
    format!("{n:02}")
}

fn day_key(p: &Parts) -> String {
    format!("{}-{}-{}", p.year, pad(p.month0 + 1), pad(p.day))
}

/// `fmtWhen`, honouring the member's clock preference (RS-83): `HH:MM` with `clock_24h`, else
/// `h:MM am`/`h:MM pm` (12 am for midnight, 12 pm for noon, no leading zero on the hour).
/// RS-91 wraps it in a `<time data-unix>` so `static/js/datefmt.mjs` can restyle it.
fn fmt_when(secs: i64, clock_24h: bool) -> String {
    let p = jsdate::parts(secs);
    let time = if clock_24h {
        format!("{}:{}", pad(p.hour), pad(p.minute))
    } else {
        let suffix = if p.hour < 12 { "am" } else { "pm" };
        let hour = match p.hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{hour}:{} {suffix}", pad(p.minute))
    };
    let text = format!("{}-{}-{} {time} UTC", p.year, pad(p.month0 + 1), pad(p.day),);
    format!("<time data-unix=\"{secs}\">{text}</time>")
}

/// A new private feed link for the member, replacing any old one. Only its SHA-256 is kept
/// (`users.cal_token`), as for sessions and draft links, so the link is shown this once and a
/// copy of the database opens no one's feed (audit 2026-11-11, D-57 finding 2).
async fn new_feed_token(db: &SqlitePool, user_id: i64) -> Result<String, AppError> {
    let token = crate::idp::new_token();
    sqlx::query("UPDATE users SET cal_token = ? WHERE id = ?")
        .bind(sha256_hex(&token))
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(token)
}

async fn has_feed(db: &SqlitePool, user_id: i64) -> Result<bool, AppError> {
    let t: Option<String> = sqlx::query_scalar("SELECT cal_token FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .flatten();
    Ok(t.is_some_and(|t| !t.is_empty()))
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

/// `expandRecurrence`: instances from `ev`'s start, stepping by its rule, that start inside
/// `[from, ..]` while the cursor is at most `to` (400 steps at most, as the reference).
fn expand(ev: &Ev, from: i64, to: i64) -> Vec<Ev> {
    let Some(rule) = ev.recurrence.as_deref().filter(|r| !r.is_empty()) else {
        return vec![ev.clone()];
    };
    let start = ev.starts_at;
    let duration = ev.ends_at.filter(|&e| e != 0).unwrap_or(start) - start;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cursor = start;
    for _ in 0..400 {
        if cursor > to {
            break;
        }
        if cursor >= from && seen.insert(cursor) {
            out.push(Ev {
                starts_at: cursor,
                ends_at: Some(cursor + duration),
                ..ev.clone()
            });
        }
        cursor = match rule {
            "daily" => cursor + 86_400,
            "weekly" => cursor + 7 * 86_400,
            "monthly" | "full-moon" | "new-moon" => jsdate::add_months(cursor, 1),
            "yearly" => jsdate::add_years(cursor, 1),
            _ => return out,
        };
    }
    out
}

/// The events member `uid` may see, as a condition on `events`: public ones, those of the
/// calendars they're crew on (`mine`, from [`project_ids`]), those they made, and those shared
/// with them. Every list and feed of a member's events uses it, and [`may_see`] is the same rule
/// for one event, so a list and a single read can't disagree (D-57 finding 1). `e` is the
/// events table's alias with its dot (`""` or `"e."`). Binds: `mine`, then `uid` twice.
fn seen_by(e: &str, mine: &[String]) -> String {
    format!(
        "({e}project IN ({}) OR {e}visibility = 'public' OR {e}created_by = ? \
          OR {e}id IN (SELECT event_id FROM calendar_shares WHERE shared_with = ?))",
        in_list(mine)
    )
}

/// Whether `sess` may see event `id`: public, crew of its project, its creator, or shared with
/// them ([`seen_by`] for one event). The single `.ics`, RSVP and the JSON reads all ask this.
async fn may_see(
    db: &SqlitePool,
    sess: Option<&Session>,
    id: i64,
    project: &str,
    visibility: &str,
) -> Result<bool, AppError> {
    if visibility == "public" {
        return Ok(true);
    }
    let Some(s) = sess else { return Ok(false) };
    if is_crew(db, Some(s), project).await? {
        return Ok(true);
    }
    let hit: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM events WHERE id = ?1 AND (created_by = ?2
           OR id IN (SELECT event_id FROM calendar_shares WHERE shared_with = ?2))",
    )
    .bind(id)
    .bind(s.user_id.0)
    .fetch_optional(db)
    .await?;
    Ok(hit.is_some())
}

/// The events `uid` may see ([`seen_by`]) with extra conditions.
async fn visible(
    db: &SqlitePool,
    mine: &[String],
    uid: i64,
    cond: &str,
    binds: &[i64],
) -> Result<Vec<Ev>, AppError> {
    let sql = format!(
        "SELECT {EV_COLS} FROM events WHERE {} {cond} ORDER BY starts_at",
        seen_by("", mine)
    );
    let mut q = sqlx::query_as::<_, Ev>(sqlx::AssertSqlSafe(sql));
    for id in mine {
        q = q.bind(id);
    }
    q = q.bind(uid).bind(uid);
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
            "/cal/token" if query_param(&uri, "regen").as_deref() == Some("1") => {
                if !origin_ok(&headers) {
                    return Ok(cal_page(
                        "<p class=\"err\">bad origin</p>",
                        StatusCode::FORBIDDEN,
                        None,
                    ));
                }
                // The link is shown on this answer only (it's stored hashed), so the page is
                // rendered here rather than after a redirect, and never cached.
                let token = new_feed_token(&db, sess.user_id.0).await?;
                let mut r = list(&db, &uri, sess, &origin, Some(&token)).await?;
                r.headers_mut().insert(
                    header::CACHE_CONTROL,
                    axum::http::HeaderValue::from_static("no-store"),
                );
                return Ok(r);
            }
            _ => {}
        }
    }
    if query_param(&uri, "regen").as_deref() == Some("confirm") {
        return Ok(cal_page(
            "<h1>regenerate feed link?</h1>
<p class=\"err\">Your current <code>/cal/me/&lt;token&gt;.ics</code> link stops working the instant you do this.</p>
<p>Any calendar app already subscribed to it — phone, desktop, Obsidian — will quietly stop
receiving updates until you paste the new link in. Do this if the old one leaked, or if you've lost
it: it was shown only once, so it can't be shown again.</p>
<form method=\"post\" action=\"/cal/token?regen=1\"><input type=\"submit\" value=\"yes, regenerate →\"></form>
<p class=\"hint\"><a href=\"/cal/?view=list\">← cancel, keep my current link</a></p>",
            StatusCode::OK,
            Some(sess),
        ));
    }
    if query_param(&uri, "view").as_deref() == Some("list") {
        return list(&db, &uri, sess, &origin, None).await;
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
    let today_p = jsdate::parts(now());
    let int = |k: &str| {
        query_param(uri, k)
            .and_then(|v| jsdate::parse_int(&v))
            .filter(|&n| n != 0)
    };
    let y = int("y").unwrap_or(today_p.year);
    let m = int("m").unwrap_or(today_p.month0 + 1);
    let first = jsdate::utc(y, m - 1, 1, 0, 0, 0);
    // RS-83/RS-91: a week starts on any day (0 = Sunday); the grid always starts on the first
    // day of the week on or before the 1st.
    let weekday = jsdate::parts(first).weekday;
    let offset = (weekday - sess.week_start).rem_euclid(7);
    let grid_start = first - offset * 86_400;
    let grid_end = grid_start + 41 * 86_400;
    let mine = project_ids(db, sess.user_id.0, sess.role).await?;
    let rows = visible(db, &mine, sess.user_id.0, "AND starts_at < ?", &[grid_end]).await?;
    let mut expanded = Vec::new();
    for ev in &rows {
        if ev.recurrence.as_deref().is_some_and(|r| !r.is_empty()) {
            expanded.extend(expand(ev, grid_start, grid_end));
        } else {
            let end = ev.ends_at.filter(|&e| e != 0).unwrap_or(ev.starts_at);
            if end >= grid_start && ev.starts_at <= grid_end {
                expanded.push(ev.clone());
            }
        }
    }
    let mut by_day: std::collections::HashMap<String, Vec<&Ev>> = std::collections::HashMap::new();
    for ev in &expanded {
        by_day
            .entry(day_key(&jsdate::parts(ev.starts_at)))
            .or_default()
            .push(ev);
    }
    let today = day_key(&today_p);
    let mut grid = String::new();
    for i in 0..42 {
        let d = jsdate::parts(grid_start + i * 86_400);
        let key = day_key(&d);
        let mut cls = vec!["cd"];
        if d.month0 != m - 1 {
            cls.push("empty");
        }
        if key == today {
            cls.push("today");
        }
        let evts: String = by_day
            .get(&key)
            .map(|evs| {
                evs.iter()
                    .map(|ev| {
                        let recurring = ev.recurrence.as_deref().is_some_and(|r| !r.is_empty());
                        format!(
                            "<a class=\"de{}\" href=\"/cal/?view=list&y={y}&m={m}{}\" title=\"{t}\">{t}</a>",
                            if ev.visibility == "public" { " pub" } else { "" },
                            if recurring { String::new() } else { format!("#e{}", ev.id) },
                            t = esc(&ev.title),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        grid.push_str(&format!(
            "<div class=\"{}\"><div class=\"dn\" data-unix=\"{}\">{}</div>{evts}</div>",
            cls.join(" "),
            grid_start + i * 86_400,
            d.day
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
<a class=\"cta add-event\" href=\"/cal/?view=list#new-event\">+ new event</a>
<div class=\"view-toggle\"><a class=\"active\" href=\"/cal/?view=month&y={y}&m={m}\">month</a> <a href=\"/cal/?view=list\">list</a> <a href=\"/cal/?view=radial&z=month&y={y}&m={m}\">radial</a></div>
{FEED_HINT}
<div class=\"cal-nav\">
  <a href=\"/cal/?view=month&y={prev_y}&m={prev_m}\">← {prev_name} {prev_y}</a>
  <span class=\"month-label\">{month_name} {y}</span>
  <a href=\"/cal/?view=month&y={next_y}&m={next_m}\">{next_name} {next_y} →</a>
</div>
<div class=\"cal-grid\">
  {header}
  {grid}
</div>
<p class=\"hint\">click an event to see details and RSVP · <a href=\"/cal/?view=list\">list view with full details →</a></p>
{display}",
        handle = esc(&sess.handle),
        prev_name = name(prev_m),
        month_name = name(m),
        next_name = name(next_m),
        display = display_form(sess),
    );
    Ok(cal_page(&body, StatusCode::OK, Some(sess)))
}

/// The line on the month and radial views that leads to the feed box. That box is only on the
/// list view, which phones never land on by themselves (hand test, 12-23).
const FEED_HINT: &str = "<p class=\"hint feed-hint\"><a href=\"/cal/?view=list#feed\">get these events in your phone or calendar app →</a></p>";

/// `new_feed`: a feed link just made, shown on this page only.
async fn list(
    db: &SqlitePool,
    uri: &axum::http::Uri,
    sess: &Session,
    origin: &str,
    new_feed: Option<&str>,
) -> Result<Response, AppError> {
    let mine = project_ids(db, sess.user_id.0, sess.role).await?;
    let grid_y = query_param(uri, "y").and_then(|v| jsdate::parse_int(&v));
    let grid_m = query_param(uri, "m").and_then(|v| jsdate::parse_int(&v));
    let events = match (grid_y.filter(|&y| y != 0), grid_m.filter(|&m| m != 0)) {
        (Some(y), Some(m)) => {
            let m_start = jsdate::utc(y, m - 1, 1, 0, 0, 0);
            let m_end = jsdate::utc(y, m, 0, 23, 59, 59);
            let rows = visible(
                db,
                &mine,
                sess.user_id.0,
                "AND starts_at <= ? AND (ends_at >= ? OR (ends_at IS NULL AND starts_at >= ?))",
                &[m_end, m_start, m_start],
            )
            .await?;
            rows.iter()
                .flat_map(|ev| expand(ev, m_start, m_end))
                .collect::<Vec<_>>()
        }
        _ => {
            visible(
                db,
                &mine,
                sess.user_id.0,
                "AND starts_at >= ?",
                &[now() - 86_400],
            )
            .await?
        }
    };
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
                "<form method=\"post\" action=\"/cal/action\" style=\"display:inline\"><input type=\"hidden\" name=\"event_id\" value=\"{}\"><input type=\"hidden\" name=\"{name}\" value=\"{val}\"><input type=\"submit\" value=\"{val}{}\"></form>",
                ev.id,
                if cur == Some(val) { " ✓" } else { "" }
            )
        };
        let (st, rs) = (stance.as_deref(), rsvp.as_deref());
        let ends = ev
            .ends_at
            .filter(|&e| e != 0)
            .map(|e| format!(" – {}", fmt_when(e, sess.clock_24h)))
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
<div class=\"event-head\"><strong>{title}</strong> <span class=\"badge {vis}\">{vis}</span> <span class=\"hint\">{project}</span></div>
<span class=\"hint\">{when}{ends}{location}</span>
{descr}
<p class=\"tally\">👍 {a} · 👎 {d} · going {g}</p>
<div class=\"event-actions\">{s1} {s2}
   {r1} {r2} {r3}</div>
<p class=\"hint\">{chat}<a href=\"/cal/event/{id}.ics\">subscribe to this event (.ics) →</a></p>
</div>",
            id = ev.id,
            title = esc(&ev.title),
            vis = ev.visibility,
            project = if ev.project.starts_with("me:") {
                "personal".to_string()
            } else {
                esc(&ev.project)
            },
            when = fmt_when(ev.starts_at, sess.clock_24h),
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
                format!("<option value=\"{}\" selected>just me</option>", esc(p))
            } else {
                format!("<option>{}</option>", esc(p))
            }
        })
        .collect();
    let create = format!(
        "<h2 id=\"new-event\">new event</h2>
<form method=\"post\" action=\"/cal/event\">
  <label>calendar</label><select aria-label=\"calendar\" name=\"project\">{opts}</select>
  <label>title</label><input aria-label=\"title\" name=\"title\" required>
  <label>starts</label><input aria-label=\"starts\" name=\"starts_at\" type=\"datetime-local\" required>
  <label>ends (optional)</label><input aria-label=\"ends (optional)\" name=\"ends_at\" type=\"datetime-local\">
  <label>location</label><input aria-label=\"location\" name=\"location\">
  <label>description</label><textarea aria-label=\"description\" name=\"descr\"></textarea>
  <label>chat link (optional)</label><input aria-label=\"chat link (optional)\" name=\"chat_url\" placeholder=\"matrix/board URL\">
  <label>who can see it</label><select aria-label=\"who can see it\" name=\"visibility\"><option value=\"crew\">only that calendar's people</option><option value=\"public\">anyone</option></select>
  <input type=\"submit\" value=\"create →\"></form>
<p class=\"hint\">Calendar events aren't end-to-end encrypted: they're stored as you type them.</p>"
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
<li>Make your private feed link here, then copy it (it's shown only once).</li>
<li><strong>Google Calendar</strong> (this covers Android): on a computer, open calendar.google.com, then
<em>Other calendars</em> → <em>+</em> → <em>From URL</em>, and paste. It shows up on your phone after that.</li>
<li><strong>iPhone</strong>: Settings → Calendar → Accounts → Add Account → Other → <em>Add Subscribed
Calendar</em>, and paste. <strong>Mac</strong>: Calendar → File → <em>New Calendar Subscription</em>.</li>
<li>Any other app: look for \"subscribe\" or \"add calendar from URL\".</li>
</ol>
The feed has every event you can see, not just public ones. Calendar apps refresh it on their own
schedule, often every few hours.<br>";
    let feed_note = match new_feed {
        Some(token) => format!(
            "{subscribe}
<code>{}</code><br>
<span class=\"err\">Copy it now: it's shown only this once. Treat it like a password — anyone who has it
can read your crew events without logging in.</span>",
            esc(&format!("{origin}/cal/me/{token}.ics"))
        ),
        None if has_feed(db, sess.user_id.0).await? => format!(
            "{subscribe}
Your private feed link is on. It was shown once, when it was made; we keep only a fingerprint of it,
so nobody can read it back, us included. Lost it? Make a new one (the old one stops working).
<a class=\"cta\" href=\"/cal/?view=list&amp;regen=confirm\">regenerate feed link</a>"
        ),
        None => format!(
            "{subscribe}
<form method=\"post\" action=\"/cal/token?regen=1\"><input type=\"submit\" value=\"make my private feed link →\"></form>"
        ),
    };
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
<a class=\"cta add-event\" href=\"/cal/?view=list#new-event\">+ new event</a>
<div class=\"view-toggle\"><a href=\"/cal/?view=month{ym}\">month</a> <a class=\"active\" href=\"/cal/?view=list{ym}\">list</a> <a href=\"/cal/?view=radial\">radial</a></div>
<div class=\"note\">{feed_note}</div>
{feeds}
{list}
{create}
{display}",
        handle = esc(&sess.handle),
        display = display_form(sess),
    );
    Ok(cal_page(&body, StatusCode::OK, Some(sess)))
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
    let ends = jsdate::parse(get("ends_at")).map(|ms| ms.div_euclid(1000));
    ensure_personal(db, get("project"), sess).await?;
    sqlx::query(
        "INSERT INTO events (project,title,descr,location,starts_at,ends_at,visibility,chat_url,uid,created_by)
         VALUES (?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(get("project"))
    .bind(get("title"))
    .bind(get("descr"))
    .bind(get("location"))
    .bind(starts.div_euclid(1000))
    .bind(ends)
    .bind(if get("visibility") == "public" { "public" } else { "crew" })
    .bind(get("chat_url"))
    .bind(new_uid())
    .bind(sess.user_id.0)
    .execute(db)
    .await?;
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
    let ev: Option<(i64, String, String)> =
        sqlx::query_as("SELECT id, project, visibility FROM events WHERE id = ?")
            .bind(get("event_id"))
            .fetch_optional(db)
            .await?;
    let Some((id, project, visibility)) = ev else {
        return Ok(super::redirect("/cal"));
    };
    if !may_see(db, Some(sess), id, &project, &visibility).await? {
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
    if !may_see(db, sess, ev.id, &ev.project, &ev.visibility).await? {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "forbidden").into_response());
    }
    Ok(ics(
        vcalendar(&vevent(&ev, origin), &ev.title),
        Some(format!("event-{}.ics", ev.id)),
    ))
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
    let rows: Vec<Ev> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EV_COLS} FROM events WHERE project = ? AND visibility = 'public' ORDER BY starts_at"
    )))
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
    let user: Option<(i64, String, String)> =
        sqlx::query_as("SELECT id, handle, role FROM users WHERE cal_token = ? AND disabled = 0")
            .bind(sha256_hex(token))
            .fetch_optional(db)
            .await?;
    let Some((id, handle, role)) = user else {
        return Ok(AppError::not_found().into_response());
    };
    let role = if role == "admin" {
        Role::Admin
    } else {
        Role::User
    };
    let mine = project_ids(db, id, role).await?;
    let rows = visible(db, &mine, id, "", &[]).await?;
    let v: Vec<String> = rows.iter().map(|e| vevent(e, origin)).collect();
    Ok(ics(
        vcalendar(&v.join("\r\n"), &format!("n3xu5 — {handle}")),
        Some(format!("n3xu5-{handle}.ics")),
    ))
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

fn one_of<'a>(v: Option<&'a Value>, list: &[&str]) -> Option<&'a str> {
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
    let mine = project_ids(&db, uid, sess.role).await?;
    let since = now() - 86_400;
    let shared = sqlx::query(
        "SELECT e.* FROM events e JOIN calendar_shares cs ON cs.event_id = e.id
          WHERE cs.shared_with = ? AND e.starts_at >= ? ORDER BY e.starts_at",
    )
    .bind(uid)
    .bind(since)
    .fetch_all(&db)
    .await?;
    let owned = sqlx::query(
        "SELECT * FROM events WHERE created_by = ? AND starts_at >= ? ORDER BY starts_at",
    )
    .bind(uid)
    .bind(since)
    .fetch_all(&db)
    .await?;
    let mut project_events = Vec::new();
    if !mine.is_empty() {
        let sql = format!(
            "SELECT * FROM events WHERE (project IN ({}) OR visibility = 'public')
               AND starts_at >= ? AND created_by != ? ORDER BY starts_at",
            in_list(&mine)
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for p in &mine {
            q = q.bind(p);
        }
        project_events = q.bind(since).bind(uid).fetch_all(&db).await?;
    }
    // A Map keyed by id: first insertion keeps its place, the last row for an id wins.
    let mut order: Vec<i64> = Vec::new();
    let mut by_id: std::collections::HashMap<i64, &SqliteRow> = std::collections::HashMap::new();
    for r in owned.iter().chain(&shared).chain(&project_events) {
        let id = col_i64(r, "id").unwrap_or_default();
        if by_id.insert(id, r).is_none() {
            order.push(id);
        }
    }
    let mut rows: Vec<&SqliteRow> = order.iter().map(|id| by_id[id]).collect();
    rows.sort_by_key(|r| col_i64(r, "starts_at").unwrap_or_default());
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
    may_see(
        db,
        Some(sess),
        col_i64(ev, "id").unwrap_or_default(),
        &col_str(ev, "project"),
        &col_str(ev, "visibility"),
    )
    .await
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
    let shares = sqlx::query(
        "SELECT cs.*, u.handle FROM calendar_shares cs JOIN users u ON u.id = cs.shared_with WHERE cs.event_id = ?",
    )
    .bind(ev_id)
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
        "INSERT INTO events (project,title,descr,location,starts_at,ends_at,visibility,chat_url,uid,created_by,
                             type,parent_id,duration_minutes,recurrence)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    );
    let bind_err = |e: String| AppError::Internal(e);
    q = rows::bind(q, f("project")).map_err(bind_err)?;
    q = rows::bind(q, f("title")).map_err(bind_err)?;
    q = rows::bind(q, Some(or(f("descr"), &empty))).map_err(bind_err)?;
    q = rows::bind(q, Some(or(f("location"), &empty))).map_err(bind_err)?;
    q = q.bind(starts.div_euclid(1000)).bind(ends);
    q = q.bind(if one_of(f("visibility"), &["public"]).is_some() {
        "public"
    } else {
        "crew"
    });
    q = rows::bind(q, Some(or(f("chat_url"), &empty))).map_err(bind_err)?;
    q = q.bind(new_uid()).bind(sess.user_id.0).bind(kind);
    q = rows::bind(q, Some(or(f("parent_id"), &null))).map_err(bind_err)?;
    q = rows::bind(q, Some(or(f("duration_minutes"), &null))).map_err(bind_err)?;
    q = q.bind(one_of(f("recurrence"), &RECURRENCES));
    let id = q.execute(&db).await?.last_insert_rowid();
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
    if b.contains_key("visibility") {
        let v = if one_of(f("visibility"), &["public"]).is_some() {
            "public"
        } else {
            "crew"
        };
        sets.push(("visibility", V::Str(Some(v))));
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
    if sets.is_empty() {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "nothing to update").into_response());
    }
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
    q.execute(&db).await?;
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
    for id in project_ids(&db, sess.user_id.0, sess.role).await? {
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
    let q = rows::bind(
        sqlx::query(
            "INSERT INTO calendar_shares (event_id, shared_by, shared_with) VALUES (?, ?, ?)",
        ),
        b.get("event_id"),
    )
    .map_err(AppError::Internal)?;
    match q.bind(sess.user_id.0).bind(target).execute(&db).await {
        Ok(_) => {}
        Err(e) if e.to_string().contains("UNIQUE") => {
            return Ok(json(
                StatusCode::OK,
                "{\"ok\":true,\"note\":\"already shared\"}".into(),
            ));
        }
        Err(e) => return Err(e.into()),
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
        sqlx::query("SELECT id FROM users WHERE handle = ? AND unfinished = 0"),
        b.get("handle"),
    )
    .map_err(AppError::Internal)?
    .fetch_optional(&db)
    .await?;
    let Some(target) = target.and_then(|r| col_i64(&r, "id")) else {
        return Ok(AppError::new(StatusCode::NOT_FOUND, "user not found").into_response());
    };
    rows::bind(
        sqlx::query(
            "DELETE FROM calendar_shares WHERE event_id = ? AND shared_by = ? AND shared_with = ?",
        ),
        b.get("event_id"),
    )
    .map_err(AppError::Internal)?
    .bind(sess.user_id.0)
    .bind(target)
    .execute(&db)
    .await?;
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
            fmt_when(at(0, 5), false),
            expect(at(0, 5), "2026-01-01 12:05 am UTC")
        );
        assert_eq!(
            fmt_when(at(9, 30), false),
            expect(at(9, 30), "2026-01-01 9:30 am UTC")
        );
        assert_eq!(
            fmt_when(at(12, 0), false),
            expect(at(12, 0), "2026-01-01 12:00 pm UTC")
        );
        assert_eq!(
            fmt_when(at(23, 59), false),
            expect(at(23, 59), "2026-01-01 11:59 pm UTC")
        );
        // The default 24-hour clock is unchanged.
        assert_eq!(
            fmt_when(at(9, 30), true),
            expect(at(9, 30), "2026-01-01 09:30 UTC")
        );
        assert_eq!(
            fmt_when(at(0, 5), true),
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
) -> Result<Vec<Occurrence>, AppError> {
    let uid = sess.user_id.0;
    let mine = project_ids(db, uid, sess.role).await?;
    let sql = format!(
        "SELECT e.id, e.project, e.title, e.descr, e.location, e.starts_at, e.ends_at, e.visibility,
                e.chat_url, e.uid, e.type, e.recurrence, e.created_by, ea.rsvp
           FROM events e
           LEFT JOIN event_actions ea ON ea.event_id = e.id AND ea.user_id = ?
          WHERE {}
            AND e.starts_at <= ?
            AND (COALESCE(e.recurrence, '') != ''
                 OR COALESCE(NULLIF(e.ends_at, 0), e.starts_at) >= ?)
          ORDER BY e.starts_at",
        seen_by("e.", &mine)
    );
    let mut q = sqlx::query_as::<_, OccRow>(sqlx::AssertSqlSafe(sql)).bind(uid);
    for p in &mine {
        q = q.bind(p);
    }
    let rows = q
        .bind(uid)
        .bind(uid)
        .bind(to)
        .bind(from)
        .fetch_all(db)
        .await?;
    let me = personal(uid);
    let mut out = Vec::new();
    for r in rows {
        let is_mine = r.created_by == uid || r.ev.project == me;
        let instances = if r.ev.recurrence.as_deref().is_some_and(|x| !x.is_empty()) {
            // An instance that began before `from` but runs into it still overlaps: start the
            // expansion a little early and filter on the end.
            let span = r.ev.ends_at.filter(|&e| e != 0).unwrap_or(r.ev.starts_at) - r.ev.starts_at;
            expand(&r.ev, from - span.max(0), to)
        } else {
            vec![r.ev.clone()]
        };
        for ev in instances {
            let end = ev.ends_at.filter(|&e| e != 0).unwrap_or(ev.starts_at);
            if end < from || ev.starts_at > to {
                continue;
            }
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
    for id in project_ids(db, sess.user_id.0, sess.role).await? {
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
