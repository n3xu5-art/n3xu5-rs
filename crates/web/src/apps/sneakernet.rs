//! Sneakernet on n3xu5 (`docs/design/SNEAKERNET.md`, D-58; `SNEAKERNET-DROPS.md`, D-60).
//!
//! - **`/sneakernet`**, open to anyone: what Sneakernet is, how to get `sn`, the five steps, and
//!   what it does not protect. No JavaScript.
//! - **`/sneakernet/drop`**, for members: n3xu5 as one more drop, reached over the internet
//!   (SNEAKERNET-DROPS §9, a tower's page without the tower; the first slice of queue row 74).
//!   A member leaves bundle files and takes everything here as one `.tar` that unpacks into a
//!   folder `sn take` reads. Every file is checked with the decoder `sn` itself uses
//!   (`sneakernet_bundle::Bundle::decode`), so nothing but a well-formed bundle is kept.
//!
//! What the drop keeps, and what it doesn't:
//!
//! - **Bundles only, sealed and mostly blind.** n3xu5 has no key to any of them and never tries
//!   one. Each is stored under the SHA-256 of its bytes, as a stick names it, beside the day it
//!   expires; nothing else.
//! - **No record of who left or took what.** The only per-member state is an in-memory rate
//!   limit (`rate_limits.RL_DROP_LEAVE`, 30 posts an hour by default) that forgets within the hour.
//! - **A ceiling** (`limits.sneakernet.drop_cap_bytes` in all): when full, new bundles are refused until old ones expire.
//!   Postage (D-60 §4.1) will decide who stays when it is built; until then nothing is evicted.
//! - **Expired bundles go** the next time anyone opens the drop.

use std::fmt::Write as _;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use n3xu5_store::{Key, Namespace, Store};
use sha2::{Digest, Sha256};
use sneakernet_bundle::{Bundle, FOLDER_CAP};
use tokio::sync::mpsc;

use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::{Bucket, utc_day};
use crate::state::AppState;

// The drop's limits are the operator's (`limits.sneakernet` and `rate_limits.RL_DROP_*`):
// posts and KiB left an hour per member (one full post an hour by default, so filling the drop
// alone takes most of a working day, audit 2026-12-23 §3.1; postage is the design's lasting
// answer, SNEAKERNET-DROPS §5), whole-drop takes an hour (§3.3), what the drop holds in all, the
// longest a bundle stays (by default the bundle format's default lifetime: a bundle meant to
// live longer is still carried by whoever took it), and one post's size and file count.
/// 2000-01-01, the day bundles count from, as a Unix day.
const DTN_EPOCH_DAY: i64 = 10_957;
/// Where the bundles sit in the store: `drop/<expiry day>/<sha256>.bundle`.
const PREFIX: &str = "drop/";
/// Where `sn` and its source live.
const RELEASES: &str = "https://github.com/n3xu5-art/sneakernet/releases";
const SOURCE: &str = "https://github.com/n3xu5-art/sneakernet";

pub fn routes(limits: &crate::limits::Limits) -> Router<AppState> {
    Router::new()
        .route("/sneakernet", get(guide))
        .route(
            "/sneakernet/drop",
            get(drop_page)
                .post(leave)
                .layer(DefaultBodyLimit::max(limits.sneakernet.max_post_bytes)),
        )
        .route("/sneakernet/drop.tar", get(take_all))
}

/// One bundle at the drop.
struct Held {
    key: Key,
    sha: String,
    size: u64,
}

/// The day a bundle expires, as a Unix day: from the day it was made (or today, for a bundle
/// with no date) plus its lifetime, and never more than `stay_days` from today.
fn expires(bundle: &Bundle, today: i64, stay_days: i64) -> i64 {
    let start = bundle
        .created_day()
        .and_then(|d| i64::try_from(d).ok())
        .map_or(today, |d| d + DTN_EPOCH_DAY);
    let days = i64::try_from(bundle.lifetime().as_secs().div_ceil(86_400)).unwrap_or(i64::MAX);
    start
        .saturating_add(days)
        .min(today.saturating_add(stay_days))
}

/// `drop/<day>/<sha>.bundle` → `(day, sha)`; `None` for anything else.
fn parse_key(key: &str) -> Option<(i64, &str)> {
    let rest = key.strip_prefix(PREFIX)?;
    let (day, file) = rest.split_once('/')?;
    let sha = file.strip_suffix(".bundle")?;
    let good = sha.len() == 64 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let day = day.parse().ok()?;
    good.then_some((day, sha))
}

/// Everything at the drop, after removing what has expired (and anything that isn't ours).
async fn held(store: &Store, today: i64) -> Result<Vec<Held>, AppError> {
    let mut out = Vec::new();
    for (key, size) in store.list(Namespace::Sneakernet, PREFIX).await? {
        match parse_key(key.as_str()) {
            Some((day, sha)) if day >= today => out.push(Held {
                sha: sha.to_string(),
                key: key.clone(),
                size,
            }),
            _ => store.delete(Namespace::Sneakernet, &key).await?,
        }
    }
    Ok(out)
}

fn size_words(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MB", bytes / MIB)
    } else if bytes >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB as f64)
    } else {
        format!("{} kB", bytes.div_ceil(1024))
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

async fn guide(app: App) -> Response {
    let body = format!(
        "<h1>Sneakernet</h1>
<p>Messages and files that travel without the internet: on a USB stick handed across a table or left in a wall, on paper, by QR code, by radio. Each one is sealed for the one person it's for. Whoever carries it can't tell who wrote it, who it's for, or what it says.</p>
<h2>Get <code>sn</code></h2>
<p><code>sn</code> is the program. It runs on Linux and macOS (on Windows, inside WSL) and never touches a network.</p>
<ul><li><a href=\"{RELEASES}\">Download a release</a>, or</li><li>build it from <a href=\"{SOURCE}\">the source</a>: <code>cargo install --git {SOURCE} sneakernet-cli</code></li></ul>
<h2>Five steps</h2>
<ol>
<li><strong>Make your key:</strong> <code>sn id new \"Your Name\"</code>. It asks for a passphrase twice.</li>
<li><strong>Make a card for a friend:</strong> <code>sn card sam</code>. Give Sam the card file, on a stick or as QR codes (<code>sn card sam --qr codes</code>).</li>
<li><strong>Read their card and check it together:</strong> <code>sn contact add sam sam-card.sncard</code>. You each read out the safety number; say yes only if they match.</li>
<li><strong>Send:</strong> <code>sn send --to sam --on /media/stick note.txt</code>. For a stick left somewhere for others to carry, add <code>--drop</code>: the stick then doesn't say whom it's for at all.</li>
<li><strong>Take:</strong> <code>sn take /media/stick</code>. What is yours opens into a new folder; everything else stays on the stick for the next person.</li>
</ol>
<h2>n3xu5 is a drop too</h2>
<p>Members can <a href=\"/sneakernet/drop\">leave bundles here and take everything here</a>, for when one end of the trip has the internet and the other doesn't. n3xu5 can't open any of them and keeps no record of who left or took what.</p>
<h2>What it does not protect</h2>
<ul>
<li><strong>Not yet post-quantum.</strong> A stick kept until quantum computers exist could be opened then. Every key says so; a post-quantum option is planned.</li>
<li><strong>Someone watching a drop</strong> sees when bundles appear and about how big they are, and a camera sees who stands there.</li>
<li><strong>A lost stick</strong> holds only sealed bundles, but a lost laptop with your key and a weak passphrase is a lost key.</li>
</ul>
<p class=\"hint\">The design, with the drops, the towers and the handheld, is in <a href=\"{SOURCE}\">the repository</a> and n3xu5's design notes (D-58, D-60).</p>"
    );
    super::doc(
        "sneakernet",
        &body,
        StatusCode::OK,
        app.session.as_ref(),
        "",
    )
}

/// The drop page, with what a post just did (`note`) above it.
async fn drop_body(
    store: &Store,
    limits: &crate::limits::SneakernetLimits,
    note: &str,
) -> Result<String, AppError> {
    let here = held(store, utc_day()).await?;
    let total: u64 = here.iter().map(|h| h.size).sum();
    let take = if here.is_empty() {
        "<p>Nothing is here right now.</p>".to_string()
    } else {
        format!(
            "<p><a class=\"btn\" href=\"/sneakernet/drop.tar\" download>Take everything here</a> ({}, {})</p>
<p class=\"hint\">Then: <code>mkdir drop &amp;&amp; tar -xf n3xu5-drop.tar -C drop &amp;&amp; sn take drop</code>. What is yours opens; carry the rest on to a stick if you're going somewhere.</p>",
            plural(here.len(), "bundle", "bundles"),
            size_words(total)
        )
    };
    Ok(format!(
        "<h1>The n3xu5 drop</h1>
{note}<p>A drop for <a href=\"/sneakernet\">Sneakernet</a> bundles, reached over the internet. n3xu5 can't open them and keeps no record of who left or took what. Bundles go when they expire, or after {stay} days here, whichever comes first.</p>
<h2>Take</h2>
{take}
<h2>Leave</h2>
<form method=\"post\" action=\"/sneakernet/drop\" enctype=\"multipart/form-data\">
<p><label for=\"bundles\">Bundle files from a stick's <code>bundles</code> folder</label><br>
<input id=\"bundles\" type=\"file\" name=\"bundle\" multiple accept=\".bundle\"></p>
<p><button>Leave them here</button></p>
</form>
<p class=\"hint\">Up to {max} files of up to 16 MB each at a time. Only well-formed bundles are kept. The drop holds {cap} in all; {used}.</p>",
        max = limits.max_files_per_post,
        cap = size_words(limits.drop_cap_bytes),
        stay = limits.drop_stay_days,
        used = if total == 0 {
            "it's empty".to_string()
        } else {
            format!("{} is used", size_words(total))
        },
    ))
}

async fn drop_page(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/drop"));
    };
    let body = drop_body(&state.store().await, &state.0.config.limits.sneakernet, "").await?;
    Ok(super::doc(
        "sneakernet",
        &body,
        StatusCode::OK,
        Some(&sess),
        "",
    ))
}

/// What happened to each file of a post.
#[derive(Default)]
struct Outcome {
    left: usize,
    already: usize,
    refused: Vec<(String, String)>,
}

fn shown_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    if n.is_empty() { "a file".into() } else { n }
}

async fn leave(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/drop"));
    };
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("sneakernet", Some(&sess)));
    }
    if !state
        .limiters()
        .await
        .allow(Bucket::Drop, &format!("m{}", sess.user_id.0))
    {
        return answer(&state, &sess,
            "<p class=\"err\" role=\"alert\">That's a lot of leaving for one hour. Try again later.</p>".into(),
            StatusCode::TOO_MANY_REQUESTS,
        )
        .await;
    }
    // The disk first: a post the disk refuses mustn't spend the member's hour.
    if let Some(full) = crate::disk::refuse(&state, body.len() as u64) {
        return Ok(full);
    }
    if !state
        .limiters()
        .await
        .allow_drop_bytes(sess.user_id.0, body.len() as u64)
    {
        return answer(&state, &sess,
            "<p class=\"err\" role=\"alert\">That's a lot of leaving for one hour. Try again later.</p>".into(),
            StatusCode::TOO_MANY_REQUESTS,
        )
        .await;
    }
    let boundary = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|ct| ct.to_ascii_lowercase().starts_with("multipart/form-data"))
        .and_then(|ct| ct.split("boundary=").nth(1))
        .map(|b| b.trim_matches('"').to_string());
    let files = boundary
        .and_then(|b| super::mail_send::multipart(&body, &b))
        .map(|(_, files)| files)
        .unwrap_or_default();
    if files.is_empty() {
        return answer(
            &state,
            &sess,
            "<p class=\"err\" role=\"alert\">Choose one or more bundle files first.</p>".into(),
            StatusCode::BAD_REQUEST,
        )
        .await;
    }

    let store = state.store().await;
    let today = utc_day();
    let here = held(&store, today).await?;
    let mut used: u64 = here.iter().map(|h| h.size).sum();
    let mut shas: std::collections::BTreeSet<String> = here.into_iter().map(|h| h.sha).collect();
    let mut out = Outcome::default();
    let limits = &state.0.config.limits.sneakernet;
    for (i, file) in files.iter().enumerate() {
        let name = shown_name(&file.filename);
        if i >= limits.max_files_per_post {
            out.refused.push((
                name,
                format!("only {} files at a time", limits.max_files_per_post),
            ));
            continue;
        }
        let bundle = match Bundle::decode(&file.bytes, FOLDER_CAP) {
            Ok(b) => b,
            Err(e) => {
                out.refused.push((name, format!("not a bundle: {e}")));
                continue;
            }
        };
        let day = expires(&bundle, today, limits.drop_stay_days);
        if day < today {
            out.refused.push((name, "already expired".into()));
            continue;
        }
        let sha: String = Sha256::digest(&file.bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if shas.contains(&sha) {
            out.already += 1;
            continue;
        }
        let size = file.bytes.len() as u64;
        if used + size > limits.drop_cap_bytes {
            out.refused
                .push((name, "the drop is full until some bundles expire".into()));
            continue;
        }
        let key = Key::parse(&format!("{PREFIX}{day}/{sha}.bundle"))?;
        store
            .put(
                Namespace::Sneakernet,
                &key,
                Bytes::copy_from_slice(&file.bytes),
            )
            .await?;
        used += size;
        shas.insert(sha);
        out.left += 1;
    }

    let mut note = String::from("<div role=\"status\">");
    let mut said = Vec::new();
    if out.left > 0 {
        said.push(format!("Left {}.", plural(out.left, "bundle", "bundles")));
    }
    if out.already > 0 {
        said.push(format!(
            "{} already here.",
            plural(out.already, "bundle was", "bundles were")
        ));
    }
    if !said.is_empty() {
        let _ = write!(note, "<p class=\"ok\">{}</p>", said.join(" "));
    }
    if !out.refused.is_empty() {
        note.push_str("<p class=\"err\">Not kept:</p><ul>");
        for (name, why) in &out.refused {
            let _ = write!(note, "<li>{}: {}</li>", esc(name), esc(why));
        }
        note.push_str("</ul>");
    }
    note.push_str("</div>");
    let status = if out.left + out.already > 0 {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    answer(&state, &sess, note, status).await
}

/// The drop page again, with what a post did above it.
async fn answer(
    state: &AppState,
    sess: &crate::session::Session,
    note: String,
    status: StatusCode,
) -> Result<Response, AppError> {
    let body = drop_body(
        &state.store().await,
        &state.0.config.limits.sneakernet,
        &note,
    )
    .await?;
    Ok(super::doc("sneakernet", &body, status, Some(sess), ""))
}

/// Everything at the drop as one ustar archive: `README.txt` and `bundles/<sha>.bundle`, the
/// folder `sn take` reads. Streamed a bundle at a time.
async fn take_all(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/drop"));
    };
    if !state
        .limiters()
        .await
        .allow(Bucket::Take, &format!("m{}", sess.user_id.0))
    {
        return Ok(AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response());
    }
    let readme = readme(app.site.domain());
    let store = state.store().await;
    let here = held(&store, utc_day()).await?;
    let now = u64::try_from(utc_day()).unwrap_or(0) * 86_400;
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(2);
    tokio::spawn(async move {
        let readme = super::export::tar_entry("README.txt", readme.as_bytes(), now);
        if tx.send(Ok(Bytes::from(readme))).await.is_err() {
            return;
        }
        for h in here {
            // A bundle that expired or went while streaming is simply left out.
            let Ok(Some(data)) = store.get(Namespace::Sneakernet, &h.key).await else {
                continue;
            };
            let entry = super::export::tar_entry(&format!("bundles/{}.bundle", h.sha), &data, now);
            if tx.send(Ok(Bytes::from(entry))).await.is_err() {
                return;
            }
        }
        let _ = tx.send(Ok(Bytes::from(vec![0u8; 1024]))).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    let mut r = Response::new(Body::from_stream(stream));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-tar"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"n3xu5-drop.tar\""),
    );
    Ok(r.into_response())
}

/// The README a stick carries, so the unpacked folder explains itself the same way.
fn readme(domain: &str) -> String {
    format!(
        "This folder holds Sneakernet bundles, taken from the drop at {domain}.\n\
Each file under bundles/ is sealed for one person; nobody else can read it.\n\
To open what is yours: sn take <this folder>\n\
To carry the rest on: copy bundles/ onto a stick.\n\
More: https://{domain}/sneakernet\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sneakernet_bundle::Mailbox;
    use std::time::Duration;

    #[test]
    fn keys_read_back_and_strangers_are_refused() {
        let sha = "a".repeat(64);
        assert_eq!(
            parse_key(&format!("drop/20000/{sha}.bundle")),
            Some((20_000, sha.as_str()))
        );
        for bad in [
            format!("drop/20000/{sha}.txt"),
            format!("drop/x/{sha}.bundle"),
            format!("drop/20000/{}.bundle", "A".repeat(64)),
            format!("drop/20000/{}.bundle", "a".repeat(63)),
            format!("other/20000/{sha}.bundle"),
            format!("drop/20000/sub/{sha}.bundle"),
        ] {
            assert_eq!(parse_key(&bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bundle_expires_by_its_own_date_and_stays_no_more_than_thirty_days() {
        let today = 20_500;
        let undated = Bundle::new(
            &Mailbox::BLIND,
            vec![1],
            Duration::from_secs(86_400 * 3),
            false,
        )
        .expect("a bundle");
        assert_eq!(expires(&undated, today, 30), today + 3);
        let dated =
            Bundle::new(&Mailbox::BLIND, vec![1], Duration::from_secs(10), true).expect("a bundle");
        let made =
            i64::try_from(dated.created_day().expect("dated")).expect("fits") + DTN_EPOCH_DAY;
        assert_eq!(expires(&dated, made + 5, 30), made + 1);
        assert_eq!(expires(&undated, i64::MAX - 400, 30), i64::MAX - 400 + 3);
        let long = Bundle::new(
            &Mailbox::BLIND,
            vec![1],
            Duration::from_secs(86_400 * 365),
            false,
        )
        .expect("a bundle");
        assert_eq!(expires(&long, today, 30), today + 30);
    }
}
