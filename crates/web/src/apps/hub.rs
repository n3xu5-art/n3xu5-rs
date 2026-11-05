//! `/sso`: the signed-in landing page (the reference's `ssoHub`): the apps the member's role can use,
//! grouped, everyday ones first. Signed out, it offers sign-in at the IdP instead of the reference's password form.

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
        .route("/games", get(games))
}

/// A heading and its (href, name, blurb) tiles.
type Section = (
    &'static str,
    Vec<(&'static str, &'static str, &'static str)>,
);

#[derive(Template)]
#[template(path = "app/hub.html")]
struct HubPage {
    nav: Option<Nav>,
    /// (handle, role) when signed in.
    who: Option<(String, &'static str)>,
    sections: Vec<Section>,
    more: Vec<(&'static str, &'static str)>,
}

/// Where the forum lives (Lemmy, `docs/TEST-DEPLOY.md`).
pub const FORUM_URL: &str = "https://forum.n3xu5.art";

/// (href, name, blurb, crew only). Grouped by what people came to do, with the everyday apps
/// first; the reference's flat list buried them among the co-op's paperwork.
type Tile = (&'static str, &'static str, &'static str, bool);
const SECTIONS: [(&str, &[Tile]); 3] = [
    (
        "everyday",
        &[
            ("/mail", "mail", "encrypted webmail", false),
            ("/drive", "drive", "your encrypted files", false),
            ("/cal", "calendar", "events and RSVPs", false),
            ("/chat", "chat", "encrypted chat, IRC and Matrix", true),
        ],
    ),
    (
        "make",
        &[
            ("/drive#new-document", "documents", "new document", false),
            (
                "/drive#new-spreadsheet",
                "spreadsheets",
                "new spreadsheet",
                false,
            ),
            ("/apps#deckcraft", "presentations", "DeckCraft", false),
            ("/apps#pdfcraft", "PDFs", "read and edit PDFs", false),
            (
                "/apps",
                "all apps",
                "photo, design, video, audio, CAD and 3D",
                false,
            ),
        ],
    ),
    (
        "community",
        &[
            (FORUM_URL, "forum", "talk with other members", false),
            (
                "/boards",
                "private boards",
                "boards only their members can read",
                false,
            ),
            ("/games", "games", "play in your browser", false),
            ("/project", "projects", "the projects you crew on", false),
            (
                "/credits",
                "credits",
                "the people whose work this stands on",
                false,
            ),
        ],
    ),
];

/// The quiet row under the apps: (href, name, crew only, admin only).
const MORE: [(&str, &str, bool, bool); 6] = [
    ("/account", "account", false, false),
    ("/settings", "settings", false, false),
    ("/support", "support", false, false),
    ("/finances", "co-op finances", false, false),
    ("/board", "old board", false, false),
    ("/admin", "admin", false, true),
];

#[derive(Template)]
#[template(path = "app/games.html")]
struct GamesPage {
    nav: Option<Nav>,
}

async fn games(app: App) -> Response {
    let Some(s) = app.session else {
        return super::sign_in(&app.site, "/games");
    };
    page(
        StatusCode::OK,
        GamesPage {
            nav: Some(Nav::new(&s, "games")),
        }
        .render(),
    )
}

async fn hub(app: App, OriginalUri(uri): OriginalUri) -> Response {
    let Some(s) = app.session else {
        let signed_out = uri.query().is_some_and(|q| {
            url::form_urlencoded::parse(q.as_bytes()).any(|(k, v)| k == "signed_out" && v == "1")
        });
        return super::sign_in_page(&app.site, "/sso", signed_out);
    };
    let crew = s.role.is_crew();
    let admin = s.role == n3xu5_core::Role::Admin;
    let sections = SECTIONS
        .iter()
        .map(|(title, tiles)| {
            let tiles = tiles
                .iter()
                .filter(|t| !t.3 || crew)
                .map(|t| (t.0, t.1, t.2))
                .collect();
            (*title, tiles)
        })
        .collect();
    let more = MORE
        .iter()
        .filter(|m| (!m.2 || crew) && (!m.3 || admin))
        .map(|m| (m.0, m.1))
        .collect();
    page(
        StatusCode::OK,
        HubPage {
            who: Some((s.handle.clone(), s.role.as_str())),
            nav: Some(Nav::new(&s, "home")),
            sections,
            more,
        }
        .render(),
    )
}
