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
use crate::theme::Theme;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings", any(page))
        .route("/settings/", any(page))
        .route("/theme.css", axum::routing::get(theme_css))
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
async fn prefs(db: &sqlx::SqlitePool, user_id: i64) -> Result<DisplayPrefs, AppError> {
    let row: Option<(i64, i64, String, String, String, String, String)> = sqlx::query_as(
        "SELECT week_start, clock_24h, date_format, time_zone, calendar_system, numerals, theme
           FROM users WHERE id = ?",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map_or_else(DisplayPrefs::default, |r| DisplayPrefs {
        week_start: r.0,
        clock_24h: r.1,
        date_format: r.2,
        time_zone: r.3,
        calendar_system: r.4,
        numerals: r.5,
        theme: Theme::parse(&r.6),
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
            return Ok(super::doc(
                "settings",
                "<p class=\"err\">bad origin</p>",
                StatusCode::FORBIDDEN,
                None,
                "",
            ));
        }
        let f: BTreeMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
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
        sqlx::query(
            "UPDATE users SET week_start = ?, clock_24h = ?, date_format = ?, time_zone = ?,
                    calendar_system = ?, numerals = ?, theme = ? WHERE id = ?",
        )
        .bind(p.week_start)
        .bind(p.clock_24h)
        .bind(&p.date_format)
        .bind(&p.time_zone)
        .bind(&p.calendar_system)
        .bind(&p.numerals)
        .bind(p.theme.name())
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
    let saved = uri.query().is_some_and(|q| {
        url::form_urlencoded::parse(q.as_bytes()).any(|(k, v)| k == "saved" && v == "1")
    });
    let idp = esc(app.site.idp_domain());
    let body = format!(
        "<h1>settings</h1>
{}
<h2>account</h2>
<p class=\"hint\">password, PGP key, data key and JavaScript: <a href=\"/account\">account</a>.</p>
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
}

/// `GET /theme.css` (RS-101, RS-102). With `?t=<name>` it's the preset's `:root` block: it reads
/// no session, so it says nothing about the member, and the same name always gives the same
/// bytes (public and cacheable). Without `t` the answer depends on who's asking: on a site, the
/// signed-in member's own look, otherwise the site default; on the identity provider, the IdP
/// session or the look cookie. That answer is personal, so it's private and varies by cookie.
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
    Ok(site_theme_css(&app?, q.t.as_deref()))
}

/// The site host's answer (RS-101, RS-102), shared with the dispatcher above.
fn site_theme_css(app: &App, t: Option<&str>) -> Response {
    if let Some(name) = t {
        return (
            StatusCode::OK,
            [
                (CONTENT_TYPE, "text/css; charset=utf-8"),
                (CACHE_CONTROL, "public, max-age=3600"),
            ],
            Theme::parse(name).css(),
        )
            .into_response();
    }
    let theme = app.session.as_ref().map_or(Theme::Default, |s| s.theme);
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "text/css; charset=utf-8"),
            (CACHE_CONTROL, "private, no-store"),
            (VARY, "Cookie"),
        ],
        theme.css(),
    )
        .into_response()
}
