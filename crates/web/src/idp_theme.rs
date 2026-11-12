//! `/theme.css` on the identity provider (RS-102). The sign-in pages are drawn before a member
//! has said who they are, so they can't carry a per-member `?t=` link. Instead this route works
//! out whose look it is from the request: a completed IdP session first, then the look cookie
//! (the last preset used on this device), then the site default. It never holds an id or a
//! handle: the cookie remembers only a preset's name.
//!
//! The route itself is registered in `apps::settings` so there's one `/theme.css` on the router;
//! this module is the identity-provider half of that handler.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, SET_COOKIE, VARY};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::error::AppError;
use crate::session;
use crate::state::AppState;
use crate::theme::{TextSize, Theme};

/// A year: the cookie only ever names a preset, so it's safe to keep.
const LOOK_MAX_AGE: i64 = 31_536_000;

fn look_cookie(value: &str, max_age: i64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{}={value}; Max-Age={max_age}; Path=/; Secure; HttpOnly; SameSite=Lax",
        crate::cookies::look()
    ))
    .expect("preset names are safe")
}

/// The cookie's value for a look and size: `light.l`, `.xl`, or just `light` (or empty) when the
/// size is normal.
fn combined(theme: Theme, size: TextSize) -> String {
    if size == TextSize::Normal {
        theme.name().to_string()
    } else {
        format!("{}.{}", theme.name(), size.name())
    }
}

/// A cookie value back to a look and size. The first `.` separates them; without one it's a look
/// alone (older cookies, and the form the site writes when only a look is chosen).
fn split(value: &str) -> (Theme, TextSize) {
    match value.split_once('.') {
        Some((t, s)) => (Theme::parse(t), TextSize::parse(s)),
        None => (Theme::parse(value), TextSize::Normal),
    }
}

/// The identity provider's answer for `GET /theme.css`. `no-store`, not a lifetime: a browser
/// kept showing the old look on reload with `max-age=300` and with `no-cache` (seen in a
/// browser, 2026-11-12), and the body is a few hundred bytes.
pub(crate) async fn theme_css(state: &AppState, headers: &HeaderMap) -> Result<Response, AppError> {
    let db = state.db().await;
    let cookie = session::token(headers, crate::cookies::look());
    let (theme, size, set_cookie) = match crate::idp::current(&db, headers).await? {
        Some(s) if s.stage == "full" => {
            let stored: Option<(Option<String>, Option<String>)> =
                sqlx::query_as("SELECT theme, text_size FROM users WHERE id = ?")
                    .bind(s.user_id)
                    .fetch_optional(&db)
                    .await?;
            let (theme, size) = stored.map_or((Theme::Default, TextSize::Normal), |r| {
                (
                    Theme::parse(r.0.as_deref().unwrap_or("")),
                    TextSize::parse(r.1.as_deref().unwrap_or("")),
                )
            });
            // Keep the cookie in step with the member's own choice: set it when it differs, and
            // clear it when they've gone back to the defaults.
            let wanted = combined(theme, size);
            let set = if cookie.as_deref().unwrap_or("") == wanted {
                None
            } else if theme == Theme::Default && size == TextSize::Normal {
                Some(look_cookie("", 0))
            } else {
                Some(look_cookie(&wanted, LOOK_MAX_AGE))
            };
            (theme, size, set)
        }
        _ => {
            let (theme, size) = cookie
                .as_deref()
                .map_or((Theme::Default, TextSize::Normal), split);
            (theme, size, None)
        }
    };
    let mut res = (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "text/css; charset=utf-8"),
            (CACHE_CONTROL, "private, no-store"),
            (VARY, "Cookie"),
        ],
        format!("{}{}", theme.css(), size.css()),
    )
        .into_response();
    if let Some(c) = set_cookie {
        res.headers_mut().insert(SET_COOKIE, c);
    }
    Ok(res)
}
