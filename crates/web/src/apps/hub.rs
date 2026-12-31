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
        .route("/hub", get(hub))
        .route("/hub/", get(hub))
        .route("/sso", get(hub))
        .route("/sso/", get(hub))
}

/// A heading and its (href, name, blurb) tiles.
type Section = (&'static str, Vec<(String, &'static str, &'static str)>);

#[derive(Template)]
#[template(path = "app/hub.html")]
struct HubPage {
    nav: Option<Nav>,
    /// (handle, role) when signed in.
    who: Option<(String, &'static str)>,
    sections: Vec<Section>,
    more: Vec<(&'static str, &'static str)>,
    /// A notice that they did not see (`super::notices`).
    notice: bool,
}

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
            ("/chat", "chat", "encrypted chat, IRC and Matrix", false),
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
            (
                "/apps#deckcraft",
                "presentations",
                "new presentation",
                false,
            ),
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
            (
                "/boards",
                "private boards",
                "boards only their members can read",
                false,
            ),
            (
                "/games",
                "games",
                "checkers and more, no account needed",
                false,
            ),
            (
                "/watch",
                "watch",
                "films and shows from members' own Jellyfins",
                false,
            ),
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
const MORE: [(&str, &str, bool, bool); 7] = [
    ("/account", "account", false, false),
    ("/settings", "settings", false, false),
    ("/share", "sharing", false, false),
    ("/support", "support", false, false),
    ("/finances", "co-op finances", false, false),
    ("/board", "old board", false, false),
    ("/admin", "admin", false, true),
];

async fn hub(
    app: App,
    axum::extract::State(state): axum::extract::State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let Some(s) = app.session else {
        let signed_out = crate::util::query_pairs(&uri)
            .iter()
            .any(|(k, v)| k == "signed_out" && v == "1");
        return super::sign_in_page(&app.site, "/sso", signed_out);
    };
    let crew = s.role.is_crew();
    let admin = s.role == n3xu5_core::Role::Admin;
    let sections = SECTIONS
        .iter()
        .map(|(title, tiles)| {
            let forum = s.forum.iter().filter(|_| *title == "community");
            let tiles = forum
                .map(|f| (f.clone(), "forum", "talk with other members"))
                .chain(
                    tiles
                        .iter()
                        .filter(|t| !t.3 || crew)
                        .filter(|t| t.0 != "/watch" || state.0.media.is_some())
                        .map(|t| (t.0.to_string(), t.1, t.2)),
                )
                .collect();
            (*title, tiles)
        })
        .collect();
    let more = MORE
        .iter()
        .filter(|m| (!m.2 || crew) && (!m.3 || admin))
        .map(|m| (m.0, m.1))
        .collect();
    let notice = super::notices::unseen(&state.db().await, s.user_id.0)
        .await
        .unwrap_or_else(|e| {
            tracing::error!(error = %e, "looking for notices failed");
            false
        });
    page(
        StatusCode::OK,
        HubPage {
            who: Some((s.handle.clone(), s.role.as_str())),
            nav: Some(Nav::new(&s, "home")),
            sections,
            more,
            notice,
        }
        .render(),
    )
}
