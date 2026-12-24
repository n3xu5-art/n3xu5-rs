//! Signing in to a member's Jellyfin with a n3xu5 account (MEDIA-LINKS.md §4).
//!
//! It is Jellyfin's Quick Connect with n3xu5 doing the approving. An app asks its Jellyfin for a
//! six-digit code and keeps a secret; whoever approves the code decides whose session the secret
//! buys. The Jellyfin needs nothing installed.
//!
//! **In a browser**, `/n3xu5/start` on the link's host asks for the code itself, keeps the secret
//! in that tab, and goes to `/watch/in/…` on the co-op site, which knows who the member is. That
//! page approves nothing: it sends the browser back with a grant, good once and for two minutes.
//! `/n3xu5/finish` approves only when the grant comes with the secret of the very code it was for,
//! so a code someone else asked for, sent as a link, signs nobody in anywhere.
//!
//! **In an app or on a TV** there is no way back into the app, so the member approves the code on
//! the co-op site by hand (`apps::watch`), after reading what asked for it.

use axum::Json;
use axum::body::{Bytes, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::jellyfin::JfError;
use super::{Link, Media, account_on};
use crate::apps::esc;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::Bucket;
use crate::state::AppState;

const SCRIPT: &str = include_str!("../../assets/media-signin.mjs");
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// `/` and everything under `/n3xu5/` on the link's host. `path` is cleaned.
pub async fn serve(
    state: &AppState,
    media: &Media,
    link: &Link,
    coop: &str,
    path: &str,
    ip: &str,
    req: Request,
) -> Response {
    let get = matches!(*req.method(), Method::GET | Method::HEAD);
    match path {
        "/" | "/n3xu5/start" | "/n3xu5/finish" if get => page(state, link, coop),
        "/n3xu5/signin.mjs" if get => (
            [
                (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            SCRIPT,
        )
            .into_response(),
        "/n3xu5/finish" if req.method() == Method::POST => {
            if !state.limiters().await.allow(Bucket::MediaSignIn, ip) {
                return said(
                    StatusCode::TOO_MANY_REQUESTS,
                    "Too many tries. Wait a minute.",
                );
            }
            match finish(state, media, link, req).await {
                Ok(r) => r,
                Err(e) => e.into_response(),
            }
        }
        _ => super::proxy::text(StatusCode::NOT_FOUND, "not found"),
    }
}

/// The one page: the script does what the address says.
fn page(state: &AppState, link: &Link, coop: &str) -> Response {
    let watch = format!("{}/watch", state.origin(coop));
    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"UTF-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\
<meta name=\"robots\" content=\"noindex, nofollow\"><meta name=\"referrer\" content=\"no-referrer\">\
<title>{handle}'s Jellyfin</title><style>{style}{font}</style></head>\
<body data-watch=\"{watch}\" data-handle=\"{handle}\"><div class=\"wrap\"><main id=\"main\">\
<h1>{handle}'s Jellyfin</h1>\
<p id=\"say\" role=\"status\">Signing you in with n3xu5…</p>\
<div id=\"code\" class=\"panel\" hidden><p>Your code is <strong id=\"digits\"></strong></p>\
<p><a class=\"cta\" id=\"open\" target=\"_blank\" rel=\"noopener noreferrer\">Sign in with n3xu5 in your browser</a></p>\
<p class=\"hint\">Check that it shows the same code, approve it, then come back here.</p></div>\
<p id=\"again\" hidden><a class=\"cta\" href=\"/n3xu5/start\">Try again</a></p>\
<noscript><p class=\"err\">Jellyfin's web app needs JavaScript, and so does signing in to it.</p></noscript>\
</main></div><script type=\"module\" src=\"/n3xu5/signin.mjs\"></script></body></html>",
        handle = esc(&link.handle),
        watch = esc(&watch),
        style = include_str!("../../templates/app/style.css"),
        font = include_str!("../../templates/font.css"),
    );
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, CSP),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        html,
    )
        .into_response()
}

fn said(status: StatusCode, msg: &str) -> Response {
    let mut r = (status, Json(json!({ "error": msg }))).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

#[derive(Deserialize)]
struct Finish {
    grant: String,
    secret: String,
}

async fn finish(
    state: &AppState,
    media: &Media,
    link: &Link,
    req: Request,
) -> Result<Response, AppError> {
    if !origin_ok(req.headers()) || crate::apps::json_only(req.headers()).is_some() {
        return Ok(said(StatusCode::FORBIDDEN, "bad origin"));
    }
    let body = to_bytes(req.into_body(), 4096).await.unwrap_or_default();
    let Ok(f) = serde_json::from_slice::<Finish>(&body) else {
        return Ok(said(StatusCode::BAD_REQUEST, "bad request"));
    };
    let stale = || {
        said(
            StatusCode::GONE,
            "That sign-in ran out or was already used.",
        )
    };
    let Some((user, code)) = media.spend(link.id, &f.grant) else {
        return Ok(stale());
    };
    // The secret must be the one behind the code the grant was given for: this is the browser
    // that asked.
    match media.code_state(&link.upstream, &f.secret).await {
        Ok((_, c)) if c == code => {}
        Ok(_) | Err(JfError::Refused(_)) => return Ok(stale()),
        Err(_) => return Ok(unreachable()),
    }
    let db = state.db().await;
    // Still on the link, a moment after the grant was given.
    let Some(jf_user) = account_on(&db, link.id, user).await? else {
        return Ok(said(StatusCode::FORBIDDEN, "You aren't on this Jellyfin."));
    };
    let Some(key) = link.api_key(state) else {
        return Err(AppError::Internal("media: the API key doesn't open".into()));
    };
    match media.approve(&link.upstream, &key, &code, &jf_user).await {
        Ok(()) => {
            media.done_waiting(link.id, &code);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Err(JfError::Refused(404)) => Ok(stale()),
        Err(JfError::Refused(_)) => Ok(said(
            StatusCode::BAD_GATEWAY,
            "This Jellyfin no longer lets n3xu5 sign people in. Its owner can reconnect it.",
        )),
        Err(_) => Ok(unreachable()),
    }
}

fn unreachable() -> Response {
    said(
        StatusCode::BAD_GATEWAY,
        "This Jellyfin isn't answering. The computer it runs on may be off or offline.",
    )
}

/// Jellyfin's sign-in screen, with a way in through n3xu5 and, when Jellyfin's own passwords
/// don't work here, without the form that asks for one. `None` leaves the answer as it was.
pub fn branding(answer: &[u8], local_accounts: bool) -> Option<Bytes> {
    let Value::Object(mut b) = serde_json::from_slice(answer).ok()? else {
        return None;
    };
    let had = |b: &serde_json::Map<String, Value>, k: &str| {
        b.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let disclaimer = had(&b, "LoginDisclaimer");
    b.insert(
        "LoginDisclaimer".into(),
        format!(
            "<form action=\"/n3xu5/start\"><button type=\"submit\" class=\"raised button-submit block emby-button\">Sign in with n3xu5</button></form>\n\n{disclaimer}"
        )
        .into(),
    );
    if !local_accounts {
        let css = had(&b, "CustomCss");
        b.insert(
            "CustomCss".into(),
            format!(
                "{css}\n#loginPage .manualLoginForm,#loginPage .visualLoginForm,#loginPage .btnManual,#loginPage .btnForgotPassword{{display:none!important}}"
            )
            .into(),
        );
    }
    Some(Bytes::from(Value::Object(b).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_screen_gains_a_way_in_and_keeps_the_owners_words() {
        let out = branding(br#"{"LoginDisclaimer":"Be kind.","X":1}"#, false).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        let d = v["LoginDisclaimer"].as_str().unwrap();
        assert!(d.contains("/n3xu5/start") && d.ends_with("Be kind."), "{d}");
        assert!(v["CustomCss"].as_str().unwrap().contains("manualLoginForm"));
        assert_eq!(v["X"], 1);
        let out = branding(b"{}", true).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert!(
            v.get("CustomCss").is_none(),
            "passwords work: keep the form"
        );
        assert!(branding(b"nonsense", true).is_none());
    }
}
