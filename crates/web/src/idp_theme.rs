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
use crate::theme::Theme;

/// A year: the cookie only ever names a preset, so it's safe to keep.
const LOOK_MAX_AGE: i64 = 31_536_000;

fn look_cookie(value: &str, max_age: i64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{}={value}; Max-Age={max_age}; Path=/; Secure; HttpOnly; SameSite=Lax",
        crate::cookies::look()
    ))
    .expect("preset names are safe")
}

/// The identity provider's answer for `GET /theme.css`. `no-store`, not a lifetime: a browser
/// kept showing the old look on reload with `max-age=300` and with `no-cache` (seen in a
/// browser, 2026-11-12), and the body is a few hundred bytes.
pub(crate) async fn theme_css(state: &AppState, headers: &HeaderMap) -> Result<Response, AppError> {
    let db = state.db().await;
    let cookie = session::token(headers, crate::cookies::look());
    let (theme, set_cookie) = match crate::idp::current(&db, headers).await? {
        Some(s) if s.stage == "full" => {
            let stored: Option<String> = sqlx::query_scalar("SELECT theme FROM users WHERE id = ?")
                .bind(s.user_id)
                .fetch_optional(&db)
                .await?;
            let theme = Theme::parse(stored.as_deref().unwrap_or(""));
            // Keep the cookie in step with the member's own choice: set it when it differs, and
            // clear it when they've gone back to the default.
            let set = if cookie.as_deref().unwrap_or("") == theme.name() {
                None
            } else if theme == Theme::Default {
                Some(look_cookie("", 0))
            } else {
                Some(look_cookie(theme.name(), LOOK_MAX_AGE))
            };
            (theme, set)
        }
        _ => (cookie.as_deref().map_or(Theme::Default, Theme::parse), None),
    };
    let mut res = (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "text/css; charset=utf-8"),
            (CACHE_CONTROL, "private, no-store"),
            (VARY, "Cookie"),
        ],
        theme.css(),
    )
        .into_response();
    if let Some(c) = set_cookie {
        res.headers_mut().insert(SET_COOKIE, c);
    }
    Ok(res)
}
