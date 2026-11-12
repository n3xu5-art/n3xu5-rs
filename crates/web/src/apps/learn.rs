//! `/learn` (Nova, 2026-11-12; `docs/design/LEARN.md`): the stack explained as courses, public,
//! no account needed.
//!
//! - `/learn`: the index, two sections. **Docs** lists the courses in `static/learn/COURSES.json`
//!   (live, work in progress). **OpenCampus** links its charter: until a project is live, its
//!   core document is the only thing published about it.
//! - `/learn/opencampus`: the charter, rendered from `static-pages/opencampus-charter.md` (a copy
//!   of `WebDev/opencampus/docs/CHARTER.md`, refreshed when that one changes).
//! - `/learn/<slug>/` and `/learn/<slug>/<file>`: a course's own files, served only when the slug
//!   is in `COURSES.json` and the file is one it lists. Nothing else under `static/` is reachable.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use serde::Deserialize;

use super::{App, esc};
use crate::error::AppError;
use crate::state::AppState;

const CHARTER: &str = include_str!("../../static-pages/opencampus-charter.md");

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/learn", get(index))
        .route("/learn/", get(|| async { Redirect::permanent("/learn") }))
        .route("/learn/opencampus", get(charter))
        .route("/learn/{slug}", get(course_root))
        .route("/learn/{slug}/", get(course_index))
        .route("/learn/{slug}/{file}", get(course_file))
}

#[derive(Deserialize)]
struct Courses {
    courses: Vec<Course>,
}

#[derive(Deserialize)]
struct Course {
    slug: String,
    title: String,
    summary: String,
    /// `repo@commit` the course describes, so a stale course shows.
    built_from: String,
    /// The files served besides `index.html`, e.g. `main.js`, `styles.css`.
    #[serde(default)]
    files: Vec<String>,
}

fn courses(state: &AppState) -> Vec<Course> {
    let path = state.0.config.static_dir.join("learn/COURSES.json");
    std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Courses>(&b).ok())
        .map(|c| c.courses)
        .unwrap_or_default()
}

/// A slug is lowercase letters, digits and dashes, and never `opencampus` (that's the charter).
fn slug_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s != "opencampus"
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn page(app: Result<App, AppError>, title: &str, body: &str) -> Response {
    match app {
        Ok(app) => super::doc(title, body, StatusCode::OK, app.session.as_ref(), ""),
        Err(e) => e.into_response(),
    }
}

async fn index(State(state): State<AppState>, app: Result<App, AppError>) -> Response {
    let list = courses(&state);
    let docs = if list.is_empty() {
        "<p>The first courses are being written. Each one will say which version of the code it \
         describes.</p>"
            .to_string()
    } else {
        let mut items = String::new();
        for c in &list {
            items.push_str(&format!(
                "<li><a href=\"/learn/{}/\">{}</a><br>{}<br><span class=\"hint\">describes {}</span></li>\n",
                esc(&c.slug),
                esc(&c.title),
                esc(&c.summary),
                esc(&c.built_from)
            ));
        }
        format!("<ul>\n{items}</ul>")
    };
    let body = format!(
        "<h1>learn</h1>
<p>How n3xu5 works, explained from its own code and standards. Free to read, no account needed.</p>
<h2>docs <span class=\"hint\">(live, work in progress)</span></h2>
<p>Interactive courses, one per part of the stack. The text and code read without JavaScript;
only the quizzes need it.</p>
{docs}
<h2>OpenCampus <span class=\"hint\">(not open yet)</span></h2>
<p>OpenCampus is n3xu5's place to learn: courses as maps of ideas, your coursework encrypted so
only you can read it. It isn't open yet. Until it is, its charter is the only thing published about
it.</p>
<p><a href=\"/learn/opencampus\">read the OpenCampus charter (draft)</a></p>"
    );
    page(app, "learn", &body)
}

async fn charter(app: Result<App, AppError>) -> Response {
    // The charter's own first line is its title.
    let body = crate::user_pages::render_markdown(CHARTER);
    let body = format!("<p><a href=\"/learn\">← learn</a></p>\n{body}");
    page(app, "OpenCampus charter", &body)
}

async fn course_root(Path(slug): Path<String>) -> Response {
    if !slug_ok(&slug) {
        return StatusCode::NOT_FOUND.into_response();
    }
    // Courses link their files relatively, so they need the trailing slash.
    Redirect::permanent(&format!("/learn/{slug}/")).into_response()
}

async fn course_index(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    serve(&state, &slug, "index.html")
}

async fn course_file(
    State(state): State<AppState>,
    Path((slug, file)): Path<(String, String)>,
) -> Response {
    serve(&state, &slug, &file)
}

fn serve(state: &AppState, slug: &str, file: &str) -> Response {
    if !slug_ok(slug) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let list = courses(state);
    let Some(course) = list.iter().find(|c| c.slug == slug) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if file != "index.html" && !course.files.iter().any(|f| f == file) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let content_type = match file.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    // The slug and the name are both checked above, so this stays inside static/learn/.
    let path = state
        .0
        .config
        .static_dir
        .join("learn")
        .join(slug)
        .join(file);
    let Ok(body) = std::fs::read(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut res = (StatusCode::OK, body).into_response();
    let h = res.headers_mut();
    if content_type.starts_with("text/html") {
        for (name, value) in crate::headers::page_headers() {
            h.insert(name, value);
        }
    }
    h.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=600"),
    );
    res
}

#[cfg(test)]
mod tests {
    #[test]
    fn slugs_are_plain() {
        use super::slug_ok;
        assert!(slug_ok("how-n3xu5-works"));
        for bad in [
            "",
            "..",
            "a/b",
            "A",
            "a.b",
            "opencampus",
            "a b",
            &"a".repeat(65),
        ] {
            assert!(!slug_ok(bad), "{bad:?}");
        }
    }
}
