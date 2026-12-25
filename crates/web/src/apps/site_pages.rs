//! A member's site pages on the co-op origin (MEMBER-SITES.md §3, §5.3, §9; RS-123): their sites,
//! invitations, a site's versions, notes and people, and **the approval page**, the one place a
//! site's live version ever changes.
//!
//! - Everything here takes the co-op **session cookie** (`App`), never a token. The token API is
//!   `apps::sites`, which can only ask (`golive`).
//! - Every `POST` passes `origin_ok` and is a form, and every page works without JavaScript.
//! - **Making a version live** (a request's approval, or an owner putting an older version back)
//!   needs, at the moment of the click: an owner of the site now; a sign-in proven within
//!   [`account::FRESH_SECS`] (otherwise the page sends them to sign in again and back); `mfa` in
//!   that sign-in's `amr` when the site asks for a second factor; and a site that isn't held. It
//!   records who, when and that sign-in's `auth_time` and `amr`, moves `live_version` in one
//!   transaction, and mails every owner.
//! - A held site (CP-11) can't be made live or deleted, and none of its versions can be deleted.
//!   People can still be changed.
//! - An owner deletes any version but the live one (RS-137, MEMBER-SITES.md §7), after a
//!   confirmation page; its files, notes and uploads go with it and the hourly sweep frees the
//!   blobs no other version names.

use std::collections::{BTreeMap, BTreeSet};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use sqlx::SqlitePool;

use super::account::{self, FRESH_SECS};
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::mailer::Message;
use crate::session::Session;
use crate::site_token::{Role, role_on};
use crate::state::AppState;
use crate::util::{form_pairs, is_form};

/// How long a pending request lasts before it can't be approved (§5.1: `expired`): the
/// operator's `limits.sites.golive_expires_days`, the same setting `sites` reads.
fn request_life_secs(state: &AppState) -> i64 {
    state
        .0
        .config
        .limits
        .sites
        .golive_expires_days
        .saturating_mul(86_400)
}
/// Rows shown per list on a site's page.
const SHOWN: i64 = 50;
/// Paths shown per kind of change on the approval page.
const CHANGES_SHOWN: usize = 200;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/sites", get(list))
        .route("/sites/new", post(new))
        .route("/sites/invitations/{id}", post(invitation))
        .route("/sites/{id}", get(site))
        .route("/sites/{id}/people", post(people))
        .route("/sites/{id}/settings", post(settings))
        .route("/sites/{id}/delete", post(delete))
        .route("/sites/{id}/versions/{v}/delete", post(delete_version))
        .route(
            "/sites/{id}/approve/{r}",
            get(approve_get).post(approve_post),
        )
        .route(
            "/sites/{id}/drafts/{v}",
            get(version_get).post(version_post),
        )
}

// ── shared ───────────────────────────────────────────────────────────────────────────────

fn now() -> i64 {
    i64::try_from(crate::util::now_secs()).unwrap_or(i64::MAX)
}

fn when(t: i64) -> String {
    format!("{} UTC", super::mail::minute(t))
}

fn num(s: &str) -> Option<i64> {
    s.parse::<i64>().ok().filter(|n| *n > 0)
}

fn html(sess: &Session, title: &str, body: &str, status: StatusCode) -> Response {
    super::doc(title, body, status, Some(sess), "")
}

fn not_found(sess: &Session) -> Response {
    html(
        sess,
        "sites",
        "<h1>Not found</h1><p>There's no such site of yours.</p><p><a href=\"/sites\">Your sites</a></p>",
        StatusCode::NOT_FOUND,
    )
}

/// Signed in, or off to sign in and come back to `path`.
fn signed_in(app: App, path: &str) -> Result<Session, Box<Response>> {
    app.session
        .ok_or_else(|| Box::new(super::redirect(&login_url(path, false))))
}

fn login_url(path: &str, fresh: bool) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    if fresh {
        q.append_pair("fresh", "1");
    }
    q.append_pair("return", path);
    format!("/sites/login?{}", q.finish())
}

/// A `POST`'s form, after `origin_ok`; `Err` is the page to answer with.
fn form(
    sess: &Session,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<BTreeMap<String, String>, Box<Response>> {
    if !origin_ok(headers) || !is_form(headers) {
        return Err(Box::new(html(
            sess,
            "sites",
            "<p class=\"err\">That form didn't come from this site.</p>",
            StatusCode::FORBIDDEN,
        )));
    }
    Ok(form_pairs(body).into_iter().collect())
}

struct SiteInfo {
    id: i64,
    name: String,
    host_user: i64,
    host_handle: String,
    live_version: Option<i64>,
    golive_mfa: bool,
}

async fn site_info(db: &SqlitePool, id: i64) -> Result<Option<SiteInfo>, AppError> {
    let row: Option<(String, i64, String, Option<i64>, bool)> = sqlx::query_as(
        "SELECT s.name, s.host_user, u.handle, s.live_version, s.golive_mfa != 0
           FROM sites s JOIN users u ON u.id = s.host_user WHERE s.id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(
        |(name, host_user, host_handle, live_version, golive_mfa)| SiteInfo {
            id,
            name,
            host_user,
            host_handle,
            live_version,
            golive_mfa,
        },
    ))
}

/// The site and the member's role on it, or `None` for a site they aren't on (which looks the
/// same as one that doesn't exist).
async fn mine(
    db: &SqlitePool,
    sess: &Session,
    id: &str,
) -> Result<Option<(SiteInfo, Role)>, AppError> {
    let Some(id) = num(id) else { return Ok(None) };
    let Some(role) = role_on(db, id, sess.user_id.0).await? else {
        return Ok(None);
    };
    Ok(site_info(db, id).await?.map(|s| (s, role)))
}

fn address(state: &AppState, s: &SiteInfo, coop: &str) -> String {
    format!(
        "{}/",
        state.own_origin(&format!("{}.{}.{coop}", s.name, s.host_handle))
    )
}

/// A new site hosted by `user_id`, who is its owner from the start. `None` when they already
/// host one of that name.
pub(crate) async fn create_site(
    db: &SqlitePool,
    user_id: i64,
    name: &str,
) -> Result<Option<i64>, AppError> {
    let mut tx = db.begin().await?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO sites (host_user, name) VALUES (?, ?)
         ON CONFLICT (host_user, name) DO NOTHING RETURNING id",
    )
    .bind(user_id)
    .bind(name)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else {
        return Ok(None);
    };
    sqlx::query(
        "INSERT INTO site_people (site_id, user_id, role, invited_by, accepted_at)
         VALUES (?, ?, 'owner', ?, unixepoch())",
    )
    .bind(id)
    .bind(user_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(id))
}

// ── /sites ───────────────────────────────────────────────────────────────────────────────

async fn list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let sess = match signed_in(app, "/sites") {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    list_page(&state, &sess, "").await
}

async fn list_page(state: &AppState, sess: &Session, said: &str) -> Result<Response, AppError> {
    let db = state.db().await;
    let rows: Vec<(i64, String, String, String, Option<i64>)> = sqlx::query_as(
        "SELECT s.id, s.name, u.handle, p.role, p.accepted_at
           FROM site_people p JOIN sites s ON s.id = p.site_id JOIN users u ON u.id = s.host_user
          WHERE p.user_id = ? ORDER BY u.handle, s.name",
    )
    .bind(sess.user_id.0)
    .fetch_all(&db)
    .await?;
    let mut sites = String::new();
    let mut invites = String::new();
    for (id, name, host, role, accepted) in &rows {
        let role = if role == "owner" {
            "an owner"
        } else {
            "an editor"
        };
        if accepted.is_some() {
            sites.push_str(&format!(
                "<li><a href=\"/sites/{id}\">{}</a> <span class=\"fine\">hosted by {}, you're {role}</span></li>",
                esc(name),
                esc(host)
            ));
        } else {
            invites.push_str(&format!(
                "<li><form method=\"post\" action=\"/sites/invitations/{id}\">{} asks you to be {role} of <b>{}</b>. \
                 <button name=\"answer\" value=\"accept\">Accept</button> \
                 <button name=\"answer\" value=\"decline\">Decline</button></form></li>",
                esc(host),
                esc(name)
            ));
        }
    }
    let mut body = String::from("<h1>Your sites</h1>");
    if !said.is_empty() {
        body.push_str(&format!(
            "<p class=\"ok\" role=\"status\">{}</p>",
            esc(said)
        ));
    }
    if !invites.is_empty() {
        body.push_str(&format!("<h2>Invitations</h2><ul>{invites}</ul>"));
    }
    if sites.is_empty() {
        body.push_str("<p>You aren't on any site yet.</p>");
    } else {
        body.push_str(&format!("<ul>{sites}</ul>"));
    }
    if account::may_publish(state, &db, sess.user_id.0).await? {
        body.push_str(
            "<h2>New site</h2><form method=\"post\" action=\"/sites/new\">\
             <label for=\"name\">Name</label> \
             <input id=\"name\" name=\"name\" required maxlength=\"32\" pattern=\"[a-z0-9]([a-z0-9-]*[a-z0-9])?\" autocapitalize=\"none\" spellcheck=\"false\" aria-describedby=\"name-hint\"> \
             <button>Make it</button>\
             <p class=\"fine\" id=\"name-hint\">Lowercase letters, digits and hyphens. It becomes part of the site's address.</p></form>",
        );
    }
    body.push_str(
        "<p class=\"fine\">Drafts, notes and sites are stored as plain data, like member pages: \
         n3xu5's operator could read them. They aren't end-to-end encrypted yet.</p>",
    );
    Ok(html(sess, "sites", &body, StatusCode::OK))
}

async fn new(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = match signed_in(app, "/sites") {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    if !account::may_publish(&state, &db, sess.user_id.0).await? {
        return list_page(
            &state,
            &sess,
            "New sites aren't open yet to accounts made without an invite.",
        )
        .await;
    }
    let name = f.get("name").map_or("", |s| s.trim());
    let Ok(name) = n3xu5_core::sites::SiteName::parse(name) else {
        return list_page(
            &state,
            &sess,
            "A site's name is 1 to 32 lowercase letters, digits or hyphens, not starting or ending with a hyphen, and not \"media\".",
        )
        .await;
    };
    match create_site(&db, sess.user_id.0, name.as_str()).await? {
        Some(id) => Ok(super::redirect(&format!("/sites/{id}"))),
        None => list_page(&state, &sess, "You already have a site with that name.").await,
    }
}

async fn invitation(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = match signed_in(app, "/sites") {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let Some(id) = num(&id) else {
        return Ok(not_found(&sess));
    };
    let db = state.db().await;
    let sql = if f.get("answer").map(String::as_str) == Some("accept") {
        "UPDATE site_people SET accepted_at = unixepoch()
          WHERE site_id = ? AND user_id = ? AND accepted_at IS NULL"
    } else {
        "DELETE FROM site_people WHERE site_id = ? AND user_id = ? AND accepted_at IS NULL"
    };
    sqlx::query(sql)
        .bind(id)
        .bind(sess.user_id.0)
        .execute(&db)
        .await?;
    Ok(super::redirect("/sites"))
}

// ── /sites/{id} ──────────────────────────────────────────────────────────────────────────

async fn site(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let coop = app.site.domain().to_string();
    let sess = match signed_in(app, &format!("/sites/{id}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    site_page(&state, &sess, &coop, &id, "").await
}

async fn site_page(
    state: &AppState,
    sess: &Session,
    coop: &str,
    id: &str,
    said: &str,
) -> Result<Response, AppError> {
    let db = state.db().await;
    let Some((s, role)) = mine(&db, sess, id).await? else {
        return Ok(not_found(sess));
    };
    let owner = role == Role::Owner;
    let held = super::safety::site_held(&db, s.id).await?;
    let mut body = format!("<h1>{}</h1>", esc(&s.name));
    if !said.is_empty() {
        body.push_str(&format!(
            "<p class=\"ok\" role=\"status\">{}</p>",
            esc(said)
        ));
    }
    if held {
        body.push_str("<p class=\"err\">This site is held while a report about it is dealt with. Nothing on it can be made live or deleted.</p>");
    } else if super::safety::site_hidden(&db, s.id).await? {
        body.push_str("<p class=\"err\">An admin hid this site after a report. Nobody sees it at its address. You can still change or delete it, and <a href=\"/support\">write to us</a> about it.</p>");
    }
    body.push_str(&format!(
        "<p>Live address: <a href=\"{a}\">{a}</a>. You're {}.</p>",
        if owner { "an owner" } else { "an editor" },
        a = esc(&address(state, &s, coop)),
    ));

    // Requests waiting for an owner.
    let pending: Vec<(i64, i64, Option<String>, i64)> = sqlx::query_as(
        "SELECT g.id, g.version_id, u.handle, g.asked_at FROM site_golive g
           LEFT JOIN users u ON u.id = g.asked_by
          WHERE g.site_id = ? AND g.state = 'pending' AND g.asked_at > ?",
    )
    .bind(s.id)
    .bind(now() - request_life_secs(state))
    .fetch_all(&db)
    .await?;
    for (r, v, by, at) in &pending {
        body.push_str(&format!(
            "<p class=\"panel\">On {}, {} asked to make version {v} live. <a href=\"/sites/{}/approve/{r}\">Look at it and decide</a></p>",
            when(*at),
            esc(by.as_deref().unwrap_or("someone")),
            s.id
        ));
    }

    // Versions.
    type VersionRow = (i64, String, String, i64, Option<i64>, i64, i64, Option<i64>);
    let versions: Vec<VersionRow> = sqlx::query_as(
        "SELECT id, label, state, made_at, live_from, files, bytes, expires_at FROM site_versions
          WHERE site_id = ? ORDER BY id DESC LIMIT ?",
    )
    .bind(s.id)
    .bind(SHOWN)
    .fetch_all(&db)
    .await?;
    body.push_str("<h2>Versions</h2>");
    if versions.is_empty() {
        body.push_str("<p>No versions yet. Make a draft from WebCraft.</p>");
    } else {
        body.push_str("<table><thead><tr><th scope=\"col\">Version</th><th scope=\"col\">What</th><th scope=\"col\">Made</th><th scope=\"col\">Files</th><th scope=\"col\"></th></tr></thead><tbody>");
        for (v, label, vstate, made, live_from, files, bytes, expires) in &versions {
            let what = if s.live_version == Some(*v) {
                "live now".to_string()
            } else if live_from.is_some() {
                "was live".to_string()
            } else {
                match vstate.as_str() {
                    "open" => "draft, still uploading".to_string(),
                    "closed" => "draft, link closed".to_string(),
                    _ => match expires {
                        Some(t) if *t > now() => format!("draft, link works until {}", when(*t)),
                        _ => "draft, link expired".to_string(),
                    },
                }
            };
            let can_go = owner
                && !held
                && s.live_version != Some(*v)
                && (vstate == "draft" || live_from.is_some());
            let mut action = if can_go {
                format!(
                    "<a href=\"/sites/{}/drafts/{v}\">{}</a>",
                    s.id,
                    if live_from.is_some() {
                        "Put this back"
                    } else {
                        "Make live"
                    }
                )
            } else {
                String::new()
            };
            if owner && !held && s.live_version != Some(*v) {
                action.push_str(&format!(
                    " <form method=\"post\" action=\"/sites/{}/versions/{v}/delete\" class=\"inline\"><button>Delete version {v}</button></form>",
                    s.id
                ));
            }
            body.push_str(&format!(
                "<tr><td>{v}{}</td><td>{what}</td><td>{}</td><td>{files}, {}</td><td>{action}</td></tr>",
                if label.is_empty() { String::new() } else { format!(" <span class=\"fine\">{}</span>", esc(label)) },
                when(*made),
                super::files::fmt_size(*bytes)
            ));
        }
        body.push_str("</tbody></table>");
    }

    // Notes.
    let notes: Vec<(i64, i64, i64, Option<i64>, String)> = sqlx::query_as(
        "SELECT id, version_id, received_at, done_at, body FROM site_notes
          WHERE site_id = ? ORDER BY id DESC LIMIT ?",
    )
    .bind(s.id)
    .bind(SHOWN)
    .fetch_all(&db)
    .await?;
    body.push_str("<h2>Notes</h2>");
    if notes.is_empty() {
        body.push_str("<p>No notes yet.</p>");
    } else {
        body.push_str("<ul>");
        for (n, v, at, done, text) in &notes {
            let v_json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
            let from = v_json
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("someone")
                .chars()
                .take(100)
                .collect::<String>();
            let general: String = v_json
                .get("general")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .chars()
                .take(300)
                .collect();
            body.push_str(&format!(
                "<li>Note {n} on version {v}, from {} at {}{}: {}</li>",
                esc(&from),
                when(*at),
                if done.is_some() { " (handled)" } else { "" },
                esc(&general)
            ));
        }
        body.push_str("</ul><p class=\"fine\">WebCraft shows each note in full, beside the page it's about.</p>");
    }

    // People.
    let people: Vec<(i64, String, String, Option<i64>)> = sqlx::query_as(
        "SELECT u.id, u.handle, p.role, p.accepted_at FROM site_people p JOIN users u ON u.id = p.user_id
          WHERE p.site_id = ? ORDER BY p.role DESC, u.handle",
    )
    .bind(s.id)
    .fetch_all(&db)
    .await?;
    body.push_str("<h2>People</h2><ul>");
    for (uid, handle, prole, accepted) in &people {
        let mut line = format!(
            "{} <span class=\"fine\">{}{}{}</span>",
            esc(handle),
            prole,
            if *uid == s.host_user { ", host" } else { "" },
            if accepted.is_none() { ", invited" } else { "" }
        );
        if owner && *uid != s.host_user {
            line.push_str(&format!(
                " <form method=\"post\" action=\"/sites/{}/people\" class=\"inline\"><input type=\"hidden\" name=\"action\" value=\"remove\"><input type=\"hidden\" name=\"handle\" value=\"{}\"><button>Remove</button></form>",
                s.id,
                esc(handle)
            ));
        }
        body.push_str(&format!("<li>{line}</li>"));
    }
    body.push_str("</ul>");
    if owner {
        body.push_str(&format!(
            "<form method=\"post\" action=\"/sites/{id}/people\"><input type=\"hidden\" name=\"action\" value=\"add\">\
             <label for=\"handle\">Add someone by handle</label> <input id=\"handle\" name=\"handle\" required> \
             <label for=\"role\">as</label> <select id=\"role\" name=\"role\"><option value=\"editor\">an editor</option><option value=\"owner\">an owner</option></select> \
             <button>Invite</button>\
             <p class=\"fine\">They accept on their own sites page. Editors make drafts and ask; owners also make versions live and change who's here.</p></form>\
             <h2>Settings</h2><form method=\"post\" action=\"/sites/{id}/settings\">\
             <label><input type=\"checkbox\" name=\"golive_mfa\" value=\"1\"{}> Making a version live needs a second factor</label> \
             <button>Save</button></form>",
            if s.golive_mfa { " checked" } else { "" },
            id = s.id
        ));
        if !held {
            body.push_str(&format!(
                "<h2>Delete this site</h2><form method=\"post\" action=\"/sites/{id}/delete\">\
                 <label for=\"confirm\">Type the site's name to delete it, with every version and note</label> \
                 <input id=\"confirm\" name=\"confirm\" required autocomplete=\"off\"> <button>Delete for good</button>\
                 <p class=\"fine\">This needs a sign-in within the last {} minutes.</p></form>",
                FRESH_SECS / 60,
                id = s.id
            ));
        }
    } else {
        body.push_str(&format!(
            "<form method=\"post\" action=\"/sites/{}/people\"><input type=\"hidden\" name=\"action\" value=\"remove\"><input type=\"hidden\" name=\"handle\" value=\"{}\"><button>Leave this site</button></form>",
            s.id,
            esc(&sess.handle)
        ));
    }
    body.push_str("<p><a href=\"/sites\">Your sites</a></p>");
    Ok(html(sess, &s.name, &body, StatusCode::OK))
}

async fn people(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let coop = app.site.domain().to_string();
    let sess = match signed_in(app, &format!("/sites/{id}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let Some((s, role)) = mine(&db, &sess, &id).await? else {
        return Ok(not_found(&sess));
    };
    let handle = f.get("handle").map_or("", |h| h.trim());
    let who: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE handle = ? COLLATE NOCASE AND disabled = 0 AND unfinished = 0",
    )
    .bind(handle)
    .fetch_optional(&db)
    .await?;
    let said = match (f.get("action").map(String::as_str), who) {
        (_, None) => "There's no member with that handle.".to_string(),
        (Some("add"), Some(uid)) if role == Role::Owner => {
            let new_role = if f.get("role").map(String::as_str) == Some("owner") {
                "owner"
            } else {
                "editor"
            };
            let added = sqlx::query(
                "INSERT INTO site_people (site_id, user_id, role, invited_by) VALUES (?, ?, ?, ?)
                 ON CONFLICT (site_id, user_id) DO NOTHING",
            )
            .bind(s.id)
            .bind(uid)
            .bind(new_role)
            .bind(sess.user_id.0)
            .execute(&db)
            .await?;
            if added.rows_affected() == 1 {
                format!("Invited {handle}. They'll see it on their sites page.")
            } else {
                format!("{handle} is already on this site, or invited.")
            }
        }
        (Some("remove"), Some(uid)) if uid == s.host_user => {
            "The host is always an owner.".to_string()
        }
        // Owners remove anyone; anyone may leave.
        (Some("remove"), Some(uid)) if role == Role::Owner || uid == sess.user_id.0 => {
            sqlx::query("DELETE FROM site_people WHERE site_id = ? AND user_id = ?")
                .bind(s.id)
                .bind(uid)
                .execute(&db)
                .await?;
            if uid == sess.user_id.0 {
                return list_page(&state, &sess, &format!("You left {}.", s.name)).await;
            }
            format!("Removed {handle}. Their sign-ins for this site stop working at once.")
        }
        _ => "Only an owner can do that.".to_string(),
    };
    site_page(&state, &sess, &coop, &id, &said).await
}

async fn settings(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let coop = app.site.domain().to_string();
    let sess = match signed_in(app, &format!("/sites/{id}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let Some((s, role)) = mine(&db, &sess, &id).await? else {
        return Ok(not_found(&sess));
    };
    if role != Role::Owner {
        return site_page(&state, &sess, &coop, &id, "Only an owner can do that.").await;
    }
    let on = f.get("golive_mfa").is_some_and(|v| v == "1");
    // Turning the protection off is the weaker choice, so it asks for a fresh sign-in too.
    if !on && s.golive_mfa && !account::fresh(&sess) {
        return Ok(super::redirect(&login_url(&format!("/sites/{id}"), true)));
    }
    sqlx::query("UPDATE sites SET golive_mfa = ? WHERE id = ?")
        .bind(on)
        .bind(s.id)
        .execute(&db)
        .await?;
    site_page(&state, &sess, &coop, &id, "Saved.").await
}

async fn delete(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let coop = app.site.domain().to_string();
    let sess = match signed_in(app, &format!("/sites/{id}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let Some((s, role)) = mine(&db, &sess, &id).await? else {
        return Ok(not_found(&sess));
    };
    if role != Role::Owner {
        return site_page(&state, &sess, &coop, &id, "Only an owner can do that.").await;
    }
    if super::safety::site_held(&db, s.id).await? {
        return site_page(&state, &sess, &coop, &id, "A held site can't be deleted.").await;
    }
    if !account::fresh(&sess) {
        return Ok(super::redirect(&login_url(&format!("/sites/{id}"), true)));
    }
    if f.get("confirm").map(|c| c.trim()) != Some(s.name.as_str()) {
        return site_page(
            &state,
            &sess,
            &coop,
            &id,
            "Type the site's name exactly to delete it. Nothing was deleted.",
        )
        .await;
    }
    // Rows only: the triggers queue the stored objects and the hourly sweep deletes them.
    sqlx::query("DELETE FROM sites WHERE id = ?")
        .bind(s.id)
        .execute(&db)
        .await?;
    tracing::info!(site_id = s.id, "site deleted");
    list_page(&state, &sess, &format!("Deleted {}.", s.name)).await
}

/// Delete one version of a site (RS-137, MEMBER-SITES.md §7). The first `POST` (a button on the
/// site's page) answers with a page asking to confirm; the second, with `confirm=yes`, deletes.
/// Rows only: the foreign keys take the version's files, notes, uploads and requests with it,
/// the `site_gone` triggers queue its uploads, and `purge::sweep_sites` frees the blobs no other
/// version names. The live version and a held site's versions are refused.
async fn delete_version(
    app: App,
    State(state): State<AppState>,
    Path((id, v)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let coop = app.site.domain().to_string();
    let sess = match signed_in(app, &format!("/sites/{id}")) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let Some((s, role)) = mine(&db, &sess, &id).await? else {
        return Ok(not_found(&sess));
    };
    if role != Role::Owner {
        return site_page(&state, &sess, &coop, &id, "Only an owner can do that.").await;
    }
    let Some(version) = num(&v) else {
        return site_page(&state, &sess, &coop, &id, "There's no such version.").await;
    };
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT id FROM site_versions WHERE id = ? AND site_id = ?")
            .bind(version)
            .bind(s.id)
            .fetch_optional(&db)
            .await?;
    if exists.is_none() {
        return site_page(&state, &sess, &coop, &id, "There's no such version.").await;
    }
    if super::safety::site_held(&db, s.id).await? {
        return site_page(
            &state,
            &sess,
            &coop,
            &id,
            "A held site's versions can't be deleted.",
        )
        .await;
    }
    if s.live_version == Some(version) {
        return site_page(
            &state,
            &sess,
            &coop,
            &id,
            "The live version can't be deleted. Put another version live first.",
        )
        .await;
    }
    if f.get("confirm").map(String::as_str) != Some("yes") {
        let page = format!(
            "<h1>Delete version {version} of {name}?</h1>\
             <p>This removes the version with its files, notes and uploaded files. It can't be undone. \
             Files that other versions use are kept.</p>\
             <form method=\"post\" action=\"/sites/{sid}/versions/{version}/delete\">\
             <input type=\"hidden\" name=\"confirm\" value=\"yes\">\
             <button>Delete version {version} for good</button></form>\
             <p><a href=\"/sites/{sid}\">No, keep it</a></p>",
            name = esc(&s.name),
            sid = s.id
        );
        return Ok(html(&sess, &s.name, &page, StatusCode::OK));
    }
    // One transaction, checking again that it isn't live: the foreign key from `sites` would
    // refuse a live version anyway.
    let mut tx = db.begin().await?;
    let live: Option<i64> = sqlx::query_scalar("SELECT live_version FROM sites WHERE id = ?")
        .bind(s.id)
        .fetch_one(&mut *tx)
        .await?;
    if live == Some(version) {
        return site_page(
            &state,
            &sess,
            &coop,
            &id,
            "The live version can't be deleted. Put another version live first.",
        )
        .await;
    }
    sqlx::query("DELETE FROM site_versions WHERE id = ? AND site_id = ?")
        .bind(version)
        .bind(s.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(site_id = s.id, version, "site version deleted");
    site_page(
        &state,
        &sess,
        &coop,
        &id,
        &format!("Deleted version {version}."),
    )
    .await
}

// ── the approval page (§5.3, §9) ─────────────────────────────────────────────────────────

/// What an approval page is about: a request someone made, or an owner's own choice of version.
#[derive(Clone, Copy)]
enum Ask {
    Request(i64),
    Own,
}

struct Proposal {
    version: i64,
    asked_by: Option<String>,
    asked_at: Option<i64>,
}

/// The version a request or a `/drafts/{v}` page is about, if it can still go live: a request
/// that's pending and not yet expired; a version that's a finished draft or was live, isn't
/// live now, and holds every file it names.
async fn proposal(
    db: &SqlitePool,
    life_secs: i64,
    s: &SiteInfo,
    ask: Ask,
    v: i64,
) -> Result<Result<Proposal, &'static str>, AppError> {
    let p = match ask {
        Ask::Request(r) => {
            let row: Option<(i64, String, i64, Option<String>)> = sqlx::query_as(
                "SELECT g.version_id, g.state, g.asked_at, u.handle FROM site_golive g
                   LEFT JOIN users u ON u.id = g.asked_by WHERE g.id = ? AND g.site_id = ?",
            )
            .bind(r)
            .bind(s.id)
            .fetch_optional(db)
            .await?;
            let Some((version, st, at, by)) = row else {
                return Ok(Err("There's no such request."));
            };
            if st != "pending" {
                return Ok(Err(match st.as_str() {
                    "approved" => "This request was already approved.",
                    "declined" => "This request was declined.",
                    _ => "A newer request replaced this one.",
                }));
            }
            if at <= now() - life_secs {
                return Ok(Err("This request has expired. Ask again from WebCraft."));
            }
            Proposal {
                version,
                asked_by: by,
                asked_at: Some(at),
            }
        }
        Ask::Own => Proposal {
            version: v,
            asked_by: None,
            asked_at: None,
        },
    };
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT state, live_from FROM site_versions WHERE id = ? AND site_id = ?")
            .bind(p.version)
            .bind(s.id)
            .fetch_optional(db)
            .await?;
    let Some((vstate, live_from)) = row else {
        return Ok(Err("There's no such version."));
    };
    if s.live_version == Some(p.version) {
        return Ok(Err("That version is live already."));
    }
    if vstate != "draft" && live_from.is_none() {
        return Ok(Err(
            "Only a finished draft or a version that was live can go live.",
        ));
    }
    let missing: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM site_files f WHERE f.version_id = ? AND f.layer = 'live'
            AND NOT EXISTS (SELECT 1 FROM site_blobs b WHERE b.site_id = ? AND b.sha256 = f.sha256)",
    )
    .bind(p.version)
    .bind(s.id)
    .fetch_one(db)
    .await?;
    if missing > 0 {
        return Ok(Err("That version is missing files."));
    }
    Ok(Ok(p))
}

/// The live layer's files of a version, path → hash.
async fn files_of(db: &SqlitePool, v: Option<i64>) -> Result<BTreeMap<String, String>, AppError> {
    let Some(v) = v else {
        return Ok(BTreeMap::new());
    };
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT path, sha256 FROM site_files WHERE version_id = ? AND layer = 'live'",
    )
    .bind(v)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// What changes against the live version, in words.
fn changes(now_live: &BTreeMap<String, String>, next: &BTreeMap<String, String>) -> String {
    let added: Vec<&String> = next.keys().filter(|p| !now_live.contains_key(*p)).collect();
    let removed: Vec<&String> = now_live.keys().filter(|p| !next.contains_key(*p)).collect();
    let changed: Vec<&String> = next
        .iter()
        .filter(|(p, h)| now_live.get(*p).is_some_and(|old| old != *h))
        .map(|(p, _)| p)
        .collect();
    if added.is_empty() && removed.is_empty() && changed.is_empty() {
        return "<p>It has the same files as the live site.</p>".into();
    }
    let section = |what: &str, list: &[&String]| -> String {
        if list.is_empty() {
            return String::new();
        }
        let shown: String = list
            .iter()
            .take(CHANGES_SHOWN)
            .map(|p| format!("<li><code>{}</code></li>", esc(p)))
            .collect();
        let more = list.len().saturating_sub(CHANGES_SHOWN);
        format!(
            "<h3>{what} ({})</h3><ul>{shown}{}</ul>",
            list.len(),
            if more > 0 {
                format!("<li>and {more} more</li>")
            } else {
                String::new()
            }
        )
    };
    format!(
        "{}{}{}",
        section("Changed", &changed),
        section("Added", &added),
        section("Removed", &removed)
    )
}

async fn approve_get(
    app: App,
    State(state): State<AppState>,
    Path((id, r)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let path = format!("/sites/{id}/approve/{r}");
    let Some(r) = num(&r) else {
        return Ok(super::redirect("/sites"));
    };
    approval(app, &state, &id, Ask::Request(r), 0, &path, None).await
}

async fn version_get(
    app: App,
    State(state): State<AppState>,
    Path((id, v)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let path = format!("/sites/{id}/drafts/{v}");
    let Some(v) = num(&v) else {
        return Ok(super::redirect("/sites"));
    };
    approval(app, &state, &id, Ask::Own, v, &path, None).await
}

async fn approve_post(
    app: App,
    State(state): State<AppState>,
    Path((id, r)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let path = format!("/sites/{id}/approve/{r}");
    let Some(r) = num(&r) else {
        return Ok(super::redirect("/sites"));
    };
    approval(
        app,
        &state,
        &id,
        Ask::Request(r),
        0,
        &path,
        Some((&headers, &body)),
    )
    .await
}

async fn version_post(
    app: App,
    State(state): State<AppState>,
    Path((id, v)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let path = format!("/sites/{id}/drafts/{v}");
    let Some(v) = num(&v) else {
        return Ok(super::redirect("/sites"));
    };
    approval(
        app,
        &state,
        &id,
        Ask::Own,
        v,
        &path,
        Some((&headers, &body)),
    )
    .await
}

/// The approval page and its two answers. `posted` is the form, for a `POST`.
async fn approval(
    app: App,
    state: &AppState,
    id: &str,
    ask: Ask,
    v: i64,
    path: &str,
    posted: Option<(&HeaderMap, &Bytes)>,
) -> Result<Response, AppError> {
    let coop = app.site.domain().to_string();
    let sess = match signed_in(app, path) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let f = match posted {
        Some((headers, body)) => match form(&sess, headers, body) {
            Ok(f) => Some(f),
            Err(r) => return Ok(*r),
        },
        None => None,
    };
    let db = state.db().await;
    let Some((s, role)) = mine(&db, &sess, id).await? else {
        return Ok(not_found(&sess));
    };
    let back = format!(
        "<p><a href=\"/sites/{}\">Back to {}</a></p>",
        s.id,
        esc(&s.name)
    );
    let stop = |msg: &str, status: StatusCode| {
        html(
            &sess,
            &s.name,
            &format!(
                "<h1>{}</h1><p class=\"err\">{}</p>{back}",
                esc(&s.name),
                esc(msg)
            ),
            status,
        )
    };
    if role != Role::Owner {
        return Ok(stop(
            "Only an owner of this site can make a version live.",
            StatusCode::FORBIDDEN,
        ));
    }
    if super::safety::site_held(&db, s.id).await? {
        return Ok(stop(
            "This site is held while a report about it is dealt with. Nothing can be made live.",
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
        ));
    }
    let p = match proposal(&db, request_life_secs(state), &s, ask, v).await? {
        Ok(p) => p,
        Err(why) => return Ok(stop(why, StatusCode::CONFLICT)),
    };

    // "Not yet" on a request.
    let answer = f.as_ref().and_then(|f| f.get("answer")).map(String::as_str);
    if answer == Some("decline") {
        if let Ask::Request(r) = ask {
            sqlx::query(
                "UPDATE site_golive SET state = 'declined', decided_by = ?, decided_at = unixepoch()
                  WHERE id = ? AND site_id = ? AND state = 'pending'",
            )
            .bind(sess.user_id.0)
            .bind(r)
            .bind(s.id)
            .execute(&db)
            .await?;
        }
        return site_page(state, &sess, &coop, id, "Not made live. Nothing changed.").await;
    }

    // The sign-in this session was made with, read fresh from its row.
    let (auth_time, amr): (Option<i64>, Option<String>) =
        sqlx::query_as("SELECT auth_time, amr FROM sessions WHERE token_hash = ?")
            .bind(&sess.token_hash)
            .fetch_one(&db)
            .await?;
    let fresh = auth_time.is_some_and(|t| now() - t <= FRESH_SECS);
    let has_mfa = amr
        .as_deref()
        .is_some_and(|a| a.split(' ').any(|w| w == "mfa"));

    if answer == Some("make") {
        if !fresh {
            return Ok(super::redirect(&login_url(path, true)));
        }
        if s.golive_mfa && !has_mfa {
            return Ok(stop(
                "This site needs a second factor to make a version live. Sign in again with your second factor, or add one at your security settings.",
                StatusCode::FORBIDDEN,
            ));
        }
        return make_live(
            state,
            &db,
            &sess,
            &s,
            ask,
            p.version,
            auth_time,
            amr.as_deref(),
            &coop,
        )
        .await;
    }

    // The page.
    let now_live = files_of(&db, s.live_version).await?;
    let next = files_of(&db, Some(p.version)).await?;
    let who = match (&p.asked_by, p.asked_at) {
        (Some(by), Some(at)) => format!("<p>{} asked for this on {}.</p>", esc(by), when(at)),
        (None, Some(at)) => format!("<p>Asked for on {}.</p>", when(at)),
        _ => String::new(),
    };
    let what = match s.live_version {
        Some(l) => format!(
            "Version {} of <b>{}</b> would replace version {l}, which is live now.",
            p.version,
            esc(&s.name)
        ),
        None => format!(
            "Version {} would be the first live version of <b>{}</b>.",
            p.version,
            esc(&s.name)
        ),
    };
    let decline = if matches!(ask, Ask::Request(_)) {
        "<button name=\"answer\" value=\"decline\">Not yet</button>"
    } else {
        ""
    };
    let gate = if !fresh {
        format!(
            "<p>To make it live, sign in again first (you last signed in more than {} minutes ago). \
             <a href=\"{}\">Sign in again</a>, and you'll come back here.</p>",
            FRESH_SECS / 60,
            esc(&login_url(path, true))
        )
    } else if s.golive_mfa && !has_mfa {
        "<p class=\"err\">This site needs a second factor to make a version live, and this sign-in didn't use one. Sign in again with your second factor.</p>".to_string()
    } else {
        String::new()
    };
    let buttons = format!(
        "<form method=\"post\" action=\"{}\"><button name=\"answer\" value=\"make\">Make this live</button> {decline}</form>",
        esc(path)
    );
    let body = format!(
        "<h1>Make it live?</h1><p>{what}</p>{who}\
         <h2>What changes</h2>{}\
         <p class=\"fine\">To look at the draft first, open the link WebCraft gave you. The live site changes the moment you click, and the version it replaces is kept so it can be put back.</p>\
         {gate}{buttons}{back}",
        changes(&now_live, &next)
    );
    Ok(html(&sess, &s.name, &body, StatusCode::OK))
}

/// **The only code that changes a site's live version.** In one transaction: the version that
/// was live stops, the new one starts, `sites.live_version` moves, and the request (or a new
/// record of the owner's own choice) is marked approved with who, when, and the sign-in's
/// `auth_time` and `amr`; any other pending request is superseded. Then every owner is told.
#[allow(clippy::too_many_arguments)]
async fn make_live(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    s: &SiteInfo,
    ask: Ask,
    version: i64,
    auth_time: Option<i64>,
    amr: Option<&str>,
    coop: &str,
) -> Result<Response, AppError> {
    let t = now();
    let mut tx = db.begin().await?;
    // Re-read inside the transaction: another owner may have just moved it.
    let live: Option<i64> = sqlx::query_scalar("SELECT live_version FROM sites WHERE id = ?")
        .bind(s.id)
        .fetch_one(&mut *tx)
        .await?;
    if live != s.live_version || live == Some(version) {
        return site_page(
            state,
            sess,
            coop,
            &s.id.to_string(),
            "Someone changed the live version just now. Nothing was done; look again.",
        )
        .await;
    }
    let record = match ask {
        Ask::Request(r) => {
            let done = sqlx::query(
                "UPDATE site_golive SET state = 'approved', decided_by = ?, decided_at = ?, auth_time = ?, amr = ?
                  WHERE id = ? AND site_id = ? AND state = 'pending'",
            )
            .bind(sess.user_id.0)
            .bind(t)
            .bind(auth_time)
            .bind(amr)
            .bind(r)
            .bind(s.id)
            .execute(&mut *tx)
            .await?;
            if done.rows_affected() != 1 {
                return site_page(
                    state,
                    sess,
                    coop,
                    &s.id.to_string(),
                    "That request was answered just now. Nothing was done.",
                )
                .await;
            }
            r
        }
        Ask::Own => {
            // Pending requests for other versions are superseded by this choice.
            sqlx::query("UPDATE site_golive SET state = 'superseded' WHERE site_id = ? AND state = 'pending'")
                .bind(s.id)
                .execute(&mut *tx)
                .await?;
            sqlx::query_scalar(
                "INSERT INTO site_golive (site_id, version_id, asked_by, asked_at, state, decided_by, decided_at, auth_time, amr)
                 VALUES (?, ?, ?, ?, 'approved', ?, ?, ?, ?) RETURNING id",
            )
            .bind(s.id)
            .bind(version)
            .bind(sess.user_id.0)
            .bind(t)
            .bind(sess.user_id.0)
            .bind(t)
            .bind(auth_time)
            .bind(amr)
            .fetch_one(&mut *tx)
            .await?
        }
    };
    if let Some(old) = live {
        sqlx::query("UPDATE site_versions SET live_until = ? WHERE id = ?")
            .bind(t)
            .bind(old)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "UPDATE site_versions SET live_from = ?, live_until = NULL WHERE id = ? AND site_id = ?",
    )
    .bind(t)
    .bind(version)
    .bind(s.id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(version)
        .bind(s.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(
        site_id = s.id,
        version,
        request = record,
        "site version made live"
    );
    tell_owners(state, db, sess, s, version, live, coop).await;
    site_page(
        state,
        sess,
        coop,
        &s.id.to_string(),
        &format!("Version {version} is live."),
    )
    .await
}

/// "Name made version n of site live. To undo it, put back version m", to every owner.
async fn tell_owners(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    s: &SiteInfo,
    version: i64,
    before: Option<i64>,
    coop: &str,
) {
    let owners: Vec<(i64, String)> = sqlx::query_as(
        "SELECT u.id, u.handle FROM site_people p JOIN users u ON u.id = p.user_id
          WHERE p.site_id = ? AND p.role = 'owner' AND p.accepted_at IS NOT NULL AND u.disabled = 0",
    )
    .bind(s.id)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let undo = match before {
        Some(m) => format!(
            "To undo it, put back version {m}:\nhttps://{coop}/sites/{}/drafts/{m}\n",
            s.id
        ),
        None => format!(
            "It's the site's first live version. The site's page:\nhttps://{coop}/sites/{}\n",
            s.id
        ),
    };
    let mut seen = BTreeSet::new();
    for (id, handle) in owners {
        if !seen.insert(id) {
            continue;
        }
        let Ok(Some(to)) = super::sites::member_address(state, db, id, &handle).await else {
            continue;
        };
        let sent = state
            .0
            .mailer
            .send(Message {
                to,
                subject: format!("{} made version {version} of {} live", sess.handle, s.name),
                text: format!(
                    "{} made version {version} of {} live.\n\n{undo}",
                    sess.handle, s.name
                ),
                ..Message::default()
            })
            .await;
        if let Err(e) = sent {
            tracing::warn!(error = %e, "made-live mail not sent");
        }
    }
}
