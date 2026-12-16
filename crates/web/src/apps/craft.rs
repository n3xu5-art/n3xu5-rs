//! `/apps`: every Craft app (`docs/design/OFFICE.md` §7), run from the office host. Apps opened
//! here keep their files on the member's device; `/files` is where they open encrypted ones.
//!
//! `/apps/mailcraft`: MailCraft with the member's n3xu5 mail (`docs/design/JMAP.md` §4). The page
//! frames it through the office relay and answers its token requests (`/apps/mailcraft.mjs`).

use askama::Template;
use axum::Router;
use axum::extract::{Extension, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::{App, Nav, esc, page};
use crate::Tenant;
use crate::error::AppError;
use crate::office::OfficeSite;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/apps", get(apps))
        .route("/apps/mailcraft", get(mailcraft))
        .route("/apps/mailcraft.mjs", get(mailcraft_module))
}

/// This site's office host, if it has one.
fn office_of<'a>(state: &'a AppState, site: &str) -> Option<&'a OfficeSite> {
    state
        .0
        .office_of
        .iter()
        .find(|(coop, _)| coop.as_str() == site)
        .and_then(|(_, office)| state.0.offices.get(office))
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
        // D-51. Lists n3xu5 mail through JMAP from `/apps/mailcraft` (JMAP.md §4); opening it
        // needs the page key holder next (docs/design/MAILCRAFT.md). Local files open as before.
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
    let Some(office) = office_of(state, site) else {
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
                        // MailCraft opens around the member's own mail (JMAP.md §4).
                        href: if key == "mailcraft" {
                            "/apps/mailcraft".to_string()
                        } else {
                            format!("{}/{key}/{}/", office.origin, a.version)
                        },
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

/// MailCraft framed through the office relay, named the member's address in the relay's
/// fragment. With JavaScript off there's nothing to frame: the page says so and links MailCraft
/// on its own (local files only).
async fn mailcraft(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: App,
) -> Result<Response, AppError> {
    let Some(s) = app.session else {
        return Ok(super::sign_in(&app.site, "/apps/mailcraft"));
    };
    let Some((office, version)) = office_of(&state, app.site.domain())
        .and_then(|o| o.apps.get("mailcraft").map(|a| (o, a.version.as_str())))
    else {
        return Err(AppError::not_found());
    };
    let alone = format!("{}/mailcraft/{version}/", office.origin);
    if !s.js_enabled {
        let body = format!(
            "<h1>MailCraft</h1>
<p class=\"note\">MailCraft shows your n3xu5 mail only with JavaScript on for your account (see <a href=\"/account\">account</a>). It can still open mail files on your device on <a href=\"{}\" target=\"_blank\" rel=\"noopener\">its own</a>.</p>",
            esc(&alone)
        );
        return Ok(super::doc("mailcraft", &body, StatusCode::OK, Some(&s), ""));
    }
    let address = format!(
        "{}@{}",
        s.handle,
        crate::jmap::session::mail_domain(&state, &t)
    );
    let body = format!(
        "<h1>MailCraft</h1>
<p class=\"sub\" id=\"mailcraft-note\" role=\"status\">Your n3xu5 mail, listed in MailCraft. Messages stay encrypted: MailCraft can't open them yet. <a href=\"{alone}\" target=\"_blank\" rel=\"noopener\">Open MailCraft on its own</a> for mail files on your device.</p>
<iframe id=\"mailcraft\" title=\"MailCraft\" data-office=\"{office}\" src=\"{office}/relay.html?app=mailcraft&amp;v={version}#account={address}\" allow=\"clipboard-read; clipboard-write; fullscreen\" style=\"width:100%;height:80vh;border:0\"></iframe>
<script src=\"/apps/mailcraft.mjs\" type=\"module\"></script>",
        alone = esc(&alone),
        office = esc(&office.origin),
        version = esc(version),
        address = esc(&address),
    );
    let mut r = super::doc("mailcraft", &body, StatusCode::OK, Some(&s), "");
    if let Ok(v) = HeaderValue::from_str(&format!(
        "{}; frame-src {}",
        crate::headers::PAGE_CSP,
        office.origin
    )) {
        r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    }
    Ok(r)
}

/// The co-op side of MailCraft's token requests.
async fn mailcraft_module() -> Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../static-pages/mailcraft.mjs"),
    )
        .into_response()
}
