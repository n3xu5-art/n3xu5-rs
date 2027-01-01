//! The co-op's own apps on a site that signs in through the IdP (RS-23 … RS-33): the shared
//! page shell, the session extractor, and one module per area.
//!
//! Every page goes through the reference's `htmlDoc` shell, ported here as
//! `templates/app/base.html`: the same style block (copied byte for byte into
//! `templates/app/style.css`), the same top nav for signed-in members, and the reference's page
//! headers. Sessions are the site's own `n3xu5_session`, started by `/auth/callback` (RS-22g); an
//! app never sees a password.

use askama::Template;
use axum::Router;
use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

use n3xu5_core::words;

use crate::error::AppError;
use crate::headers::page_headers;
use crate::rp::RpSite;
use crate::session::{Session, Stage, lookup};
use crate::state::AppState;

/// Unwraps a helper's `Result<T, Box<Response>>` (`groups::gate`, `groups::session`), or
/// returns the boxed response from the handler. Visible to every app module below.
macro_rules! try_r {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(r) => return Ok(*r),
        }
    };
}

pub mod account;
pub mod admin;
pub mod admin_inbox;
pub mod admin_members;
pub mod admin_tickets;
pub mod board;
pub mod calendar;
pub mod canary;
pub mod chat;
pub mod collection;
pub mod commons;
pub mod conquest;
pub mod craft;
pub mod drive;
mod drive_tree;
pub mod export;
pub mod file_links;
pub mod files;
pub mod finances;
pub mod friends;
pub mod games;
pub mod group_drive;
pub mod groups;
pub mod hub;
pub mod intimate;
pub mod invite;
pub mod js;
pub mod jsdate;
mod kids;
pub mod landlord;
pub mod learn;
pub mod mail;
pub mod mail_send;
pub mod news;
pub mod notices;
pub mod place;
pub mod podcast_lists;
pub mod podcast_mine;
pub mod podcasts;
pub mod policy;
pub mod project;
pub mod results;
pub mod rows;
pub mod safety;
pub mod sealed_cal;
pub mod settings;
pub mod share;
pub mod site_hosts;
pub mod site_pages;
pub mod sites;
pub mod sneakernet;
pub mod spare_key;
pub mod support;
pub mod uploads;
pub mod watch;

pub fn routes(limits: &crate::limits::Limits) -> Router<AppState> {
    Router::new()
        .merge(hub::routes())
        .merge(craft::routes())
        .merge(drive::routes())
        .merge(file_links::routes())
        .merge(group_drive::routes())
        .merge(games::routes())
        .merge(sneakernet::routes())
        .merge(board::routes())
        .merge(support::routes())
        .merge(finances::routes())
        .merge(account::routes())
        .merge(admin::routes())
        .merge(admin_members::routes())
        .merge(admin_tickets::routes())
        .merge(admin_inbox::routes())
        .merge(spare_key::routes())
        .merge(sealed_cal::routes())
        .merge(project::routes())
        .merge(calendar::routes())
        .merge(chat::routes())
        .merge(files::routes())
        .merge(groups::routes(limits))
        .merge(mail::routes())
        .merge(mail_send::routes())
        .merge(settings::routes())
        .merge(share::routes())
        .merge(policy::routes())
        .merge(intimate::routes())
        .merge(canary::routes())
        .merge(learn::routes())
        .merge(news::routes())
        .merge(safety::routes())
        .merge(sites::routes(limits))
        .merge(site_pages::routes())
        .merge(watch::routes())
        .merge(podcasts::routes())
        .merge(podcast_lists::routes())
        .merge(podcast_mine::routes())
        .merge(invite::routes())
        .merge(kids::routes())
        .merge(export::routes())
}

/// The bar on every signed-in page, with the current section marked. Shorter than the
/// reference's `appNav`: the rest is on the home page.
pub struct Nav {
    pub items: Vec<(&'static str, String)>,
    pub active: &'static str,
    pub handle: String,
    /// The member's date preferences (RS-91), as the `<meta name="n3xu5-dates">` JSON.
    pub dates: String,
    /// The member's choice of look (RS-101), a preset name or empty for the site's own.
    pub theme: &'static str,
    /// The member's text size (RS-106), a preset name or empty for the stylesheet's own.
    pub text_size: &'static str,
}

impl Nav {
    pub fn new(s: &Session, active: &'static str) -> Nav {
        let mut items: Vec<(&'static str, String)> = [
            ("home", "/hub"),
            (words::MAIL, "/mail"),
            (words::DRIVE, "/drive"),
            ("apps", "/apps"),
            (words::CALENDAR, "/cal"),
        ]
        .map(|(label, href)| (label, href.to_string()))
        .into();
        items.push(("chat", "/chat".to_string()));
        if let Some(forum) = &s.forum {
            items.push(("forum", forum.clone()));
        }
        items.push(("games", "/games".to_string()));
        items.push(("learn", "/learn".to_string()));
        items.push((words::ACCOUNT, "/account".to_string()));
        Nav {
            items,
            active,
            handle: s.handle.clone(),
            dates: serde_json::json!({
                "date_format": s.date_format,
                "time_zone": s.time_zone,
                "calendar_system": s.calendar_system,
                "numerals": s.numerals,
                "clock_24h": s.clock_24h,
            })
            .to_string(),
            theme: s.theme.name(),
            text_size: s.text_size.name(),
        }
    }
}

/// The reference's `escHtml`: `& < > " '` → `&amp; &lt; &gt; &quot; &#39;`. Use it on every
/// value interpolated into HTML built with `format!` (askama's own escaping writes `&#38;`
/// etc., which isn't byte-identical to the reference).
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[derive(askama::Template)]
#[template(path = "app/doc.html")]
struct Doc<'a> {
    title: &'a str,
    body: &'a str,
    scripts: &'a str,
    nav: Option<Nav>,
}

/// The page a form POST gets when its `Origin` isn't this site: a 403 in the usual shell. The
/// check itself (`origin_ok`) stays at each route.
pub fn bad_origin(title: &str, sess: Option<&Session>) -> Response {
    doc(
        title,
        "<p class=\"err\">bad origin</p>",
        StatusCode::FORBIDDEN,
        sess,
        "",
    )
}

/// The reference's `htmlDoc(title, body, status, {}, sess, scripts)`: the shell around `body`
/// (already-escaped HTML), with the nav when `sess` is given. The active nav entry is the
/// reference's `NAV_TITLE_MAP[title] || title`.
pub fn doc(
    title: &str,
    body: &str,
    status: StatusCode,
    sess: Option<&Session>,
    scripts: &str,
) -> Response {
    let active: &'static str = match title {
        "webmail" => "mail",
        "crew board" => "board",
        "chat" => "chat",
        "calendar" => words::CALENDAR,
        "account" => "account",
        "admin" => "admin",
        "home" => "home",
        "drive" => "drive",
        "mail" => "mail",
        "files" => "files",
        "board" => "board",
        "project" => "project",
        "finances" => "finances",
        "support" => "support",
        "learn" | "OpenCampus charter" => "learn",
        _ => "",
    };
    // The reference interpolates `escHtml(title)` into <title>; askama's escaping differs.
    let title_html = esc(title);
    page(
        status,
        Doc {
            title: &title_html,
            body,
            scripts,
            nav: sess.map(|s| Nav::new(s, active)),
        }
        .render(),
    )
}

/// The reference's JSON-API gate for an app endpoint: a POST that isn't `application/json`
/// gets `415 {"error":"json only"}` (with the `SameSite=Strict` session cookie, this is the API's
/// CSRF defence). `None` means go ahead.
pub fn json_only(headers: &axum::http::HeaderMap) -> Option<Response> {
    let ct = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let essence = ct
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    (essence != "application/json")
        .then(|| AppError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "json only").into_response())
}

/// [`json_only`], then signed in or `401 {"error":"no session"}`: the opening of every JSON POST
/// that a member makes. Use it with `try_r!`.
pub(crate) fn json_session<'a>(
    app: &'a App,
    headers: &axum::http::HeaderMap,
) -> Result<&'a Session, Box<Response>> {
    if let Some(r) = json_only(headers) {
        return Err(Box::new(r));
    }
    app.session.as_ref().ok_or_else(|| {
        Box::new(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response())
    })
}

/// JavaScript's `encodeURIComponent`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(char::from(b)),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The reference's `redirectCookie(location)` without a cookie: a `303` to `location`.
pub fn redirect(location: &str) -> Response {
    crate::util::see_other(location)
}

/// A rendered app page with the reference's page headers.
pub fn page(status: StatusCode, html: Result<String, askama::Error>) -> Response {
    match html {
        Ok(body) => (status, page_headers(), body).into_response(),
        Err(e) => AppError::Internal(format!("template: {e}")).into_response(),
    }
}

#[derive(askama::Template)]
#[template(path = "app/signin.html")]
struct SignInPage<'a> {
    nav: Option<Nav>,
    idp: &'a str,
    login: String,
    /// Just signed out of this site (`/sso?signed_out=1`).
    signed_out: bool,
}

/// What a signed-out member sees on any app page: a way to sign in at the IdP. The reference
/// shows its password form here; the port never does (RS-22g).
/// `path` is the page itself, and the member comes back to it.
pub fn sign_in(site: &RpSite, path: &str) -> Response {
    sign_in_page(site, path, false)
}

/// [`sign_in`], optionally with the "you're signed out of this site" notice.
pub fn sign_in_page(site: &RpSite, path: &str, signed_out: bool) -> Response {
    page(
        StatusCode::OK,
        SignInPage {
            nav: None,
            idp: site.idp_domain(),
            login: crate::rp::login_link(path),
            signed_out,
        }
        .render(),
    )
}

/// The request is for a site that signs in through an IdP, with the member's session if they
/// have one. Elsewhere (the IdP itself, a persona site without apps) the app routes are 404s.
pub struct App {
    pub site: RpSite,
    pub session: Option<Session>,
}

impl FromRequestParts<AppState> for App {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<App, AppError> {
        App::at(parts, state, Stage::Full).await
    }
}

/// [`App`] for the pages under `/watch`, which are also open to an account an invitation made and
/// nobody has finished ([`Stage::Watch`]). No other page may take it.
pub struct Watcher(pub App);

impl FromRequestParts<AppState> for Watcher {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Watcher, AppError> {
        Ok(Watcher(App::at(parts, state, Stage::Watch).await?))
    }
}

impl App {
    async fn at(parts: &mut Parts, state: &AppState, stage: Stage) -> Result<App, AppError> {
        let site = RpSite::from_request_parts(parts, state).await?;
        let mut session = lookup(
            &state.db().await,
            &parts.headers,
            &state.0.cookie_name,
            stage,
        )
        .await
        .map_err(AppError::from)?;
        if let Some(s) = &mut session {
            s.forum = state
                .0
                .config
                .tenants
                .iter()
                .find(|t| t.domain.as_str() == site.domain())
                .and_then(|t| t.forum.clone());
        }
        Ok(App { site, session })
    }

    /// A sentence pointing at this site's forum, or nothing if it has none.
    pub fn site_forum(&self) -> String {
        self.session
            .as_ref()
            .and_then(|s| s.forum.as_deref())
            .map_or(String::new(), |f| {
                format!(
                    " For open talk, there's the <a href=\"{}\">forum</a>.",
                    esc(f)
                )
            })
    }
}

/// A page whose work is done by scripts says this in a browser that has them off, such as Tor
/// Browser at its safest level.
const NO_SCRIPTS: &str = "<noscript><p class=\"note\">Scripts are off in this browser, so it can't open your keys here. You can download your messages in <a href=\"/mail\">mail</a> and your files in <a href=\"/files\">files</a>, and open them with your own tools. To get the pages that need no scripts each time, press \"disable JavaScript\" in <a href=\"/account\">account</a>.</p></noscript>";

/// Encryption with nothing to set up (D-27, D-32, `/unlock.mjs`). A member with no keys yet
/// gets them made in the browser; one with keys has them opened from this device without a
/// prompt, so the form below only ever appears on a device that doesn't hold them.
pub fn unlock_panel(sess: &Session) -> String {
    if sess.data_pubkey.as_deref().is_none_or(str::is_empty) {
        return format!(
            "{NO_SCRIPTS}<div class=\"panel\" id=\"unlock\" data-state=\"setup\" role=\"status\"></div>
<script src=\"/unlock.mjs\" type=\"module\"></script>"
        );
    }
    format!(
        "{NO_SCRIPTS}<div class=\"panel\" id=\"unlock\" data-state=\"locked\" hidden>
<div id=\"unlock-form\" hidden>
<p>This device doesn't have your encryption keys yet.</p>
<label for=\"unlock-pass\">your password</label>
<input type=\"password\" id=\"unlock-pass\" autocomplete=\"current-password\">
<button id=\"unlock-go\" type=\"button\">{}</button>
<span id=\"unlock-status\" class=\"hint\" role=\"status\"></span>
<p class=\"hint\">Your recovery phrase or your own passphrase works here too. If none of them do, sign in on the device you first used.</p>
</div>
</div>
<script src=\"/unlock.mjs\" type=\"module\"></script>",
        words::UNLOCK
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esc_matches_the_reference_esc_html() {
        assert_eq!(
            esc(r#"<a href="x">Tom & Jerry's</a>"#),
            "&lt;a href=&quot;x&quot;&gt;Tom &amp; Jerry&#39;s&lt;/a&gt;"
        );
        assert_eq!(esc("plain ✓"), "plain ✓");
    }
}
