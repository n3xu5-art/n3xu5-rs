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
//!
//! - **`/sneakernet/mailboxes`** and **`/sneakernet/inbox`**, for members (SN-4b, row 74): a
//!   member registers the mailboxes `sn` made for their contacts, by the **key** each was made
//!   from (sneakernet SPEC §2.1), never the mailbox alone: every bundle shows its mailbox, so a
//!   mailbox proves nothing. A bundle left at the drop for a registered mailbox waits in that
//!   member's inbox instead, which only they take and empty. n3xu5 then knows which member a
//!   mailbox belongs to (that is what a node is, SNEAKERNET §3.3), still not who sent what or
//!   what it says. Only the mailbox's 26 letters are kept, never the key. Blind bundles always
//!   go to the drop. A member who knows a mailbox can tell whether it is registered here (a
//!   bundle for it doesn't appear at the drop); not to whom.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use n3xu5_store::{Key, Namespace, Store};
use sha2::{Digest, Sha256};
use sneakernet_bundle::{Bundle, FOLDER_CAP, Mailbox, MailboxKey};
use tokio::sync::mpsc;

use super::uploads::{Kind, UploadSlot, declared_len, incoming, turn};
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::incoming::{Form, Stop};
use crate::limits::SneakernetLimits;
use crate::ratelimit::{Bucket, utc_day};
use crate::state::AppState;

// The drop's limits are the operator's (`limits.sneakernet` and `rate_limits.RL_DROP_*`):
// posts and KiB left an hour per member (one full post an hour by default, so filling the drop
// alone takes most of a working day, audit 2026-12-23 §3.1; postage is the design's lasting
// answer, SNEAKERNET-DROPS §5), whole archives taken an hour, the drop's and an inbox's together
// (§3.3), what the drop holds in all, what one inbox holds and how many mailboxes a member may
// register, the longest a bundle stays in either (by default the bundle format's default
// lifetime: a bundle meant to live longer is still carried by whoever took it), and one post's
// size and file count.
/// 2000-01-01, the day bundles count from, as a Unix day.
const DTN_EPOCH_DAY: i64 = 10_957;
/// Where the bundles sit in the store: `drop/<expiry day>/<sha256>.bundle`.
const PREFIX: &str = "drop/";
/// Where a member's bundles sit: `inbox/<member>/<expiry day>/<sha256>.bundle`.
const INBOX: &str = "inbox/";
/// What a post is told when a bundle has nowhere to go, whether that is the drop or an inbox, so
/// that whoever leaves it can't tell which.
const FULL: &str = "there's no room for it until some bundles expire";
/// Where `sn` and its source live.
const RELEASES: &str = "https://github.com/n3xu5-art/sneakernet/releases";
const SOURCE: &str = "https://github.com/n3xu5-art/sneakernet";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/sneakernet", get(guide))
        .route("/sneakernet/drop", get(drop_page).post(leave))
        .route("/sneakernet/drop.tar", get(take_all))
        .route(
            "/sneakernet/mailboxes",
            get(mailboxes_page).post(mailboxes_post),
        )
        .route("/sneakernet/inbox", get(inbox_page).post(inbox_post))
        .route("/sneakernet/inbox.tar", get(take_inbox))
}

/// Where a member's inbox starts in the store.
pub(super) fn inbox_prefix(member: i64) -> String {
    format!("{INBOX}{member}/")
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

/// `<prefix><day>/<sha>.bundle` → `(day, sha)`; `None` for anything else.
fn parse_key<'a>(prefix: &str, key: &'a str) -> Option<(i64, &'a str)> {
    let rest = key.strip_prefix(prefix)?;
    let (day, file) = rest.split_once('/')?;
    let sha = file.strip_suffix(".bundle")?;
    let good = sha.len() == 64 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let day = day.parse().ok()?;
    good.then_some((day, sha))
}

/// Everything under `prefix` (the drop, or one inbox), after removing what has expired (and
/// anything that isn't ours).
async fn held(store: &Store, prefix: &str, today: i64) -> Result<Vec<Held>, AppError> {
    let mut out = Vec::new();
    for (key, size) in store.list(Namespace::Sneakernet, prefix).await? {
        match parse_key(prefix, key.as_str()) {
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

/// Delete every bundle past its day, in the drop and in every inbox, so one left for a member who
/// stays away goes when the page says it does. `n3xu5d` calls this hourly. Returns how many went.
pub async fn sweep(store: &Store) -> Result<u64, AppError> {
    let today = utc_day();
    let mut gone = 0;
    for (key, _) in store.list(Namespace::Sneakernet, "").await? {
        let folder = key.as_str().rsplitn(3, '/').nth(2).map(|f| format!("{f}/"));
        let day = folder.and_then(|f| parse_key(&f, key.as_str()).map(|(day, _)| day));
        if day.is_some_and(|day| day < today) {
            store.delete(Namespace::Sneakernet, &key).await?;
            gone += 1;
        }
    }
    Ok(gone)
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
    limits: &SneakernetLimits,
    note: &str,
) -> Result<String, AppError> {
    let here = held(store, PREFIX, utc_day()).await?;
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
<p class=\"hint\">Up to {max} files of up to 16 MB each at a time. Only well-formed bundles are kept. The drop holds {cap} in all; {used}.</p>
<h2>Your own</h2>
<p>Bundles for <a href=\"/sneakernet/mailboxes\">mailboxes you register</a> wait in <a href=\"/sneakernet/inbox\">your inbox</a> instead of here.</p>",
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
    /// Files past the most one post may hold, after the first.
    more: usize,
    /// The member's hour ran out.
    spent: bool,
}

const SPENT: &str = "that's a lot of leaving for one hour; try again later";

fn shown_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    if n.is_empty() { "a file".into() } else { n }
}

async fn leave(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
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
    let limits = &state.0.config.limits.sneakernet;
    let member = sess.user_id.0;
    let most = limits.max_post_bytes as u64;
    let Some(declared) = declared_len(&headers, &body) else {
        return Err(AppError::new(
            StatusCode::LENGTH_REQUIRED,
            "send the post with its Content-Length",
        ));
    };
    if declared > most {
        return Err(Stop::TooLong.into());
    }
    let mut room = crate::disk::reserve(&state, declared)?;
    let _slot = UploadSlot::take(&state, Kind::Sneakernet, member)?;
    let _turn = turn(&state, 1).await?;
    let mut form = Form::new(&headers, incoming(&state, body, most)).ok();

    let store = state.store().await;
    let db = state.db().await;
    let today = utc_day();
    // Where bundles go: the drop (`None`) or a member's inbox, each with what it holds already.
    let mut places: HashMap<Option<i64>, Place> = HashMap::new();
    let mut owners: HashMap<String, Option<i64>> = HashMap::new();
    let mut placed = None;
    let mut out = Outcome::default();
    let limiters = state.limiters().await;
    let mut files = 0;
    // One bundle in memory at a time. Each that came whole is kept, whatever becomes of the rest.
    loop {
        let wanted = files < limits.max_files_per_post;
        let (name, bytes) = match next_file(form.as_mut(), wanted).await {
            Ok(Some(file)) => file,
            Ok(None) => break,
            Err(Stop::Cut) => {
                files += 1;
                (out.refused).push(("the rest".into(), "the post stopped before its end".into()));
                break;
            }
            Err(stop) => return Err(stop.into()),
        };
        files += 1;
        let name = shown_name(&name);
        let Some(bytes) = bytes else {
            if files > limits.max_files_per_post + 1 {
                out.more += 1;
            } else {
                out.refused.push((
                    name,
                    format!("only {} files at a time", limits.max_files_per_post),
                ));
            }
            continue;
        };
        let size = bytes.len() as u64;
        let bundle = match Bundle::decode(&bytes, FOLDER_CAP) {
            Ok(b) => b,
            Err(e) => {
                // It took the line all the same, so it counts toward the hour.
                limiters.allow_drop_bytes(member, size);
                out.refused.push((name, format!("not a bundle: {e}")));
                continue;
            }
        };
        let day = expires(&bundle, today, limits.drop_stay_days);
        if day < today {
            out.refused.push((name, "already expired".into()));
            continue;
        }
        let owner = if bundle.destination().is_blind() {
            None
        } else {
            let mailbox = letters(&bundle.destination().to_string());
            match owners.get(&mailbox) {
                Some(o) => *o,
                None => {
                    let o: Option<i64> = sqlx::query_scalar(
                        "SELECT user_id FROM sneakernet_mailboxes WHERE mailbox = ?",
                    )
                    .bind(&mailbox)
                    .fetch_optional(&db)
                    .await?;
                    owners.insert(mailbox, o);
                    o
                }
            }
        };
        // One bundle finds its place at a time, whoever leaves it, so posts arriving together can't
        // each see the same room and fill it twice. What this post saw holds while only it adds.
        let mut turn = state.0.bundles_placed.lock().await;
        if placed != Some(*turn) {
            places.clear();
        }
        let place = match places.entry(owner) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(Place::open(&store, limits, owner, today).await?)
            }
        };
        placed = Some(*turn);
        let sha: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if place.shas.contains(&sha) {
            out.already += 1;
            continue;
        }
        if place.used + size > place.cap {
            out.refused.push((name, FULL.into()));
            continue;
        }
        // The disk first: a bundle the disk refuses mustn't spend the member's hour.
        room.used(size)?;
        if !limiters.allow_drop_bytes(member, size) {
            out.spent = true;
            out.refused.push((name, SPENT.into()));
            continue;
        }
        let key = Key::parse(&format!("{}{day}/{sha}.bundle", place.prefix))?;
        // Counted first: if this request ends here, the bundle may still land.
        *turn += 1;
        placed = Some(*turn);
        store.put(Namespace::Sneakernet, &key, bytes.into()).await?;
        place.used += size;
        place.shas.insert(sha);
        out.left += 1;
    }
    if files == 0 {
        return answer(
            &state,
            &sess,
            "<p class=\"err\" role=\"alert\">Choose one or more bundle files first.</p>".into(),
            StatusCode::BAD_REQUEST,
        )
        .await;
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
        if out.more > 0 {
            let _ = write!(
                note,
                "<li>and {} more</li>",
                plural(out.more, "file", "files")
            );
        }
        note.push_str("</ul>");
    }
    note.push_str("</div>");
    let status = if out.left + out.already > 0 {
        StatusCode::OK
    } else if out.spent {
        StatusCode::TOO_MANY_REQUESTS
    } else {
        StatusCode::BAD_REQUEST
    };
    answer(&state, &sess, note, status).await
}

/// The post's next file: its name, and its bytes (one past `FOLDER_CAP` at most) if they're
/// wanted. `None` after the last, and where the post stops being a form.
async fn next_file(
    form: Option<&mut Form>,
    wanted: bool,
) -> Result<Option<(String, Option<Vec<u8>>)>, Stop> {
    let Some(form) = form else { return Ok(None) };
    let read = async {
        while let Some(part) = form.part().await? {
            if let Some(name) = part.filename.filter(|n| !n.is_empty()) {
                let bytes = match wanted {
                    true => Some(form.take(FOLDER_CAP).await?),
                    false => None,
                };
                return Ok(Some((name, bytes)));
            }
        }
        Ok(None)
    };
    match read.await {
        Err(Stop::Malformed) => Ok(None),
        other => other,
    }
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
    let here = held(&store, PREFIX, utc_day()).await?;
    Ok(tar(store, here, readme, "n3xu5-drop.tar"))
}

/// `README.txt` and the bundles as one ustar archive, streamed a bundle at a time.
fn tar(store: Store, here: Vec<Held>, readme: String, filename: &'static str) -> Response {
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
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
    );
    r.into_response()
}

/// Where a post's bundles go: the drop, or one member's inbox, with what it holds already.
struct Place {
    prefix: String,
    cap: u64,
    used: u64,
    shas: BTreeSet<String>,
}

impl Place {
    async fn open(
        store: &Store,
        limits: &SneakernetLimits,
        owner: Option<i64>,
        today: i64,
    ) -> Result<Place, AppError> {
        let (prefix, cap) = match owner {
            None => (PREFIX.to_string(), limits.drop_cap_bytes),
            Some(member) => (inbox_prefix(member), limits.inbox_cap_bytes),
        };
        let here = held(store, &prefix, today).await?;
        Ok(Place {
            used: here.iter().map(|h| h.size).sum(),
            shas: here.into_iter().map(|h| h.sha).collect(),
            prefix,
            cap,
        })
    }
}

/// A mailbox's 26 letters, from its address.
fn letters(address: &str) -> String {
    address
        .strip_prefix("dtn://sn/")
        .unwrap_or(address)
        .to_string()
}

/// What a pasted line is: a mailbox key, as `sn`'s `mailbox-keys` file writes them, gives its
/// mailbox's 26 letters; a mailbox alone is told apart, because it proves nothing.
enum Line {
    Key(String),
    Mailbox,
    Unread,
}

fn line_of(line: &str) -> Line {
    let Some(word) = line.split_whitespace().next() else {
        return Line::Unread;
    };
    if let Ok(key) = word.parse::<MailboxKey>() {
        return Line::Key(letters(&key.mailbox().to_string()));
    }
    if word.parse::<Mailbox>().is_ok_and(|m| !m.is_blind()) {
        return Line::Mailbox;
    }
    Line::Unread
}

/// The mailboxes a member has registered, newest first.
async fn registered(state: &AppState, member: i64) -> Result<Vec<String>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT mailbox FROM sneakernet_mailboxes WHERE user_id = ? ORDER BY added_at DESC, mailbox",
    )
    .bind(member)
    .fetch_all(&state.db().await)
    .await?)
}

async fn mailboxes_body(state: &AppState, member: i64, note: &str) -> Result<String, AppError> {
    let mine = registered(state, member).await?;
    let list = if mine.is_empty() {
        "<p>None yet.</p>".to_string()
    } else {
        let mut l = String::from("<ul>");
        for m in &mine {
            let _ = write!(
                l,
                "<li><code>dtn://sn/{m}</code> <form method=\"post\" action=\"/sneakernet/mailboxes\" class=\"inline\"><input type=\"hidden\" name=\"remove\" value=\"{m}\"><button aria-label=\"Stop holding bundles for dtn://sn/{m}\">Remove</button></form></li>"
            );
        }
        l.push_str("</ul>");
        l
    };
    Ok(format!(
        "<h1>Your Sneakernet mailboxes</h1>
{note}<p>When you give someone your card, <code>sn</code> makes a mailbox for them, from a key only you have. Register those keys here and bundles left at <a href=\"/sneakernet/drop\">the drop</a> for their mailboxes wait in <a href=\"/sneakernet/inbox\">your inbox</a>, which only you can take.</p>
<p>n3xu5 then knows these mailboxes are yours. It still can't open what comes to them or tell who sent it. Only the mailbox is kept, never the key.</p>
<h2>Registered ({n} of {max})</h2>
{list}
<h2>Add</h2>
<form method=\"post\" action=\"/sneakernet/mailboxes\">
<p><label for=\"add\">Mailbox keys, one a line</label><br>
<textarea id=\"add\" name=\"add\" rows=\"6\" cols=\"60\" spellcheck=\"false\"></textarea></p>
<p><button>Register them</button></p>
</form>
<p class=\"hint\">They are in the file <code>mailbox-keys</code> in <code>sn</code>'s folder, one for each card you made, beginning <code>snkey:</code>. Paste the file, or the lines for the mailboxes you want here. A mailbox alone (<code>dtn://sn/…</code>) isn't enough: anyone who has seen a bundle to it knows it.</p>",
        n = mine.len(),
        max = state.0.config.limits.sneakernet.max_mailboxes,
    ))
}

async fn mailboxes_page(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/mailboxes"));
    };
    let body = mailboxes_body(&state, sess.user_id.0, "").await?;
    Ok(super::doc(
        "sneakernet",
        &body,
        StatusCode::OK,
        Some(&sess),
        "",
    ))
}

async fn mailboxes_post(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/mailboxes"));
    };
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("sneakernet", Some(&sess)));
    }
    let member = sess.user_id.0;
    if !state
        .limiters()
        .await
        .allow(Bucket::Drop, &format!("m{member}"))
    {
        let note =
            "<p class=\"err\" role=\"alert\">That's a lot for one hour. Try again later.</p>";
        let body = mailboxes_body(&state, member, note).await?;
        return Ok(super::doc(
            "sneakernet",
            &body,
            StatusCode::TOO_MANY_REQUESTS,
            Some(&sess),
            "",
        ));
    }
    let form = crate::util::form_pairs(&body);
    let db = state.db().await;
    let most = state.0.config.limits.sneakernet.max_mailboxes;
    let mut note = String::from("<div role=\"status\">");
    if let Some((_, m)) = form.iter().find(|(k, _)| k == "remove") {
        let gone =
            sqlx::query("DELETE FROM sneakernet_mailboxes WHERE mailbox = ? AND user_id = ?")
                .bind(m)
                .bind(member)
                .execute(&db)
                .await?
                .rows_affected();
        note.push_str(if gone > 0 {
            "<p class=\"ok\">Removed. Bundles already in your inbox stay until they expire.</p>"
        } else {
            "<p class=\"err\">That mailbox isn't one of yours.</p>"
        });
    } else {
        let text = form
            .iter()
            .find(|(k, _)| k == "add")
            .map_or("", |(_, v)| v.as_str());
        let mut have = registered(&state, member).await?.len();
        let (mut added, mut already, mut unread, mut bare, mut taken, mut over) =
            (0, 0, 0, 0, 0, 0);
        for line in text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(most.saturating_add(1))
        {
            let m = match line_of(line) {
                Line::Key(m) => m,
                Line::Mailbox => {
                    bare += 1;
                    continue;
                }
                Line::Unread => {
                    unread += 1;
                    continue;
                }
            };
            let owner: Option<i64> =
                sqlx::query_scalar("SELECT user_id FROM sneakernet_mailboxes WHERE mailbox = ?")
                    .bind(&m)
                    .fetch_optional(&db)
                    .await?;
            match owner {
                Some(o) if o == member => already += 1,
                Some(_) => taken += 1,
                None if have >= most => over += 1,
                None => {
                    let n = sqlx::query(
                        "INSERT INTO sneakernet_mailboxes (mailbox, user_id, added_at) VALUES (?, ?, ?) ON CONFLICT DO NOTHING",
                    )
                    .bind(&m)
                    .bind(member)
                    .bind(i64::try_from(crate::util::now_secs()).unwrap_or(i64::MAX))
                    .execute(&db)
                    .await?
                    .rows_affected();
                    if n > 0 {
                        added += 1;
                        have += 1;
                    } else {
                        taken += 1;
                    }
                }
            }
        }
        let mut said = Vec::new();
        if added > 0 {
            said.push(format!(
                "Registered {}.",
                plural(added, "mailbox", "mailboxes")
            ));
        }
        if already > 0 {
            said.push(format!("{} already yours.", plural(already, "was", "were")));
        }
        if !said.is_empty() {
            let _ = write!(note, "<p class=\"ok\">{}</p>", said.join(" "));
        }
        let mut not = Vec::new();
        if unread > 0 {
            not.push(format!(
                "{} didn't start with a mailbox key",
                plural(unread, "line", "lines")
            ));
        }
        if bare > 0 {
            not.push(format!(
                "{} {} a mailbox, not the key it was made from (from <code>mailbox-keys</code>)",
                plural(bare, "line", "lines"),
                if bare == 1 { "was" } else { "were" }
            ));
        }
        if taken > 0 {
            not.push(format!(
                "{} can't be registered here",
                plural(taken, "mailbox", "mailboxes")
            ));
        }
        if over > 0 {
            not.push(format!(
                "{} would be more than {most}",
                plural(over, "mailbox", "mailboxes")
            ));
        }
        if !not.is_empty() {
            let _ = write!(
                note,
                "<p class=\"err\">Not registered: {}.</p>",
                not.join("; ")
            );
        }
        if added + already + unread + bare + taken + over == 0 {
            note.push_str("<p class=\"err\">Paste one or more mailbox keys first.</p>");
        }
    }
    note.push_str("</div>");
    let body = mailboxes_body(&state, member, &note).await?;
    Ok(super::doc(
        "sneakernet",
        &body,
        StatusCode::OK,
        Some(&sess),
        "",
    ))
}

async fn inbox_body(
    store: &Store,
    limits: &SneakernetLimits,
    member: i64,
    note: &str,
) -> Result<String, AppError> {
    let here = held(store, &inbox_prefix(member), utc_day()).await?;
    let total: u64 = here.iter().map(|h| h.size).sum();
    let take = if here.is_empty() {
        "<p>Nothing is waiting for you.</p>".to_string()
    } else {
        let mut taken = String::new();
        for h in &here {
            let _ = write!(
                taken,
                "<input type=\"hidden\" name=\"taken\" value=\"{}\">",
                h.sha
            );
        }
        format!(
            "<p><a class=\"btn\" href=\"/sneakernet/inbox.tar\" download>Take them</a> ({}, {})</p>
<p class=\"hint\">Then: <code>mkdir inbox &amp;&amp; tar -xf n3xu5-inbox.tar -C inbox &amp;&amp; sn take inbox</code>.</p>
<form method=\"post\" action=\"/sneakernet/inbox\">{taken}<p><button>Empty these from n3xu5</button></p></form>
<p class=\"hint\">Empties only the bundles counted above, once you've taken them; anything that arrives later stays.</p>",
            plural(here.len(), "bundle", "bundles"),
            size_words(total)
        )
    };
    Ok(format!(
        "<h1>Your Sneakernet inbox</h1>
{note}<p>Bundles left at <a href=\"/sneakernet/drop\">the drop</a> for <a href=\"/sneakernet/mailboxes\">your mailboxes</a>. n3xu5 can't open them. They go when they expire, after {stay} days here, or when you empty them, whichever comes first.</p>
{take}
<p class=\"hint\">Your inbox holds {cap}.</p>",
        cap = size_words(limits.inbox_cap_bytes),
        stay = limits.drop_stay_days,
    ))
}

async fn inbox_page(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/inbox"));
    };
    let body = inbox_body(
        &state.store().await,
        &state.0.config.limits.sneakernet,
        sess.user_id.0,
        "",
    )
    .await?;
    Ok(super::doc(
        "sneakernet",
        &body,
        StatusCode::OK,
        Some(&sess),
        "",
    ))
}

/// Empties the bundles the page listed (by their SHA-256), and nothing else.
async fn inbox_post(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/inbox"));
    };
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("sneakernet", Some(&sess)));
    }
    let taken: BTreeSet<String> = crate::util::form_pairs(&body)
        .into_iter()
        .filter(|(k, _)| k == "taken")
        .map(|(_, v)| v)
        .collect();
    let store = state.store().await;
    let mut gone = 0;
    for h in held(&store, &inbox_prefix(sess.user_id.0), utc_day()).await? {
        if taken.contains(&h.sha) {
            store.delete(Namespace::Sneakernet, &h.key).await?;
            gone += 1;
        }
    }
    let note = format!(
        "<div role=\"status\"><p class=\"ok\">Emptied {}.</p></div>",
        plural(gone, "bundle", "bundles")
    );
    let body = inbox_body(
        &store,
        &state.0.config.limits.sneakernet,
        sess.user_id.0,
        &note,
    )
    .await?;
    Ok(super::doc(
        "sneakernet",
        &body,
        StatusCode::OK,
        Some(&sess),
        "",
    ))
}

/// The member's inbox as one archive, as [`take_all`] gives the drop. Both count against the same
/// `RL_DROP_TAKE`: one allowance for whole archives, so having an inbox doesn't double what a
/// member may download in an hour.
async fn take_inbox(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/sneakernet/inbox"));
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
    let here = held(&store, &inbox_prefix(sess.user_id.0), utc_day()).await?;
    Ok(tar(store, here, readme, "n3xu5-inbox.tar"))
}

/// What waits in a member's inbox, once each, for their export: `(store key, sha256)`.
pub async fn inbox_bundles(store: &Store, member: i64) -> Result<Vec<(Key, String)>, AppError> {
    let mut seen = BTreeSet::new();
    Ok(held(store, &inbox_prefix(member), utc_day())
        .await?
        .into_iter()
        .filter(|h| seen.insert(h.sha.clone()))
        .map(|h| (h.key, h.sha))
        .collect())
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
    use std::time::Duration;

    #[test]
    fn keys_read_back_and_strangers_are_refused() {
        let sha = "a".repeat(64);
        assert_eq!(
            parse_key(PREFIX, &format!("drop/20000/{sha}.bundle")),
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
            assert_eq!(parse_key(PREFIX, &bad), None, "{bad}");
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
