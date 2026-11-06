//! `/settings` (RS-81): one place that lists every setting a member has. The display settings
//! (week start and clock format) are saved here; everything else links to where it lives: the
//! account page, the IdP, and the chat page.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::any;

use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings", any(page))
        .route("/settings/", any(page))
}

/// The member's display preferences, as stored.
async fn prefs(db: &sqlx::SqlitePool, user_id: i64) -> Result<(i64, i64), AppError> {
    let row: Option<(i64, i64)> =
        sqlx::query_as("SELECT week_start, clock_24h FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(db)
            .await?;
    Ok(row.unwrap_or((0, 1)))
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
        let field = |k: &str| f.get(k).map_or("", String::as_str);
        let (Some(week_start), Some(clock_24h)) = (
            field("week_start").parse::<i64>().ok(),
            field("clock_24h").parse::<i64>().ok(),
        ) else {
            return Err(AppError::new(
                StatusCode::BAD_REQUEST,
                "week_start and clock_24h must be 0 or 1",
            ));
        };
        if !matches!(week_start, 0 | 1) || !matches!(clock_24h, 0 | 1) {
            return Err(AppError::new(
                StatusCode::BAD_REQUEST,
                "week_start and clock_24h must be 0 or 1",
            ));
        }
        sqlx::query("UPDATE users SET week_start = ?, clock_24h = ? WHERE id = ?")
            .bind(week_start)
            .bind(clock_24h)
            .bind(sess.user_id.0)
            .execute(&db)
            .await?;
        return Ok(super::redirect("/settings?saved=1"));
    }

    let (week_start, clock_24h) = prefs(&db, sess.user_id.0).await?;
    let saved = uri.query().is_some_and(|q| {
        url::form_urlencoded::parse(q.as_bytes()).any(|(k, v)| k == "saved" && v == "1")
    });
    let idp = esc(app.site.idp_domain());
    let sel = |v: i64, want: i64| if v == want { " selected" } else { "" };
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
  <label>week starts on</label><select aria-label=\"week starts on\" name=\"week_start\"><option value=\"0\"{sun}>Sunday</option><option value=\"1\"{mon}>Monday</option></select>
  <label>clock</label><select aria-label=\"clock\" name=\"clock_24h\"><option value=\"1\"{c24}>24-hour (14:30)</option><option value=\"0\"{c12}>12-hour (2:30 pm)</option></select>
  <input type=\"submit\" value=\"save\">
</form>
<h2>chat</h2>
<p class=\"hint\">talk with the co-op on IRC or Matrix: <a href=\"/chat\">chat</a>.</p>",
        if saved {
            "<p class=\"ok\">saved.</p>"
        } else {
            ""
        },
        sun = sel(week_start, 0),
        mon = sel(week_start, 1),
        c24 = sel(clock_24h, 1),
        c12 = sel(clock_24h, 0),
    );
    Ok(super::doc(
        "settings",
        &body,
        StatusCode::OK,
        Some(sess),
        "",
    ))
}
