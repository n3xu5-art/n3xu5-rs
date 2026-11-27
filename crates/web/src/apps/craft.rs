//! `/apps`: every Craft app (`docs/design/OFFICE.md` §7), run from the office host. Apps opened
//! here keep their files on the member's device; `/files` is where they open encrypted ones.

use askama::Template;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;

use super::{App, Nav, page};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/apps", get(apps))
}

/// (key, name, what it does, opens from `/files`).
type Entry = (&'static str, &'static str, &'static str, bool);
const CATALOG: [(&str, &[Entry]); 5] = [
    (
        "documents",
        &[
            ("wordcraft", "WordCraft", "documents", true),
            ("gridcraft", "GridCraft", "spreadsheets", true),
            ("deckcraft", "DeckCraft", "presentations", true),
            ("pdfcraft", "PdfCraft", "read and edit PDFs", true),
        ],
    ),
    (
        "mail and calendar",
        // D-51. Opens local .eml, .mbox, .ics, .vcf and .pst files for now; n3xu5 mail needs
        // JMAP and a key holder first (docs/design/MAILCRAFT.md).
        &[(
            "mailcraft",
            "MailCraft",
            "mail, calendar, contacts and tasks",
            false,
        )],
    ),
    (
        "design",
        &[
            ("photocraft", "PhotoCraft", "photo editing", false),
            (
                "lightcraft",
                "LightCraft",
                "non-destructive photo work",
                false,
            ),
            ("vectorcraft", "VectorCraft", "vector art", false),
            (
                "designcraft",
                "DesignCraft",
                "page and layout design",
                false,
            ),
            (
                "figcraft",
                "FigCraft",
                "interface design and prototypes",
                true,
            ),
            ("cadcraft", "CADCraft", "drafting and CAD", true),
        ],
    ),
    (
        "audio and video",
        &[
            ("filmcraft", "FilmCraft", "video editing", true),
            (
                "soundcraft",
                "SoundCraft",
                "audio recording and mixing",
                false,
            ),
            (
                "effectcraft",
                "EffectCraft",
                "motion graphics and compositing",
                false,
            ),
        ],
    ),
    (
        "3D",
        &[
            (
                "materialcraft",
                "MaterialCraft",
                "node-based materials",
                false,
            ),
            ("texturecraft", "TextureCraft", "3D texture painting", false),
        ],
    ),
];

struct Card {
    key: &'static str,
    name: &'static str,
    what: &'static str,
    href: String,
    from_files: bool,
}

type Group = (&'static str, Vec<Card>);

#[derive(Template)]
#[template(path = "app/apps.html")]
struct AppsPage {
    nav: Option<Nav>,
    groups: Vec<Group>,
}

/// The groups, keeping only the apps this site's office host has.
fn groups(state: &AppState, site: &str) -> Vec<Group> {
    let office = state
        .0
        .office_of
        .iter()
        .find(|(coop, _)| coop.as_str() == site)
        .and_then(|(_, office)| state.0.offices.get(office));
    let Some(office) = office else {
        return Vec::new();
    };
    CATALOG
        .iter()
        .map(|(title, entries)| {
            let cards = entries
                .iter()
                .filter_map(|&(key, name, what, from_files)| {
                    office.apps.get(key).map(|a| Card {
                        key,
                        name,
                        what,
                        href: format!("{}/{key}/{}/", office.origin, a.version),
                        from_files,
                    })
                })
                .collect();
            (*title, cards)
        })
        .filter(|(_, cards): &Group| !cards.is_empty())
        .collect()
}

async fn apps(State(state): State<AppState>, app: App) -> Response {
    let Some(s) = app.session else {
        return super::sign_in(&app.site, "/apps");
    };
    page(
        StatusCode::OK,
        AppsPage {
            groups: groups(&state, app.site.domain()),
            nav: Some(Nav::new(&s, "apps")),
        }
        .render(),
    )
}
