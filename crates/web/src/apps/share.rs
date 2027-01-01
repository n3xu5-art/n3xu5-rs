//! The share sheet (RS-145 step 4, D-57, `docs/design/SHARING.md`): one page for every kind of thing
//! a member shares, saying who can see it and stopping any of it. `/share` lists everything of
//! theirs that is open to someone, and what others opened to them.
//!
//! - `/share/{kind}/{id}` is one thing's sheet: `event`, `page` (by its slug, `_home` for the
//!   homepage), `site`, `draft` (a site version) or `feed` (`me`, the member's private calendar feed).
//! - Every form works without JavaScript. Opening a thing to anyone, to every member or by link asks
//!   first, in one line that says who will see it. Stopping never asks (SHARING §2.3 rule 2).
//! - Who may do what is `crate::access`, asked again on every request, and every change goes through it.
//!   Nobody gets here by being an admin. A thing that isn't theirs and one that doesn't exist answer the
//!   same 404.
//! - A link's secret is shown on the answer that makes it and never again: only its SHA-256 is kept.
//! - `/s/{secret}` is where an event's link leads. A page's link leads to the member's own address
//!   (`crate::user_pages`), because a page may run scripts and mustn't share an origin with the co-op.
//! - `/share/read/{handle}/{slug}` shows a page to a member it was shared with. That page is someone
//!   else's HTML on the co-op's origin, so it sits in a frame with an empty `sandbox`: no scripts, no
//!   forms, no cookies.
//!
//! Drive's files and groups keep their own sharing, which is their encryption (SHARING §5). The links of a
//! file in My Drive are made in Drive ([`super::file_links`]). Its sheet, `/share/file/{id}`, lists and stops them.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use sqlx::SqlitePool;

use super::{App, account, calendar, esc, file_links, safety, sealed_cal, site_hosts, sites};
use crate::access::{self, Caller, Grantee, Kind, NewLink, ObjectRef, Role, Share};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::Bucket;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;
use crate::util::{form_pairs, is_form};
use crate::{ClientIp, user_pages};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/share", get(overview))
        .route("/share/leave", post(leave))
        .route("/share/read/{handle}/{slug}", get(read_page))
        .route("/share/{kind}/{id}", get(sheet_get).post(sheet_post))
        .route("/s/{secret}", get(by_link))
        .route("/s/{secret}/event.ics", get(by_link_ics))
}

const DAY: i64 = 86_400;
/// How long a link may last (SHARING §4.1): days, and how the form says it.
const LASTS: [(i64, &str); 5] = [
    (1, "1 day"),
    (7, "7 days"),
    (30, "30 days"),
    (90, "90 days"),
    (365, "1 year"),
];
/// Whether a link may last this many days.
pub(super) fn lasts(days: i64) -> bool {
    LASTS.iter().any(|(d, _)| *d == days)
}

/// The homepage's slug is empty, which a path can't say. Reserved: no page can take it (`save_page`).
const HOME: &str = "_home";
/// Things of one kind the overview lists.
const LISTED: i64 = 200;

fn now() -> i64 {
    access::now()
}

fn when(t: i64) -> String {
    format!("{} UTC", super::mail::minute(t))
}

fn html(sess: &Session, body: &str, status: StatusCode) -> Response {
    let mut r = super::doc("sharing", body, status, Some(sess), "");
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn not_found(sess: &Session) -> Response {
    html(
        sess,
        "<h1>Not found</h1><p>There's no such thing of yours to share.</p><p><a href=\"/share\">What you share</a></p>",
        StatusCode::NOT_FOUND,
    )
}

fn login(path: &str) -> Response {
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("return", path)
        .finish();
    super::redirect(&format!("/share/login?{q}"))
}

// ── who can see it, in words ─────────────────────────────────────────────────────────────

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Who a thing is open to, widest first. `private` is what to say when nobody else is. When it names
/// people who always see the thing ("only the people on bakery"), they are in every answer.
pub(super) fn audience(shares: &[Share], now: i64, private: &str) -> String {
    let of = |g: &str| {
        shares
            .iter()
            .filter(|s| s.grantee == g && s.live(now) && !s.unanswered())
            .count()
    };
    if of("anyone") > 0 {
        return "public".into();
    }
    let mut who = Vec::new();
    if of("members") > 0 {
        who.push("every member".to_string());
    }
    if of("link") > 0 {
        who.push("anyone with the link".to_string());
    }
    if of("group") > 0 {
        who.push(count(of("group"), "group", "groups"));
    }
    if of("person") > 0 {
        who.push(count(of("person"), "person", "people"));
    }
    if !who.is_empty() && of("members") == 0 {
        let always = private
            .strip_prefix("only ")
            .filter(|p| p.starts_with("the "));
        who.extend(always.map(String::from));
    }
    match who.split_last() {
        None => private.to_string(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Who sees an event nobody shared.
pub(super) fn event_private(project: &str) -> String {
    if project.starts_with("me:") {
        "only you".into()
    } else {
        format!("only the people on {project}")
    }
}

// ── the thing a sheet is about ───────────────────────────────────────────────────────────

struct Thing {
    obj: ObjectRef,
    /// The sheet's path.
    path: String,
    title: String,
    private: String,
    /// The member's own role on it.
    role: Role,
    /// A site's host, always one of its owners: that isn't a share to count or to stop.
    host: Option<i64>,
    /// Why nothing about it can change now (a report is being dealt with).
    stuck: Option<&'static str>,
    /// Hidden after a report: its shares stay, and open nothing.
    hidden: bool,
    back: (String, &'static str),
}

impl Thing {
    /// Whether the member may change who sees it. On a shared calendar, whoever may write there may
    /// also make an event public or stop that, as the calendar has always let them; people and links
    /// are its maker's. A draft's links belong to everyone who works on the site.
    fn manages(&self) -> bool {
        self.role >= Role::Manage || matches!(self.obj, ObjectRef::SiteVersion(_))
    }

    fn is_event_or_page(&self) -> bool {
        matches!(self.obj, ObjectRef::Event(_) | ObjectRef::Page { .. })
    }

    fn may_stop(&self, s: &Share, me: i64) -> bool {
        match &self.obj {
            ObjectRef::Event(_) if s.grantee == "anyone" => true,
            // Anyone may leave a site.
            ObjectRef::Site(_) if s.grantee_id == Some(me) => true,
            _ => self.manages(),
        }
    }

    fn is_host(&self, s: &Share) -> bool {
        s.grantee == "person" && self.host.is_some() && s.grantee_id == self.host
    }
}

pub(super) const STUCK: &str =
    "This can't be changed right now, because of a report about it. Write to support.";

/// The thing at `/share/{kind}/{id}`, when the member may at least write to it.
async fn find(
    db: &SqlitePool,
    sess: &Session,
    kind: &str,
    id: &str,
) -> Result<Option<Thing>, AppError> {
    let me = sess.user_id.0;
    let num = || id.parse::<i64>().ok().filter(|n| *n > 0);
    let obj = match kind {
        "event" => num().map(ObjectRef::Event),
        "site" => num().map(ObjectRef::Site),
        "draft" => num().map(ObjectRef::SiteVersion),
        "feed" => (id == "me").then_some(ObjectRef::Feed(me)),
        "file" => num().map(ObjectRef::DriveFile),
        "page" => Some(ObjectRef::Page {
            user: me,
            slug: if id == HOME { String::new() } else { id.into() },
        }),
        _ => None,
    };
    let Some(obj) = obj else { return Ok(None) };
    let role = access::role(db, Caller::Member(me), &obj, now()).await?;
    let Some(role) = role.filter(|r| *r >= Role::Write) else {
        return Ok(None);
    };
    let site_stuck = async |site: i64| -> Result<Option<&'static str>, AppError> {
        Ok(safety::site_held(db, site).await?.then_some(STUCK))
    };
    let (mut host, mut hidden) = (None, false);
    let (title, private, stuck, back) = match &obj {
        ObjectRef::Event(e) => {
            let (title, project): (String, String) =
                sqlx::query_as("SELECT title, project FROM events WHERE id = ?")
                    .bind(e)
                    .fetch_one(db)
                    .await?;
            let back = ("/cal/?view=list".to_string(), "your calendar");
            (title, event_private(&project), None, back)
        }
        ObjectRef::Page { user, slug } => {
            let title: String =
                sqlx::query_scalar("SELECT title FROM user_pages WHERE user_id = ? AND slug = ?")
                    .bind(user)
                    .bind(slug)
                    .fetch_one(db)
                    .await?;
            let stuck = safety::held(db, *user, slug).await?.then_some(STUCK);
            hidden = safety::hidden(db, *user, slug).await?;
            let back = ("/account".to_string(), "your pages");
            (page_title(&title, slug), "only you".into(), stuck, back)
        }
        ObjectRef::Site(s) => {
            let (name, owner): (String, i64) =
                sqlx::query_as("SELECT name, host_user FROM sites WHERE id = ?")
                    .bind(s)
                    .fetch_one(db)
                    .await?;
            host = Some(owner);
            hidden = safety::site_hidden(db, *s).await?;
            let back = (format!("/sites/{s}"), "the site");
            (name, "only its people".into(), site_stuck(*s).await?, back)
        }
        ObjectRef::SiteVersion(v) => {
            let (site, name): (i64, String) = sqlx::query_as(
                "SELECT s.id, s.name FROM site_versions v JOIN sites s ON s.id = v.site_id WHERE v.id = ?",
            )
            .bind(v)
            .fetch_one(db)
            .await?;
            hidden = safety::site_hidden(db, site).await?;
            (
                format!("{name}, version {v}"),
                "only the site's people".into(),
                site_stuck(site).await?,
                (format!("/sites/{site}"), "the site"),
            )
        }
        ObjectRef::DriveFile(f) => {
            let slug = safety::file_hold_slug(*f);
            let stuck = safety::held(db, me, &slug).await?.then_some(STUCK);
            hidden = safety::hidden(db, me, &slug).await?;
            let back = ("/drive".to_string(), "your drive");
            (A_FILE.into(), "only you".into(), stuck, back)
        }
        ObjectRef::Feed(_) | ObjectRef::Calendar(_) => (
            "your private calendar feed".into(),
            "nobody: it's off".into(),
            None,
            ("/cal/?view=list#feed".to_string(), "your calendar"),
        ),
    };
    Ok(Some(Thing {
        path: format!("/share/{kind}/{id}"),
        obj,
        title,
        private,
        role,
        host,
        stuck,
        hidden,
        back,
    }))
}

/// A file's name is encrypted, and this page also works with scripts off.
const A_FILE: &str = "a file in your drive";

fn page_title(title: &str, slug: &str) -> String {
    match (title, slug) {
        ("", "") => "homepage".into(),
        ("", slug) => slug.into(),
        (title, _) => title.into(),
    }
}

fn slug_path(slug: &str) -> &str {
    if slug.is_empty() { HOME } else { slug }
}

// ── the sheet ────────────────────────────────────────────────────────────────────────────

/// What the page says about what just happened.
#[derive(Default)]
struct Said {
    ok: String,
    err: String,
    /// A new link's address, shown this once.
    link: Option<String>,
}

async fn sheet_get(
    app: App,
    State(state): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(login(&format!("/share/{kind}/{id}")));
    };
    let db = state.db().await;
    match find(&db, &sess, &kind, &id).await? {
        Some(t) => sheet(&state, &db, &sess, app.site.domain(), &t, Said::default()).await,
        None => Ok(not_found(&sess)),
    }
}

/// The member's own groups, each named by who is in it: a group's own name is encrypted, and only
/// its members' browsers can read it.
async fn groups(db: &SqlitePool, me: i64) -> Result<BTreeMap<i64, String>, AppError> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT g.id, u.handle FROM groups g
           JOIN key_group_members m ON m.group_id = g.id JOIN users u ON u.id = m.user_id
          WHERE g.owner_id = ?1 AND u.id != ?1 ORDER BY g.id, u.handle COLLATE NOCASE",
    )
    .bind(me)
    .fetch_all(db)
    .await?;
    let mut people: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for (g, handle) in rows {
        people.entry(g).or_default().push(handle);
    }
    Ok(people
        .into_iter()
        .map(|(g, who)| {
            let first = who.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            let more = who.len().saturating_sub(3);
            let name = if more > 0 {
                format!("{first} and {more} more")
            } else {
                first
            };
            (g, format!("your group with {name}"))
        })
        .collect())
}

fn who_is(s: &Share, groups: &BTreeMap<i64, String>) -> String {
    match s.grantee.as_str() {
        "anyone" => "Anyone on the internet".into(),
        "members" => "Every member of n3xu5".into(),
        "link" if s.label.is_empty() => "Anyone with the link".into(),
        "link" => format!("Anyone with the link “{}”", esc(&s.label)),
        "group" => s
            .grantee_id
            .and_then(|g| groups.get(&g))
            .map_or_else(|| "A group".into(), |g| esc(g)),
        _ => esc(s.handle.as_deref().unwrap_or("someone")),
    }
}

fn may(t: &Thing, s: &Share) -> &'static str {
    match (&t.obj, s.grantee.as_str(), s.role.as_str()) {
        (ObjectRef::Site(_), "person", "manage") => "an owner: makes it live, chooses its people",
        (ObjectRef::Site(_), "person", _) => "an editor: makes drafts, asks to go live",
        (_, _, "comment") => "sees it and leaves notes",
        (ObjectRef::Feed(_), ..) => "reads every event you can see",
        _ => "sees it",
    }
}

async fn sheet(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    coop: &str,
    t: &Thing,
    said: Said,
) -> Result<Response, AppError> {
    let now = now();
    let me = sess.user_id.0;
    let shares = access::shares_on(db, &t.obj).await?;
    let groups = groups(db, me).await?;
    let path = esc(&t.path);
    // Whoever may write to an event but didn't make it sees how many people it's open to, not who.
    let names = t.manages() || !matches!(t.obj, ObjectRef::Event(_));

    let mut body = format!("<h1>who can see “{}”</h1>", esc(&t.title));
    if !said.ok.is_empty() {
        body.push_str(&format!(
            "<p class=\"ok\" role=\"status\">{}</p>",
            esc(&said.ok)
        ));
    }
    if !said.err.is_empty() {
        body.push_str(&format!(
            "<p class=\"err\" role=\"alert\">{}</p>",
            esc(&said.err)
        ));
    }
    if let Some(link) = &said.link {
        body.push_str(&format!(
            "<div class=\"panel\"><p>Your new link:</p><p><code>{}</code></p>\
             <p class=\"err\">Copy it now: it's shown only this once. We keep only a fingerprint of it, so nobody can read it back, us included.</p></div>",
            esc(link)
        ));
    }
    let counted: Vec<Share> = shares.iter().filter(|s| !t.is_host(s)).cloned().collect();
    body.push_str(&format!(
        "<p>Now: <strong>{}</strong>.</p>",
        esc(&audience(&counted, now, &t.private))
    ));
    if let Some(why) = t.stuck {
        body.push_str(&format!("<p class=\"err\">{why}</p>"));
    } else if t.hidden {
        body.push_str(
            "<p class=\"err\">It's hidden after a report, so nobody can open it now.</p>",
        );
    }
    if let Some(at) = address(state, sess, coop, t, &shares).await? {
        body.push_str(&at);
    }

    // Each share, with the way to stop it.
    let mut rows = String::new();
    let mut stoppable = 0;
    for s in shares
        .iter()
        .filter(|s| names || s.grantee == "anyone" || s.grantee_id == Some(me))
    {
        let until = match (s.expires_at, s.accepted_at) {
            (Some(e), _) if e <= now => format!("ended {}", when(e)),
            (Some(e), _) => format!("until {}", when(e)),
            (None, None) if matches!(t.obj, ObjectRef::Site(_)) && s.grantee == "person" => {
                "invited, hasn't answered".into()
            }
            _ => String::new(),
        };
        let host = t.is_host(s);
        let button = if host {
            "<span class=\"hint\">the host</span>".to_string()
        } else if t.stuck.is_none() && t.may_stop(s, me) {
            stoppable += 1;
            let word = match (&t.obj, s.grantee.as_str()) {
                (ObjectRef::Site(_), "person") if s.grantee_id == Some(me) => "leave",
                (ObjectRef::Site(_), "anyone") => "take it offline",
                _ if !s.live(now) => "remove",
                _ => "stop",
            };
            let renew = if s.grantee == "link"
                && t.manages()
                && !matches!(t.obj, ObjectRef::DriveFile(_))
            {
                format!(
                    " <form method=\"post\" action=\"{path}\" class=\"bare\" style=\"display:inline\"><input type=\"hidden\" name=\"do\" value=\"link\"><input type=\"hidden\" name=\"instead\" value=\"{}\"><input type=\"hidden\" name=\"label\" value=\"{}\"><input type=\"hidden\" name=\"role\" value=\"{}\"><button>new link instead</button></form>",
                    s.token(),
                    esc(&s.label),
                    esc(&s.role)
                )
            } else {
                String::new()
            };
            format!(
                "<form method=\"post\" action=\"{path}\" class=\"bare\" style=\"display:inline\"><input type=\"hidden\" name=\"do\" value=\"stop\"><input type=\"hidden\" name=\"share\" value=\"{}\"><button>{word}</button></form>{renew}",
                s.token()
            )
        } else {
            String::new()
        };
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{until}</td><td>{button}</td></tr>",
            who_is(s, &groups),
            may(t, s),
        ));
    }
    if !rows.is_empty() {
        body.push_str(&format!(
            "<table class=\"stack\"><tr><th scope=\"col\">who</th><th scope=\"col\">may</th><th scope=\"col\">until</th><th scope=\"col\"></th></tr>{rows}</table>"
        ));
    }
    if stoppable > 1 && t.manages() && !matches!(t.obj, ObjectRef::Site(_)) {
        body.push_str(&format!(
            "<form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"do\" value=\"stop-all\"><button>stop all of it</button></form>"
        ));
    }

    if t.stuck.is_none() {
        body.push_str(&openers(db, t, &shares, &groups).await?);
    }
    body.push_str(&format!(
        "<p><a href=\"{}\">← {}</a> · <a href=\"/share\">everything you share</a></p>",
        esc(&t.back.0),
        t.back.1
    ));
    Ok(html(sess, &body, StatusCode::OK))
}

/// Where people the thing is open to find it.
async fn address(
    state: &AppState,
    sess: &Session,
    coop: &str,
    t: &Thing,
    shares: &[Share],
) -> Result<Option<String>, AppError> {
    let open = |g: &str| shares.iter().any(|s| s.grantee == g);
    let origin = state.origin(coop);
    Ok(match &t.obj {
        ObjectRef::Event(id) if open("anyone") => Some(format!(
            "<p class=\"hint\">Anyone can add it to a calendar from <code>{}</code>.</p>",
            esc(&format!("{origin}/cal/event/{id}.ics"))
        )),
        ObjectRef::Event(_) if open("members") || open("person") || open("group") => Some(
            "<p class=\"hint\">The members you share it with find it on their own calendar.</p>"
                .into(),
        ),
        ObjectRef::Page { slug, .. } => {
            let own = state.own_origin(&format!("{}.{coop}", sess.handle));
            let public = if slug.is_empty() {
                format!("{own}/")
            } else {
                format!("{own}/p/{slug}")
            };
            let read = format!("/share/read/{}/{}", sess.handle, slug_path(slug));
            Some(if open("anyone") {
                format!(
                    "<p class=\"hint\">It's at <a href=\"{0}\">{0}</a>.</p>",
                    esc(&public)
                )
            } else if open("members") || open("person") || open("group") {
                format!(
                    "<p class=\"hint\">The members you share it with read it at <a href=\"{}\">{}</a>. People you named also find it under <em>sharing</em>.</p>",
                    esc(&read),
                    esc(&format!("{origin}{read}"))
                )
            } else {
                format!(
                    "<p class=\"hint\"><a href=\"{}\">Look at it as a member would →</a></p>",
                    esc(&read)
                )
            })
        }
        ObjectRef::DriveFile(_) => Some(
            "<p class=\"hint\">Only your browser can read its name. To see which file it is, or to make a link, press <em>share</em> beside the file in <a href=\"/drive\">your drive</a>.</p>".into(),
        ),
        _ => None,
    })
}

/// The forms that open a thing to more people.
async fn openers(
    db: &SqlitePool,
    t: &Thing,
    shares: &[Share],
    groups: &BTreeMap<i64, String>,
) -> Result<String, AppError> {
    let open = |g: &str| shares.iter().any(|s| s.grantee == g);
    let path = esc(&t.path);
    let form = |act: &str, inner: &str| {
        format!(
            "<form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"do\" value=\"{act}\">{inner}</form>"
        )
    };
    let mut out = String::new();
    let public = form(
        "public",
        "<button>make it public…</button><p class=\"hint\">Anyone on the internet can see it.</p>",
    );
    if !t.manages() {
        // On a calendar with others: its people choose public or not, its maker the rest.
        if matches!(t.obj, ObjectRef::Event(_)) && !open("anyone") {
            out.push_str("<h2>open it to more people</h2>");
            out.push_str(&public);
        }
        return Ok(out);
    }
    if matches!(t.obj, ObjectRef::DriveFile(_)) {
        return Ok(out);
    }
    out.push_str("<h2>open it to more people</h2>");
    if let ObjectRef::Site(id) = &t.obj {
        out.push_str(&form(
            "people",
            "<label for=\"handles\">invite someone by handle</label> <input id=\"handles\" name=\"handles\" required autocapitalize=\"none\" spellcheck=\"false\"> \
             <label for=\"role\">they will be</label> <select id=\"role\" name=\"role\"><option value=\"editor\">an editor</option><option value=\"owner\">an owner</option></select> \
             <button>invite</button>\
             <p class=\"hint\">They accept on their own sites page. Editors make drafts and ask; owners also make versions live and choose the site's people.</p>",
        ));
        if !open("anyone") {
            out.push_str(&format!(
                "<p class=\"hint\">The site isn't public. To make it public, make one of its versions live on <a href=\"/sites/{id}\">the site's page</a>.</p>"
            ));
        }
        return Ok(out);
    }
    if t.is_event_or_page() {
        out.push_str(&form(
            "people",
            "<label for=\"handles\">members, by handle</label> <input id=\"handles\" name=\"handles\" required autocapitalize=\"none\" spellcheck=\"false\" placeholder=\"ana, bo\"> \
             <button>share with them</button>\
             <p class=\"hint\">They can see it, not change it.</p>",
        ));
        let more: String = groups
            .iter()
            .filter(|(g, _)| {
                !shares
                    .iter()
                    .any(|s| s.grantee == "group" && s.grantee_id == Some(**g))
            })
            .map(|(g, name)| format!("<option value=\"{g}\">{}</option>", esc(name)))
            .collect();
        if !more.is_empty() {
            out.push_str(&form(
                "group",
                &format!(
                    "<label for=\"group\">one of your groups</label> <select id=\"group\" name=\"group\">{more}</select> \
                     <button>share with the group</button>\
                     <p class=\"hint\">Whoever joins the group later sees it too, and whoever leaves stops seeing it.</p>"
                ),
            ));
        }
    }
    if link_refused(db, t).await?.is_none() {
        let feed = matches!(t.obj, ObjectRef::Feed(_));
        let days: String = LASTS
            .iter()
            .map(|(d, name)| {
                format!(
                    "<option value=\"{d}\"{}>{name}</option>",
                    if *d == default_days(&t.obj) {
                        " selected"
                    } else {
                        ""
                    }
                )
            })
            .collect();
        let role = if matches!(t.obj, ObjectRef::SiteVersion(_)) {
            "<label for=\"role\">whoever has it</label> <select id=\"role\" name=\"role\"><option value=\"comment\">sees it and leaves notes</option><option value=\"read\">only sees it</option></select> "
        } else {
            ""
        };
        out.push_str(&form(
            "link",
            &format!(
                "<label for=\"label\">name of a new link{}</label> <input id=\"label\" name=\"label\" maxlength=\"80\" placeholder=\"{}\"> \
                 <label for=\"days\">it works for</label> <select id=\"days\" name=\"days\">{days}</select> {role}\
                 <button>make a link…</button>\
                 <p class=\"hint\">Name it after who gets it, so you know which one to stop.{}</p>",
                if feed { ", one for each calendar app" } else { "" },
                if feed { "my phone" } else { "for the printer" },
                if matches!(t.obj, ObjectRef::SiteVersion(_)) {
                    " WebCraft's own “new link” stops every link to the draft."
                } else {
                    ""
                }
            ),
        ));
    }
    if t.is_event_or_page() {
        if !open("members") && !open("anyone") {
            out.push_str(&form(
                "members",
                "<button>share it with every member…</button>",
            ));
        }
        if !open("anyone") {
            out.push_str(&public);
        }
    }
    Ok(out)
}

/// Days a new link lasts unless its maker says otherwise. A subscription that stops unannounced is
/// worse than a long one, which the sheet lists and can stop (SHARING §4.1).
fn default_days(obj: &ObjectRef) -> i64 {
    if matches!(obj, ObjectRef::Feed(_)) {
        365
    } else {
        90
    }
}

/// Why the thing can't have a link, if it can't.
async fn link_refused(db: &SqlitePool, t: &Thing) -> Result<Option<&'static str>, AppError> {
    Ok(match &t.obj {
        ObjectRef::Site(_) | ObjectRef::Calendar(_) => {
            Some("A site has an address, not a link. Its drafts have links.")
        }
        // The key must go into the link, and only the member's own device has it.
        ObjectRef::DriveFile(_) => Some("Make the link in your drive."),
        ObjectRef::SiteVersion(v) => {
            let state: Option<String> =
                sqlx::query_scalar("SELECT state FROM site_versions WHERE id = ?")
                    .bind(v)
                    .fetch_optional(db)
                    .await?;
            (state.as_deref() != Some("draft"))
                .then_some("Only a finished draft that isn't closed can have a link.")
        }
        _ => None,
    })
}

// ── changing it ──────────────────────────────────────────────────────────────────────────

/// A `POST`'s form, or the page that refuses it.
fn form(
    sess: &Session,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<BTreeMap<String, String>, Box<Response>> {
    if !origin_ok(headers) || !is_form(headers) {
        return Err(Box::new(html(
            sess,
            "<p class=\"err\">That form didn't come from this site.</p>",
            StatusCode::FORBIDDEN,
        )));
    }
    Ok(form_pairs(body).into_iter().collect())
}

/// The one-line question before a thing is opened to people its owner can't list.
fn confirm(
    sess: &Session,
    t: &Thing,
    f: &BTreeMap<String, String>,
    ask: &str,
    yes: &str,
) -> Response {
    let fields: String = f
        .iter()
        .filter(|(k, _)| k.as_str() != "confirm")
        .map(|(k, v)| {
            format!(
                "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
                esc(k),
                esc(v)
            )
        })
        .collect();
    html(
        sess,
        &format!(
            "<h1>“{}”</h1><p>{ask}</p><form method=\"post\" action=\"{path}\">{fields}\
             <input type=\"hidden\" name=\"confirm\" value=\"yes\"><button>{yes}</button></form>\
             <p><a href=\"{path}\">No, leave it as it is</a></p>",
            esc(&t.title),
            path = esc(&t.path)
        ),
        StatusCode::OK,
    )
}

async fn sheet_post(
    app: App,
    State(state): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(login(&format!("/share/{kind}/{id}")));
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let coop = app.site.domain();
    let db = state.db().await;
    let Some(t) = find(&db, &sess, &kind, &id).await? else {
        return Ok(not_found(&sess));
    };
    let get = |k: &str| f.get(k).map_or("", |v| v.trim());
    let sure = get("confirm") == "yes";
    let mut said = Said::default();
    let title = esc(&t.title);
    match get("do") {
        _ if t.stuck.is_some() => {}
        "stop" => said = stop(&db, &sess, &t, get("share")).await?,
        "stop-all" if t.manages() && !matches!(t.obj, ObjectRef::Site(_)) => {
            let shares = access::shares_on(&db, &t.obj).await?;
            let mut tx = db.begin().await?;
            for s in shares {
                access::revoke(&mut tx, &t.obj, &s).await?;
            }
            tx.commit().await?;
            said.ok = format!(
                "Stopped. Now: {}.{}",
                t.private,
                unsealed(&db, &sess, &t).await?
            );
        }
        "public" if t.is_event_or_page() => {
            if matches!(t.obj, ObjectRef::Page { .. })
                && !account::may_publish(&state, &db, sess.user_id.0).await?
            {
                said.err = NOT_OPEN.into();
            } else if !sure {
                let ask = if matches!(t.obj, ObjectRef::Event(_)) {
                    format!(
                        "Anyone on the internet will be able to see “{title}”, and it will be on every member's calendar."
                    )
                } else {
                    format!(
                        "Anyone on the internet will be able to read “{title}”, search engines included. Copies they make stay after you stop it."
                    )
                };
                return Ok(confirm(&sess, &t, &f, &ask, "Yes, make it public"));
            } else {
                open(&db, &sess, &t, Grantee::Anyone).await?;
                said.ok = "It's public now.".into();
            }
        }
        "members" if t.manages() && t.is_event_or_page() => {
            if !sure {
                let ask = if matches!(t.obj, ObjectRef::Event(_)) {
                    format!("Every member of n3xu5 will see “{title}” on their calendar.")
                } else {
                    format!("Every member of n3xu5 will be able to read “{title}”.")
                };
                return Ok(confirm(
                    &sess,
                    &t,
                    &f,
                    &ask,
                    "Yes, share it with every member",
                ));
            }
            open(&db, &sess, &t, Grantee::Members).await?;
            said.ok = "Every member can see it now.".into();
        }
        "group" if t.manages() && t.is_event_or_page() => {
            let group = get("group").parse::<i64>().unwrap_or(0);
            if groups(&db, sess.user_id.0).await?.contains_key(&group) {
                open(&db, &sess, &t, Grantee::Group(group)).await?;
                said.ok = "The group can see it now.".into();
            } else {
                said.err = "That isn't one of your groups.".into();
            }
        }
        "people"
            if t.manages() && !matches!(t.obj, ObjectRef::Feed(_) | ObjectRef::SiteVersion(_)) =>
        {
            said = people(&db, &sess, &t, get("handles"), get("role")).await?;
        }
        "link" if t.manages() => {
            if let Some(why) = link_refused(&db, &t).await? {
                said.err = why.into();
            } else if matches!(t.obj, ObjectRef::Page { .. })
                && !account::may_publish(&state, &db, sess.user_id.0).await?
            {
                said.err = NOT_OPEN.into();
            } else {
                let days = get("days").parse::<i64>().ok();
                let days = days
                    .filter(|d| lasts(*d))
                    .unwrap_or_else(|| default_days(&t.obj));
                let expires_at = now() + days * DAY;
                if !sure {
                    let what = if matches!(t.obj, ObjectRef::Feed(_)) {
                        "every event you can see, private ones too".to_string()
                    } else {
                        format!("“{title}”")
                    };
                    let instead = if get("instead").is_empty() {
                        ""
                    } else {
                        " The old link stops working at once."
                    };
                    let ask = format!(
                        "Anyone you send the link to, and anyone they send it to, will be able to see {what} until {}, or until you stop it.{instead}",
                        when(expires_at)
                    );
                    return Ok(confirm(&sess, &t, &f, &ask, "Yes, make the link"));
                }
                said = link(&state, &db, &sess, coop, &t, &f, expires_at).await?;
            }
        }
        _ => said.err = "You can't do that here.".into(),
    }
    // Stopping may have closed it to them too: a site they left.
    match find(&db, &sess, &kind, &id).await? {
        Some(t) => sheet(&state, &db, &sess, coop, &t, said).await,
        None => Ok(super::redirect(
            &t.back.0.replace(&format!("/sites/{id}"), "/sites"),
        )),
    }
}

const NOT_OPEN: &str = "Public pages aren't open yet to accounts made without an invite: they open once automated abuse-image checks are in place (see /terms).";

async fn open(db: &SqlitePool, sess: &Session, t: &Thing, to: Grantee) -> Result<bool, AppError> {
    let mut conn = db.acquire().await?;
    Ok(access::grant(&mut conn, &t.obj, to, Role::Read, sess.user_id.0).await?)
}

async fn stop(db: &SqlitePool, sess: &Session, t: &Thing, token: &str) -> Result<Said, AppError> {
    let mut said = Said::default();
    let share = access::shares_on(db, &t.obj)
        .await?
        .into_iter()
        .find(|s| s.token() == token);
    let Some(s) = share else {
        said.ok = "That was stopped already.".into();
        return Ok(said);
    };
    if t.is_host(&s) {
        said.err = "The host is always an owner.".into();
        return Ok(said);
    }
    if !t.may_stop(&s, sess.user_id.0) {
        said.err = "Only an owner can do that.".into();
        return Ok(said);
    }
    let mut tx = db.begin().await?;
    access::revoke(&mut tx, &t.obj, &s).await?;
    tx.commit().await?;
    said.ok = match (&t.obj, s.grantee.as_str()) {
        (ObjectRef::Site(_), "anyone") => {
            "The site is offline. Its versions are kept: you can put one back.".into()
        }
        (_, "link") => "That link doesn't work any more.".into(),
        (ObjectRef::Site(_), "person") => format!(
            "{} doesn't work on the site any more. The draft links they made have stopped too.",
            s.handle.as_deref().unwrap_or("That person")
        ),
        (_, "person") => format!(
            "You stopped sharing it with {}.",
            s.handle.as_deref().unwrap_or("them")
        ),
        _ => "Stopped.".into(),
    };
    said.ok.push_str(unsealed(db, sess, t).await?);
    Ok(said)
}

/// What to add when an event of the member's own calendar has just become private, and their private
/// events are sealed: this one isn't until their browser does it.
async fn unsealed(db: &SqlitePool, sess: &Session, t: &Thing) -> Result<&'static str, AppError> {
    let open = matches!(t.obj, ObjectRef::Event(_))
        && t.private == "only you"
        && sealed_cal::is_on(db, sess.user_id.0).await?
        && !access::shares_on(db, &t.obj)
            .await?
            .iter()
            .any(|s| s.live(now()));
    Ok(if open {
        " It's private now, but not sealed: open your sealed calendar to finish."
    } else {
        ""
    })
}

/// Share with members by handle; on a site, invite them.
async fn people(
    db: &SqlitePool,
    sess: &Session,
    t: &Thing,
    handles: &str,
    role: &str,
) -> Result<Said, AppError> {
    let site = matches!(t.obj, ObjectRef::Site(_));
    let role = if site && role == "owner" {
        Role::Manage
    } else {
        Role::Write
    };
    let (mut now_can, mut already, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
    for handle in handles
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|h| h.trim_start_matches('@'))
        .filter(|h| !h.is_empty())
        .take(50)
    {
        let who: Option<(i64, String)> = sqlx::query_as(
            "SELECT id, handle FROM users
              WHERE handle = ? COLLATE NOCASE AND disabled = 0 AND unfinished = 0",
        )
        .bind(handle)
        .fetch_optional(db)
        .await?;
        let Some((id, handle)) = who else {
            unknown.push(handle.to_string());
            continue;
        };
        let new = id != sess.user_id.0 && {
            let mut conn = db.acquire().await?;
            access::grant(&mut conn, &t.obj, Grantee::Person(id), role, sess.user_id.0).await?
        };
        if new {
            now_can.push(handle);
        } else {
            already.push(handle);
        }
    }
    let mut said = Said::default();
    if !now_can.is_empty() {
        let who = now_can.join(", ");
        said.ok = if site {
            format!("Invited {who}. They'll see it on their sites page.")
        } else {
            format!("Shared with {who}.")
        };
    }
    if !already.is_empty() {
        said.err = format!("Already on it: {}. ", already.join(", "));
    }
    if !unknown.is_empty() {
        said.err
            .push_str(&format!("No member is called {}.", unknown.join(", ")));
    }
    if now_can.is_empty() && said.err.is_empty() {
        said.err = "Type at least one handle.".into();
    }
    Ok(said)
}

async fn link(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    coop: &str,
    t: &Thing,
    f: &BTreeMap<String, String>,
    expires_at: i64,
) -> Result<Said, AppError> {
    let mut said = Said::default();
    let secret = sites::new_secret();
    let label: String = f
        .get("label")
        .map_or("", |l| l.trim())
        .chars()
        .take(80)
        .collect();
    let comment = matches!(t.obj, ObjectRef::SiteVersion(_))
        && f.get("role").map(String::as_str) != Some("read");
    let instead = f.get("instead").map_or("", String::as_str);
    let old = access::shares_on(db, &t.obj)
        .await?
        .into_iter()
        .find(|s| s.grantee == "link" && s.token() == instead);
    if old.is_none() && !instead.is_empty() {
        said.err = "That link was stopped already. Nothing new was made.".into();
        return Ok(said);
    }
    // One transaction: the old link never works beside the one that replaces it, and never stops
    // without it.
    let mut tx = db.begin().await?;
    if let Some(old) = &old {
        access::revoke(&mut tx, &t.obj, old).await?;
    }
    let new = NewLink {
        hash: &sha256_hex(&secret),
        label: &label,
        role: if comment { Role::Comment } else { Role::Read },
        expires_at,
        by: sess.user_id.0,
        sealed: None,
    };
    let limits = &state.0.config.limits.shares;
    if !access::add_link(&mut tx, &t.obj, &new, limits, now()).await? {
        tx.rollback().await?;
        if let Some(why) = link_refused(db, t).await? {
            said.err = why.into();
            return Ok(said);
        }
        said.err = format!(
            "That's as many links as there can be: {} to one thing, {} of yours in all. Stop one first.",
            limits.links_per_object, limits.links_per_member
        );
        return Ok(said);
    }
    tx.commit().await?;
    said.ok = format!("The link works until {}.", when(expires_at));
    said.link = Some(match &t.obj {
        ObjectRef::Feed(_) => format!("{}/cal/me/{secret}.ics", state.origin(coop)),
        ObjectRef::SiteVersion(_) => sites::draft_url(state, &secret, coop),
        ObjectRef::Page { .. } => format!(
            "{}/s/{secret}",
            state.own_origin(&format!("{}.{coop}", sess.handle))
        ),
        _ => format!("{}/s/{secret}", state.origin(coop)),
    });
    Ok(said)
}

// ── /share ───────────────────────────────────────────────────────────────────────────────

async fn overview(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(login("/share"));
    };
    overview_page(&state.db().await, &sess, "").await
}

async fn overview_page(db: &SqlitePool, sess: &Session, said: &str) -> Result<Response, AppError> {
    let me = sess.user_id.0;
    let now = now();
    // Everything of theirs with a share that works; a site's host isn't one of its shares.
    let own: Vec<(String, String, String, i64, String)> = sqlx::query_as(
        "SELECT * FROM (SELECT 'event' AS kind, CAST(e.id AS TEXT) AS id, e.title AS title, e.id AS n,
                              e.project AS project
             FROM events e WHERE e.created_by = ?1 AND EXISTS (SELECT 1 FROM shares s
               WHERE s.object_kind = 'event' AND s.object_id = CAST(e.id AS TEXT)
                 AND (s.expires_at IS NULL OR s.expires_at > ?2)) ORDER BY e.starts_at DESC LIMIT ?3)
         UNION ALL SELECT * FROM (SELECT 'page', p.slug, p.title, p.rowid, ''
             FROM user_pages p WHERE p.user_id = ?1 AND EXISTS (SELECT 1 FROM shares s
               WHERE s.object_kind = 'page' AND s.object_id = ?1 || ':' || p.slug
                 AND (s.expires_at IS NULL OR s.expires_at > ?2)) ORDER BY p.slug LIMIT ?3)
         UNION ALL SELECT * FROM (SELECT 'site', CAST(t.id AS TEXT), t.name, t.id, ''
             FROM sites t WHERE t.host_user = ?1 AND EXISTS (SELECT 1 FROM shares s
               WHERE s.object_kind = 'site' AND s.object_id = CAST(t.id AS TEXT)
                 AND NOT (s.grantee = 'person' AND s.grantee_id = ?1)) ORDER BY t.name LIMIT ?3)
         UNION ALL SELECT * FROM (SELECT 'draft', CAST(v.id AS TEXT), t.name || ', version ' || v.id, v.id, ''
             FROM site_versions v JOIN sites t ON t.id = v.site_id
            WHERE EXISTS (SELECT 1 FROM shares s WHERE s.object_kind = 'site_version'
                 AND s.object_id = CAST(v.id AS TEXT) AND s.expires_at > ?2
                 AND (t.host_user = ?1 OR (s.created_by = ?1 AND EXISTS (SELECT 1 FROM shares w
                       WHERE w.object_kind = 'site' AND w.object_id = CAST(t.id AS TEXT)
                         AND w.grantee = 'person' AND w.grantee_id = ?1 AND w.accepted_at IS NOT NULL)))) ORDER BY v.id DESC LIMIT ?3)
         UNION ALL SELECT * FROM (SELECT 'file', CAST(f.id AS TEXT), '', f.id, ''
             FROM user_files f WHERE f.user_id = ?1 AND f.deleted_at IS NULL AND EXISTS (SELECT 1 FROM shares s
               WHERE s.object_kind = 'drive_file' AND s.object_id = CAST(f.id AS TEXT)
                 AND s.expires_at > ?2) ORDER BY f.id DESC LIMIT ?3)
         UNION ALL SELECT 'feed', 'me', 'your private calendar feed', 0, ''
             WHERE EXISTS (SELECT 1 FROM shares s WHERE s.object_kind = 'feed'
                 AND s.object_id = CAST(?1 AS TEXT) AND s.expires_at > ?2)",
    )
    .bind(me)
    .bind(now)
    .bind(LISTED)
    .fetch_all(db)
    .await?;
    let mut mine = String::new();
    for (kind, id, title, n, project) in &own {
        let (obj, id, title) = match kind.as_str() {
            "event" => (ObjectRef::Event(*n), id.as_str(), title.clone()),
            "site" => (ObjectRef::Site(*n), id.as_str(), title.clone()),
            "draft" => (ObjectRef::SiteVersion(*n), id.as_str(), title.clone()),
            "feed" => (ObjectRef::Feed(me), "me", title.clone()),
            "file" => (ObjectRef::DriveFile(*n), id.as_str(), A_FILE.into()),
            _ => {
                let obj = ObjectRef::Page {
                    user: me,
                    slug: id.clone(),
                };
                (obj, slug_path(id), page_title(title, id))
            }
        };
        let mut shares = access::shares_on(db, &obj).await?;
        if kind == "site" {
            shares.retain(|s| s.grantee_id != Some(me));
        }
        let private = match kind.as_str() {
            "event" => event_private(project),
            "site" => "only its people".into(),
            "draft" => "only the site's people".into(),
            _ => "only you".into(),
        };
        mine.push_str(&format!(
            "<tr><td>{kind}</td><td>{}</td><td>{}</td><td><a href=\"/share/{kind}/{}\">see or stop</a></td></tr>",
            esc(&title),
            esc(&audience(&shares, now, &private)),
            esc(id)
        ));
    }

    // What others opened to them by name, or to a group they're in.
    let theirs: Vec<(String, i64, i64, bool, String, String, String)> = sqlx::query_as(
        "SELECT s.object_kind, s.id, s.created_at, s.grantee = 'person', o.handle,
                COALESCE(e.title, p.title), COALESCE(p.slug, '')
           FROM shares s
           LEFT JOIN events e ON s.object_kind = 'event' AND s.object_id = CAST(e.id AS TEXT)
           LEFT JOIN user_pages p ON s.object_kind = 'page'
                 AND s.object_id = p.user_id || ':' || p.slug
           JOIN users o ON o.id = COALESCE(e.created_by, p.user_id)
          WHERE s.object_kind IN ('event', 'page') AND o.id != ?1 AND o.disabled = 0
            AND (s.expires_at IS NULL OR s.expires_at > ?2)
            AND ((s.grantee = 'person' AND s.grantee_id = ?1)
                 OR (s.grantee = 'group' AND EXISTS (SELECT 1 FROM key_group_members m
                       WHERE m.group_id = s.grantee_id AND m.user_id = ?1)))
          ORDER BY s.created_at DESC, s.id DESC LIMIT ?3",
    )
    .bind(me)
    .bind(now)
    .bind(LISTED)
    .fetch_all(db)
    .await?;
    let mut from_others = String::new();
    for (kind, id, created, by_name, handle, title, slug) in &theirs {
        let (href, title) = if kind == "page" {
            (
                format!("/share/read/{handle}/{}", slug_path(slug)),
                page_title(title, slug),
            )
        } else {
            ("/cal/?view=list".to_string(), title.clone())
        };
        let leave = if *by_name {
            format!(
                "<form method=\"post\" action=\"/share/leave\" class=\"bare\" style=\"display:inline\"><input type=\"hidden\" name=\"share\" value=\"{id}.{created}\"><button>remove it for me</button></form>"
            )
        } else {
            "<span class=\"hint\">through a group</span>".into()
        };
        from_others.push_str(&format!(
            "<tr><td>{kind}</td><td><a href=\"{}\">{}</a></td><td>{}</td><td>{leave}</td></tr>",
            esc(&href),
            esc(&title),
            esc(handle)
        ));
    }
    let table = |rows: String, who: &str, none: &str| {
        if rows.is_empty() {
            format!("<p>{none}</p>")
        } else {
            format!(
                "<table class=\"stack\"><tr><th scope=\"col\">what</th><th scope=\"col\">name</th><th scope=\"col\">{who}</th><th scope=\"col\"></th></tr>{rows}</table>"
            )
        }
    };
    let body = format!(
        "<h1>sharing</h1>{}
<h2>what you share</h2>
{}
<p class=\"hint\">Everything else of yours is private. To share something, use <em>share</em> beside it on your <a href=\"/cal/?view=list\">calendar</a>, your <a href=\"/account\">pages</a> or your <a href=\"/sites\">sites</a>. Files are shared in your <a href=\"/drive\">drive</a>, where they stay encrypted. Folders that you share with members are only there.</p>
<h2>shared with you</h2>
{}
<p class=\"hint\">Invitations to work on a site are on <a href=\"/sites\">your sites page</a>.</p>",
        if said.is_empty() {
            String::new()
        } else {
            format!("<p class=\"ok\" role=\"status\">{}</p>", esc(said))
        },
        table(mine, "who can see it", "Nothing of yours is open to anyone else."),
        table(from_others, "from", "Nothing yet."),
    );
    Ok(html(sess, &body, StatusCode::OK))
}

/// Take something out of one's own view: the person a share is for may always end it.
async fn leave(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(login("/share"));
    };
    let f = match form(&sess, &headers, &body) {
        Ok(f) => f,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let token = f.get("share").map_or("", String::as_str);
    let said = match access::given_to(&db, sess.user_id.0, token).await? {
        Some((obj, share)) => {
            access::revoke(&mut *db.acquire().await?, &obj, &share).await?;
            "Removed. You can still see it if it's public, or shared with every member or a group you're in."
        }
        None => "That was gone already.",
    };
    overview_page(&db, &sess, said).await
}

// ── reading what a share opens ───────────────────────────────────────────────────────────

/// A member's page, for a member who may read it: its owner, or someone it was shared with.
async fn read_page(
    app: App,
    State(state): State<AppState>,
    Path((handle, slug)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let Some(sess) = app.session else {
        return Ok(login(&format!("/share/read/{handle}/{slug}")));
    };
    let db = state.db().await;
    let slug = if slug == HOME { "" } else { slug.as_str() };
    let owner: Option<(i64, String)> = sqlx::query_as(
        "SELECT id, handle FROM users WHERE handle = ? COLLATE NOCASE AND disabled = 0",
    )
    .bind(&handle)
    .fetch_optional(&db)
    .await?;
    let Some((user, handle)) = owner else {
        return Ok(not_found(&sess));
    };
    let page = user_pages::read(&state, &db, user, slug, Caller::of(Some(&sess))).await?;
    let page = match page {
        user_pages::Read::Page(p) => p,
        user_pages::Read::Unavailable => {
            return Ok(html(
                &sess,
                "<p class=\"err\">This page is unavailable while a report about it is dealt with.</p>",
                StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            ));
        }
        user_pages::Read::No => return Ok(not_found(&sess)),
    };
    let mine = user == sess.user_id.0;
    let title = page_title(&page.title, slug);
    let body = format!(
        "<style>.wrap{{max-width:980px}}.shared-page{{width:100%;height:80vh;border:1px solid var(--border);background:#14110F}}</style>\
         <p class=\"hint\">{} Scripts, forms, and pictures from other sites don't work here. {}</p>\
         <iframe class=\"shared-page\" sandbox=\"\" title=\"{}\" srcdoc=\"{}\"></iframe>",
        if mine {
            "Your page, as a member you share it with sees it.".to_string()
        } else {
            format!("{} shares this page with you.", esc(&handle))
        },
        if mine {
            format!(
                "<a href=\"/share/page/{}\">who can see it →</a>",
                esc(slug_path(slug))
            )
        } else {
            "<a href=\"/share\">← shared with you</a>".into()
        },
        esc(&title),
        esc(&page.document(&title))
    );
    Ok(html(&sess, &body, StatusCode::OK))
}

/// Limited, looked up, and answered with the headers of a link, whatever the answer.
async fn event_link(state: &AppState, ip: &str, secret: &str, origin: &str, ics: bool) -> Response {
    let found = async {
        if !state.limiters().await.allow(Bucket::SiteRead, ip) {
            return Ok(AppError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many requests. Please slow down and try again in a minute.",
            )
            .into_response());
        }
        let db = state.db().await;
        let id = access::link_target(&db, Kind::Event, &sha256_hex(secret), now()).await?;
        let page = match id.and_then(|id| id.parse::<i64>().ok()) {
            Some(id) => calendar::by_link(&db, id, secret, origin, ics).await?,
            None if !ics => file_links::page(state, secret).await?,
            None => None,
        };
        Ok::<_, AppError>(page.unwrap_or_else(|| {
            super::doc(
                "not found",
                "<h1>Not found</h1><p>This link doesn't work. It may have ended, or whoever sent it stopped it.</p>",
                StatusCode::NOT_FOUND,
                None,
                "",
            )
        }))
    };
    let mut r = found.await.unwrap_or_else(IntoResponse::into_response);
    site_hosts::draft_headers(r.headers_mut());
    r
}

async fn by_link(
    app: App,
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(secret): Path<String>,
) -> Response {
    let origin = state.origin(app.site.domain());
    event_link(&state, &ip, &secret, &origin, false).await
}

async fn by_link_ics(
    app: App,
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(secret): Path<String>,
) -> Response {
    let origin = state.origin(app.site.domain());
    event_link(&state, &ip, &secret, &origin, true).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(grantee: &str, expires_at: Option<i64>) -> Share {
        Share {
            id: 1,
            grantee: grantee.into(),
            grantee_id: None,
            handle: None,
            role: "read".into(),
            label: String::new(),
            expires_at,
            created_at: 0,
            accepted_at: None,
        }
    }

    #[test]
    fn the_audience_names_everyone_and_forgets_ended_links() {
        let say = |s: &[Share]| audience(s, 100, "only you");
        assert_eq!(say(&[]), "only you");
        assert_eq!(say(&[share("link", Some(100))]), "only you");
        assert_eq!(say(&[share("link", Some(101))]), "anyone with the link");
        assert_eq!(say(&[share("person", None)]), "1 person");
        assert_eq!(
            say(&[
                share("person", None),
                share("person", None),
                share("link", Some(101)),
                share("members", None),
            ]),
            "every member, anyone with the link and 2 people"
        );
        assert_eq!(
            say(&[share("person", None), share("anyone", None)]),
            "public"
        );
        let crew = |s: &[Share]| audience(s, 100, &event_private("bakery"));
        assert_eq!(crew(&[]), "only the people on bakery");
        assert_eq!(
            crew(&[share("person", None)]),
            "1 person and the people on bakery"
        );
        assert_eq!(crew(&[share("members", None)]), "every member");
    }
}
