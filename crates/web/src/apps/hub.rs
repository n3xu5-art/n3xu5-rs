//! `/sso`: the signed-in landing page (the reference's `ssoHub`): one tile per app the member's
//! role can use. Signed out, it offers sign-in at the IdP instead of the reference's password form.

use askama::Template;
use axum::Router;
use axum::extract::OriginalUri;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;

use super::{App, Nav, page};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/sso", get(hub))
        .route("/sso/", get(hub))
}

#[derive(Template)]
#[template(path = "app/hub.html")]
struct HubPage {
    nav: Option<Nav>,
    /// (handle, role) when signed in.
    who: Option<(String, &'static str)>,
    tiles: Vec<(&'static str, &'static str, &'static str)>,
}

/// The reference's tiles: (href, name, blurb, crew only, admin only).
const TILES: [(&str, &str, &str, bool, bool); 12] = [
    ("/mail", "mail", "encrypted webmail", false, false),
    ("/files", "files", "encrypted file storage", false, false),
    ("/board", "board", "the forum", false, false),
    // Not in the reference: boards and documents only their members can read (GROUPS.md).
    (
        "/spaces",
        "private spaces",
        "encrypted boards and shared documents",
        false,
        false,
    ),
    (
        "/chat",
        "chat",
        "encrypted chat, IRC and Matrix",
        true,
        false,
    ),
    ("/cal", "calendar", "events and RSVPs", false, false),
    (
        "/project",
        "projects",
        "the projects you crew on",
        false,
        false,
    ),
    (
        "/finances",
        "finances",
        "public co-op accounts",
        false,
        false,
    ),
    ("/support", "support", "open a ticket", false, false),
    (
        "/account",
        "account",
        "password, keys, settings",
        false,
        false,
    ),
    // Not in the reference: the one page that lists every setting (RS-81).
    (
        "/settings",
        "settings",
        "display, sign-in, recovery",
        false,
        false,
    ),
    (
        "/admin",
        "admin",
        "invites, grants, mail routing",
        false,
        true,
    ),
];

async fn hub(app: App, OriginalUri(uri): OriginalUri) -> Response {
    let Some(s) = app.session else {
        let signed_out = uri.query().is_some_and(|q| {
            url::form_urlencoded::parse(q.as_bytes()).any(|(k, v)| k == "signed_out" && v == "1")
        });
        return super::sign_in_page(&app.site, "/sso", signed_out);
    };
    let crew = s.role.is_crew();
    let admin = s.role == n3xu5_core::Role::Admin;
    let tiles = TILES
        .iter()
        .filter(|t| (!t.3 || crew) && (!t.4 || admin))
        .map(|t| (t.0, t.1, t.2))
        .collect();
    page(
        StatusCode::OK,
        HubPage {
            who: Some((s.handle.clone(), s.role.as_str())),
            nav: Some(Nav::new(&s, "home")),
            tiles,
        }
        .render(),
    )
}
