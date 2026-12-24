//! The link's host, `media.<handle>.<co-op>`: everything a Jellyfin app asks for, passed to the
//! member's own machine once it may be.
//!
//! **What may pass** (MEDIA-LINKS.md §3):
//! - with no session, only what an app needs to find the server and start signing in
//!   ([`for_strangers`]);
//! - with one, everything, if Jellyfin says the session is live and its account belongs to
//!   someone on the link (or the owner lets Jellyfin's own accounts in);
//! - a stream or a picture with no session, only from an address that made a signed-in request
//!   within the hour. Jellyfin itself serves a film's file to anyone who knows its id, and some
//!   apps rely on that.
//!
//! What is being sent stops when its viewer loses access ([`Media::cut`]).
//!
//! Cookies pass in neither direction, so a member's machine never sees one of n3xu5's and can't
//! set one on its domain. Bodies are streamed, never kept, and no log line names what was asked
//! for.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody, to_bytes};
use axum::extract::Request;
use axum::http::header::{self, HeaderName};
use axum::http::uri::PathAndQuery;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, Version};
use axum::response::{IntoResponse, Response};
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::time::Sleep;

use super::{For, Link, Load, Media, Sending, Waiting, jellyfin, kids, perf, signin};
use crate::error::AppError;
use crate::ratelimit::{Bucket, bucket_key};
use crate::session::sha256_hex;
use crate::state::AppState;
use crate::util::now_secs;

/// Headers that belong to one connection (RFC 9110 §7.6.1), never passed on.
const HOP: [HeaderName; 8] = [
    header::CONNECTION,
    HeaderName::from_static("keep-alive"),
    header::PROXY_AUTHENTICATE,
    header::PROXY_AUTHORIZATION,
    header::TE,
    header::TRAILER,
    header::TRANSFER_ENCODING,
    header::UPGRADE,
];
/// What this server says about the client, whatever the client said itself.
const FORWARDED: [HeaderName; 5] = [
    header::FORWARDED,
    HeaderName::from_static("x-forwarded-for"),
    HeaderName::from_static("x-forwarded-host"),
    HeaderName::from_static("x-forwarded-proto"),
    HeaderName::from_static("x-real-ip"),
];
/// What a member's machine may not tell a browser about n3xu5's domain: cookies set on it or
/// cleared from all of it, another place to find it, and a script that would answer for `/n3xu5/`.
const NOT_THEIRS: [HeaderName; 4] = [
    header::SET_COOKIE,
    header::ALT_SVC,
    HeaderName::from_static("clear-site-data"),
    HeaderName::from_static("service-worker-allowed"),
];
/// How long the member's machine may take to start an answer. Jellyfin gives itself half an hour
/// to pull the subtitles out of a film; a machine that is gone is noticed sooner, by its silence
/// (`Media::new`; for a computer that calls in, by Caddy, which holds that connection).
const START: Duration = Duration::from_secs(1800);
/// The most of an answer that is read when it has to be looked at.
const MAX_LOOK: usize = 1024 * 1024;

pub(super) fn text(status: StatusCode, msg: &'static str) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "text/plain;charset=UTF-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        msg,
    )
        .into_response()
}

/// A request's path as Jellyfin will route it: percent-decoded once, lower case, no slash at the
/// end, without the prefix old clients use. `None` for one that could mean something else there
/// than here (dot segments, empty segments, backslashes, control characters).
fn clean(path: &str) -> Option<String> {
    let mut out = Vec::with_capacity(path.len());
    let b = path.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = path.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?.to_ascii_lowercase();
    if !s.starts_with('/') || s.contains(['\\', '\0']) || s.chars().any(char::is_control) {
        return None;
    }
    let s = s.strip_suffix('/').unwrap_or(&s);
    if s.split('/').skip(1).any(|p| matches!(p, "" | "." | "..")) {
        return None;
    }
    let s = ["/emby", "/mediabrowser"]
        .iter()
        .find_map(|p| {
            s.strip_prefix(p)
                .filter(|r| r.is_empty() || r.starts_with('/'))
        })
        .unwrap_or(s);
    Some(if s.is_empty() { "/".into() } else { s.into() })
}

/// Never passed on, whoever asks: setting the server up, resetting a password, and restarting it
/// (Jellyfin lets any account do that from its own network, where every request here comes from).
fn never(path: &str) -> bool {
    path == "/startup"
        || path.starts_with("/startup/")
        || path.starts_with("/users/forgotpassword")
        || matches!(path, "/system/restart" | "/system/shutdown")
}

const BY_PASSWORD: &str = "/users/authenticatebyname";
const BY_CODE: &str = "/users/authenticatewithquickconnect";
const ASK_CODE: &str = "/quickconnect/initiate";
const APPROVE: &str = "/quickconnect/authorize";
const BRANDING: &str = "/branding/configuration";

/// What anyone may ask for with no session: the web app's own files, what the server calls
/// itself, and the steps of signing in.
fn for_strangers(method: &Method, path: &str) -> bool {
    match *method {
        Method::GET | Method::HEAD => {
            path == "/web"
                || path.starts_with("/web/")
                || matches!(
                    path,
                    "/system/info/public"
                        | "/system/ping"
                        | BRANDING
                        | "/branding/css"
                        | "/branding/css.css"
                        | "/branding/splashscreen"
                        | "/quickconnect/enabled"
                        | "/quickconnect/connect"
                        | "/users/public"
                        | "/favicon.ico"
                        | "/robots.txt"
                )
        }
        Method::POST => matches!(path, ASK_CODE | BY_CODE | "/system/ping"),
        // A browser app on another origin asks first; the answer says nothing about the library.
        Method::OPTIONS => true,
        _ => false,
    }
}

/// Streams and pictures, which players and `<img>` fetch without a session.
fn media_file(method: &Method, path: &str) -> bool {
    matches!(*method, Method::GET | Method::HEAD)
        && (path.starts_with("/videos/")
            || path.starts_with("/audio/")
            || path.starts_with("/livetv/livestreamfiles/")
            || path.starts_with("/livetv/liverecordings/")
            || path.contains("/images/")
            || path == "/userimage")
}

#[derive(PartialEq, Eq)]
enum Film {
    /// Played as it comes.
    Now,
    /// The file itself, to watch where nobody counts the minutes.
    ToKeep,
}

/// Whether a request is for a film, a show or a song: what a child's limits are about.
fn plays(path: &str) -> Option<Film> {
    if path.starts_with("/items/") && (path.ends_with("/file") || path.ends_with("/download")) {
        return Some(Film::ToKeep);
    }
    let sent = ["/videos/", "/audio/", "/livetv/live"];
    let sent = sent.iter().any(|p| path.starts_with(p));
    (sent || path.ends_with("/playbackinfo")).then_some(Film::Now)
}

/// The session a request carries, wherever Jellyfin would look for one. `Err` when it carries
/// two different ones: Jellyfin might pick the other. Something that isn't a session (the web app
/// sends `Token="undefined"` before it has one) is none.
fn session_in(headers: &HeaderMap, uri: &Uri) -> Result<Option<String>, ()> {
    let mut found: Option<String> = None;
    let mut take = |t: &str| {
        let Some(t) = jellyfin::token(t.trim()) else {
            return Ok(());
        };
        let t = t.to_ascii_lowercase();
        match &found {
            Some(f) if *f != t => Err(()),
            _ => {
                found = Some(t);
                Ok(())
            }
        }
    };
    for name in ["authorization", "x-emby-authorization"] {
        for v in headers.get_all(name) {
            let v = v.to_str().map_err(|_| ())?;
            let rest = v.split_once(' ').map_or("", |(_, r)| r);
            for part in rest.split(',') {
                if let Some((k, t)) = part.split_once('=')
                    && k.trim().eq_ignore_ascii_case("token")
                {
                    take(t.trim().trim_matches('"'))?;
                }
            }
        }
    }
    for name in ["x-emby-token", "x-mediabrowser-token"] {
        for v in headers.get_all(name) {
            take(v.to_str().map_err(|_| ())?)?;
        }
    }
    for (k, v) in crate::util::query_pairs(uri) {
        if k.eq_ignore_ascii_case("apikey") || k.eq_ignore_ascii_case("api_key") {
            take(&v)?;
        }
    }
    Ok(found)
}

/// An answer that ends the request where it stands.
type Stop = Box<Response>;

/// The Jellyfin account this session is for, if it may use the link now.
async fn may_use(
    state: &AppState,
    media: &Media,
    link: &Link,
    session: &str,
    ip: &str,
    cuts: u64,
) -> Result<Option<String>, Stop> {
    let hash = sha256_hex(session);
    let who = match media.token(link.id, &hash) {
        Some(known) => known,
        None => {
            // Asking costs the member's machine a request, so made-up sessions run out. One it has
            // vouched for before isn't made up.
            if !media.has_known(link.id, &hash)
                && !state.limiters().await.allow(Bucket::SiteRead, ip)
            {
                return Err(slow_down().into());
            }
            let who = media
                .whose(&link.upstream, session)
                .await
                .map_err(|_| Stop::from(away()))?;
            media.remember_token(link.id, hash, who.clone(), cuts);
            who
        }
    };
    let Some(who) = who else { return Ok(None) };
    let may = on_link(state, link, &who).await?;
    Ok(may.then_some(who))
}

/// Whether this Jellyfin account may use the link.
async fn on_link(state: &AppState, link: &Link, who: &str) -> Result<bool, Stop> {
    // A child's is its adult's, while children's profiles are on.
    let kids = state.0.media.as_ref().is_some_and(|m| m.kids);
    let disabled: Option<bool> = sqlx::query_scalar(
        "SELECT u.disabled != 0 FROM media_people p JOIN users u ON u.id = p.user_id
          WHERE p.link_id = ?1 AND p.jf_user = ?2
         UNION ALL
         SELECT u.disabled != 0 OR NOT ?3 FROM media_kids k JOIN users u ON u.id = k.user_id
          WHERE k.link_id = ?1 AND k.jf_user = ?2",
    )
    .bind(link.id)
    .bind(who)
    .bind(kids)
    .fetch_optional(&state.db().await)
    .await
    .map_err(|e| Stop::from(AppError::from(e).into_response()))?;
    Ok(match disabled {
        Some(disabled) => !disabled,
        // On nobody's list: one of Jellyfin's own, if the owner lets those in.
        None => link.local_accounts,
    })
}

/// Whether what passed the gate still would, asked once more because someone somewhere lost access
/// meanwhile.
async fn still_may(
    state: &AppState,
    media: &Media,
    was: &Link,
    who: &For,
    from: &str,
) -> Result<bool, Stop> {
    let internal = |e: AppError| Stop::from(e.into_response());
    let db = state.db().await;
    let Some(link) = Link::by_id(&db, was.id).await.map_err(internal)? else {
        return Ok(false);
    };
    if !link.open()
        || link.upstream != was.upstream
        || super::held(&db, link.user_id).await.map_err(internal)?
    {
        return Ok(false);
    }
    match who {
        For::Account(who) => on_link(state, &link, who).await,
        For::Near => Ok(media.nearby(link.id, from).is_some()),
        For::Anyone => Ok(true),
    }
}

/// The member's machine didn't answer.
fn away() -> Response {
    text(
        StatusCode::BAD_GATEWAY,
        "This Jellyfin isn't answering. The computer it runs on may be off or offline.",
    )
}

fn unauthorized() -> Response {
    text(StatusCode::UNAUTHORIZED, "Sign in first.")
}

fn slow_down() -> Response {
    let mut r = text(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many tries. Wait a minute.",
    );
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    r
}

/// Answer a request on `media.<handle>.<coop>`.
pub async fn serve(state: &AppState, handle: &str, coop: &str, ip: &str, req: Request) -> Response {
    match answer(state, handle, coop, ip, req).await {
        Ok(r) => r,
        Err(r) => *r,
    }
}

async fn answer(
    state: &AppState,
    handle: &str,
    coop: &str,
    ip: &str,
    req: Request,
) -> Result<Response, Stop> {
    let gone = || text(StatusCode::NOT_FOUND, "not found");
    let Some(media) = &state.0.media else {
        return Ok(gone());
    };
    let internal = |e: AppError| Stop::from(e.into_response());
    let cuts = media.cuts.load(Ordering::SeqCst);
    let db = state.db().await;
    let Some(link) = Link::by_handle(&db, handle).await.map_err(internal)? else {
        return Ok(gone());
    };
    if super::held(&db, link.user_id).await.map_err(internal)? {
        return Ok(text(
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            "This link is unavailable while a report about it is dealt with.",
        ));
    }
    if !link.open() {
        return Ok(gone());
    }
    if let Err(e) = media.flush(&db, false).await {
        tracing::warn!(error = %e, "media: usage not written");
    }
    let method = req.method().clone();
    let Some(path) = clean(req.uri().path()) else {
        return Ok(text(StatusCode::BAD_REQUEST, "bad address"));
    };
    if path == "/" || path == "/n3xu5" || path.starts_with("/n3xu5/") {
        return Ok(signin::serve(state, media, &link, coop, &path, ip, req).await);
    }
    // A page's script may keep answering for part of this host from then on (a service worker).
    // Jellyfin's own lives under `/web/`; one from anywhere else could stand in for `/n3xu5/`.
    let worker = req.headers().contains_key("service-worker") && !path.starts_with("/web/");
    if worker || never(&path) || (path == BY_PASSWORD && !link.local_accounts) {
        return Ok(text(
            StatusCode::FORBIDDEN,
            "That isn't open through this link.",
        ));
    }
    let limiters = state.limiters().await;
    if matches!(path.as_str(), ASK_CODE | BY_CODE | BY_PASSWORD | APPROVE)
        && !limiters.allow(Bucket::MediaSignIn, ip)
    {
        return Ok(slow_down());
    }
    let from = bucket_key(ip);
    let session = session_in(req.headers(), req.uri()).map_err(|()| Stop::from(unauthorized()))?;
    let who = match &session {
        Some(s) => may_use(state, media, &link, s, ip, cuts).await?,
        None => None,
    };
    let near = match who {
        None if session.is_none() && media_file(&method, &path) => media.nearby(link.id, &from),
        _ => None,
    };
    let marks = who.is_some();
    let who = who.map(For::Account).or(near);
    let film = plays(&path);
    let kid = match &who {
        Some(For::Account(a)) if media.kids => kids::of_account(&db, link.id, a)
            .await
            .map_err(|e| internal(e.into()))?,
        _ => None,
    };
    if let Some(kid) = &kid {
        // Letting someone else in, or setting a password to sign in with, isn't a child's to do.
        if path == APPROVE || (path.starts_with("/users/") && path.ends_with("password")) {
            return Ok(text(StatusCode::FORBIDDEN, "Ask a grown-up."));
        }
        let resting = kid.resting(now_secs()).is_some();
        if film == Some(Film::ToKeep) || (film.is_some() && resting) {
            if path.ends_with("/playbackinfo") {
                // As Jellyfin says it, so an app has words for it.
                let no = serde_json::json!({ "MediaSources": [], "ErrorCode": "NotAllowed" });
                return Ok(axum::Json(no).into_response());
            }
            return Ok(text(StatusCode::FORBIDDEN, "No films now."));
        }
    }
    let over = kid.is_some() && film.is_some();
    if marks {
        media.mark_nearby(link.id, &from, cuts, kid.map(|k| k.jf_user).as_deref());
    } else {
        if who.is_none() && !limiters.allow(Bucket::SiteRead, ip) {
            return Ok(slow_down());
        }
        let open = for_strangers(&method, &path) || (path == BY_PASSWORD && link.local_accounts);
        // Jellyfin opens its event socket on any path that asks for one, `/system/ping` too.
        if (!open && who.is_none()) || upgrades(req.headers()) {
            return Ok(unauthorized());
        }
    }
    // Who has an account here is nobody's business when they can't sign in with it.
    if path == "/users/public" && !link.local_accounts {
        return Ok(axum::Json(Value::Array(Vec::new())).into_response());
    }
    // Jellyfin calls whoever it takes for its own network's fast enough for anything, and its player
    // then skips what it measured. Nobody at this address is on that network.
    if path == "/system/endpoint" {
        return Ok(
            axum::Json(serde_json::json!({ "IsLocal": false, "IsInNetwork": false }))
                .into_response(),
        );
    }
    let host = req.headers().get(header::HOST).cloned();
    let look = matches!(path.as_str(), BRANDING | ASK_CODE);
    let browser = req
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|u| u.contains("Mozilla/"));
    let who = who.unwrap_or(For::Anyone);
    let mut sending = Sending::new(media.load(link.id), who.clone(), film.is_some());
    let open = super::lock(&sending.load.open).len();
    if media.requests_per_link > 0 && open > media.requests_per_link {
        return Ok(text(
            StatusCode::SERVICE_UNAVAILABLE,
            "This Jellyfin has as many requests open as n3xu5's operator allows.",
        ));
    }
    // From here a cut finds it on the list. One that came between the gate and here didn't.
    if media.cuts.load(Ordering::SeqCst) != cuts
        && !still_may(state, media, &link, &who, &from).await?
    {
        return Ok(unauthorized());
    }
    let mut timing = media.perf.start(link.id, perf::kind(&path));
    let res = tokio::select! {
        r = pass_on(media, &link, req, host, ip, look) => r.inspect_err(|_| timing.failed())?,
        // A child's time ran out while it waited: they are still signed in.
        _ = &mut sending.cut => return Ok(if over {
            text(StatusCode::FORBIDDEN, "No films now.")
        } else {
            unauthorized()
        }),
    };
    let res = match res {
        Passed::Answer(r) => counted(media, r, sending, timing),
        Passed::Socket(r, near, far) => {
            timing.never_mind();
            tokio::spawn(join(near, far, sending));
            return Ok(r);
        }
    };
    if !look {
        return Ok(res);
    }
    let (mut parts, body) = res.into_parts();
    let bytes = to_bytes(body, MAX_LOOK)
        .await
        .map_err(|_| Stop::from(away()))?;
    let bytes = if !parts.status.is_success() {
        bytes
    } else if path == ASK_CODE {
        remember_device(media, &link, &bytes, from);
        bytes
    } else if browser {
        signin::branding(&bytes, link.local_accounts).unwrap_or(bytes)
    } else {
        bytes
    };
    parts.headers.remove(header::CONTENT_LENGTH);
    Ok(Response::from_parts(parts, Body::from(bytes)))
}

/// Keep what a device calls itself with the code it was given, for the page that approves it.
fn remember_device(media: &Media, link: &Link, answer: &[u8], from: String) {
    let Ok(v) = serde_json::from_slice::<Value>(answer) else {
        return;
    };
    let word = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect::<String>()
    };
    if let Some(code) = v
        .get("Code")
        .and_then(Value::as_str)
        .and_then(jellyfin::code)
    {
        media.note_waiting(
            link.id,
            code,
            Waiting {
                app: word("AppName"),
                device: word("DeviceName"),
                from,
                at: std::time::Instant::now(),
            },
        );
    }
}

fn upgrades(h: &HeaderMap) -> bool {
    h.contains_key(header::UPGRADE)
}

fn drop_hop(h: &mut HeaderMap) {
    let named: Vec<HeaderName> = h
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    for n in named.iter().chain(&HOP) {
        h.remove(n);
    }
}

/// What the member's machine said.
enum Passed {
    Answer(Response),
    /// It switched to a WebSocket: the answer, and both ends to join.
    Socket(Response, OnUpgrade, OnUpgrade),
}

/// Join a WebSocket's two ends until one hangs up, which isn't an error worth a line, or its
/// viewer loses access.
async fn join(near: OnUpgrade, far: OnUpgrade, mut sending: Sending) {
    let joined = async {
        if let (Ok(near), Ok(far)) = tokio::join!(near, far) {
            let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(near), &mut TokioIo::new(far))
                .await;
        }
    };
    tokio::select! {
        () = joined => {}
        _ = &mut sending.cut => {}
    }
}

fn counted(media: &Media, res: Response, sending: Sending, mut timing: perf::Timing) -> Response {
    let (parts, inner) = res.into_parts();
    if parts.status.is_server_error() {
        timing.failed();
    }
    Response::from_parts(
        parts,
        Body::new(Counted {
            inner,
            sending,
            timing,
            total: media.total.clone(),
            per_link: media.mbit_per_link,
            in_all: media.mbit_total,
            held: None,
            sleep: None,
        }),
    )
}

/// Send the request to the member's machine and give back its answer, streaming both ways.
/// `look`: the answer will be read here, so ask for it uncompressed.
async fn pass_on(
    media: &Media,
    link: &Link,
    mut req: Request,
    host: Option<HeaderValue>,
    ip: &str,
    look: bool,
) -> Result<Passed, Stop> {
    let bad = || Stop::from(text(StatusCode::BAD_REQUEST, "bad address"));
    let websocket = req
        .headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let near_side = websocket.then(|| hyper::upgrade::on(&mut req));
    let pq = req
        .uri()
        .path_and_query()
        .map_or("/", PathAndQuery::as_str)
        .to_string();
    *req.uri_mut() = format!("{}{pq}", link.upstream)
        .parse::<Uri>()
        .map_err(|_| bad())?;
    *req.version_mut() = Version::HTTP_11;
    let h = req.headers_mut();
    drop_hop(h);
    h.remove(header::COOKIE);
    for n in &FORWARDED {
        h.remove(n);
    }
    if look {
        h.remove(header::ACCEPT_ENCODING);
    }
    if let Some(host) = host {
        h.insert("x-forwarded-host", host.clone());
        h.insert(header::HOST, host);
    }
    if let Ok(v) = HeaderValue::from_str(ip) {
        h.insert("x-forwarded-for", v);
    }
    h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    if websocket {
        h.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
        h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    }
    let mut res = match tokio::time::timeout(START, media.client.request(req)).await {
        Ok(Ok(r)) => r,
        _ => return Err(away().into()),
    };
    let switched = res.status() == StatusCode::SWITCHING_PROTOCOLS;
    if switched {
        let Some(near_side) = near_side else {
            return Err(away().into());
        };
        let far_side = hyper::upgrade::on(&mut res);
        let (mut parts, _) = res.into_parts();
        for n in &NOT_THEIRS {
            parts.headers.remove(n);
        }
        return Ok(Passed::Socket(
            Response::from_parts(parts, Body::empty()),
            near_side,
            far_side,
        ));
    }
    let (mut parts, body) = res.into_parts();
    drop_hop(&mut parts.headers);
    for n in &NOT_THEIRS {
        parts.headers.remove(n);
    }
    // Players put the session in addresses; keep those out of a `Referer`.
    parts
        .headers
        .entry(header::REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("no-referrer"));
    Ok(Passed::Answer(Response::from_parts(parts, Body::new(body))))
}

/// A body that counts what it sends, holds it to the operator's speeds when there are any, and
/// stops when its viewer loses access.
struct Counted {
    inner: Body,
    sending: Sending,
    timing: perf::Timing,
    total: Arc<Load>,
    per_link: u32,
    in_all: u32,
    held: Option<Bytes>,
    sleep: Option<Pin<Box<Sleep>>>,
}

impl HttpBody for Counted {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, axum::Error>>> {
        let me = self.get_mut();
        if Pin::new(&mut me.sending.cut).poll(cx).is_ready() {
            // An error, not an end, so nothing takes half a film for a whole one.
            return Poll::Ready(Some(Err(axum::Error::new("access ended"))));
        }
        loop {
            if let Some(s) = me.sleep.as_mut() {
                if s.as_mut().poll(cx).is_pending() {
                    return Poll::Pending;
                }
                me.sleep = None;
            }
            if let Some(b) = me.held.take() {
                me.sending
                    .load
                    .bytes
                    .fetch_add(u64::try_from(b.len()).unwrap_or(0), Ordering::Relaxed);
                return Poll::Ready(Some(Ok(hyper::body::Frame::data(b))));
            }
            let next = Pin::new(&mut me.inner).poll_frame(cx);
            match &next {
                Poll::Pending => me.timing.waits(),
                Poll::Ready(Some(Err(_))) => me.timing.failed(),
                Poll::Ready(_) => me.timing.came(),
            }
            let Poll::Ready(Some(Ok(frame))) = next else {
                return next;
            };
            match frame.into_data() {
                Ok(b) => {
                    let wait = me
                        .sending
                        .load
                        .wait(b.len(), me.per_link)
                        .max(me.total.wait(b.len(), me.in_all));
                    if !wait.is_zero() {
                        me.sleep = Some(Box::pin(tokio::time::sleep(wait)));
                    }
                    me.held = Some(b);
                }
                Err(other) => return Poll::Ready(Some(Ok(other))),
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.held.is_none() && self.inner.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        let mut h = self.inner.size_hint();
        if let Some(b) = &self.held {
            let n = u64::try_from(b.len()).unwrap_or(0);
            let upper = h.upper().map(|u| u + n);
            h.set_lower(h.lower() + n);
            if let Some(u) = upper {
                h.set_upper(u);
            }
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "505e10d727c5464094abf9fdc6d69acb";
    const B: &str = "605e10d727c5464094abf9fdc6d69acb";

    #[test]
    fn a_path_means_here_what_it_means_there() {
        for (p, want) in [
            ("/", "/"),
            ("/web/", "/web"),
            ("/%55sers/AuthenticateByName/", "/users/authenticatebyname"),
            (
                "/emby/Users/AuthenticateByName",
                "/users/authenticatebyname",
            ),
            ("/embyx", "/embyx"),
            ("/emby", "/"),
            ("/Videos/a/stream.mp4", "/videos/a/stream.mp4"),
        ] {
            assert_eq!(clean(p).as_deref(), Some(want), "{p}");
        }
        for bad in [
            "/web/../Users/AuthenticateByName",
            "/web/%2e%2e/Users",
            "/web/%2E./Users",
            "/web%2f..%2fUsers",
            "/web/./x",
            "//Users",
            "/web//x",
            "/web\\..\\Users",
            "/web/%5c../x",
            "/web/%00",
            "/web/%zz",
            "/web/%",
            "/web/%0a",
        ] {
            assert_eq!(clean(bad), None, "{bad}");
        }
    }

    #[test]
    fn strangers_get_only_the_way_in() {
        let ok = |m: Method, p: &str| for_strangers(&m, &clean(p).unwrap());
        for p in [
            "/web/index.html",
            "/System/Info/Public",
            "/QuickConnect/Enabled",
            "/Branding/Configuration",
        ] {
            assert!(ok(Method::GET, p), "{p}");
        }
        assert!(ok(Method::POST, "/QuickConnect/Initiate"));
        assert!(ok(Method::POST, "/Users/AuthenticateWithQuickConnect"));
        for (m, p) in [
            (Method::GET, "/Items"),
            (Method::GET, "/System/Info"),
            (Method::GET, "/Videos/x/stream"),
            (Method::GET, "/Items/x/Images/Primary"),
            (Method::GET, "/webs"),
            (Method::GET, "/socket"),
            (Method::POST, "/web/x"),
            (Method::POST, "/Users/AuthenticateByName"),
            (Method::POST, "/QuickConnect/Authorize"),
            (Method::DELETE, "/web/x"),
        ] {
            assert!(!ok(m.clone(), p), "{m} {p}");
        }
        assert!(never("/startup/user"));
        assert!(never("/system/restart"));
        assert!(never("/users/forgotpassword/pin"));
    }

    #[test]
    fn the_session_is_found_wherever_an_app_puts_it() {
        let find = |hs: &[(&'static str, String)], uri: &str| {
            let mut h = HeaderMap::new();
            for (k, v) in hs {
                h.append(*k, v.parse().unwrap());
            }
            session_in(&h, &uri.parse().unwrap())
        };
        let found = Ok(Some(A.to_string()));
        assert_eq!(find(&[], "/x"), Ok(None));
        assert_eq!(
            find(
                &[(
                    "authorization",
                    format!(r#"MediaBrowser Client="a, b", Token="{A}""#)
                )],
                "/x"
            ),
            found
        );
        assert_eq!(
            find(
                &[("x-emby-authorization", format!("Emby Token={A}, Device=x"))],
                "/x"
            ),
            found
        );
        assert_eq!(find(&[("x-emby-token", A.into())], "/x"), found);
        assert_eq!(find(&[], &format!("/x?ApiKey={A}")), found);
        assert_eq!(find(&[], &format!("/x?a=1&api_key={A}")), found);
        // The same one twice is one; two different ones are refused.
        assert_eq!(
            find(&[("x-emby-token", A.into())], &format!("/x?ApiKey={A}")),
            found
        );
        assert_eq!(
            find(&[("x-emby-token", A.into())], &format!("/x?ApiKey={B}")),
            Err(())
        );
        assert_eq!(find(&[], "/x?ApiKey=undefined"), Ok(None));
    }
}
