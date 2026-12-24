//! A member's computer that calls in (`bins/n3xu5-link`), for a Jellyfin with no address n3xu5
//! could reach: no port opened at home, no private network to join (MEDIA-LINKS.md §6).
//!
//! The program keeps a few connections to `/watch/link` waiting. Each is an HTTP/1.1 `Upgrade` to
//! `n3xu5-link/1`, so it passes any proxy a web page passes. When n3xu5d needs a connection to
//! that Jellyfin it takes a waiting one, and the program joins it to the Jellyfin on its own
//! computer. **The program decides where that is.** Nothing here can name another address, so
//! n3xu5 reaches one port on a member's computer and nothing else in their home.
//!
//! On a waiting connection each side says a byte at a time:
//! - the program sends `0` every [`BEAT`], and n3xu5d answers `0`. Silence for [`QUIET`] ends it;
//! - n3xu5d sends `1 + n` to take it. `n` more are wanted right now;
//! - the program sends `1` once Jellyfin has answered it (then the bytes are Jellyfin's) or `2`
//!   when it hasn't.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::Response;
use hyper::rt::{Read, ReadBufCursor, Write};
use hyper::upgrade::Upgraded;
use hyper_util::client::legacy::connect::{Connected, Connection, HttpConnector};
use hyper_util::rt::TokioIo;
use sqlx::SqlitePool;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::{Notify, oneshot};

use super::{lock, proxy::text};
use crate::ClientIp;
use crate::error::AppError;
use crate::ratelimit::Bucket;
use crate::session::sha256_hex;
use crate::state::AppState;

pub const PROTOCOL: &str = "n3xu5-link/1";
/// How often the program says it is there.
pub const BEAT: Duration = Duration::from_secs(20);
/// How long without a word before a connection is taken for dead.
pub const QUIET: Duration = Duration::from_secs(50);
/// How long a request waits for a connection to the member's computer.
const PATIENCE: Duration = Duration::from_secs(10);
/// The most connections one computer may keep waiting.
const WAITING_MAX: usize = 64;
/// The end of the made-up host names that mean "the computer that called in". `.invalid` never
/// exists (RFC 2606), so one that got out would reach nothing.
const HOST: &str = ".n3xu5-link.invalid";

/// Where a link's Jellyfin is when its computer calls in. It changes with the key, so a
/// connection from the computer that had the old one is never used again.
pub fn upstream(link: i64, key_hash: Option<&str>) -> String {
    let key = key_hash.and_then(|k| k.get(..16)).unwrap_or("none");
    format!("http://l{link}-{key}{HOST}")
}

pub fn calls_in(upstream: &str) -> bool {
    upstream.ends_with(HOST)
}

/// What takes a waiting connection: how many more are wanted, and where to put it.
struct Take {
    more: u8,
    to: oneshot::Sender<Taken>,
}

/// A connection joined to the Jellyfin, or `None`: its computer is there and the Jellyfin isn't.
type Taken = Option<TokioIo<Upgraded>>;

#[derive(Default)]
struct Computer {
    waiting: Vec<(u64, oneshot::Sender<Take>)>,
    /// Requests with no connection yet.
    wanted: usize,
    /// When it last said anything.
    heard: Option<Instant>,
    came: Arc<Notify>,
}

/// The computers that have called in, by the host in their upstream.
#[derive(Default)]
pub struct Computers {
    all: Mutex<HashMap<String, Computer>>,
    n: std::sync::atomic::AtomicU64,
}

fn host(upstream: &str) -> &str {
    upstream.trim_start_matches("http://")
}

/// One more request waiting, for as long as it does.
struct Wanted<'a>(&'a Computers, &'a str);

impl Drop for Wanted<'_> {
    fn drop(&mut self) {
        if let Some(c) = lock(&self.0.all).get_mut(self.1) {
            c.wanted = c.wanted.saturating_sub(1);
        }
    }
}

impl Computers {
    /// Whether the computer behind `upstream` is there now.
    pub fn there(&self, upstream: &str) -> bool {
        lock(&self.all)
            .get(host(upstream))
            .is_some_and(|c| c.heard.is_some_and(|t| t.elapsed() < QUIET))
    }

    /// Send a computer away: its key was replaced or its link turned off.
    pub fn send_away(&self, upstream: &str) {
        if let Some(c) = lock(&self.all).remove(host(upstream)) {
            // Whoever waits for it needn't any longer.
            c.came.notify_waiters();
        }
    }

    /// Put a connection on the list of `host`'s, and forget the computers long gone.
    fn add(&self, host: &str) -> Option<(u64, oneshot::Receiver<Take>)> {
        let mut all = lock(&self.all);
        all.retain(|h, c| {
            h == host
                || !c.waiting.is_empty()
                || c.wanted > 0
                || c.heard.is_some_and(|t| t.elapsed() < QUIET)
        });
        let c = all.entry(host.to_string()).or_default();
        if c.waiting.len() >= WAITING_MAX {
            return None;
        }
        let id = self.n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        c.waiting.push((id, tx));
        c.heard = Some(Instant::now());
        c.came.notify_one();
        Some((id, rx))
    }

    fn heard(&self, host: &str) {
        if let Some(c) = lock(&self.all).get_mut(host) {
            c.heard = Some(Instant::now());
        }
    }

    fn drop_one(&self, host: &str, id: u64) {
        if let Some(c) = lock(&self.all).get_mut(host) {
            c.waiting.retain(|(i, _)| *i != id);
        }
    }

    /// A connection to the Jellyfin of the computer that calls in as `host`.
    async fn connect(&self, host: &str) -> io::Result<TokioIo<Upgraded>> {
        let away = || io::Error::new(io::ErrorKind::NotConnected, "that computer isn't there");
        {
            let mut all = lock(&self.all);
            let c = all.get_mut(host).ok_or_else(away)?;
            if c.waiting.is_empty() && c.heard.is_none_or(|t| t.elapsed() >= QUIET) {
                return Err(away());
            }
            c.wanted += 1;
        }
        let _wanted = Wanted(self, host);
        let got = async {
            loop {
                let came = lock(&self.all).get(host).ok_or_else(away)?.came.clone();
                // Listening before looking, so one that comes between the two is noticed.
                let mut came = std::pin::pin!(came.notified());
                came.as_mut().enable();
                let (taken, more) = {
                    let mut all = lock(&self.all);
                    let c = all.get_mut(host).ok_or_else(away)?;
                    // This one isn't among the others wanted.
                    let more = u8::try_from(c.wanted.saturating_sub(1)).unwrap_or(u8::MAX);
                    // The newest is the likeliest to be alive.
                    (c.waiting.pop(), more.min(u8::MAX - 1))
                };
                let Some((_, conn)) = taken else {
                    came.await;
                    continue;
                };
                let (to, back) = oneshot::channel();
                if conn.send(Take { more, to }).is_ok()
                    && let Ok(taken) = back.await
                {
                    // Only a connection that died is worth trying another for.
                    return taken.ok_or_else(away);
                }
            }
        };
        tokio::time::timeout(PATIENCE, got)
            .await
            .unwrap_or_else(|_| Err(away()))
    }
}

/// Look after one waiting connection until it is taken or goes quiet.
async fn wait(
    all: &Computers,
    host: &str,
    mut io: TokioIo<Upgraded>,
    mut take: oneshot::Receiver<Take>,
) {
    let mut b = [0u8; 1];
    let (mut last, mut early) = (Instant::now(), 0);
    loop {
        tokio::select! {
            t = &mut take => {
                let Ok(t) = t else { return };
                let took = async {
                    io.write_all(&[1 + t.more]).await.ok()?;
                    loop {
                        io.read_exact(&mut b).await.ok()?;
                        match b[0] {
                            // A beat that crossed the taking.
                            0 => {}
                            1 => return Some(true),
                            2 => return Some(false),
                            _ => return None,
                        }
                    }
                };
                if let Ok(Some(joined)) = tokio::time::timeout(PATIENCE / 2, took).await {
                    let _ = t.to.send(joined.then_some(io));
                }
                return;
            }
            r = tokio::time::timeout(QUIET, io.read(&mut b)) => {
                if !matches!(r, Ok(Ok(1))) || b[0] != 0 {
                    return;
                }
                // Beats are free to send and not to answer.
                early = if last.elapsed() < BEAT / 2 { early + 1 } else { 0 };
                last = Instant::now();
                let answered = tokio::time::timeout(PATIENCE / 2, io.write_all(&[0])).await;
                if early > 3 || !matches!(answered, Ok(Ok(()))) {
                    return;
                }
                all.heard(host);
            }
        }
    }
}

fn bearer(h: &HeaderMap) -> Option<&str> {
    let v = h.get(header::AUTHORIZATION)?.to_str().ok()?;
    let k = v.strip_prefix("Bearer ")?;
    (k.len() == 64 && k.bytes().all(|b| b.is_ascii_hexdigit())).then_some(k)
}

/// The link a key is for: where it is, and whether the operator has turned it off.
async fn known(db: &SqlitePool, hash: Option<&str>) -> Result<Option<(String, bool)>, AppError> {
    let Some(hash) = hash else { return Ok(None) };
    Ok(sqlx::query_as(
        "SELECT l.upstream, l.stopped != 0 FROM media_links l
           JOIN users u ON u.id = l.user_id AND u.disabled = 0 WHERE l.link_key = ?",
    )
    .bind(hash)
    .fetch_optional(db)
    .await?)
}

/// `GET /watch/link`: a member's computer calling in.
pub async fn call_in(
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    mut req: Request,
) -> Result<Response, AppError> {
    let Some(media) = &state.0.media else {
        return Err(AppError::not_found());
    };
    let asks = req
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(PROTOCOL.as_bytes()));
    if !asks {
        let mut r = text(
            StatusCode::UPGRADE_REQUIRED,
            "This address is for the n3xu5-link program.",
        );
        r.headers_mut()
            .insert(header::UPGRADE, HeaderValue::from_static(PROTOCOL));
        return Ok(r);
    }
    let db = state.db().await;
    let hash = bearer(req.headers()).map(|k| sha256_hex(&k.to_ascii_lowercase()));
    let link = known(&db, hash.as_deref()).await?;
    let Some((upstream, stopped)) = link else {
        if !state.limiters().await.allow(Bucket::SiteRead, &ip) {
            return Ok(text(StatusCode::TOO_MANY_REQUESTS, "Too many tries."));
        }
        return Ok(text(
            StatusCode::UNAUTHORIZED,
            "That key isn't one, or has been replaced.",
        ));
    };
    if stopped {
        return Ok(text(
            StatusCode::FORBIDDEN,
            "n3xu5's operator has turned this link off.",
        ));
    }
    let name = host(&upstream).to_string();
    let Some((id, take)) = media.computers.add(&name) else {
        return Ok(text(
            StatusCode::TOO_MANY_REQUESTS,
            "Enough connections are waiting.",
        ));
    };
    // It may have been sent away between the look above and joining the list.
    if known(&db, hash.as_deref()).await? != Some((upstream.clone(), false)) {
        media.computers.drop_one(&name, id);
        return Ok(text(StatusCode::UNAUTHORIZED, "That key has just changed."));
    }
    let up = hyper::upgrade::on(&mut req);
    let computers = media.computers.clone();
    tokio::spawn(async move {
        if let Ok(Ok(io)) = tokio::time::timeout(PATIENCE, up).await {
            wait(&computers, &name, TokioIo::new(io), take).await;
        }
        computers.drop_one(&name, id);
    });
    let mut r = Response::new(Body::empty());
    *r.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let h = r.headers_mut();
    h.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    h.insert(header::UPGRADE, HeaderValue::from_static(PROTOCOL));
    Ok(r)
}

// ── what the HTTP client connects with ───────────────────────────────────────────────────

/// Connects to an address, or takes a connection from the computer that called in.
#[derive(Clone)]
pub struct Dial {
    pub http: HttpConnector,
    pub computers: Arc<Computers>,
}

pub enum Io {
    Tcp(TokioIo<TcpStream>),
    Link(Upgraded),
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

impl tower::Service<Uri> for Dial {
    type Response = Io;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Io, BoxError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.http.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, to: Uri) -> Self::Future {
        match to.host().filter(|h| h.ends_with(HOST)) {
            Some(h) => {
                let (computers, h) = (self.computers.clone(), h.to_string());
                Box::pin(async move { Ok(Io::Link(computers.connect(&h).await?.into_inner())) })
            }
            None => {
                let tcp = self.http.call(to);
                Box::pin(async move { Ok(Io::Tcp(tcp.await?)) })
            }
        }
    }
}

impl Connection for Io {
    fn connected(&self) -> Connected {
        match self {
            Io::Tcp(t) => t.connected(),
            Io::Link(_) => Connected::new(),
        }
    }
}

impl Read for Io {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Io::Tcp(t) => Pin::new(t).poll_read(cx, buf),
            Io::Link(u) => Pin::new(u).poll_read(cx, buf),
        }
    }
}

impl Write for Io {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Io::Tcp(t) => Pin::new(t).poll_write(cx, b),
            Io::Link(u) => Pin::new(u).poll_write(cx, b),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Io::Tcp(t) => Pin::new(t).poll_flush(cx),
            Io::Link(u) => Pin::new(u).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Io::Tcp(t) => Pin::new(t).poll_shutdown(cx),
            Io::Link(u) => Pin::new(u).poll_shutdown(cx),
        }
    }
}
