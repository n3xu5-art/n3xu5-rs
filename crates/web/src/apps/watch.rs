//! `/watch`: members' own Jellyfin servers, reached at `media.<handle>.<co-op>` with n3xu5
//! accounts (`docs/design/MEDIA-LINKS.md`). Opening one, letting an app or a TV in by its code,
//! and, for a server's owner, connecting it and saying who may use it.
//!
//! Every page takes the co-op session (`App`) and works without JavaScript; every `POST` passes
//! `origin_ok` and is a form. A member not on a link gets the same answer as for one that doesn't
//! exist. The Jellyfin API key is made by a code its owner types into their own Jellyfin, is
//! sealed at once, and is never shown.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use n3xu5_core::{Domain, Role};
use sqlx::SqlitePool;

use super::{App, Watcher, esc};
use crate::ClientIp;
use crate::error::AppError;
use crate::idp::{new_token, origin_ok};
use crate::media::jellyfin::{self, Account, JfError};
use crate::media::{
    Link, Media, account_on, held, host_of, key_aad, perf, shut_out, tunnel, upstream_of,
};
use crate::ratelimit::{Bucket, bucket_key};
use crate::session::{Session, sha256_hex};
use crate::state::AppState;
use crate::util::{form_pairs, is_form};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/watch", get(main).post(typed_code))
        .route("/watch/in/{handle}/{code}", get(sign_in))
        .route("/watch/code/{handle}/{code}", get(code_get).post(code_post))
        .route("/watch/link", get(tunnel::call_in))
        .route("/watch/server", post(server))
        .route("/watch/people", post(people))
        .route("/watch/operator", post(operator))
}

// ── shared ───────────────────────────────────────────────────────────────────────────────

pub(super) fn html(sess: &Session, body: &str, status: StatusCode) -> Response {
    // The menu leads to pages an unfinished account can't open.
    let menu = (!sess.unfinished).then_some(sess);
    super::doc("watch", body, status, menu, "")
}

pub(super) fn note(sess: &Session, title: &str, words: &str, status: StatusCode) -> Response {
    html(
        sess,
        &format!(
            "<h1>{}</h1><p>{}</p><p><a href=\"/watch\">Back to watch</a></p>",
            esc(title),
            esc(words)
        ),
        status,
    )
}

pub(super) fn on(state: &AppState) -> Result<&Media, AppError> {
    state.0.media.as_ref().ok_or_else(AppError::not_found)
}

pub(super) fn signed_in(app: App, path: &str) -> Result<(Session, String), Box<Response>> {
    let coop = app.site.domain().to_string();
    match app.session {
        Some(s) => Ok((s, coop)),
        None => {
            let q = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("return", path)
                .finish();
            Err(Box::new(super::redirect(&format!("/watch/login?{q}"))))
        }
    }
}

pub(super) fn form(
    sess: &Session,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<BTreeMap<String, String>, Box<Response>> {
    if !origin_ok(headers) || !is_form(headers) {
        return Err(Box::new(note(
            sess,
            "Not sent",
            "That form didn't come from this site.",
            StatusCode::FORBIDDEN,
        )));
    }
    Ok(form_pairs(body).into_iter().collect())
}

/// What went wrong with someone's Jellyfin, in words.
pub(super) fn trouble(e: &JfError) -> &'static str {
    match e {
        JfError::Unreachable => {
            "That Jellyfin isn't answering. The computer it runs on may be off or offline."
        }
        JfError::Refused(401 | 403) => {
            "That Jellyfin no longer accepts n3xu5's key. Its owner can connect it again."
        }
        JfError::Refused(_) | JfError::Odd => "That Jellyfin refused, and didn't say why.",
    }
}

/// `1.4 TB`: bytes as people meet them on a hosting bill.
fn traffic(bytes: i64) -> String {
    let b = bytes as f64;
    if b >= 1e12 {
        format!("{:.1} TB", b / 1e12)
    } else if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else {
        format!("{:.0} MB", (b / 1e6).ceil())
    }
}

async fn sent_this_month(db: &SqlitePool, link: i64) -> Result<i64, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT bytes FROM media_usage WHERE link_id = ? AND month = strftime('%Y-%m', 'now')",
    )
    .bind(link)
    .fetch_optional(db)
    .await?
    .unwrap_or(0))
}

/// The link `handle` names, if it is open and this member is on it, and their account there.
pub(super) async fn mine(
    db: &SqlitePool,
    sess: &Session,
    handle: &str,
) -> Result<Option<(Link, String)>, AppError> {
    let Some(link) = Link::by_handle(db, handle).await? else {
        return Ok(None);
    };
    if !link.open() || held(db, link.user_id).await? {
        return Ok(None);
    }
    // As the account is now: a guest's session (`Stage::Watch`) ends when they finish it, however
    // long ago this request began.
    let account: Option<String> = sqlx::query_scalar(
        "SELECT p.jf_user FROM media_people p JOIN users u ON u.id = p.user_id
          WHERE p.link_id = ? AND u.id = ? AND u.disabled = 0 AND u.unfinished = ?",
    )
    .bind(link.id)
    .bind(sess.user_id.0)
    .bind(sess.unfinished)
    .fetch_optional(db)
    .await?;
    Ok(account.map(|a| (link, a)))
}

fn not_on(sess: &Session) -> Response {
    note(
        sess,
        "Not on that one",
        "There's no such Jellyfin for you to open. If someone shares theirs with you, ask them to add your handle.",
        StatusCode::NOT_FOUND,
    )
}

/// `123456` → `123 456`.
fn spaced(code: &str) -> String {
    let (a, b) = code.split_at(3);
    format!("{a} {b}")
}

// ── /watch ───────────────────────────────────────────────────────────────────────────────

async fn main(Watcher(app): Watcher, State(state): State<AppState>) -> Result<Response, AppError> {
    on(&state)?;
    let (sess, coop) = match signed_in(app, "/watch") {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    front(&state, &sess, &coop, Said::Nothing).await
}

/// What the last form did, said at the top of the page.
pub(super) enum Said<'a> {
    Nothing,
    Good(&'a str),
    Bad(&'a str),
    /// Already HTML: an invitation's address, shown once.
    Html(String),
}

pub(super) async fn front(
    state: &AppState,
    sess: &Session,
    coop: &str,
    said: Said<'_>,
) -> Result<Response, AppError> {
    let media = on(state)?;
    let db = state.db().await;
    media.flush(&db, true).await?;
    let mut b = String::from("<h1>Watch</h1>");
    let status = match &said {
        Said::Bad(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::OK,
    };
    match said {
        Said::Nothing => {}
        Said::Good(s) => b.push_str(&format!("<p class=\"ok\" role=\"status\">{}</p>", esc(s))),
        Said::Bad(s) => b.push_str(&format!("<p class=\"err\" role=\"alert\">{}</p>", esc(s))),
        Said::Html(s) => b.push_str(&s),
    }

    let open: Vec<(String, String)> = sqlx::query_as(
        "SELECT u.handle, l.server_name FROM media_people p
           JOIN media_links l ON l.id = p.link_id AND l.paused = 0 AND l.stopped = 0
                              AND l.api_key_sealed IS NOT NULL
           JOIN users u ON u.id = l.user_id AND u.disabled = 0
          WHERE p.user_id = ?1 ORDER BY l.user_id != ?1, u.handle",
    )
    .bind(sess.user_id.0)
    .fetch_all(&db)
    .await?;
    if open.is_empty() {
        b.push_str(if sess.unfinished {
            "<p>There's nothing here for you to watch right now. Ask whoever invited you.</p>"
        } else {
            "<p>Members can put their own Jellyfin at a n3xu5 address and share it. When someone adds you to theirs, it shows up here.</p>"
        });
    } else {
        let mut options = String::new();
        for (handle, name) in &open {
            let host = host_of(handle, coop);
            let whose = if *handle == sess.handle {
                "Your Jellyfin".to_string()
            } else {
                format!("{handle}'s Jellyfin")
            };
            b.push_str(&format!(
                "<div class=\"panel\"><h2>{}</h2><p><a class=\"cta\" href=\"{}/\">Open it here</a></p>\
                 <p class=\"hint\">In a Jellyfin app or on a TV, the server address is <code>{}</code></p></div>",
                esc(&whose),
                esc(&state.own_origin(&host)),
                esc(&host)
            ));
            options.push_str(&format!(
                "<option value=\"{0}\">{1}{2}</option>",
                esc(handle),
                esc(&whose),
                if name.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", esc(name))
                }
            ));
        }
        let which = if let [(only, _)] = open.as_slice() {
            format!(
                "<input type=\"hidden\" name=\"handle\" value=\"{}\">",
                esc(only)
            )
        } else {
            format!(
                "<label for=\"handle\">Which Jellyfin</label><select id=\"handle\" name=\"handle\">{options}</select>"
            )
        };
        b.push_str(&format!(
            "<h2>Let an app or a TV in</h2><form method=\"post\" action=\"/watch\">\
             <p>In the app, choose Quick Connect. It shows six digits.</p>{which}\
             <label for=\"code\">The six digits</label>\
             <input id=\"code\" name=\"code\" inputmode=\"numeric\" autocomplete=\"one-time-code\" maxlength=\"9\" required>\
             <input type=\"submit\" value=\"Next\"></form>"
        ));
    }
    let on: Vec<String> = open.into_iter().map(|(handle, _)| handle).collect();
    super::kids::section(&db, media, sess, &on, &mut b).await?;
    if sess.unfinished {
        super::invite::unfinished(sess, &mut b);
        return Ok(html(sess, &b, status));
    }
    yours(state, media, &db, sess, coop, &mut b).await?;
    if sess.role == Role::Admin {
        operator_view(&db, media, coop, &mut b).await?;
    }
    Ok(html(sess, &b, status))
}

/// The owner's half: connecting their Jellyfin, and who is on it.
async fn yours(
    state: &AppState,
    media: &Media,
    db: &SqlitePool,
    sess: &Session,
    coop: &str,
    b: &mut String,
) -> Result<(), AppError> {
    let Some(link) = Link::of_member(db, sess.user_id.0).await? else {
        if media.open_to_members {
            b.push_str(&format!(
                "<h2>Your own server</h2><form method=\"post\" action=\"/watch/server\"><p>Have a Jellyfin at home? Put it at <code>{}</code>, for you and the people you choose.</p>\
                 <button name=\"do\" value=\"start\">Set it up</button>\
                 <p class=\"hint\">Films stay on your computer, and pass through n3xu5 on the way to whoever watches. Share only what you may share.</p></form>",
                esc(&host_of(&sess.handle, coop))
            ));
        }
        return Ok(());
    };
    b.push_str("<h2>Your own server</h2>");
    if link.stopped {
        b.push_str("<p class=\"err\">The operator has turned this address off.</p>");
    }
    let host = host_of(&link.handle, coop);
    if link.calls_in() {
        program(media, &link, b);
        if link.api_key_sealed.is_none() && !media.computers.there(&link.upstream) {
            return Ok(());
        }
    }
    if link.api_key_sealed.is_none() || media.connecting(link.id).is_some() {
        if let Some((_, code)) = media.connecting(link.id) {
            b.push_str(&format!(
                "<form method=\"post\" action=\"/watch/server\"><p>In your own Jellyfin, signed in as an administrator, tap your picture at the top right and choose <b>Quick Connect</b>. Enter:</p>\
                 <h1>{}</h1><button name=\"do\" value=\"connected\">I've entered it</button> \
                 <button name=\"do\" value=\"connect\">Show a new code</button>\
                 <p class=\"hint\">On a page of settings that doesn't list it? Tap your picture again there: it's in the menu, just above Sign Out. Or, in a browser, open your Jellyfin's address with <code>/web/#/quickconnect</code> after it. If it asks which user, choose yourself.</p></form>",
                spaced(&code)
            ));
        } else {
            b.push_str("<form method=\"post\" action=\"/watch/server\"><p>n3xu5 can reach your Jellyfin's computer. Connect the two so your people can sign in with their n3xu5 accounts.</p>\
                 <button name=\"do\" value=\"connect\">Connect it</button>\
                 <p class=\"hint\">n3xu5 gets a key that manages your Jellyfin. It uses it to make accounts for the people you add and to sign them in. It's stored sealed, and you can take it back here or in Jellyfin's dashboard.</p></form>");
        }
        return Ok(());
    }
    b.push_str(&format!(
        "<p>{} is at <code>{}</code>{}. It has sent {} through n3xu5 this month.</p>",
        if link.server_name.is_empty() {
            "It".to_string()
        } else {
            format!("<b>{}</b>", esc(&link.server_name))
        },
        esc(&host),
        if link.paused {
            ", turned off by you"
        } else {
            ""
        },
        traffic(sent_this_month(db, link.id).await?)
    ));
    b.push_str(&perf::table(db, link.id).await?);
    let on: Vec<(i64, String, i64, i64, String)> = sqlx::query_as(
        "SELECT u.id, u.handle, p.made_here, u.unfinished = 1 AND u.invited_by IS ?2,
                COALESCE((SELECT ', with ' || group_concat(name, ', ') FROM media_kids k
                           WHERE k.link_id = p.link_id AND k.user_id = p.user_id), '')
           FROM media_people p JOIN users u ON u.id = p.user_id
          WHERE p.link_id = ?1 ORDER BY u.id != ?2, u.handle",
    )
    .bind(link.id)
    .bind(link.user_id)
    .fetch_all(db)
    .await?;
    b.push_str("<h2>Who can watch</h2><table>");
    for (id, handle, made_here, guest, with) in &on {
        let act = if *id == link.user_id {
            "you".to_string()
        } else {
            format!(
                "<form class=\"bare\" method=\"post\" action=\"/watch/people\"><input type=\"hidden\" name=\"user\" value=\"{id}\">\
                 <button name=\"do\" value=\"remove\" aria-label=\"Remove {0}\">Remove</button>{1}{2}</form>",
                esc(handle),
                if *guest == 1 {
                    format!(
                        " <button name=\"do\" value=\"again\" aria-label=\"Send {} a new link\">Send a new link</button>",
                        esc(handle)
                    )
                } else {
                    String::new()
                },
                if *made_here == 1 {
                    " <span class=\"hint\">their watch history goes too</span>"
                } else {
                    ""
                }
            )
        };
        b.push_str(&format!(
            "<tr><td>{}{}</td><td>{act}</td></tr>",
            esc(handle),
            esc(with)
        ));
    }
    b.push_str("</table>");
    let mut existing = String::new();
    if let Some(key) = link.api_key(state) {
        match media.accounts(&link.upstream, &key).await {
            Ok(all) => {
                let taken = taken(db, link.id).await?;
                for a in all.iter().filter(|a| !taken.contains(&a.id)) {
                    existing.push_str(&format!(
                        "<option value=\"{}\">{}{}</option>",
                        esc(&a.id),
                        esc(&a.name),
                        if a.admin { " (administrator)" } else { "" }
                    ));
                }
            }
            Err(e) => b.push_str(&format!("<p class=\"err\">{}</p>", trouble(&e))),
        }
    } else {
        b.push_str("<p class=\"err\">n3xu5's key to your Jellyfin doesn't open any more. Connect it again below.</p>");
    }
    b.push_str(&format!(
        "<form method=\"post\" action=\"/watch/people\"><label for=\"who\">Add a member by handle</label>\
         <input id=\"who\" name=\"handle\" autocapitalize=\"none\" spellcheck=\"false\" maxlength=\"32\" required>{}\
         <p><button name=\"do\" value=\"add\">Add</button></p></form>\
         <form method=\"post\" action=\"/watch/people\"><p>Someone with no n3xu5 account yet? Send them a link. It works once, for {} days.</p>\
         <label for=\"note\">Their first name (they'll see it)</label><input id=\"note\" name=\"note\" maxlength=\"40\">\
         <p><button name=\"do\" value=\"invite\">Make a link</button></p></form>",
        if existing.is_empty() {
            String::new()
        } else {
            format!("<label for=\"as\">Their Jellyfin account</label><select id=\"as\" name=\"as\"><option value=\"\">Make a new one</option>{existing}</select>")
        },
        state.0.config.limits.media.invite_days
    ));
    // One in use, with no account to it yet, is listed; a used one is only kept for a few minutes
    // (`invite`).
    let invites: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT i.token_hash, COALESCE(u.handle || ', a new link', i.note), i.expires_at
           FROM media_invites i LEFT JOIN users u ON u.id = i.user_id
          WHERE i.link_id = ? AND i.expires_at > unixepoch()
            AND (i.once_hash IS NULL OR i.user_id IS NULL)
          ORDER BY i.expires_at",
    )
    .bind(link.id)
    .fetch_all(db)
    .await?;
    if !invites.is_empty() {
        b.push_str("<h2>Links not used yet</h2><table>");
        for (hash, words, until) in invites {
            b.push_str(&format!(
                "<tr><td>{}</td><td>until {} UTC</td><td><form class=\"bare\" method=\"post\" action=\"/watch/people\"><input type=\"hidden\" name=\"invite\" value=\"{}\"><button name=\"do\" value=\"uninvite\">Cancel</button></form></td></tr>",
                if words.is_empty() { "a link".into() } else { esc(&words) },
                super::mail::minute(until),
                esc(&hash)
            ));
        }
        b.push_str("</table>");
    }
    b.push_str(&format!(
        "<h2>Settings</h2><form method=\"post\" action=\"/watch/server\">\
         <button name=\"do\" value=\"{0}\">{1}</button> \
         <button name=\"do\" value=\"{2}\">{3}</button> \
         <button name=\"do\" value=\"connect\">Connect it again</button> \
         <button name=\"do\" value=\"disconnect\">Take n3xu5's key back</button>\
         <p class=\"hint\">{4}</p></form>",
        if link.paused { "resume" } else { "pause" },
        if link.paused {
            "Turn the address on"
        } else {
            "Turn the address off"
        },
        if link.local_accounts {
            "members-only"
        } else {
            "passwords"
        },
        if link.local_accounts {
            "Only let the people above in"
        } else {
            "Also allow Jellyfin passwords"
        },
        if link.local_accounts {
            "Anyone with an account on your Jellyfin can sign in here with its password. Use strong ones: the whole internet can try."
        } else {
            "Only the people above get in, with their n3xu5 accounts. Jellyfin's own passwords don't work at this address."
        }
    ));
    Ok(())
}

/// The program that joins the owner's computer to n3xu5: whether it's there, and its key.
fn program(media: &Media, link: &Link, b: &mut String) {
    let there = media.computers.there(&link.upstream);
    b.push_str(&format!(
        "<form method=\"post\" action=\"/watch/server\"><p>{}</p><button name=\"do\" value=\"key\">{}</button></form>",
        if there {
            "Your computer is connected to n3xu5.".to_string()
        } else {
            format!(
                "Your computer isn't connected to n3xu5. It needs <a href=\"{}\">n3xu5-link</a>, a small program, running beside Jellyfin with a key from here. It opens no port, and n3xu5 can reach nothing on your computer but Jellyfin.",
                esc(&media.program)
            )
        },
        if link.upstream == tunnel::upstream(link.id, None) {
            "Make its key"
        } else {
            "Make a new key"
        }
    ));
}

// ── codes ────────────────────────────────────────────────────────────────────────────────

/// The form on `/watch`: on to the page that asks before it approves.
async fn typed_code(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    on(&state)?;
    let (sess, coop) = match signed_in(app, "/watch") {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = try_r!(form(&sess, &headers, &body));
    let db = state.db().await;
    let handle = f.get("handle").map_or("", String::as_str);
    let Some((link, _)) = mine(&db, &sess, handle).await? else {
        return Ok(not_on(&sess));
    };
    match f.get("code").and_then(|c| jellyfin::code(c)) {
        Some(code) => Ok(super::redirect(&format!(
            "/watch/code/{}/{code}",
            link.handle
        ))),
        None => {
            front(
                &state,
                &sess,
                &coop,
                Said::Bad("A code is six digits, like 123 456."),
            )
            .await
        }
    }
}

const NOT_A_NAME: &str =
    "That handle can't be part of a web address, so this can't work until it's changed.";

fn too_fast(sess: &Session) -> Response {
    note(
        sess,
        "Too many tries",
        "Wait a minute, then ask the app for a new code.",
        StatusCode::TOO_MANY_REQUESTS,
    )
}

/// Where a browser signing in on the link's host comes to say who it is. It changes nothing: it
/// goes back with a grant only the tab that asked can use (`media::signin`).
async fn sign_in(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    Path((handle, code)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let media = on(&state)?;
    let (sess, coop) = match signed_in(app, &format!("/watch/in/{handle}/{code}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let (Some((link, _)), Some(code)) = (mine(&db, &sess, &handle).await?, jellyfin::code(&code))
    else {
        return Ok(not_on(&sess));
    };
    if !state.limiters().await.allow(Bucket::MediaSignIn, &ip) {
        return Ok(too_fast(&sess));
    }
    let grant = media.grant(link.id, sess.user_id.0, &code);
    Ok(super::redirect(&format!(
        "{}/n3xu5/finish#{grant}",
        state.own_origin(&host_of(&link.handle, &coop))
    )))
}

async fn code_get(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    Path((handle, code)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let media = on(&state)?;
    let (sess, _) = match signed_in(app, &format!("/watch/code/{handle}/{code}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let (Some((link, _)), Some(code)) = (mine(&db, &sess, &handle).await?, jellyfin::code(&code))
    else {
        return Ok(not_on(&sess));
    };
    let what = match media.waiting(link.id, &code) {
        Some(w) => {
            let name = match (w.app.is_empty(), w.device.is_empty()) {
                (false, false) => format!("{} on {}", w.app, w.device),
                (false, true) => w.app.clone(),
                _ => "An app".into(),
            };
            let minutes = w.at.elapsed().as_secs() / 60;
            let place = if w.from == bucket_key(&ip) {
                "from the same network as you"
            } else {
                "from a different network than yours"
            };
            format!(
                "<p><b>{}</b> asked for this {}, {place}.</p>",
                esc(&name),
                match minutes {
                    0 => "just now".to_string(),
                    1 => "a minute ago".to_string(),
                    n => format!("{n} minutes ago"),
                }
            )
        }
        None => {
            "<p>n3xu5 didn't see which device asked for this code. That's normal for one on the server's own home network.</p>".into()
        }
    };
    let kids = super::kids::whose_device(&db, media, &sess, &link).await?;
    let whose = if kids.is_empty() {
        format!(" It will be signed in as you, {}.</p>", esc(&sess.handle))
    } else {
        let kids: String = kids
            .iter()
            .map(|k| format!("<option value=\"{}\">{}</option>", k.id, esc(&k.name)))
            .collect();
        format!(
            "</p><label for=\"as\">Who is it for?</label><select id=\"as\" name=\"as\" required><option value=\"\">Choose</option>{kids}<option value=\"me\">Me, {}</option></select>",
            esc(&sess.handle)
        )
    };
    Ok(html(
        &sess,
        &format!(
            "<h1>Let this device in?</h1><form method=\"post\"><p>The code is <strong>{}</strong>, for {}'s Jellyfin.</p>{what}\
             <p>Say yes only if you started this yourself and your device shows the same code.{whose}\
             <input type=\"submit\" value=\"Yes, let it in\"></form><p><a href=\"/watch\">No, go back</a></p>",
            spaced(&code),
            esc(&link.handle)
        ),
        StatusCode::OK,
    ))
}

async fn code_post(
    Watcher(app): Watcher,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    Path((handle, code)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let media = on(&state)?;
    let (sess, _) = match signed_in(app, &format!("/watch/code/{handle}/{code}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = try_r!(form(&sess, &headers, &body));
    let db = state.db().await;
    let (Some((link, account)), Some(code)) =
        (mine(&db, &sess, &handle).await?, jellyfin::code(&code))
    else {
        return Ok(not_on(&sess));
    };
    let kids = super::kids::whose_device(&db, media, &sess, &link).await?;
    let account = try_r!(super::kids::signing_in(&sess, &kids, account, &f));
    let_in(&state, media, &sess, &link, &account, &code, &ip).await
}

/// Approve a code for `sess`, whose account on `link` is `account`.
pub(super) async fn let_in(
    state: &AppState,
    media: &Media,
    sess: &Session,
    link: &Link,
    account: &str,
    code: &str,
    ip: &str,
) -> Result<Response, AppError> {
    if !state.limiters().await.allow(Bucket::MediaSignIn, ip) {
        return Ok(too_fast(sess));
    }
    let Some(key) = link.api_key(state) else {
        return Err(AppError::Internal("media: the API key doesn't open".into()));
    };
    Ok(
        match media.approve(&link.upstream, &key, code, account).await {
            Ok(()) => {
                media.done_waiting(link.id, code);
                note(
                    sess,
                    "It's in",
                    "Your device signs itself in within a few seconds.",
                    StatusCode::OK,
                )
            }
            Err(JfError::Refused(404)) => note(
                sess,
                "That code didn't work",
                "It may have run out, or a digit is wrong. Ask the app for a new one.",
                StatusCode::NOT_FOUND,
            ),
            Err(e) => note(sess, "Not this time", trouble(&e), StatusCode::BAD_GATEWAY),
        },
    )
}

// ── people ───────────────────────────────────────────────────────────────────────────────

/// The Jellyfin accounts that are someone's on this link, a child's too.
async fn taken(db: &SqlitePool, link: i64) -> Result<Vec<String>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT jf_user FROM media_people WHERE link_id = ?1
         UNION ALL SELECT jf_user FROM media_kids WHERE link_id = ?1",
    )
    .bind(link)
    .fetch_all(db)
    .await?)
}

/// What to say when a link has as many people as the operator allows, children counted.
pub(super) async fn full(
    state: &AppState,
    db: &SqlitePool,
    link: i64,
) -> Result<Option<&'static str>, AppError> {
    let cap = state.0.config.limits.media.people_per_link;
    let full = cap > 0 && taken(db, link).await?.len().cast_signed() as i64 >= cap;
    Ok(full.then_some("That Jellyfin has as many people as n3xu5's operator allows."))
}

/// A name nobody has in a Jellyfin. Never one that is there: that account is someone else's until
/// the owner says otherwise.
pub(super) fn free_name(all: &[Account], name: &str, more: &str) -> String {
    std::iter::once(name.to_string())
        .chain(std::iter::once(format!("{name}.{more}")))
        .chain((2..100).map(|n| format!("{name}.{more}.{n}")))
        .find(|n| !all.iter().any(|a| a.name.eq_ignore_ascii_case(n)))
        .unwrap_or_else(|| name.to_string())
}

/// Put a member on a link, with `existing` as their Jellyfin account or a new one made for them.
/// `Err` is what to tell whoever asked.
pub(super) async fn put_on(
    state: &AppState,
    media: &Media,
    db: &SqlitePool,
    link: &Link,
    user: i64,
    handle: &str,
    existing: Option<&str>,
) -> Result<Result<(), &'static str>, AppError> {
    if account_on(db, link.id, user).await?.is_some() {
        return Ok(Ok(()));
    }
    // Whoever invited an unfinished account can still sign in to it, so it goes nowhere but
    // their own Jellyfin.
    let theirs: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM users WHERE id = ? AND (unfinished = 0 OR invited_by IS ?)",
    )
    .bind(user)
    .bind(link.user_id)
    .fetch_optional(db)
    .await?;
    if theirs.is_none() {
        return Ok(Err(
            "That account came with an invitation to someone else's Jellyfin and isn't finished yet. Until it is, it only opens that one.",
        ));
    }
    if let Some(s) = full(state, db, link.id).await? {
        return Ok(Err(s));
    }
    let Some(key) = link.api_key(state) else {
        return Ok(Err(trouble(&JfError::Refused(401))));
    };
    let all = match media.accounts(&link.upstream, &key).await {
        Ok(a) => a,
        Err(e) => return Ok(Err(trouble(&e))),
    };
    let (account, made_here) = match existing {
        Some(id) if taken(db, link.id).await?.iter().any(|t| t == id) => {
            return Ok(Err(
                "That Jellyfin account already belongs to someone here.",
            ));
        }
        Some(id) => match all.into_iter().find(|a| a.id == id) {
            Some(a) => (a, false),
            None => return Ok(Err("That Jellyfin account isn't there any more.")),
        },
        None => {
            let name = free_name(&all, handle, "n3xu5");
            match media.new_account(&link.upstream, &key, &name).await {
                Ok(a) => (a, true),
                Err(e) => return Ok(Err(trouble(&e))),
            }
        }
    };
    let added = sqlx::query(
        "INSERT INTO media_people (link_id, user_id, jf_user, made_here) VALUES (?, ?, ?, ?)
         ON CONFLICT DO NOTHING",
    )
    .bind(link.id)
    .bind(user)
    .bind(&account.id)
    .bind(made_here)
    .execute(db)
    .await?
    .rows_affected();
    if added == 0 {
        // Added twice at once, or that account is someone else's here. Leave no spare behind.
        if made_here {
            let _ = media
                .delete_account(&link.upstream, &key, &account.id)
                .await;
        }
        if account_on(db, link.id, user).await?.is_none() {
            return Ok(Err(
                "That Jellyfin account already belongs to someone here.",
            ));
        }
    }
    Ok(Ok(()))
}

fn shown_once(url: &str) -> String {
    format!(
        "<div class=\"panel\" role=\"status\"><p>Send them this. It's shown only now, and works once, for whoever opens it first:</p><p><code>{}</code></p></div>",
        esc(url)
    )
}

async fn people(
    app: App,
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
    let db = state.db().await;
    let Some(link) = Link::of_member(&db, sess.user_id.0)
        .await?
        .filter(|l| l.api_key_sealed.is_some())
    else {
        return Ok(not_on(&sess));
    };
    let field = |k: &str| f.get(k).map_or("", |s| s.trim());
    let host = host_of(&link.handle, &coop);
    match field("do") {
        "add" => {
            let who: Option<(i64, String)> = sqlx::query_as(
                "SELECT id, handle FROM users WHERE handle = ? COLLATE NOCASE AND disabled = 0",
            )
            .bind(field("handle"))
            .fetch_optional(&db)
            .await?;
            let Some((user, handle)) = who else {
                return front(
                    &state,
                    &sess,
                    &coop,
                    Said::Bad("No member has that handle. Make them a link instead?"),
                )
                .await;
            };
            let existing = jellyfin::id(field("as"));
            if existing.is_none() && !field("as").is_empty() {
                return front(
                    &state,
                    &sess,
                    &coop,
                    Said::Bad("Pick an account from the list."),
                )
                .await;
            }
            match put_on(
                &state,
                media,
                &db,
                &link,
                user,
                &handle,
                existing.as_deref(),
            )
            .await?
            {
                Ok(()) => {
                    let s = format!("{handle} can watch now, at {host}.");
                    front(&state, &sess, &coop, Said::Good(&s)).await
                }
                Err(s) => front(&state, &sess, &coop, Said::Bad(s)).await,
            }
        }
        "remove" => {
            let Some(user) = field("user")
                .parse::<i64>()
                .ok()
                .filter(|u| *u != link.user_id)
            else {
                return front(&state, &sess, &coop, Said::Bad("Pick someone to remove.")).await;
            };
            // Their children's profiles are read and gone in the same step, so one made meanwhile
            // isn't left in the Jellyfin.
            let mut tx = db.begin().await?;
            let kids: Vec<String> = sqlx::query_scalar(
                "DELETE FROM media_kids WHERE link_id = ? AND user_id = ? RETURNING jf_user",
            )
            .bind(link.id)
            .bind(user)
            .fetch_all(&mut *tx)
            .await?;
            let has_kids = !kids.is_empty();
            let gone: Option<(String, i64)> = sqlx::query_as(
                "DELETE FROM media_people WHERE link_id = ? AND user_id = ? RETURNING jf_user, made_here",
            )
            .bind(link.id)
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM media_invites WHERE link_id = ? AND user_id = ?")
                .bind(link.id)
                .bind(user)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            // Their account in the Jellyfin: gone, was there before n3xu5, or couldn't be deleted.
            let mut kept = false;
            let mut left = false;
            if let Some((account, made_here)) = gone {
                media.cut(link.id, Some(&account));
                kept = made_here == 0;
                let theirs = (!kept).then_some(account);
                left = !shut_out(&state, &link, theirs.into_iter().chain(kids).collect()).await;
            }
            let s = match (left, kept, link.local_accounts) {
                (false, false, _) | (_, true, false) => {
                    "Removed: they can't use this address any more."
                }
                (_, true, true) => {
                    "Removed from the list, but not shut out: Jellyfin's own accounts can sign in here, and theirs is one. Delete or disable it in Jellyfin's dashboard."
                }
                (true, false, false) => {
                    "Removed: they can't use this address any more. Your Jellyfin wasn't answering, so their account is still in it; delete it in Jellyfin's dashboard."
                }
                (true, false, true) => {
                    "Removed from the list, but not shut out yet: your Jellyfin wasn't answering, so their account is still in it, and Jellyfin's own accounts can sign in here. Delete it in Jellyfin's dashboard."
                }
            };
            let s = if left && has_kids {
                format!(
                    "{s} Their children's accounts may still be in it too: delete those in Jellyfin's dashboard."
                )
            } else {
                s.to_string()
            };
            front(&state, &sess, &coop, Said::Good(&s)).await
        }
        "invite" => {
            let name: String = field("note")
                .chars()
                .filter(|c| !c.is_control())
                .take(40)
                .collect();
            let url = super::invite::make(&state, &db, &coop, link.id, name.trim(), None).await?;
            front(&state, &sess, &coop, Said::Html(shown_once(&url))).await
        }
        "again" => {
            // Only while the account is theirs to let in: made by their invitation, not finished.
            let who: Option<(i64, String)> = sqlx::query_as(
                "SELECT u.id, u.handle FROM users u JOIN media_people p ON p.user_id = u.id
                  WHERE p.link_id = ? AND u.id = ? AND u.unfinished = 1 AND u.invited_by = ?",
            )
            .bind(link.id)
            .bind(field("user").parse::<i64>().unwrap_or(0))
            .bind(link.user_id)
            .fetch_optional(&db)
            .await?;
            let Some((user, handle)) = who else {
                return front(
                    &state,
                    &sess,
                    &coop,
                    Said::Bad("They've finished their account, so only they can sign in to it."),
                )
                .await;
            };
            let url = super::invite::make(&state, &db, &coop, link.id, &handle, Some(user)).await?;
            front(&state, &sess, &coop, Said::Html(shown_once(&url))).await
        }
        "uninvite" => {
            let gone = sqlx::query(
                "DELETE FROM media_invites
                  WHERE token_hash = ? AND link_id = ? AND once_hash IS NULL",
            )
            .bind(field("invite"))
            .bind(link.id)
            .execute(&db)
            .await?
            .rows_affected();
            let said = if gone == 1 {
                Said::Good("That link is dead now.")
            } else {
                Said::Bad("Someone is using that link now, or just did. Look again in a minute.")
            };
            front(&state, &sess, &coop, said).await
        }
        _ => Err(AppError::new(StatusCode::BAD_REQUEST, "unknown action")),
    }
}

// ── the owner's server ───────────────────────────────────────────────────────────────────

/// Jellyfin 10.10 and later can approve a code for a named account.
fn new_enough(version: &str) -> bool {
    let mut n = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
    major > 10 || (major == 10 && minor >= 10)
}

async fn server(
    app: App,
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
    let db = state.db().await;
    if f.get("do").is_some_and(|d| d == "start") && media.open_to_members {
        if Domain::parse(&host_of(&sess.handle, &coop)).is_err() {
            return front(&state, &sess, &coop, Said::Bad(NOT_A_NAME)).await;
        }
        give_link(&db, media, sess.user_id.0, None).await?;
        return front(&state, &sess, &coop, Said::Nothing).await;
    }
    let Some(link) = Link::of_member(&db, sess.user_id.0).await? else {
        return Ok(not_on(&sess));
    };
    let set = |column: &'static str, v: i64| {
        let sql = match column {
            "paused" => "UPDATE media_links SET paused = ? WHERE id = ?",
            _ => "UPDATE media_links SET local_accounts = ? WHERE id = ?",
        };
        sqlx::query(sql).bind(v).bind(link.id)
    };
    let said = match f.get("do").map_or("", String::as_str) {
        "connect" => match start_connecting(media, &link).await {
            Ok(()) => Said::Nothing,
            Err(s) => Said::Bad(s),
        },
        "connected" => match connect(&state, media, &db, &link).await? {
            Ok(()) => Said::Good("Connected. Your Jellyfin has its n3xu5 address now."),
            Err(s) => Said::Bad(s),
        },
        "key" if link.calls_in() => {
            // As hex, so it reads as one word wherever it is pasted.
            let key = sha256_hex(&new_token());
            let hash = sha256_hex(&key);
            sqlx::query("UPDATE media_links SET link_key = ?, upstream = ? WHERE id = ?")
                .bind(&hash)
                .bind(tunnel::upstream(link.id, Some(&hash)))
                .bind(link.id)
                .execute(&db)
                .await?;
            media.computers.send_away(&link.upstream);
            media.stop_connecting(link.id);
            media.cut(link.id, None);
            Said::Html(format!(
                "<div class=\"panel\" role=\"status\"><p>This is the key for <a href=\"{}\">n3xu5-link</a>. It's shown only now, and any older one has stopped working:</p>\
                 <p><code>{}/{key}</code></p><p class=\"hint\">Whoever has it can stand in for your Jellyfin, so keep it like a password. If it ever gets out: make a new one, press Connect it again below, and sign out the devices listed in Jellyfin's dashboard. When the program runs, open this page again.</p></div>",
                esc(&media.program),
                esc(&state.origin(&coop).replace("https://", ""))
            ))
        }
        "pause" => {
            set("paused", 1).execute(&db).await?;
            media.cut(link.id, None);
            Said::Good("The address is off. Your Jellyfin still works at home.")
        }
        "resume" => {
            set("paused", 0).execute(&db).await?;
            Said::Good("The address is on.")
        }
        "passwords" => {
            set("local_accounts", 1).execute(&db).await?;
            Said::Good("Jellyfin's own accounts can sign in here with their passwords.")
        }
        "members-only" => {
            set("local_accounts", 0).execute(&db).await?;
            media.cut(link.id, None);
            Said::Good("Only the people on your list get in.")
        }
        "disconnect" => {
            if let Some(key) = link.api_key(&state) {
                // If it doesn't answer, the key is still forgotten here.
                let _ = media.drop_key(&link.upstream, &key).await;
            }
            sqlx::query("UPDATE media_links SET api_key_sealed = NULL WHERE id = ?")
                .bind(link.id)
                .execute(&db)
                .await?;
            media.cut(link.id, None);
            media.stop_connecting(link.id);
            Said::Good(
                "n3xu5 has no key to your Jellyfin any more, and the address is off. Accounts it made are still in your Jellyfin.",
            )
        }
        _ => return Err(AppError::new(StatusCode::BAD_REQUEST, "unknown action")),
    };
    front(&state, &sess, &coop, said).await
}

/// Give a member a link, or move the one they have: at `upstream`, or for their computer to call
/// in.
async fn give_link(
    db: &SqlitePool,
    media: &Media,
    user: i64,
    upstream: Option<String>,
) -> Result<(), AppError> {
    let mut tx = db.begin().await?;
    let old: Option<(i64, String)> =
        sqlx::query_as("SELECT id, upstream FROM media_links WHERE user_id = ?")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
    if upstream.is_none() && old.as_ref().is_some_and(|(_, u)| tunnel::calls_in(u)) {
        return Ok(());
    }
    // A key goes only to the machine it came from: at a new address, whose machine that is hasn't
    // been shown yet, so its owner connects it again.
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO media_links (user_id, upstream) VALUES (?, ?)
         ON CONFLICT (user_id) DO UPDATE SET upstream = excluded.upstream, link_key = NULL,
           api_key_sealed = CASE WHEN upstream = excluded.upstream THEN api_key_sealed END
         RETURNING id",
    )
    .bind(user)
    .bind(upstream.as_deref().unwrap_or(""))
    .fetch_one(&mut *tx)
    .await?;
    if upstream.is_none() {
        sqlx::query("UPDATE media_links SET upstream = ? WHERE id = ?")
            .bind(tunnel::upstream(id, None))
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if let Some((_, old)) = old {
        media.computers.send_away(&old);
    }
    media.cut(id, None);
    media.stop_connecting(id);
    Ok(())
}

async fn start_connecting(media: &Media, link: &Link) -> Result<(), &'static str> {
    let (_, _, version) = media.info(&link.upstream).await.map_err(|e| trouble(&e))?;
    if !new_enough(&version) {
        return Err("That Jellyfin is too old for this. Update it to 10.10 or later.");
    }
    let (secret, code) = media.ask_code(&link.upstream).await.map_err(|e| match e {
        JfError::Refused(401) => {
            "Quick Connect is off in your Jellyfin. Turn it on in its dashboard, under General."
        }
        e => trouble(&e),
    })?;
    media.start_connecting(link.id, secret, code);
    Ok(())
}

/// The owner entered the code: trade it for a session, that for a key, and end the session.
async fn connect(
    state: &AppState,
    media: &Media,
    db: &SqlitePool,
    link: &Link,
) -> Result<Result<(), &'static str>, AppError> {
    let up = &link.upstream;
    let Some((secret, _)) = media.connecting(link.id) else {
        return Ok(Err("That code ran out. Start again."));
    };
    match media.code_state(up, &secret).await {
        Ok((true, _)) => {}
        Ok((false, _)) => {
            return Ok(Err(
                "Your Jellyfin hasn't had that code yet. Enter it there, then press the button again.",
            ));
        }
        Err(JfError::Refused(_)) => {
            media.stop_connecting(link.id);
            return Ok(Err("That code ran out. Start again."));
        }
        Err(e) => return Ok(Err(trouble(&e))),
    }
    media.stop_connecting(link.id);
    let (session, who) = match media.session_for(up, &secret).await {
        Ok(s) => s,
        Err(e) => return Ok(Err(trouble(&e))),
    };
    let done = async {
        if !who.admin {
            return Err("That Jellyfin account isn't an administrator. Start again, and enter the code signed in as one.");
        }
        let (server_id, name, _) = media.info(up).await.map_err(|e| trouble(&e))?;
        let label = format!("n3xu5-{}", &sha256_hex(&new_token())[..8]);
        let key = media
            .new_key(up, &session, &label)
            .await
            .map_err(|e| trouble(&e))?;
        Ok((server_id, name, key))
    }
    .await;
    let _ = media.end_session(up, &session).await;
    let (server_id, name, key) = match done {
        Ok(d) => d,
        Err(s) => return Ok(Err(s)),
    };
    let old = link.api_key(state);
    let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    let mut tx = db.begin().await?;
    // Another server than last time: the accounts on the list aren't in it.
    sqlx::query(
        "DELETE FROM media_people WHERE link_id = ?1
            AND EXISTS (SELECT 1 FROM media_links WHERE id = ?1 AND server_id IS NOT NULL AND server_id != ?2)",
    )
    .bind(link.id)
    .bind(&server_id)
    .execute(&mut *tx)
    .await?;
    let set = sqlx::query(
        "UPDATE media_links SET api_key_sealed = ?, server_id = ?, server_name = ?
          WHERE id = ? AND upstream = ?",
    )
    .bind(
        state
            .0
            .seal
            .seal(key.as_bytes(), &key_aad(link.user_id, link.id)),
    )
    .bind(&server_id)
    .bind(name)
    .bind(link.id)
    .bind(up)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if set == 0 {
        // The operator moved the address meanwhile. This key is the old machine's.
        drop(tx);
        let _ = media.drop_key(up, &key).await;
        return Ok(Err("Its address was just changed. Start again."));
    }
    // The account that entered the code is the owner's, whoever had it before.
    sqlx::query("DELETE FROM media_people WHERE link_id = ? AND user_id != ? AND jf_user = ?")
        .bind(link.id)
        .bind(link.user_id)
        .bind(&who.id)
        .execute(&mut *tx)
        .await?;
    // Changed in place: their children's profiles hang on this row.
    sqlx::query(
        "INSERT INTO media_people (link_id, user_id, jf_user) VALUES (?, ?, ?)
         ON CONFLICT (link_id, user_id) DO UPDATE SET jf_user = excluded.jf_user, made_here = 0",
    )
    .bind(link.id)
    .bind(link.user_id)
    .bind(&who.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    media.cut(link.id, None);
    if let Some(old) = old.filter(|o| *o != key) {
        let _ = media.drop_key(up, &old).await;
    }
    Ok(Ok(()))
}

// ── the operator ─────────────────────────────────────────────────────────────────────────

async fn operator_view(
    db: &SqlitePool,
    media: &Media,
    coop: &str,
    b: &mut String,
) -> Result<(), AppError> {
    let links: Vec<(i64, String, String, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT l.id, u.handle, l.upstream, l.api_key_sealed IS NOT NULL, l.stopped,
                (SELECT COUNT(*) FROM media_people p WHERE p.link_id = l.id),
                COALESCE((SELECT bytes FROM media_usage g
                           WHERE g.link_id = l.id AND g.month = strftime('%Y-%m', 'now')), 0)
           FROM media_links l JOIN users u ON u.id = l.user_id ORDER BY u.handle",
    )
    .fetch_all(db)
    .await?;
    b.push_str("<h2>Operator: every server</h2>");
    if !links.is_empty() {
        b.push_str("<table><tr><th>address</th><th>reached at</th><th>people</th><th>this month</th><th></th></tr>");
        for (id, handle, upstream, connected, stopped, people, bytes) in links {
            b.push_str(&format!(
                "<tr><td>{}{}</td><td>{}</td><td>{people}</td><td>{}</td><td><form class=\"bare\" method=\"post\" action=\"/watch/operator\"><input type=\"hidden\" name=\"link\" value=\"{id}\"><button name=\"do\" value=\"{}\">{}</button></form></td></tr>",
                esc(&host_of(&handle, coop)),
                if connected == 1 { "" } else { " (not connected)" },
                if tunnel::calls_in(&upstream) {
                    if media.computers.there(&upstream) {
                        "its own computer"
                    } else {
                        "its own computer (away)"
                    }
                    .to_string()
                } else {
                    esc(upstream.trim_start_matches("http://"))
                },
                traffic(bytes),
                if stopped == 1 { "start" } else { "stop" },
                if stopped == 1 { "Turn on" } else { "Turn off" },
            ));
        }
        b.push_str("</table>");
    }
    b.push_str("<form method=\"post\" action=\"/watch/operator\"><label for=\"op-handle\">Member</label>\
         <input id=\"op-handle\" name=\"handle\" autocapitalize=\"none\" spellcheck=\"false\" maxlength=\"32\" required>\
         <label for=\"op-at\">Their Jellyfin's address on the private network</label>\
         <input id=\"op-at\" name=\"at\" placeholder=\"100.64.0.1:8096\" maxlength=\"60\">\
         <p><button name=\"do\" value=\"add\">Give them an address</button></p>\
         <p class=\"hint\">Leave the address empty and their computer calls in, with a program they run. For someone who has one already, this moves it, and they connect it again.</p></form>");
    Ok(())
}

async fn operator(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let media = on(&state)?;
    let (sess, coop) = match signed_in(app, "/watch") {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    if sess.role != Role::Admin {
        return Err(AppError::not_found());
    }
    let f = try_r!(form(&sess, &headers, &body));
    let db = state.db().await;
    let field = |k: &str| f.get(k).map_or("", |s| s.trim());
    let said = match field("do") {
        "add" => {
            let user: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM users WHERE handle = ? COLLATE NOCASE AND disabled = 0 AND unfinished = 0",
            )
            .bind(field("handle"))
            .fetch_optional(&db)
            .await?;
            // A handle can hold what a host name can't (`a_b`).
            let named = Domain::parse(&host_of(field("handle"), &coop)).is_ok();
            let at = match field("at") {
                "" => Ok(None),
                at => media.upstream(at).map(Some),
            };
            match (user, at) {
                (None, _) => Said::Bad("No member has that handle."),
                _ if !named => Said::Bad(NOT_A_NAME),
                (_, Err(s)) => Said::Bad(s),
                (Some(user), Ok(upstream)) => {
                    give_link(&db, media, user, upstream).await?;
                    Said::Good("Done. They connect their Jellyfin on this page.")
                }
            }
        }
        what @ ("stop" | "start") => {
            let id = field("link").parse::<i64>().unwrap_or(0);
            sqlx::query("UPDATE media_links SET stopped = ? WHERE id = ?")
                .bind(what == "stop")
                .bind(id)
                .execute(&db)
                .await?;
            media.cut(id, None);
            if what == "stop"
                && let Some(up) = upstream_of(&db, id).await?
            {
                media.computers.send_away(&up);
            }
            Said::Good(if what == "stop" {
                "Turned off."
            } else {
                "Turned on."
            })
        }
        _ => return Err(AppError::new(StatusCode::BAD_REQUEST, "unknown action")),
    };
    front(&state, &sess, &coop, said).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_words() {
        for ok in ["10.10.0", "10.11.6", "12.4.0"] {
            assert!(new_enough(ok), "{ok}");
        }
        for old in ["10.9.11", "10.8", "", "x"] {
            assert!(!new_enough(old), "{old}");
        }
        assert_eq!(traffic(0), "0 MB");
        assert_eq!(traffic(1_400_000_000_000), "1.4 TB");
        assert_eq!(spaced("123456"), "123 456");
    }
}
