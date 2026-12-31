//! Invitations to a member's Jellyfin (`docs/design/MEDIA-LINKS.md` §10): one page and one button
//! between the link someone was sent and a film.
//!
//! Someone with no n3xu5 account gets one by pressing it, and the page says so above the button.
//! The account is **unfinished**: it has no password, belongs to whoever pressed, and opens
//! `/watch` and nothing else (`session::Stage::Watch`) until they choose a password at the IdP
//! (`join::finish`). Until then whoever invited them can send a new link in; after that nobody but
//! them can.
//!
//! An invitation is spent by the button, never by opening the page: chat apps open links to
//! preview them. It is spent before anything is made, by one `UPDATE` only one request can win.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use n3xu5_core::UserId;
use sqlx::SqlitePool;

use super::watch::{Said, form, front, html, let_in, mine, note, on, put_on};
use super::{Watcher, esc};
use crate::ClientIp;
use crate::error::AppError;
use crate::idp::{new_token, origin_ok};
use crate::join::OpenMember;
use crate::media::jellyfin;
use crate::media::{Link, Media, account_on, held, host_of};
use crate::ratelimit::{Bucket, bucket_key};
use crate::session::{Session, Stage, member, sha256_hex};
use crate::state::AppState;
use crate::util::{form_pairs, is_form};

/// How long the page that used an invitation may press its button again.
const AGAIN_SECS: i64 = 600;
/// How long the way to the page that finishes an account is open.
const FINISH_SECS: i64 = 900;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/watch/join/{token}", get(join_get).post(join_post))
        .route("/watch/finish", post(finish))
}

/// A new invitation to `link`, for anyone or for one unfinished account: its address, which is
/// never stored.
pub(super) async fn make(
    state: &AppState,
    db: &SqlitePool,
    coop: &str,
    link: i64,
    name: &str,
    user: Option<i64>,
) -> Result<String, AppError> {
    let token = new_token();
    let mut tx = db.begin().await?;
    if user.is_some() {
        // One way in at a time.
        sqlx::query("DELETE FROM media_invites WHERE link_id = ? AND user_id = ?")
            .bind(link)
            .bind(user)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT INTO media_invites (token_hash, link_id, note, user_id, expires_at)
         VALUES (?, ?, ?, ?, unixepoch() + ? * 86400)",
    )
    .bind(sha256_hex(&token))
    .bind(link)
    .bind(name)
    .bind(user)
    .bind(state.0.config.limits.media.invite_days)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(format!("{}/watch/join/{token}", state.origin(coop)))
}

#[derive(sqlx::FromRow)]
struct Row {
    link_id: i64,
    note: String,
    user_id: Option<i64>,
    once_hash: Option<String>,
}

/// An invitation, used or not, while it and its link still work.
struct Invitation {
    link: Link,
    row: Row,
}

async fn invited(db: &SqlitePool, token: &str) -> Result<Option<Invitation>, AppError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT link_id, note, user_id, once_hash FROM media_invites
          WHERE token_hash = ? AND expires_at > unixepoch()",
    )
    .bind(sha256_hex(token))
    .fetch_optional(db)
    .await?;
    let Some(row) = row else { return Ok(None) };
    match Link::by_id(db, row.link_id).await? {
        Some(link) if link.open() && !held(db, link.user_id).await? => {
            Ok(Some(Invitation { link, row }))
        }
        _ => Ok(None),
    }
}

/// Take an unused invitation for the page that knows `once`. False: someone else was first.
async fn take(db: &SqlitePool, token: &str, once: &str) -> Result<bool, AppError> {
    Ok(sqlx::query(
        "UPDATE media_invites SET once_hash = ?
          WHERE token_hash = ? AND once_hash IS NULL AND expires_at > unixepoch()",
    )
    .bind(sha256_hex(once))
    .bind(sha256_hex(token))
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

/// Put one back whose account couldn't be made.
async fn put_back(db: &SqlitePool, token: &str) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE media_invites SET once_hash = NULL WHERE token_hash = ? AND user_id IS NULL",
    )
    .bind(sha256_hex(token))
    .execute(db)
    .await?;
    Ok(())
}

/// Say whose it became, and keep it only for the same page's second press.
async fn used_by(db: &SqlitePool, token: &str, user: i64) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE media_invites SET user_id = ?, expires_at = min(expires_at, unixepoch() + ?)
          WHERE token_hash = ?",
    )
    .bind(user)
    .bind(AGAIN_SECS)
    .bind(sha256_hex(token))
    .execute(db)
    .await?;
    Ok(())
}

/// A page for someone who may not be signed in.
fn plain(body: &str, status: StatusCode) -> Response {
    let mut r = super::doc("watch", body, status, None, "");
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    r
}

/// For a link that is used up, cancelled or old. Whoever used it may well open it again to get
/// back: a link followed from a message doesn't carry their session, and the one here does.
fn used_up() -> Response {
    plain(
        "<h1>This link has been used, or it ran out</h1>\
         <p>If it was you who used it, in this browser, you're still in:</p>\
         <p><a class=\"cta\" href=\"/watch\">Go to your films and shows</a></p>\
         <p>Otherwise, ask whoever sent it for a new one.</p>",
        StatusCode::NOT_FOUND,
    )
}

/// `Sam O'Neil` → `sam-oneil`: a handle to offer, before anyone checks that it's free.
fn handle_from(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        match c {
            c if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            ' ' | '-' | '_' if !out.ends_with('-') && !out.is_empty() => out.push('-'),
            _ => {}
        }
    }
    out.truncate(24);
    let out = out.trim_end_matches('-');
    if out.len() < 2 {
        "friend".into()
    } else {
        out.into()
    }
}

/// `wanted`, or the first of `wanted2`, `wanted3`… nobody has.
async fn free_handle(state: &AppState, db: &SqlitePool, wanted: &str) -> Result<String, AppError> {
    for n in 1..200 {
        let h = if n == 1 {
            wanted.to_string()
        } else {
            format!("{wanted}{n}")
        };
        let taken: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM users WHERE handle = ? COLLATE NOCASE")
                .bind(&h)
                .fetch_optional(db)
                .await?;
        if taken.is_none() && crate::join::handle_problem(state, &h).await?.is_none() {
            return Ok(h);
        }
    }
    let odd: String = sha256_hex(&new_token()).chars().take(8).collect();
    Ok(format!("friend-{odd}"))
}

async fn join_get(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Response, AppError> {
    on(&state)?;
    let coop = app.site.domain().to_string();
    let db = state.db().await;
    let Some(inv) = invited(&db, &token)
        .await?
        .filter(|i| i.row.once_hash.is_none())
    else {
        return Ok(used_up());
    };
    if let Some(sess) = &app.session {
        return Ok(match for_another(sess, &inv) {
            Some(r) => r,
            None if inv.row.user_id.is_some() => super::redirect("/watch"),
            None => yes_or_no(sess, &inv.link),
        });
    }
    if inv.row.user_id.is_none() && !state.0.config.join.open {
        // Accounts here are by the operator's own invitations, so this one can't make any.
        return Ok(sign_in_first(
            &state,
            app.site.idp_domain(),
            &inv.link,
            &token,
        ));
    }
    let handle = free_handle(&state, &db, &handle_from(&inv.row.note)).await?;
    let ask = Ask {
        state: &state,
        coop: &coop,
        idp: app.site.idp_domain(),
        token: &token,
        inv: &inv,
        handle: &handle,
        offered: &handle,
        once: &new_token(),
        code: "",
        problem: None,
    };
    Ok(plain(&ask.page(), StatusCode::OK))
}

/// Someone signed in who this invitation isn't for: what to tell them.
fn for_another(sess: &Session, inv: &Invitation) -> Option<Response> {
    let theirs = inv.row.user_id;
    if theirs.is_some_and(|u| u != sess.user_id.0) {
        return Some(note(
            sess,
            "This link is for someone else",
            &format!(
                "It signs {} in, and this browser is signed in as {}. Open it in another browser or on another device.",
                inv.row.note, sess.handle
            ),
            StatusCode::CONFLICT,
        ));
    }
    None
}

fn yes_or_no(sess: &Session, link: &Link) -> Response {
    html(
        sess,
        &format!(
            "<h1>{0} is sharing their Jellyfin with you</h1><form method=\"post\">\
             <p>You'd sign in to it as {1}. It runs on {0}'s own computer, so {0} can see what's played on it.</p>\
             <input type=\"submit\" value=\"join\"></form><p><a href=\"/watch\">not now</a></p>",
            esc(&link.handle),
            esc(&sess.handle)
        ),
        StatusCode::OK,
    )
}

fn login_url(token: &str) -> String {
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("return", &format!("/watch/join/{token}"))
        .finish();
    format!("/watch/login?{q}")
}

fn sign_in_first(state: &AppState, idp: &str, link: &Link, token: &str) -> Response {
    plain(
        &format!(
            "<h1>{} is sharing their Jellyfin with you</h1>\
             <p>You sign in to it with a n3xu5 account.</p>\
             <p><a class=\"cta\" href=\"{}\">I have one: sign in</a></p>\
             <p><a class=\"cta\" href=\"{}/join\">Make one</a> <span class=\"hint\">then open this link again</span></p>",
            esc(&link.handle),
            esc(&login_url(token)),
            esc(&state.origin(idp)),
        ),
        StatusCode::OK,
    )
}

/// The one page.
struct Ask<'a> {
    state: &'a AppState,
    coop: &'a str,
    idp: &'a str,
    token: &'a str,
    inv: &'a Invitation,
    /// What the handle box says, and what this page first offered.
    handle: &'a str,
    offered: &'a str,
    once: &'a str,
    code: &'a str,
    problem: Option<&'a str>,
}

impl Ask<'_> {
    fn page(&self) -> String {
        let owner = esc(&self.inv.link.handle);
        let name = esc(&self.inv.row.note);
        let back = self.inv.row.user_id.is_some();
        let mut b = if back {
            format!("<h1>Welcome back, {name}</h1>")
        } else if name.is_empty() {
            format!("<h1>{owner} shared their films and shows with you</h1>")
        } else {
            format!("<h1>{owner} shared their films and shows with you, {name}</h1>")
        };
        if let Some(p) = self.problem {
            b.push_str(&format!("<p class=\"err\" role=\"alert\">{}</p>", esc(p)));
        }
        if back {
            b.push_str(&format!(
                "<p>This signs you in to {owner}'s films and shows in this browser. It works once.</p>"
            ));
        } else {
            b.push_str(&format!(
                "<p>Start watching, and you also have a n3xu5 account called <strong>{handle}</strong>. It only opens these films and shows, unless you choose a password for it one day.</p>\
                 <p>By starting you agree to n3xu5's <a href=\"{idp}/terms\">terms</a> and say you're 16 or older. {owner} runs this on their own computer and can see what's played. <a href=\"{idp}/privacy\">What n3xu5 keeps</a>.</p>",
                handle = esc(self.handle),
                idp = esc(&self.state.origin(self.idp)),
            ));
        }
        b.push_str(&format!(
            "<form method=\"post\"><input type=\"hidden\" name=\"once\" value=\"{}\">\
             <p><button name=\"do\" value=\"here\">start watching</button></p>",
            esc(self.once)
        ));
        if !back {
            b.push_str(&format!(
                "<input type=\"hidden\" name=\"offered\" value=\"{}\">\
                 <details{}><summary>use another name</summary><label for=\"handle\">your name on n3xu5</label>\
                 <input id=\"handle\" name=\"handle\" value=\"{}\" maxlength=\"32\" autocapitalize=\"none\" spellcheck=\"false\" autocomplete=\"username\">\
                 <p class=\"hint\">2 to 32 letters, digits, _ or -. Other members can see it.</p></details>",
                esc(self.offered),
                if self.handle == self.offered { "" } else { " open" },
                esc(self.handle),
            ));
        }
        b.push_str(&format!(
            "<details{}><summary>on a TV, or in the Jellyfin app</summary><ol style=\"margin-inline-start:1.4rem\">\
             <li>Open Jellyfin there and give it this server address: <code>{}</code></li>\
             <li>Choose <b>Quick Connect</b>. It shows six digits.</li></ol>\
             <label for=\"code\">the six digits</label>\
             <input id=\"code\" name=\"code\" value=\"{}\" inputmode=\"numeric\" autocomplete=\"one-time-code\" maxlength=\"9\">\
             <p><button name=\"do\" value=\"tv\">start watching there</button></p></details></form>",
            if self.code.is_empty() { "" } else { " open" },
            esc(&host_of(&self.inv.link.handle, self.coop)),
            esc(self.code),
        ));
        if !back {
            b.push_str(&format!(
                "<p class=\"hint\">Have a n3xu5 account already? <a href=\"{}\">Sign in with it</a> instead.</p>",
                esc(&login_url(self.token))
            ));
        }
        b
    }
}

async fn join_post(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    Path(token): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let media = on(&state)?;
    let coop = app.site.domain().to_string();
    if !origin_ok(&headers) || !is_form(&headers) {
        return Ok(plain(
            "<h1>Not sent</h1><p>That form didn't come from this site.</p>",
            StatusCode::FORBIDDEN,
        ));
    }
    let f: BTreeMap<String, String> = form_pairs(&body).into_iter().collect();
    let db = state.db().await;
    let field = |k: &str| f.get(k).map_or("", |v| v.trim());
    let code = jellyfin::code(field("code")).filter(|_| field("do") == "tv");
    if let Some(was) = app.session {
        // Read again: whoever invited a guest may have begun this before the guest finished the
        // account, and sent the rest after.
        let Some(sess) = member(&db, was.user_id, Stage::Watch)
            .await?
            .filter(|s| s.unfinished == was.unfinished)
        else {
            return Ok(super::redirect("/watch"));
        };
        // Their cookie doesn't come along from a message, so they may have been shown the page for
        // someone with no account, TV and all.
        return join_as(&state, media, &sess, &coop, &token, code, &ip).await;
    }
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return Ok(plain(
            "<h1>Too many tries</h1><p>Wait a minute, then go back and press the button again.</p>",
            StatusCode::TOO_MANY_REQUESTS,
        ));
    }
    let once = field("once");
    let Some(inv) = invited(&db, &token).await? else {
        return Ok(used_up());
    };
    if inv.row.user_id.is_none() && !state.0.config.join.open {
        return Ok(sign_in_first(
            &state,
            app.site.idp_domain(),
            &inv.link,
            &token,
        ));
    }
    let fresh = new_token();
    let ask = |problem: &str, status: StatusCode| {
        let page = Ask {
            state: &state,
            coop: &coop,
            idp: app.site.idp_domain(),
            token: &token,
            inv: &inv,
            handle: field("handle"),
            offered: field("offered"),
            // The same again: if this press gets through after all, the next one finds it.
            once: if once.len() < 32 { &fresh } else { once },
            code: field("code"),
            problem: Some(problem),
        };
        plain(&page.page(), status)
    };
    // What was typed is checked before the invitation is spent on it.
    if once.len() < 32 {
        return Ok(ask("Press the button again.", StatusCode::BAD_REQUEST));
    }
    if field("do") == "tv" && code.is_none() {
        return Ok(ask(
            "A code is six digits, like 123 456.",
            StatusCode::BAD_REQUEST,
        ));
    }
    let user = if !take(&db, &token, once).await? {
        // Used, then: by this same page's button, pressed twice, or by someone else.
        match made(&db, &token, once).await? {
            Made::By(u) => u,
            Made::NotYet => {
                return Ok(ask(
                    "That hasn't finished yet. Press the button again.",
                    StatusCode::CONFLICT,
                ));
            }
            Made::Elsewhere => return Ok(used_up()),
        }
    } else if let Some(u) = inv.row.user_id {
        used_by(&db, &token, u).await?;
        u
    } else {
        let who = Who::New {
            handle: field("handle").to_string(),
            offered: field("offered").to_string(),
        };
        match begin(&state, &inv.link, &token, who).await? {
            Ok(u) => u,
            Err(why) => return Ok(ask(why, StatusCode::BAD_REQUEST)),
        }
    };
    let ttl = state.0.config.limits.media.guest_days.max(1) * 86_400;
    let Some(account) = account_on(&db, inv.link.id, user).await? else {
        return Ok(used_up());
    };
    let Some(session) = sign_in(&db, user, ttl).await? else {
        return Ok(used_up());
    };
    let Some(sess) = member(&db, UserId(user), Stage::Watch).await? else {
        return Ok(used_up());
    };
    let mut res = match code {
        Some(code) => tv(&state, media, &sess, &inv.link, &account, &code, &ip).await?,
        // A page and not a redirect: `form-action 'self'` covers where a form's redirects lead.
        None => crate::rp::continue_page(
            "You're in.",
            &format!("{}/", state.own_origin(&host_of(&inv.link.handle, &coop))),
        ),
    };
    res.headers_mut().append(
        SET_COOKIE,
        crate::rp::cookie(&state.0.cookie_name, &session, ttl, "/", "Strict"),
    );
    Ok(res)
}

/// A session for an account that is unfinished as the session is written: one statement, because
/// it may be finished at this very moment, and from then on nobody signs in to it this way.
async fn sign_in(db: &SqlitePool, user: i64, ttl: i64) -> Result<Option<String>, AppError> {
    let token = new_token();
    let made = sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, stage, expires_at)
         SELECT ?, id, 'full', unixepoch() + ? FROM users
          WHERE id = ? AND unfinished = 1 AND disabled = 0",
    )
    .bind(sha256_hex(&token))
    .bind(ttl)
    .bind(user)
    .execute(db)
    .await?
    .rows_affected();
    Ok((made == 1).then_some(token))
}

/// After a restart: whoever's account was being made pressed for nothing, so their invitation
/// works again.
pub async fn after_a_restart(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE media_invites SET once_hash = NULL WHERE user_id IS NULL")
        .execute(db)
        .await?;
    Ok(())
}

enum Made {
    By(i64),
    /// It is still being made, or that failed and the invitation works again.
    NotYet,
    /// Not by the page that knows `once`.
    Elsewhere,
}

/// What became of a used invitation, for the page that knows `once`. Waits a little for an
/// account still being made.
async fn made(db: &SqlitePool, token: &str, once: &str) -> Result<Made, AppError> {
    for _ in 0..120 {
        let row: Option<(Option<i64>, Option<String>)> =
            sqlx::query_as("SELECT user_id, once_hash FROM media_invites WHERE token_hash = ?")
                .bind(sha256_hex(token))
                .fetch_optional(db)
                .await?;
        match row {
            Some((_, None)) => return Ok(Made::NotYet),
            Some((user, Some(h))) if h == sha256_hex(once) => match user {
                Some(u) => return Ok(Made::By(u)),
                None => tokio::time::sleep(Duration::from_millis(250)).await,
            },
            _ => return Ok(Made::Elsewhere),
        }
    }
    Ok(Made::NotYet)
}

/// Who an invitation just used is for.
enum Who {
    Member(i64, String),
    /// Nobody yet: the handle they chose, and the one the page offered.
    New {
        handle: String,
        offered: String,
    },
}

/// Put them on the Jellyfin, with a n3xu5 account first if they have none. If anything can't be
/// done nothing is, and the invitation works again. On its own, so a phone that hangs up halfway
/// doesn't leave half an account.
async fn begin(
    state: &AppState,
    link: &Link,
    token: &str,
    who: Who,
) -> Result<Result<i64, &'static str>, AppError> {
    let (state, link, token) = (state.clone(), link.clone(), token.to_string());
    let task = tokio::spawn(async move {
        let media = on(&state)?;
        let db = state.db().await;
        let done = match who {
            Who::Member(id, handle) => put_on(&state, media, &db, &link, id, &handle, None)
                .await
                .map(|r| r.map(|()| id)),
            Who::New { handle, offered } => {
                make_account(&state, media, &db, &link, &handle, &offered).await
            }
        };
        match &done {
            Ok(Ok(user)) => used_by(&db, &token, *user).await?,
            _ => put_back(&db, &token).await?,
        }
        done
    });
    task.await
        .map_err(|e| AppError::Internal(format!("invitation: {e}")))?
}

async fn make_account(
    state: &AppState,
    media: &Media,
    db: &SqlitePool,
    link: &Link,
    handle: &str,
    offered: &str,
) -> Result<Result<i64, &'static str>, AppError> {
    // The same count as open sign-up's, so invitations are no way round it.
    if let Err(why) = crate::join::open_checks(db, state.0.config.join.open_per_hour, "").await? {
        return Ok(Err(why));
    }
    // The name the page offered may have gone since; one they typed is theirs to change.
    let handle = if handle == offered || handle.is_empty() {
        free_handle(state, db, &handle_from(offered)).await?
    } else {
        if let Some(problem) = crate::join::handle_problem(state, handle).await? {
            return Ok(Err(problem));
        }
        handle.to_string()
    };
    let mut tx = db.begin().await?;
    let new = OpenMember {
        handle: &handle,
        pass_hash: crate::split::NO_PASSWORD,
        auth_salt: None,
        auth_v: 1,
        pgp_pubkey: "",
        pgp_fpr: None,
        files_quota: state.0.config.files.open_signup_quota,
    };
    let user = match crate::join::insert_open(&mut *tx, &new).await? {
        Ok(id) => id,
        Err(_) => return Ok(Err("Someone has that name. Choose another.")),
    };
    sqlx::query("UPDATE users SET unfinished = 1, invited_by = ? WHERE id = ?")
        .bind(link.user_id)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let on_it = put_on(state, media, db, link, user, &handle, None).await;
    if !matches!(on_it, Ok(Ok(()))) {
        // Nobody has been in it, so its name isn't retired either.
        sqlx::query("DELETE FROM users WHERE id = ? AND unfinished = 1")
            .bind(user)
            .execute(db)
            .await?;
    }
    Ok(on_it?.map(|()| user))
}

/// Let the TV or app that shows `code` in, as part of using an invitation. When it asked from
/// this same network that's the one in front of them; otherwise the page that says what asked
/// has them look first.
async fn tv(
    state: &AppState,
    media: &Media,
    sess: &Session,
    link: &Link,
    account: &str,
    code: &str,
    ip: &str,
) -> Result<Response, AppError> {
    let near = media
        .waiting(link.id, code)
        .is_some_and(|w| w.from == bucket_key(ip));
    // It may be a child's, which only that page asks.
    let db = state.db().await;
    if near
        && super::kids::whose_device(&db, media, sess, link)
            .await?
            .is_empty()
    {
        return let_in(state, media, sess, link, account, code, ip).await;
    }
    Ok(super::redirect(&format!(
        "/watch/code/{}/{code}",
        link.handle
    )))
}

/// Someone signed in uses an invitation.
async fn join_as(
    state: &AppState,
    media: &Media,
    sess: &Session,
    coop: &str,
    token: &str,
    code: Option<String>,
    ip: &str,
) -> Result<Response, AppError> {
    let db = state.db().await;
    let me = sess.user_id.0;
    let Some(inv) = invited(&db, token)
        .await?
        .filter(|i| i.row.once_hash.is_none() || i.row.user_id == Some(me))
    else {
        return Ok(used_up());
    };
    if let Some(r) = for_another(sess, &inv) {
        return Ok(r);
    }
    let link = &inv.link;
    if account_on(&db, link.id, me).await?.is_none() {
        if !take(&db, token, &new_token()).await? {
            return Ok(used_up());
        }
        let who = Who::Member(me, sess.handle.clone());
        if let Err(why) = begin(state, link, token, who).await? {
            return Ok(note(sess, "Not this time", why, StatusCode::BAD_GATEWAY));
        }
    }
    if let (Some(code), Some((link, account))) = (code, mine(&db, sess, &link.handle).await?) {
        return tv(state, media, sess, &link, &account, &code, ip).await;
    }
    let s = format!("You're on {}'s Jellyfin.", link.handle);
    front(state, sess, coop, Said::Good(&s)).await
}

// ── finishing an account ─────────────────────────────────────────────────────────────────

/// What `/watch` says at the end to an account nobody has finished.
pub(super) fn unfinished(sess: &Session, b: &mut String) {
    b.push_str(&format!(
        "<h2>Your n3xu5 account</h2><form method=\"post\" action=\"/watch/finish\">\
         <p>You have one, called <strong>{}</strong>, and it only opens this page. Choose a password and the rest of n3xu5 opens too: mail, files, a calendar, a forum. You can sign in anywhere then, and nobody can let themselves in with a new link.</p>\
         <button name=\"do\" value=\"finish\">choose a password</button> \
         <button name=\"do\" value=\"delete\">delete the account</button></form>",
        esc(&sess.handle)
    ));
}

async fn finish(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    on(&state)?;
    let idp = app.site.idp_domain().to_string();
    let Some(sess) = app.session.filter(|s| s.unfinished) else {
        return Ok(super::redirect("/watch"));
    };
    let f = try_r!(form(&sess, &headers, &body));
    let db = state.db().await;
    match f.get("do").map_or("", String::as_str) {
        "finish" => {
            let token = new_token();
            let mut tx = db.begin().await?;
            sqlx::query("DELETE FROM account_finishes WHERE user_id = ?")
                .bind(sess.user_id.0)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO account_finishes (token_hash, user_id, expires_at)
                 VALUES (?, ?, unixepoch() + ?)",
            )
            .bind(sha256_hex(&token))
            .bind(sess.user_id.0)
            .bind(FINISH_SECS)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(crate::rp::continue_page(
                "On to the page where passwords are set.",
                &format!("{}/join/finish?t={token}", state.origin(&idp)),
            ))
        }
        "delete" => Ok(html(
            &sess,
            &format!(
                "<h1>Delete {0}?</h1><form method=\"post\" action=\"/watch/finish\">\
                 <p>Your n3xu5 account goes, and so does your place in the Jellyfin you were invited to, with what you've watched. This can't be undone.</p>\
                 <button name=\"do\" value=\"delete-it\">yes, delete it</button></form><p><a href=\"/watch\">No, keep it</a></p>",
                esc(&sess.handle)
            ),
            StatusCode::OK,
        )),
        "delete-it" => Ok(
            match super::account::delete_account(&state, &db, &sess).await? {
                Ok(()) => plain(
                    "<h1>Account deleted</h1><p>It's gone, with what it could open. Thank you for stopping by.</p>",
                    StatusCode::OK,
                ),
                Err(why) => note(&sess, "Not deleted", why, StatusCode::CONFLICT),
            },
        ),
        _ => Err(AppError::new(StatusCode::BAD_REQUEST, "unknown action")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The check and the session are one statement: a finished account gets none, even from a
    /// request that read it a moment before.
    #[tokio::test]
    async fn only_an_unfinished_account_is_signed_in() {
        let db = n3xu5_db::open_memory().await.unwrap();
        for (id, unfinished, disabled, want) in
            [(1, 1, 0, true), (2, 0, 0, false), (3, 1, 1, false)]
        {
            sqlx::query("INSERT INTO users (id, handle, pass_hash, role, unfinished, disabled) VALUES (?1, 'u' || ?1, '!', 'user', ?2, ?3)")
                .bind(id).bind(unfinished).bind(disabled)
                .execute(&db)
                .await
                .unwrap();
            assert_eq!(sign_in(&db, id, 60).await.unwrap().is_some(), want, "{id}");
        }
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn a_name_becomes_a_handle_to_offer() {
        for (name, want) in [
            ("Sam", "sam"),
            ("  Sam O'Neil ", "sam-oneil"),
            ("Zoë", "zo"),
            ("Ø", "friend"),
            ("", "friend"),
            ("Mum & Dad", "mum-dad"),
            ("---", "friend"),
            ("<script>", "script"),
        ] {
            assert_eq!(handle_from(name), want, "{name}");
        }
        assert!(handle_from(&"long name ".repeat(9)).len() <= 24);
    }
}
