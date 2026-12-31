//! `/podcasts`: find shows, open them, and play their episodes (docs/design/PODCASTS.md §2). These
//! pages work without JavaScript.
//!
//! What a member searches for is in the body of a `POST`, so no log can keep it. A show's page is a
//! `GET` that names a number in our own index, never an address, and only a signed-in member can
//! make the server read a feed. Nothing goes to a publisher's server from the member's browser before
//! they press play or follow a link.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::Response;
use axum::routing::get;
use n3xu5_core::Role;
use n3xu5_podcast::{Episode, Feed, Kind, Person, episode_id, show_id, web_address};
use sqlx::SqlitePool;

use super::jsdate::parts;
use super::podcast_mine::buttons;
use super::{App, esc, redirect};
use crate::access::now;
use crate::error::AppError;
use crate::headers::PAGE_CSP;
use crate::idp::{is_visit, origin_ok};
use crate::podcasts::feeds::{Answer, Trouble};
use crate::podcasts::index::{PER_PAGE, Show};
use crate::podcasts::{Podcasts, Waits};
use crate::ratelimit::Bucket;
use crate::session::Session;
use crate::state::AppState;
use crate::util::{form_pairs, is_form, query_pairs};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/podcasts", get(front).post(search))
        .route("/podcasts/show/{id}", get(show))
        .route("/podcasts/show/{id}/{episode}", get(episode))
        .route("/podcasts/blocked", get(blocked).post(block))
}

/// The most of a search that is read, in bytes. A feed's address has no more than this.
const MAX_WORDS: usize = 4096;

/// Episodes on one page of a show.
const EPISODES: usize = 100;

const STYLE: &str = "<style>#pod-tabs{flex-wrap:wrap}.pod-keys{display:flex;flex-wrap:wrap;gap:.6rem;align-items:center;margin:.6rem 0}#pod-player label{display:inline-flex;gap:.4rem;align-items:center;margin:.2rem .8rem .2rem 0}#pod-player select{width:auto}#pod-tabs [aria-pressed=true]{background:var(--accent);color:var(--bg)}.wrap{max-width:760px}.pod{list-style:none;padding:0}.pod li{display:grid;grid-template-columns:3rem minmax(0,1fr);gap:.2rem .9rem;padding:.8rem 0;border-bottom:1px solid var(--border);overflow-wrap:anywhere}.pod p{margin:0}.pod .art{grid-row:span 3}.art{display:flex;align-items:center;justify-content:center;width:3rem;height:3rem;background:var(--bg2);border:1px solid var(--accent2);color:var(--accent);font-weight:900}.tag{border:1px solid var(--dim);color:var(--dim);font-size:.7rem;padding:0 .35rem;margin-inline-start:.4rem;white-space:nowrap}.words p,.words ul{margin:.6rem 0;overflow-wrap:anywhere}.words ul{padding-inline-start:1.2rem}audio,video{width:100%;margin:.6rem 0}.eps{padding:0;list-style:none}.eps li{padding:.6rem 0;border-bottom:1px solid var(--border);overflow-wrap:anywhere}</style>";

// ── shared ───────────────────────────────────────────────────────────────────────────────

/// `title` is the text of the page's heading, not escaped.
pub(super) fn html(sess: &Session, title: &str, body: &str, status: StatusCode) -> Response {
    let page = format!("{STYLE}{body}");
    let title = format!("{title} · podcasts");
    let mut res = super::doc(&title, &page, status, Some(sess), "");
    // What a member looks for and listens to stays out of the browser's disk too.
    let no = HeaderValue::from_static("no-store");
    res.headers_mut().insert(CACHE_CONTROL, no);
    res
}

fn note(sess: &Session, title: &str, words: &str, status: StatusCode) -> Response {
    let body = format!(
        "<h1>{}</h1><p>{}</p><p><a href=\"/podcasts\">Back to podcasts</a></p>",
        esc(title),
        esc(words)
    );
    html(sess, title, &body, status)
}

/// The page is on, somebody is signed in, and they don't ask too often. `here`: the page to come back
/// to from the sign-in.
async fn open<'a>(
    state: &'a AppState,
    app: &'a App,
    here: &str,
) -> Result<(&'a Podcasts, &'a Session, Waits<'a>), Box<Response>> {
    use axum::response::IntoResponse as _;
    let Some(podcasts) = state.0.podcasts.as_ref() else {
        return Err(Box::new(AppError::not_found().into_response()));
    };
    let Some(sess) = app.session.as_ref() else {
        return Err(Box::new(super::sign_in(&app.site, here)));
    };
    let member = format!("m{}", sess.user_id.0);
    let soon = state.limiters().await.allow(Bucket::Podcasts, &member);
    let (true, Some(waits)) = (soon, podcasts.wait(&member, "pages")) else {
        return Err(Box::new(note(
            sess,
            "Too fast",
            "That was a lot of pages at a time. Wait a moment, then go on.",
            StatusCode::TOO_MANY_REQUESTS,
        )));
    };
    Ok((podcasts, sess, waits))
}

/// A feed without `http` or `https`: the same show is often in the index with both.
pub(super) fn bare(feed: &str) -> &str {
    feed.split_once("://").map_or(feed, |(_, rest)| rest)
}

/// The shows that an admin blocked, as [`bare`] gives them.
pub(super) async fn blocks(db: &SqlitePool) -> Result<HashSet<String>, AppError> {
    let all: Vec<String> = sqlx::query_scalar("SELECT feed FROM podcast_blocks")
        .fetch_all(db)
        .await?;
    Ok(all.iter().map(|f| bare(f).to_string()).collect())
}

/// `30 Dec 2026`, which `datefmt.mjs` turns into the member's own form.
fn day(secs: i64) -> String {
    let p = parts(secs);
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = usize::try_from(p.month0).ok().and_then(|m| months.get(m));
    format!(
        "<time data-unix=\"{secs}\">{} {} {}</time>",
        p.day,
        month.unwrap_or(&""),
        p.year
    )
}

/// `1 h 2 min`, or `45 s`.
fn length(secs: u32) -> String {
    match (secs / 3600, secs % 3600 / 60) {
        (0, 0) => format!("{secs} s"),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn explicit(yes: bool) -> &'static str {
    if yes {
        " <span class=\"tag\">explicit</span>"
    } else {
        ""
    }
}

/// Until the server can pass on pictures (P-8): the first letters of the title.
fn art(title: &str) -> String {
    let letters: String = (title.split_whitespace())
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .collect();
    format!(
        "<span class=\"art\" aria-hidden=\"true\">{}</span>",
        esc(&letters)
    )
}

fn link(address: &str, words: &str) -> String {
    format!(
        "<a href=\"{}\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">{}</a>",
        esc(address),
        esc(words)
    )
}

fn people(all: &[Person], out: &mut String) {
    if all.is_empty() {
        return;
    }
    let one = |p: &Person| {
        let name = match &p.link {
            Some(l) => link(l, &p.name),
            None => esc(&p.name),
        };
        format!("<li>{name} ({})</li>", esc(&p.role))
    };
    let list: String = all.iter().map(one).collect();
    let _ = write!(out, "<h2>People</h2><ul>{list}</ul>");
}

/// The ways to act on a show that breaks the terms. `/report` is for everybody and needs no account.
fn complain(state: &AppState, app: &App, sess: &Session, id: i64) -> Vec<String> {
    let here = format!("{}/podcasts/show/{id}", state.origin(app.site.domain()));
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("where", &here)
        .finish();
    let mut ways = vec![format!(
        "<a href=\"/report?{}\">Report this show</a>",
        esc(&query)
    )];
    if sess.role == Role::Admin {
        ways.push(format!(
            "<a href=\"/podcasts/blocked?show={id}\">Block this show</a>"
        ));
    }
    ways
}

// ── search ───────────────────────────────────────────────────────────────────────────────

fn search_form(words: &str, hide: bool) -> String {
    format!(
        "<form method=\"post\" action=\"/podcasts\" role=\"search\"><label for=\"q\">name, person or subject, or the address of a feed</label>\
         <input id=\"q\" name=\"q\" type=\"search\" value=\"{}\" maxlength=\"4096\" required autocomplete=\"off\">\
         <p><input id=\"hide\" name=\"hide\" type=\"checkbox\" value=\"1\" style=\"width:auto\"{}> <label for=\"hide\" style=\"display:inline\">hide explicit shows</label></p>\
         <input type=\"submit\" value=\"search\"></form>",
        esc(words),
        if hide { " checked" } else { "" }
    )
}

async fn front(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let (podcasts, sess, _waits) = try_r!(open(&state, &app, "/podcasts").await);
    let mut b = String::from("<h1>Podcasts</h1>");
    if podcasts.index.is_there().await {
        b.push_str(&search_form("", false));
        b.push_str(
            "<p class=\"hint\">The search is on this server, in our own copy of the public list of Podcast Index. \
             Nobody else sees what you look for, and we don't keep it.</p>",
        );
    } else {
        b.push_str("<p>There's no list of shows here yet, so there's nothing to search.</p>");
    }
    b.push_str("<p><a href=\"/podcasts/my\">My podcasts</a></p>");
    if sess.role == Role::Admin {
        b.push_str("<p><a href=\"/podcasts/blocked\">Blocked shows</a></p>");
    }
    Ok(html(sess, "Podcasts", &b, StatusCode::OK))
}

async fn search(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (podcasts, sess, _waits) = try_r!(open(&state, &app, "/podcasts").await);
    if !origin_ok(&headers) || !is_form(&headers) {
        return Ok(super::bad_origin("podcasts", Some(sess)));
    }
    let f: HashMap<String, String> = form_pairs(&body).into_iter().collect();
    let words = f.get("q").map_or("", |q| q.trim());
    let words = &words[..words.floor_char_boundary(MAX_WORDS)];
    let hide = f.contains_key("hide");
    let page: u32 = f.get("page").and_then(|p| p.parse().ok()).unwrap_or(0);
    let db = state.db().await;
    let failed = |e: sqlx::Error| {
        // The error's own text can repeat the words, so only its number goes to the log.
        let code = e
            .as_database_error()
            .and_then(|d| d.code())
            .map(|c| c.into_owned());
        tracing::warn!(code, "a search for podcasts failed");
        note(
            sess,
            "No answer",
            "The search took too long or didn't work. Try again in a moment.",
            StatusCode::SERVICE_UNAVAILABLE,
        )
    };

    let mut b = format!("<h1>Podcasts</h1>{}", search_form(words, hide));
    if words.contains("://") {
        // An address. If we know it, it opens the show; if not, it can be somebody's secret, so it
        // is neither read nor kept.
        let known = match web_address(words) {
            Some(a) => {
                let whole = a.split('#').next().unwrap_or(&a);
                podcasts.index.by_feed(whole).await
            }
            None => Ok(None),
        };
        return Ok(match known {
            Ok(Some(s)) => redirect(&format!("/podcasts/show/{}", s.id)),
            Ok(None) => {
                b.push_str("<p role=\"status\">No show in our list has that address. Private feeds come later.</p>");
                html(sess, "Search", &b, StatusCode::OK)
            }
            Err(e) => failed(e),
        });
    }
    let found = match podcasts.index.search(words, hide, page, now()).await {
        Ok(f) => f,
        Err(e) => return Ok(failed(e)),
    };
    let more = i64::try_from(found.len()).is_ok_and(|n| n == PER_PAGE);
    let blocked = blocks(&db).await?;
    let shown: Vec<&Show> = found
        .iter()
        .filter(|s| !blocked.contains(bare(&s.feed)))
        .collect();
    if shown.is_empty() && more {
        b.push_str("<p role=\"status\">No show on this page is available here.</p>");
    } else if shown.is_empty() {
        b.push_str("<p role=\"status\">Nothing found. Try fewer words, or the name of a person in the show.</p>");
    } else {
        b.push_str("<h2>Shows</h2><ul class=\"pod\">");
        for s in shown {
            let _ = write!(
                b,
                "<li>{}<p><a href=\"/podcasts/show/{}\">{}</a>{}</p><p class=\"hint\">{}{}</p><p>{}</p></li>",
                art(&s.title),
                s.id,
                esc(&s.title),
                explicit(s.explicit),
                esc(&s.author),
                match s.newest {
                    0 => String::new(),
                    n => format!(
                        "{}newest episode {}",
                        if s.author.is_empty() { "" } else { " · " },
                        day(n)
                    ),
                },
                esc(&s.about)
            );
        }
        b.push_str("</ul>");
    }
    let to = |page: u32, words_on: &str| {
        format!(
            "<form class=\"bare\" method=\"post\" action=\"/podcasts\"><input type=\"hidden\" name=\"q\" value=\"{}\">{}<button name=\"page\" value=\"{page}\">{words_on}</button></form>",
            esc(words),
            if hide {
                "<input type=\"hidden\" name=\"hide\" value=\"1\">"
            } else {
                ""
            }
        )
    };
    b.push_str("<div class=\"pager\">");
    if page > 0 {
        b.push_str(&to(page - 1, "← Better matches"));
    }
    if more {
        b.push_str(&to(page + 1, "More shows →"));
    }
    b.push_str("</div>");
    Ok(html(sess, "Search", &b, StatusCode::OK))
}

// ── a show ───────────────────────────────────────────────────────────────────────────────

/// The show and its feed, or the page that says why not.
async fn read(
    state: &AppState,
    app: &App,
    podcasts: &Podcasts,
    sess: &Session,
    id: i64,
) -> Result<(Show, Answer), Box<Response>> {
    let say = |title: &str, words: &str, status| Box::new(note(sess, title, words, status));
    let there = podcasts.index.by_id(id).await;
    let blocked = blocks(&state.db().await).await;
    let (Ok(there), Ok(blocked)) = (there, blocked) else {
        return Err(say(
            "No answer",
            "Something went wrong here. Try again in a moment.",
            StatusCode::SERVICE_UNAVAILABLE,
        ));
    };
    let Some(show) = there else {
        return Err(say(
            "No such show",
            "It isn't in our list, or not any more.",
            StatusCode::NOT_FOUND,
        ));
    };
    if blocked.contains(bare(&show.feed)) {
        return Err(say(
            "Not here",
            "This show isn't available on this site.",
            StatusCode::NOT_FOUND,
        ));
    }
    let closed = |why: &str, status| {
        let body = format!(
            "<h1>{}</h1><p>{}</p><p>{}</p><p><a href=\"/podcasts\">Back to podcasts</a></p>",
            esc(&show.title),
            esc(why),
            complain(state, app, sess, id).join(" · ")
        );
        Box::new(html(sess, &show.title, &body, status))
    };
    let answer = match podcasts.feeds.get(&show.feed, now()).await {
        Ok(a) => a,
        Err(t) => {
            let status = if t == Trouble::Gone {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_GATEWAY
            };
            let why = format!("We couldn't read this show: {t}. We try again later.");
            return Err(closed(&why, status));
        }
    };
    if answer.feed.block {
        let why = "The people who make this show don't want apps to list it.";
        return Err(closed(why, StatusCode::NOT_FOUND));
    }
    Ok((show, answer))
}

/// What the buttons of `/podcasts.mjs` save. A show has a second name (`alt`) for a list in which a
/// different show has the first one.
fn data(show: &Show, feed: &Feed, e: Option<&Episode>) -> String {
    let (id, alt) = (name_of(show, feed), show_id(None, &show.feed));
    // A date in the future would hide each new episode until then.
    let newest = feed.episodes.iter().filter_map(|e| e.published).max();
    let newest = newest.map(|t| t.min(now()));
    let mut all = vec![
        ("show", id),
        ("alt", alt),
        ("feed", show.feed.clone()),
        ("title", feed.title.clone()),
        ("newest", newest.unwrap_or(0).to_string()),
    ];
    if let Some(e) = e {
        all.push(("guid", e.guid.clone()));
        all.push(("episode-title", e.title.clone()));
    }
    all.iter().fold(String::new(), |mut out, (name, value)| {
        let _ = write!(out, " data-{name}=\"{}\"", esc(value));
        out
    })
}

/// Which voice a screen reader uses for the show's own words.
fn lang(feed: &Feed) -> String {
    let tag = |l: &&String| l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let language = feed.language.as_ref().filter(tag);
    language.map_or_else(String::new, |l| format!(" lang=\"{l}\""))
}

/// How this show's episodes are named in an address, and later in a member's lists.
fn name_of(show: &Show, feed: &Feed) -> String {
    show_id(feed.guid.as_deref(), &show.feed)
}

fn facts(e: &Episode) -> String {
    let mut all: Vec<String> = Vec::new();
    all.extend(e.published.map(day));
    all.extend(e.duration.map(length));
    match (e.season, e.number) {
        (Some(s), Some(n)) => all.push(format!("season {s}, episode {n}")),
        (None, Some(n)) => all.push(format!("episode {n}")),
        _ => {}
    }
    match e.kind {
        Kind::Full => {}
        Kind::Trailer => all.push("trailer".into()),
        Kind::Bonus => all.push("bonus".into()),
    }
    all.join(" · ")
}

/// An old copy, because the last read failed.
fn old_copy(a: &Answer) -> String {
    a.trouble.map_or_else(String::new, |t| {
        format!(
            "<p class=\"note\" role=\"status\">This is our copy of {}. We couldn't read a newer one: {}.</p>",
            day(a.read_at),
            esc(&t.to_string())
        )
    })
}

async fn show(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, AppError> {
    if !is_visit(&headers) {
        return Ok(super::bad_origin("podcasts", None));
    }
    let here = format!("/podcasts/show/{id}");
    let (podcasts, sess, _waits) = try_r!(open(&state, &app, &here).await);
    let (show, answer) = try_r!(read(&state, &app, podcasts, sess, id).await);
    let feed = &answer.feed;
    let page: usize = query_pairs(&uri)
        .iter()
        .find(|(k, _)| k == "page")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut b = format!(
        "<p><a href=\"/podcasts\">Podcasts</a></p><h1>{}{}</h1>",
        esc(&feed.title),
        explicit(feed.explicit || show.explicit)
    );
    if !feed.author.is_empty() {
        let _ = write!(b, "<p class=\"sub\">{}</p>", esc(&feed.author));
    }
    b.push_str(&old_copy(&answer));
    let _ = write!(b, "<div class=\"words\"{}>{}</div>", lang(feed), feed.notes);
    let mut ways: Vec<String> = feed.link.iter().map(|l| link(l, "Website")).collect();
    for s in &feed.support {
        let words = if s.text.is_empty() {
            "Support this show"
        } else {
            &s.text
        };
        ways.push(link(&s.address, words));
    }
    ways.extend(complain(&state, &app, sess, id));
    let _ = write!(b, "<p>{}</p>", ways.join(" · "));
    // After what the member came to read, and before the list.
    b.push_str(&buttons(sess, &data(&show, feed, None)));
    people(&feed.people, &mut b);

    let name = name_of(&show, feed);
    let count = feed.episodes.len();
    let _ = write!(
        b,
        "<h2>{count} {}{}</h2>",
        if count == 1 { "episode" } else { "episodes" },
        if feed.serial {
            ", the first one first"
        } else {
            ""
        }
    );
    let mut all: Vec<&Episode> = feed.episodes.iter().collect();
    if feed.serial {
        all.reverse();
    }
    b.push_str("<ul class=\"eps\">");
    for e in all
        .iter()
        .skip(page.saturating_mul(EPISODES))
        .take(EPISODES)
    {
        let _ = write!(
            b,
            "<li><a href=\"/podcasts/show/{id}/{}\">{}</a>{}<p class=\"hint\">{}</p></li>",
            episode_id(&name, &e.guid),
            esc(&e.title),
            explicit(e.explicit),
            facts(e)
        );
    }
    b.push_str("</ul><div class=\"pager\">");
    if page > 0 {
        let _ = write!(
            b,
            "<a href=\"/podcasts/show/{id}?page={}\">← Before</a>",
            page - 1
        );
    }
    if page.saturating_add(1).saturating_mul(EPISODES) < count {
        let _ = write!(
            b,
            "<a href=\"/podcasts/show/{id}?page={}\">More episodes →</a>",
            page + 1
        );
    }
    b.push_str("</div>");
    if feed.cut {
        b.push_str(
            "<p class=\"hint\">This feed is very long. The rest of its episodes isn't here.</p>",
        );
    }
    Ok(html(sess, &feed.title, &b, StatusCode::OK))
}

// ── an episode ───────────────────────────────────────────────────────────────────────────

/// The browser plays nothing that comes without https, and most servers have both.
pub(super) fn over_https(address: &str) -> String {
    match address.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => address.to_string(),
    }
}

async fn episode(
    app: App,
    State(state): State<AppState>,
    Path((id, which)): Path<(i64, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if !is_visit(&headers) {
        return Ok(super::bad_origin("podcasts", None));
    }
    let here = format!("/podcasts/show/{id}/{which}");
    let (podcasts, sess, _waits) = try_r!(open(&state, &app, &here).await);
    let (show, answer) = try_r!(read(&state, &app, podcasts, sess, id).await);
    let feed = &answer.feed;
    let name = name_of(&show, feed);
    let Some(e) = (feed.episodes.iter()).find(|e| episode_id(&name, &e.guid) == which) else {
        return Ok(note(
            sess,
            "No such episode",
            "The show doesn't list it any more.",
            StatusCode::NOT_FOUND,
        ));
    };
    let sound = over_https(&e.sound.address);
    let host = url::Url::parse(&sound)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    let host = host.unwrap_or_default();
    let mut b = format!(
        "<p><a href=\"/podcasts\">Podcasts</a> / <a href=\"/podcasts/show/{id}\">{}</a></p><h1>{}{}</h1><p class=\"sub\">{}</p>{}",
        esc(&feed.title),
        esc(&e.title),
        explicit(e.explicit),
        facts(e),
        old_copy(&answer)
    );
    // `preload="none"`: nothing goes to that server before play.
    let _ = write!(
        b,
        "<{tag} id=\"pod-media\" controls preload=\"none\" aria-label=\"{}\" aria-describedby=\"who-sees\" src=\"{src}\"></{tag}><div id=\"pod-player\"></div>\
         <p class=\"hint\" id=\"who-sees\">When you press play or download, the show's server (<code>{}</code>) sees your internet address (IP address), as with each podcast app. Before that, it sees nothing.</p>\
         <p><a class=\"cta\" href=\"{src}\" rel=\"noopener noreferrer nofollow\" target=\"_blank\" download>download</a>{}</p>",
        esc(&format!("Play {}", e.title)),
        esc(&host),
        e.sound
            .bytes
            .filter(|n| *n < 1 << 40)
            .map_or_else(String::new, |n| format!(
                " <span class=\"hint\">{} MB</span>",
                n.div_ceil(1_000_000)
            )),
        tag = if e.sound.is_video() { "video" } else { "audio" },
        src = esc(&sound),
    );
    b.push_str(&buttons(sess, &data(&show, feed, Some(e))));
    let _ = write!(b, "<div class=\"words\"{}>{}</div>", lang(feed), e.notes);
    people(&e.people, &mut b);
    let mut ways: Vec<String> = e
        .link
        .iter()
        .map(|l| link(l, "This episode's page"))
        .collect();
    ways.extend(complain(&state, &app, sess, id));
    let _ = write!(b, "<p>{}</p>", ways.join(" · "));
    Ok(with_sound(html(sess, &e.title, &b, StatusCode::OK)))
}

/// Sound and video can come from any host over https. All other rules of our pages stay.
pub(super) fn with_sound(mut page: Response) -> Response {
    let csp = format!("{PAGE_CSP}; media-src 'self' https:");
    if let Ok(v) = HeaderValue::from_str(&csp) {
        page.headers_mut().insert(CONTENT_SECURITY_POLICY, v);
    }
    page
}

// ── blocks ───────────────────────────────────────────────────────────────────────────────

fn admin<'a>(state: &AppState, app: &'a App) -> Result<&'a Session, AppError> {
    (app.session.as_ref())
        .filter(|s| s.role == Role::Admin && state.0.podcasts.is_some())
        .ok_or_else(AppError::not_found)
}

/// `?show=N` fills in the number: the link on a show's page.
async fn blocked(app: App, State(state): State<AppState>, uri: Uri) -> Result<Response, AppError> {
    let sess = admin(&state, &app)?;
    let db = state.db().await;
    let all: Vec<(String, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT b.feed, b.title, b.note, date(b.created_at), u.handle FROM podcast_blocks b
           LEFT JOIN users u ON u.id = b.blocked_by ORDER BY b.created_at DESC, b.feed",
    )
    .fetch_all(&db)
    .await?;
    let show: Option<i64> = (query_pairs(&uri).iter())
        .find(|(k, _)| k == "show")
        .and_then(|(_, v)| v.parse().ok());
    let mut b = format!(
        "<p><a href=\"/podcasts\">Podcasts</a></p><h1>Blocked shows</h1>\
         <form method=\"post\" action=\"/podcasts/blocked\"><label for=\"show\">number of the show (at the end of its address)</label>\
         <input id=\"show\" name=\"show\" inputmode=\"numeric\" required value=\"{}\">\
         <label for=\"why\">why, for the other admins</label><input id=\"why\" name=\"why\" maxlength=\"300\" required>\
         <input type=\"submit\" value=\"block it for everybody\"></form>",
        show.map(|n| n.to_string()).unwrap_or_default()
    );
    if all.is_empty() {
        b.push_str("<p>No show is blocked.</p>");
    }
    for (feed, title, why, when, who) in all {
        let _ = write!(
            b,
            "<form method=\"post\" action=\"/podcasts/blocked\"><p><strong>{}</strong></p><p>{}</p><p class=\"hint\">{when} · {} · <code>{}</code></p>\
             <button name=\"lift\" value=\"{}\">show it again</button></form>",
            esc(&title),
            esc(&why),
            esc(who.as_deref().unwrap_or("an admin who left")),
            esc(&feed),
            esc(&feed)
        );
    }
    Ok(html(sess, "Blocked shows", &b, StatusCode::OK))
}

async fn block(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = admin(&state, &app)?;
    if !origin_ok(&headers) || !is_form(&headers) {
        return Ok(super::bad_origin("podcasts", Some(sess)));
    }
    let f: HashMap<String, String> = form_pairs(&body).into_iter().collect();
    let db = state.db().await;
    if let Some(feed) = f.get("lift") {
        sqlx::query("DELETE FROM podcast_blocks WHERE feed = ?")
            .bind(feed)
            .execute(&db)
            .await?;
        return Ok(redirect("/podcasts/blocked"));
    }
    let id: Option<i64> = f.get("show").and_then(|s| s.parse().ok());
    let why: String = f
        .get("why")
        .map_or("", |w| w.trim())
        .chars()
        .take(300)
        .collect();
    let podcasts = state.0.podcasts.as_ref().ok_or_else(AppError::not_found)?;
    let found = podcasts
        .index
        .by_id(id.unwrap_or(-1))
        .await
        .unwrap_or_default();
    let (Some(s), false) = (found, why.is_empty()) else {
        return Ok(note(
            sess,
            "Not blocked",
            "Give the number of a show in our list, and say why.",
            StatusCode::BAD_REQUEST,
        ));
    };
    sqlx::query(
        "INSERT INTO podcast_blocks (feed, show_id, title, note, blocked_by) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (feed) DO UPDATE SET note = excluded.note, blocked_by = excluded.blocked_by",
    )
    .bind(&s.feed)
    .bind(s.id)
    .bind(&s.title)
    .bind(why)
    .bind(sess.user_id.0)
    .execute(&db)
    .await?;
    Ok(redirect("/podcasts/blocked"))
}
