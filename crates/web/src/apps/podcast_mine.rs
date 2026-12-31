//! `/podcasts/my`: what a member follows, new episodes, favorites and the queue. The lists are sealed
//! (`super::podcast_lists`), so the page is made in the browser (`/podcasts.mjs`).
//!
//! The browser asks for the feeds of these shows one at a time, without the sign-in, because a hundred
//! such requests with it would tell the server the whole list of one member (PODCASTS.md §8). A
//! pass that is the same for all members keeps everybody else out.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use n3xu5_podcast::{episode_id, show_id, web_address};
use serde::Deserialize;
use serde_json::json;

use super::podcasts::{bare, blocks, html, over_https, with_sound};
use super::{App, unlock_panel};
use crate::ClientIp;
use crate::access::now;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::podcasts::feeds::Trouble;
use crate::ratelimit::Bucket;
use crate::session::Session;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/podcasts/my", get(page))
        .route("/podcasts.mjs", get(module))
        .route("/podcast-player.mjs", get(player))
        .route(
            "/api/podcasts/pass",
            post(pass).layer(DefaultBodyLimit::max(BODY)),
        )
        .route(
            "/api/podcasts/feeds",
            post(feed).layer(DefaultBodyLimit::max(BODY)),
        )
}

/// Bytes of a request: an address and three names.
const BODY: usize = 16 << 10;
/// Bytes of the longest name of a show (docs/formats/podcast-lists). A longer one costs time for each episode.
const NAME: usize = 64;

/// The newest episodes that one answer has. The show's page has the others.
const NEWEST: usize = 100;

async fn module(State(state): State<AppState>) -> Result<Response, AppError> {
    script(&state, include_str!("../../static-pages/podcasts.mjs"))
}

async fn player(State(state): State<AppState>) -> Result<Response, AppError> {
    script(
        &state,
        include_str!("../../static-pages/podcast-player.mjs"),
    )
}

fn script(state: &AppState, text: &'static str) -> Result<Response, AppError> {
    if state.0.podcasts.is_none() {
        return Err(AppError::not_found());
    }
    let kind = [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")];
    Ok((kind, text).into_response())
}

/// The place for "Follow" and the like on the page of a show or an episode. `data` is what the button
/// saves, as `data-…` attributes. Empty for a member who can't have lists yet.
pub(super) fn buttons(sess: &Session, data: &str) -> String {
    if !sess.js_enabled {
        return "<p class=\"hint\">To follow shows and keep favorites, turn on JavaScript in <a href=\"/account\">your account settings</a>.</p>".into();
    }
    if sess.data_pubkey.as_deref().is_none_or(str::is_empty) {
        return "<p class=\"hint\">To follow shows and keep favorites, open <a href=\"/podcasts/my\">My podcasts</a> one time first.</p>".into();
    }
    format!(
        "{}<noscript><p class=\"hint\">To follow shows and keep favorites, turn on JavaScript in your browser.</p></noscript><div id=\"pod-act\"{data}></div><p id=\"pod-state\" role=\"status\"></p>\
         <script src=\"/podcasts.mjs\" type=\"module\"></script>",
        unlock_panel(sess)
    )
}

async fn page(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    if state.0.podcasts.is_none() {
        return Err(AppError::not_found());
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/podcasts/my"));
    };
    let head = "<p><a href=\"/podcasts\">Podcasts</a></p><h1>My podcasts</h1>";
    let why = "<p>Your shows, favorites and queue are encrypted in your browser, and nobody else can read them. This needs JavaScript.</p>";
    if !sess.js_enabled {
        let b = format!(
            "{head}{why}<p>JavaScript is off in <a href=\"/account\">your account settings</a>. Turn it on there to use this page.</p>"
        );
        return Ok(html(sess, "My podcasts", &b, StatusCode::OK));
    }
    let b = format!(
        "{head}{unlock}<noscript>{why}</noscript>\
         <p id=\"pod-state\" role=\"status\"></p>\
         <div id=\"pod-my\" hidden>\
         <section id=\"pod-now\" aria-labelledby=\"pod-title\" hidden><h2 id=\"pod-title\" tabindex=\"-1\"></h2><p class=\"hint\" id=\"pod-show\"></p>\
         <audio id=\"pod-media\" controls preload=\"none\" aria-labelledby=\"pod-title\"></audio><div id=\"pod-player\"></div></section>\
         <div class=\"view-toggle\" id=\"pod-tabs\" role=\"group\" aria-label=\"Lists\">\
         <button type=\"button\" data-list=\"new\">new</button> <button type=\"button\" data-list=\"queue\">queue</button> \
         <button type=\"button\" data-list=\"favorites\">favorites</button> <button type=\"button\" data-list=\"shows\">shows</button></div>\
         <section aria-labelledby=\"pod-head\"><h2 id=\"pod-head\" tabindex=\"-1\"></h2><div id=\"pod-more\" class=\"hint\"></div>\
         <ul class=\"eps\" id=\"pod-list\"></ul></section>\
         <p class=\"hint\">When you press \"play\", the show's server sees your internet address (IP address), as with each podcast app.</p>\
         <p class=\"hint\">Your lists are encrypted in your browser. The server sees their size, and not what is in them.</p></div>\
         <script src=\"/podcasts.mjs\" type=\"module\"></script>",
        unlock = unlock_panel(sess),
    );
    Ok(with_sound(html(sess, "My podcasts", &b, StatusCode::OK)))
}

fn said(status: StatusCode, v: serde_json::Value) -> Response {
    let mut r = (status, Json(v)).into_response();
    let no = HeaderValue::from_static("no-store");
    r.headers_mut().insert(header::CACHE_CONTROL, no);
    r
}

/// A pass for `feed`, for a signed-in member.
async fn pass(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let podcasts = state.0.podcasts.as_ref().ok_or_else(AppError::not_found)?;
    let _ = try_r!(super::json_session(&app, &headers));
    if !origin_ok(&headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let pass = podcasts.pass(now());
    Ok(said(StatusCode::OK, json!({ "pass": pass })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    pass: String,
    /// The address of a show in our index. Any other one is refused and not kept.
    feed: String,
    /// The name that the member's list has for the show, which names its episodes.
    show: Option<String>,
    /// Only this episode, however old it is.
    episode: Option<String>,
}

/// One show, for the browser of a member who doesn't say which.
async fn feed(
    // Only on a site with accounts. Who is signed in is never looked at here.
    _app: App,
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let podcasts = state.0.podcasts.as_ref().ok_or_else(AppError::not_found)?;
    if let Some(r) = super::json_only(&headers) {
        return Ok(r);
    }
    if !origin_ok(&headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let soon = state.limiters().await.allow(Bucket::PodcastFeeds, &ip);
    let (true, Some(_waits)) = (soon, podcasts.wait(&ip, "feeds")) else {
        let why = "too many shows at a time: wait a moment";
        return Err(AppError::new(StatusCode::TOO_MANY_REQUESTS, why));
    };
    let bad = || AppError::new(StatusCode::BAD_REQUEST, "not a request for a show");
    let asked: Wanted = serde_json::from_slice(&body).map_err(|_| bad())?;
    if !podcasts.pass_ok(&asked.pass, now()) {
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "the pass is old"));
    }
    let gone = |why: &str| Err(AppError::new(StatusCode::NOT_FOUND, why));
    if asked.show.as_ref().is_some_and(|s| s.len() > NAME) {
        return Err(bad());
    }
    let address = web_address(&asked.feed).ok_or_else(bad)?;
    let found = podcasts.index.by_feed(&address).await;
    let Ok(found) = found else {
        let why = "something went wrong here: try again in a moment";
        return Err(AppError::new(StatusCode::SERVICE_UNAVAILABLE, why));
    };
    let Some(show) = found else {
        return gone("this show is not in our list any more");
    };
    if blocks(&state.db().await).await?.contains(bare(&show.feed)) {
        return gone("this show isn't available on this site");
    }
    let answer = match podcasts.feeds.get(&show.feed, now()).await {
        Ok(a) if !a.feed.block => a,
        Ok(_) => return gone("the people who make this show don't want apps to list it"),
        Err(Trouble::Gone) => return gone(&Trouble::Gone.to_string()),
        Err(t) => return Err(AppError::new(StatusCode::BAD_GATEWAY, t.to_string())),
    };
    let f = &answer.feed;
    // On its own page, a show has the name that its feed gives now.
    let here = show_id(f.guid.as_deref(), &show.feed);
    let name = asked.show.as_deref().unwrap_or(&here);
    let episodes: Vec<_> = (f.episodes.iter())
        .map(|e| (episode_id(name, &e.guid), e))
        .filter(|(id, _)| asked.episode.as_ref().is_none_or(|want| want == id))
        .take(NEWEST)
        .map(|(id, e)| {
            json!({
                "id": id,
                "title": e.title,
                "published": e.published,
                "duration": e.duration,
                "explicit": e.explicit,
                "page": format!("/podcasts/show/{}/{}", show.id, episode_id(&here, &e.guid)),
                "sound": over_https(&e.sound.address),
                "video": e.sound.is_video(),
            })
        })
        .collect();
    Ok(said(
        StatusCode::OK,
        json!({
            "title": f.title,
            "page": format!("/podcasts/show/{}", show.id),
            "old": answer.trouble.is_some(),
            "episodes": episodes,
        }),
    ))
}
