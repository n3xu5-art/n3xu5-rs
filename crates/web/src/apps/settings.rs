//! `/settings` (RS-81, RS-91): one place that lists every setting a member has. The display
//! settings are saved here; everything else links to where it lives: the account page, the IdP,
//! and the chat page.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Extension, OriginalUri, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, VARY};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;

use super::{App, esc};
use crate::Tenant;
use crate::config::TenantKind;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;
use crate::theme::{TextSize, Theme};
use n3xu5_core::words;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings", any(page))
        .route("/settings/", any(page))
        .route("/theme.css", axum::routing::get(theme_css))
        .route("/words.mjs", axum::routing::get(words_module))
        .route("/api/settings", axum::routing::get(api_settings))
}

/// How the member wants dates, times and colors, for the desktop app.
async fn api_settings(app: App) -> Response {
    let Some(s) = app.session.as_ref() else {
        return AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response();
    };
    let body = serde_json::json!({
        "week_start": s.week_start,
        "clock_24h": s.clock_24h,
        "date_format": s.date_format,
        "time_zone": s.time_zone,
        "theme": s.theme.name(),
        "text_size": s.text_size.name(),
    });
    crate::util::json(StatusCode::OK, body.to_string())
}

/// The shared names (`n3xu5_core::words`) for the website's scripts, and `size`.
async fn words_module() -> Response {
    let js = words::module() + include_str!("../../static-pages/shared.mjs");
    ([(CONTENT_TYPE, "text/javascript; charset=utf-8")], js).into_response()
}

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// `value`, and the example the label shows.
const DATE_FORMATS: [(&str, &str); 6] = [
    ("auto", "automatic"),
    ("iso", "2026-11-06"),
    ("dmy", "6/11/2026"),
    ("mdy", "11/6/2026"),
    ("long", "6 November 2026"),
    ("unix", "unix seconds"),
];

/// The calendar systems `Intl.DateTimeFormat` knows.
const CALENDAR_SYSTEMS: [&str; 18] = [
    "buddhist",
    "chinese",
    "coptic",
    "dangi",
    "ethioaa",
    "ethiopic",
    "gregory",
    "hebrew",
    "indian",
    "islamic",
    "islamic-civil",
    "islamic-rgsa",
    "islamic-tbla",
    "islamic-umalqura",
    "iso8601",
    "japanese",
    "persian",
    "roc",
];

/// The numbering systems `Intl.DateTimeFormat` knows.
const NUMERALS: [&str; 11] = [
    "latn", "arab", "arabext", "beng", "deva", "fullwide", "hanidec", "hebr", "tamldec", "thai",
    "tibt",
];

/// The member's display preferences, as stored (RS-83 and RS-91).
#[derive(Clone)]
pub(crate) struct DisplayPrefs {
    pub week_start: i64,
    pub clock_24h: i64,
    pub date_format: String,
    pub time_zone: String,
    pub calendar_system: String,
    pub numerals: String,
    pub theme: Theme,
    pub text_size: TextSize,
}

impl Default for DisplayPrefs {
    fn default() -> DisplayPrefs {
        DisplayPrefs {
            week_start: 0,
            clock_24h: 1,
            date_format: "auto".into(),
            time_zone: String::new(),
            calendar_system: "gregory".into(),
            numerals: "latn".into(),
            theme: Theme::Default,
            text_size: TextSize::Normal,
        }
    }
}

impl DisplayPrefs {
    pub(crate) fn from_session(s: &Session) -> DisplayPrefs {
        DisplayPrefs {
            week_start: s.week_start,
            clock_24h: if s.clock_24h { 1 } else { 0 },
            date_format: s.date_format.clone(),
            time_zone: s.time_zone.clone(),
            calendar_system: s.calendar_system.clone(),
            numerals: s.numerals.clone(),
            theme: s.theme,
            text_size: s.text_size,
        }
    }
}

/// The look picker (RS-101), only on `/settings`: the calendar's own display form posts the same
/// handler without it, and an absent field leaves the stored choice alone.
pub(crate) fn theme_html(p: &DisplayPrefs) -> String {
    let mut options = String::new();
    for (theme, label) in Theme::ALL {
        options.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            theme.name(),
            if p.theme == theme { " selected" } else { "" },
            label
        ));
    }
    format!(
        "<label for=\"set-theme\">look</label><select id=\"set-theme\" aria-label=\"look\" name=\"theme\">{options}</select>"
    )
}

/// The text size picker (RS-106), only on `/settings`, directly under the look picker.
pub(crate) fn size_html(p: &DisplayPrefs) -> String {
    let mut options = String::new();
    for (size, label) in TextSize::ALL {
        options.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            size.name(),
            if p.text_size == size { " selected" } else { "" },
            label
        ));
    }
    format!(
        "<label for=\"set-size\">text size</label><select id=\"set-size\" aria-label=\"text size\" name=\"text_size\">{options}</select>"
    )
}

/// The display form's fields, shared by `/settings` and the calendar page's own form.
pub(crate) fn fields_html(p: &DisplayPrefs) -> String {
    let mut week = String::new();
    for (i, name) in WEEKDAYS.iter().enumerate() {
        week.push_str(&format!(
            "<option value=\"{i}\"{}>{name}</option>",
            if p.week_start == i as i64 {
                " selected"
            } else {
                ""
            }
        ));
    }
    let clock = format!(
        "<option value=\"1\"{}>24-hour (14:30)</option><option value=\"0\"{}>12-hour (2:30 pm)</option>",
        if p.clock_24h == 1 { " selected" } else { "" },
        if p.clock_24h == 0 { " selected" } else { "" },
    );
    let date_formats: String = DATE_FORMATS
        .iter()
        .map(|(value, label)| {
            format!(
                "<option value=\"{value}\"{}>{label}</option>",
                if p.date_format == *value {
                    " selected"
                } else {
                    ""
                }
            )
        })
        .collect();
    let calendars: String = CALENDAR_SYSTEMS
        .iter()
        .map(|value| {
            format!(
                "<option value=\"{value}\"{}>{value}</option>",
                if p.calendar_system == *value {
                    " selected"
                } else {
                    ""
                }
            )
        })
        .collect();
    let numerals: String = NUMERALS
        .iter()
        .map(|value| {
            format!(
                "<option value=\"{value}\"{}>{value}</option>",
                if p.numerals == *value {
                    " selected"
                } else {
                    ""
                }
            )
        })
        .collect();
    format!(
        "<label for=\"set-week\">week starts on</label><select id=\"set-week\" aria-label=\"week starts on\" name=\"week_start\">{week}</select>
  <label for=\"set-clock\">clock</label><select id=\"set-clock\" aria-label=\"clock\" name=\"clock_24h\">{clock}</select>
  <label for=\"set-date\">date format</label><select id=\"set-date\" aria-label=\"date format\" name=\"date_format\">{date_formats}</select>
  <label for=\"set-calendar\">calendar</label><select id=\"set-calendar\" aria-label=\"calendar\" name=\"calendar_system\">{calendars}</select>
  <label for=\"set-numerals\">numerals</label><select id=\"set-numerals\" aria-label=\"numerals\" name=\"numerals\">{numerals}</select>
  <label for=\"tz-list\">time zone</label><select id=\"tz-list\" aria-label=\"time zone\" name=\"time_zone\"><option value=\"\">browser default</option>{tz}</select>",
        // The rest of the list comes from the browser (`datefmt.mjs`), which is also what uses it.
        tz = if p.time_zone.is_empty() {
            String::new()
        } else {
            format!("<option selected>{}</option>", esc(&p.time_zone))
        },
    )
}

/// The member's display preferences, as stored.
#[derive(sqlx::FromRow)]
struct PrefsRow {
    week_start: i64,
    clock_24h: i64,
    date_format: String,
    time_zone: String,
    calendar_system: String,
    numerals: String,
    theme: String,
    text_size: String,
}

async fn prefs(db: &sqlx::SqlitePool, user_id: i64) -> Result<DisplayPrefs, AppError> {
    let row: Option<PrefsRow> = sqlx::query_as(
        "SELECT week_start, clock_24h, date_format, time_zone, calendar_system, numerals, theme,
                text_size
           FROM users WHERE id = ?",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map_or_else(DisplayPrefs::default, |r| DisplayPrefs {
        week_start: r.week_start,
        clock_24h: r.clock_24h,
        date_format: r.date_format,
        time_zone: r.time_zone,
        calendar_system: r.calendar_system,
        numerals: r.numerals,
        theme: Theme::parse(&r.theme),
        text_size: TextSize::parse(&r.text_size),
    }))
}

fn bad_setting() -> AppError {
    AppError::new(StatusCode::BAD_REQUEST, "invalid display setting")
}

/// Empty (the browser's own zone), or 1–64 characters of `A-Za-z0-9_+/-`.
fn valid_time_zone(z: &str) -> bool {
    z.is_empty()
        || (z.len() <= 64
            && z.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'/' | b'-')))
}

async fn page(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/settings"));
    };
    let db = state.db().await;
    if method == Method::POST {
        // The same check as every other form here: a foreign Origin is refused, a missing one
        // passes (as in the reference; the session cookie isn't sent cross-site anyway).
        if !origin_ok(&headers) {
            return Ok(super::bad_origin("settings", None));
        }
        let f: BTreeMap<String, String> = crate::util::form_pairs(&body).into_iter().collect();
        let mut p = prefs(&db, sess.user_id.0).await?;
        // Every field is optional in the POST: an absent one keeps its stored value, so an
        // older form (or the calendar's) can save only what it shows. Anything present must be
        // one of the allowed values.
        if let Some(v) = f.get("week_start") {
            let n: i64 = v.parse().map_err(|_| bad_setting())?;
            if !(0..=6).contains(&n) {
                return Err(bad_setting());
            }
            p.week_start = n;
        }
        if let Some(v) = f.get("clock_24h") {
            let n: i64 = v.parse().map_err(|_| bad_setting())?;
            if !matches!(n, 0 | 1) {
                return Err(bad_setting());
            }
            p.clock_24h = n;
        }
        if let Some(v) = f.get("date_format") {
            if !DATE_FORMATS.iter().any(|(value, _)| value == v) {
                return Err(bad_setting());
            }
            p.date_format = v.clone();
        }
        if let Some(v) = f.get("calendar_system") {
            if !CALENDAR_SYSTEMS.contains(&v.as_str()) {
                return Err(bad_setting());
            }
            p.calendar_system = v.clone();
        }
        if let Some(v) = f.get("numerals") {
            if !NUMERALS.contains(&v.as_str()) {
                return Err(bad_setting());
            }
            p.numerals = v.clone();
        }
        if let Some(v) = f.get("time_zone") {
            if !valid_time_zone(v) {
                return Err(bad_setting());
            }
            p.time_zone = v.clone();
        }
        // The look is a preset name or empty; anything else falls back to the site default rather
        // than being stored (RS-101). No 400 here: a stale or tampered picker just gets the default.
        if let Some(v) = f.get("theme") {
            p.theme = Theme::parse(v);
        }
        // Same for the text size (RS-106): only a preset's name (or nothing) is stored.
        if let Some(v) = f.get("text_size") {
            p.text_size = TextSize::parse(v);
        }
        sqlx::query(
            "UPDATE users SET week_start = ?, clock_24h = ?, date_format = ?, time_zone = ?,
                    calendar_system = ?, numerals = ?, theme = ?, text_size = ? WHERE id = ?",
        )
        .bind(p.week_start)
        .bind(p.clock_24h)
        .bind(&p.date_format)
        .bind(&p.time_zone)
        .bind(&p.calendar_system)
        .bind(&p.numerals)
        .bind(p.theme.name())
        .bind(p.text_size.name())
        .bind(sess.user_id.0)
        .execute(&db)
        .await?;
        // The calendar page's own form comes back to the calendar; nothing else may be named
        // here (no open redirect).
        if f.get("return").map(String::as_str) == Some("/cal") {
            return Ok(super::redirect("/cal"));
        }
        return Ok(super::redirect("/settings?saved=1"));
    }

    let p = prefs(&db, sess.user_id.0).await?;
    let saved = crate::util::query_pairs(&uri)
        .iter()
        .any(|(k, v)| k == "saved" && v == "1");
    let idp = esc(app.site.idp_domain());
    let body = format!(
        "<h1>settings</h1>
{}
<h2>account</h2>
<p class=\"hint\">password, PGP key, data key and JavaScript: <a href=\"/account\">account</a>.</p>
<h2>sharing</h2>
<p class=\"hint\">everything of yours that someone else can see, and the way to stop it: <a href=\"/share\">sharing</a>.</p>
<h2>sign-in and security</h2>
<p class=\"hint\">second factors, recovery and your password are managed at the identity provider:</p>
<ul>
<li><a href=\"https://{idp}/security\">second factors</a></li>
<li><a href=\"https://{idp}/recovery\">how you can recover your account</a></li>
<li><a href=\"https://{idp}/password\">change your password</a></li>
</ul>
<h2>display</h2>
<p class=\"hint\">how dates and times are shown to you.</p>
<form method=\"post\" action=\"/settings\">
  {}
  {}
  {}
  <input type=\"submit\" value=\"save\">
</form>
<h2>chat</h2>
<p class=\"hint\">talk with the co-op on IRC or Matrix: <a href=\"/chat\">chat</a>.</p>",
        if saved {
            "<p class=\"ok\">saved.</p>"
        } else {
            ""
        },
        theme_html(&p),
        size_html(&p),
        fields_html(&p),
    );
    Ok(super::doc(
        "settings",
        &body,
        StatusCode::OK,
        Some(sess),
        "",
    ))
}

#[derive(serde::Deserialize)]
pub(crate) struct ThemeQuery {
    t: Option<String>,
    s: Option<String>,
}

/// `GET /theme.css` (RS-101, RS-102, RS-106). With `?t=<look>&s=<size>` it's the preset's `:root`
/// block followed by the size rule; it reads no session, so it says nothing about the member, and
/// the same names always give the same bytes (public and cacheable). Either may be absent. Without
/// a query the answer depends on who's asking: on a site, the signed-in member's own look and size,
/// otherwise the defaults; on the identity provider, the IdP session or the look cookie. That
/// answer is personal, so it's private and varies by cookie.
async fn theme_css(
    Extension(tenant): Extension<Tenant>,
    State(state): State<AppState>,
    app: Result<App, AppError>,
    headers: HeaderMap,
    Query(q): Query<ThemeQuery>,
) -> Result<Response, AppError> {
    if tenant.kind == TenantKind::Idp {
        return crate::idp_theme::theme_css(&state, &headers).await;
    }
    Ok(site_theme_css(&app?, q.t.as_deref(), q.s.as_deref()))
}

/// The site host's answer (RS-101, RS-102, RS-106), shared with the dispatcher above.
fn site_theme_css(app: &App, t: Option<&str>, s: Option<&str>) -> Response {
    if t.is_some() || s.is_some() {
        let theme = Theme::parse(t.unwrap_or(""));
        let size = TextSize::parse(s.unwrap_or(""));
        return (
            StatusCode::OK,
            [
                (CONTENT_TYPE, "text/css; charset=utf-8"),
                (CACHE_CONTROL, "public, max-age=3600"),
            ],
            format!("{}{}", theme.css(), size.css()),
        )
            .into_response();
    }
    let (theme, size) = app
        .session
        .as_ref()
        .map_or((Theme::Default, TextSize::Normal), |s| {
            (s.theme, s.text_size)
        });
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "text/css; charset=utf-8"),
            (CACHE_CONTROL, "private, no-store"),
            (VARY, "Cookie"),
        ],
        format!("{}{}", theme.css(), size.css()),
    )
        .into_response()
}
