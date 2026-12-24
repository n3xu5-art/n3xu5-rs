//! `/watch/kids`: an adult's profiles for children on a Jellyfin they are on
//! (`docs/design/MEDIA-LINKS.md` §11). Everything here takes the adult's session; a child has none.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::post;
use sqlx::SqlitePool;

use super::watch::{Said, form, free_name, front, full, mine, note, on, signed_in, trouble};
use super::{Watcher, esc};
use crate::error::AppError;
use crate::media::jellyfin::JfError;
use crate::media::kids::{ALL_DAY, Kid, of_member};
use crate::media::{Link, Media, account_on, shut_out};
use crate::ratelimit::Bucket;
use crate::session::Session;
use crate::state::AppState;
use crate::util::now_secs;

pub fn routes() -> Router<AppState> {
    Router::new().route("/watch/kids", post(change))
}

/// Jellyfin's scale for the ratings a grown-up knows, by its United States list.
const RATINGS: [(i64, &str); 5] = [
    (0, "For everyone (G, TV-G)"),
    (7, "From 7 (TV-Y7)"),
    (10, "With a parent (PG, TV-PG)"),
    (13, "From 13 (PG-13)"),
    (14, "From 14 (TV-14)"),
];

struct Limits {
    rating: i64,
    opens: i64,
    closes: i64,
    minutes: i64,
    ahead: i64,
}

/// `HH:MM` as minutes after midnight. Some browsers send the seconds too.
fn minute(s: &str) -> Option<i64> {
    let mut parts = s.split(':').map(|p| p.parse::<i64>().ok());
    let (h, m) = (parts.next()??, parts.next()??);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

impl Limits {
    fn read(f: &BTreeMap<String, String>) -> Result<Limits, &'static str> {
        let get = |k: &str| f.get(k).map_or("", |s| s.trim());
        let number = |k: &str| get(k).parse::<i64>().ok();
        Ok(Limits {
            rating: number("rating")
                .filter(|r| RATINGS.iter().any(|(n, _)| n == r))
                .ok_or("Pick a rating from the list.")?,
            opens: minute(get("opens")).ok_or("Say from what time they may watch.")?,
            closes: minute(get("closes")).ok_or("Say until what time they may watch.")?,
            minutes: match get("minutes") {
                "" => ALL_DAY,
                _ => number("minutes")
                    .filter(|m| (1..=ALL_DAY).contains(m))
                    .ok_or("Minutes a day go from 1 to 1440. Leave it empty for no limit.")?,
            },
            ahead: number("ahead")
                .filter(|a| (-720..=720).contains(a))
                .ok_or("Say what time it is where they are.")?,
        })
    }
}

fn time(minute: i64) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn time_as(minute: i64, clock_24h: bool) -> String {
    if clock_24h {
        return time(minute);
    }
    let half = if minute < 720 { "AM" } else { "PM" };
    format!("{}:{:02} {half}", (minute / 60 + 11) % 12 + 1, minute % 60)
}

/// The fields for a profile's limits. `n` keeps the labels of several forms apart.
fn fields(l: Option<&Limits>, n: i64, clock_24h: bool) -> String {
    let chosen = |yes: bool| if yes { " selected" } else { "" };
    // One lowered to its adult's own may fall between two.
    let now = RATINGS.iter().rev().map(|(r, _)| *r);
    let now = now
        .clone()
        .find(|r| l.is_some_and(|l| *r <= l.rating))
        .unwrap_or(0);
    let ratings: String = RATINGS
        .iter()
        .map(|(r, words)| {
            let is = chosen(*r == now);
            format!("<option value=\"{r}\"{is}>{words}</option>")
        })
        .collect();
    // The site prints UTC and leaves zones to the browser, but nobody's browser is there when a
    // film has to stop. Which half-hour it is there now says the same as a zone, until the clocks
    // change.
    let utc = (now_secs() / 60).cast_signed();
    let clocks: String = (-23..=24)
        .map(|half| half * 30)
        .map(|ahead| {
            format!(
                "<option value=\"{ahead}\"{}>{}</option>",
                chosen(l.is_some_and(|l| l.ahead == ahead)),
                time_as((utc + ahead).rem_euclid(ALL_DAY), clock_24h)
            )
        })
        .collect();
    format!(
        "<label for=\"rating{n}\">Films and shows up to</label><select id=\"rating{n}\" name=\"rating\">{ratings}</select>\
         <label for=\"opens{n}\">From</label><input id=\"opens{n}\" name=\"opens\" type=\"time\" value=\"{}\" required>\
         <label for=\"closes{n}\">Until (the same time twice is all day)</label><input id=\"closes{n}\" name=\"closes\" type=\"time\" value=\"{}\" required>\
         <label for=\"minutes{n}\">Minutes a day (empty is no limit)</label><input id=\"minutes{n}\" name=\"minutes\" type=\"number\" min=\"1\" max=\"1440\" value=\"{}\">\
         <label for=\"ahead{n}\">What time is it where they are?</label><select id=\"ahead{n}\" name=\"ahead\" required><option value=\"\">Choose</option>{clocks}</select>",
        time(l.map_or(480, |l| l.opens)),
        time(l.map_or(1200, |l| l.closes)),
        match l.map_or(60, |l| l.minutes) {
            ALL_DAY => String::new(),
            m => m.to_string(),
        },
    )
}

/// The part of `/watch` with an adult's profiles, and a form for another on any of `open` (whose
/// Jellyfins, by handle).
pub(super) async fn section(
    db: &SqlitePool,
    media: &Media,
    sess: &Session,
    open: &[String],
    b: &mut String,
) -> Result<(), AppError> {
    let kids = of_member(db, sess.user_id.0).await?;
    let open = if media.kids { open } else { &[] };
    if open.is_empty() && kids.is_empty() {
        return Ok(());
    }
    b.push_str("<h2>Children</h2>");
    for k in &kids {
        let used = k.used_today(now_secs());
        let l = Limits {
            rating: k.rating,
            opens: k.opens,
            closes: k.closes,
            minutes: k.minutes,
            ahead: k.ahead,
        };
        b.push_str(&format!(
            "<details><summary>{0}: {used} min today{1}</summary>\
             <form method=\"post\" action=\"/watch/kids\"><input type=\"hidden\" name=\"kid\" value=\"{2}\">{3}\
             <p><button name=\"do\" value=\"remove\" formnovalidate>Remove {0}</button> \
             <span class=\"hint\">removing takes their watch history too</span></p></form></details>",
            esc(&k.name),
            if k.minutes == ALL_DAY {
                String::new()
            } else {
                format!(" of {}", k.minutes)
            },
            k.id,
            if media.kids {
                format!(
                    "{}<p><button name=\"do\" value=\"save\">Save</button></p>",
                    fields(Some(&l), k.id, sess.clock_24h)
                )
            } else {
                "<p>Profiles are turned off here, so it opens nothing.</p>".into()
            },
        ));
    }
    if open.is_empty() {
        return Ok(());
    }
    let whose: String = open
        .iter()
        .map(|h| format!("<option value=\"{0}\">{0}'s Jellyfin</option>", esc(h)))
        .collect();
    b.push_str(&format!(
        "<details><summary>Make a profile for a child</summary><form method=\"post\" action=\"/watch/kids\">\
         <p>It's part of your account: no n3xu5 account, no password, and nothing a child can change. To sign them in, choose Quick Connect on their phone or TV, type its six digits above, and say it's for them.</p>\
         <label for=\"kid-name\">What to call them (a nickname is fine)</label><input id=\"kid-name\" name=\"name\" maxlength=\"40\" autocomplete=\"off\" required>\
         <label for=\"kid-on\">On</label><select id=\"kid-on\" name=\"handle\">{whose}</select>{}\
         <p><label><input type=\"checkbox\" name=\"mine\" value=\"1\" required> I'm their parent or guardian, or have that person's OK</label></p>\
         <p class=\"hint\">Films with no rating don't show. After the clocks change, choose the time here again. Whoever runs the Jellyfin can see the name and what's played.</p>\
         <p><button name=\"do\" value=\"add\">Make it</button></p></form></details>",
        fields(None, 0, sess.clock_24h)
    ));
    Ok(())
}

/// For the page that lets a device in: whose it is, when the member has children on this link.
pub(super) async fn whose_device(
    db: &SqlitePool,
    media: &Media,
    sess: &Session,
    link: &Link,
) -> Result<Vec<Kid>, AppError> {
    if !media.kids {
        return Ok(Vec::new());
    }
    let mut kids = of_member(db, sess.user_id.0).await?;
    kids.retain(|k| k.link_id == link.id);
    Ok(kids)
}

async fn change(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let media = on(&state)?;
    let (sess, coop) = match signed_in(app, "/watch") {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = try_r!(form(&sess, &headers, &body));
    if !media.kids && f.get("do").is_none_or(|d| d != "remove") {
        return Err(AppError::not_found());
    }
    let db = state.db().await;
    let done = match f.get("do").map_or("", String::as_str) {
        "add" => {
            // To its end even if they hang up, so no half of it is left in the Jellyfin.
            let (state, sess) = (state.clone(), sess.clone());
            tokio::spawn(async move { add(&state, &sess, &f).await })
                .await
                .map_err(|e| AppError::Internal(format!("media: {e}")))??
        }
        "save" => save(&state, media, &db, &sess, &f).await?,
        "remove" => remove(&state, &db, &sess, &f).await?,
        _ => return Err(AppError::new(StatusCode::BAD_REQUEST, "unknown action")),
    };
    match done {
        Ok(s) => front(&state, &sess, &coop, Said::Good(&s)).await,
        Err(s) => front(&state, &sess, &coop, Said::Bad(s)).await,
    }
}

/// What to say at the top of the page.
type Done = Result<Result<String, &'static str>, AppError>;

fn no_more_than_you(set: i64, asked: i64) -> &'static str {
    if set < asked {
        " The rating is your own there: they can't see more than you do."
    } else {
        ""
    }
}

const NOT_YOURS: &str = "There's no such profile of yours.";

async fn add(state: &AppState, sess: &Session, f: &BTreeMap<String, String>) -> Done {
    let (media, db) = (on(state)?, &state.db().await);
    // What Jellyfin takes for a name.
    let name: String = f
        .get("name")
        .map_or("", String::as_str)
        .chars()
        .filter(|c| c.is_alphanumeric() || " -'._".contains(*c))
        .take(40)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        return Ok(Err("Give them a name to go by."));
    }
    if !f.contains_key("mine") {
        return Ok(Err(
            "A profile for a child needs their parent's or guardian's OK.",
        ));
    }
    let l = match Limits::read(f) {
        Ok(l) => l,
        Err(s) => return Ok(Err(s)),
    };
    let handle = f.get("handle").map_or("", String::as_str);
    let Some((link, own)) = mine(db, sess, handle).await? else {
        return Ok(Err("Pick a Jellyfin that you're on."));
    };
    // Every one is an account in someone's Jellyfin.
    let who = format!("user:{}", sess.user_id.0);
    if !state.limiters().await.allow(Bucket::MediaSignIn, &who) {
        return Ok(Err("That's a lot at once. Wait a minute."));
    }
    if let Some(s) = full(state, db, link.id).await? {
        return Ok(Err(s));
    }
    let Some(key) = link.api_key(state) else {
        return Ok(Err(trouble(&JfError::Refused(401))));
    };
    let account = match media.accounts(&link.upstream, &key).await {
        Ok(all) => {
            let name = free_name(&all, name, &sess.handle);
            media.new_account(&link.upstream, &key, &name).await
        }
        Err(e) => Err(e),
    };
    let account = match account {
        Ok(a) => a,
        Err(e) => return Ok(Err(trouble(&e))),
    };
    let set = media.limit_child(&link.upstream, &key, &account.id, &own, l.rating);
    let rating = match set.await {
        Ok(r) => r,
        Err(e) => {
            shut_out(state, &link, vec![account.id]).await;
            return Ok(Err(trouble(&e)));
        }
    };
    // As things are now: they may have been taken off the link while the Jellyfin answered.
    let made = sqlx::query(
        "INSERT INTO media_kids (link_id, user_id, jf_user, name, rating, opens, closes, minutes, ahead)
         SELECT p.link_id, p.user_id, ?3, ?4, ?5, ?6, ?7, ?8, ?9
           FROM media_people p JOIN users u ON u.id = p.user_id
          WHERE p.link_id = ?1 AND u.id = ?2 AND u.disabled = 0 AND u.unfinished = ?10",
    )
    .bind(link.id)
    .bind(sess.user_id.0)
    .bind(&account.id)
    .bind(name)
    .bind(rating)
    .bind(l.opens)
    .bind(l.closes)
    .bind(l.minutes)
    .bind(l.ahead)
    .bind(sess.unfinished)
    .execute(db)
    .await
    .map(|r| r.rows_affected());
    if !matches!(made, Ok(1)) {
        shut_out(state, &link, vec![account.id]).await;
        made?;
        return Ok(Err("Pick a Jellyfin that you're on."));
    }
    Ok(Ok(format!(
        "{name} has a profile. On their phone or TV choose Quick Connect, and type its six digits here.{}",
        no_more_than_you(rating, l.rating)
    )))
}

/// The profile a form is about, if it is this member's, and its link.
async fn theirs(
    db: &SqlitePool,
    sess: &Session,
    f: &BTreeMap<String, String>,
) -> Result<Option<(Kid, Link)>, AppError> {
    let id = f.get("kid").and_then(|k| k.parse::<i64>().ok());
    let mut kids = of_member(db, sess.user_id.0).await?;
    kids.retain(|k| Some(k.id) == id);
    let Some(kid) = kids.pop() else {
        return Ok(None);
    };
    Ok(Link::by_id(db, kid.link_id).await?.map(|l| (kid, l)))
}

/// A profile is changed only by the account as the session knew it (`watch::mine`).
const STILL: &str =
    "user_id IN (SELECT id FROM users WHERE id = ? AND disabled = 0 AND unfinished = ?)";

async fn save(
    state: &AppState,
    media: &Media,
    db: &SqlitePool,
    sess: &Session,
    f: &BTreeMap<String, String>,
) -> Done {
    let l = match Limits::read(f) {
        Ok(l) => l,
        Err(s) => return Ok(Err(s)),
    };
    let Some((kid, link)) = theirs(db, sess, f).await? else {
        return Ok(Err(NOT_YOURS));
    };
    let saved = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE media_kids SET opens = ?, closes = ?, minutes = ?, ahead = ? WHERE id = ? AND {STILL}"
    )))
    .bind(l.opens)
    .bind(l.closes)
    .bind(l.minutes)
    .bind(l.ahead)
    .bind(kid.id)
    .bind(sess.user_id.0)
    .bind(sess.unfinished)
    .execute(db)
    .await?
    .rows_affected();
    if saved == 0 {
        return Ok(Err(NOT_YOURS));
    }
    // Every time: the rating is Jellyfin's to keep, and so is what the adult sees, which the owner
    // may have changed since.
    let own = account_on(db, link.id, sess.user_id.0).await?;
    let set = match (link.api_key(state), own) {
        (Some(key), Some(own)) => {
            media
                .limit_child(&link.upstream, &key, &kid.jf_user, &own, l.rating)
                .await
        }
        _ => Err(JfError::Refused(401)),
    };
    let Ok(rating) = set else {
        return Ok(Err(
            "The hours and minutes are saved. The rating isn't: that Jellyfin isn't answering. Try again later.",
        ));
    };
    sqlx::query("UPDATE media_kids SET rating = ? WHERE id = ?")
        .bind(rating)
        .bind(kid.id)
        .execute(db)
        .await?;
    Ok(Ok(format!(
        "Saved for {}.{}",
        kid.name,
        no_more_than_you(rating, l.rating)
    )))
}

async fn remove(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    f: &BTreeMap<String, String>,
) -> Done {
    let Some((kid, link)) = theirs(db, sess, f).await? else {
        return Ok(Err(NOT_YOURS));
    };
    let still: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT 1 FROM media_kids WHERE id = ? AND {STILL}"
    )))
    .bind(kid.id)
    .bind(sess.user_id.0)
    .bind(sess.unfinished)
    .fetch_optional(db)
    .await?;
    if still.is_none() {
        return Ok(Err(NOT_YOURS));
    }
    // Where Jellyfin's own accounts may sign in, one that is still there and no longer on the list
    // here would have no limits at all.
    let account = || vec![kid.jf_user.clone()];
    if link.local_accounts && !shut_out(state, &link, account()).await {
        return Ok(Err(
            "Not removed: the Jellyfin isn't answering. The limits still hold. Try again when it's on.",
        ));
    }
    sqlx::query("DELETE FROM media_kids WHERE id = ?")
        .bind(kid.id)
        .execute(db)
        .await?;
    if link.local_accounts || shut_out(state, &link, account()).await {
        return Ok(Ok(format!("{}'s profile is gone.", kid.name)));
    }
    Ok(Err(
        "It's gone, and can't be used at this address any more. The Jellyfin wasn't answering, so the account is still in it. Ask whoever runs it to delete it.",
    ))
}

/// Which account a device is let in as: the member's own, or a child's of theirs. `Err` is a page
/// that asks again.
pub(super) fn signing_in(
    sess: &Session,
    kids: &[Kid],
    own: String,
    f: &BTreeMap<String, String>,
) -> Result<String, Box<Response>> {
    match f.get("as").map(String::as_str) {
        _ if kids.is_empty() => Ok(own),
        Some("me") => Ok(own),
        chosen => kids
            .iter()
            .find(|k| chosen.is_some_and(|c| c.parse() == Ok(k.id)))
            .map(|k| k.jf_user.clone())
            .ok_or_else(|| {
                Box::new(note(
                    sess,
                    "Who is it for?",
                    "Go back and choose who the device is for: you, or one of your children.",
                    StatusCode::BAD_REQUEST,
                ))
            }),
    }
}
