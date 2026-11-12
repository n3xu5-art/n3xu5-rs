//! `/learn` (docs/design/LEARN.md): public, the course list, the OpenCampus charter, and course
//! files served only when listed.

mod common;

use axum::http::StatusCode;
use common::*;

fn guest(state: &n3xu5_web::state::AppState) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c
}

#[tokio::test]
async fn learn_is_public_and_has_both_sections() {
    let (_, state) = Client::new().await;
    let r = guest(&state).get("/learn").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("<h1>learn</h1>"));
    assert!(r.body.contains("live, work in progress"));
    assert!(r.body.contains("href=\"/learn/opencampus\""));
}

#[tokio::test]
async fn the_opencampus_charter_is_the_one_thing_published_about_it() {
    let (_, state) = Client::new().await;
    let r = guest(&state).get("/learn/opencampus").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("OpenCampus charter"), "{}", r.body);
    assert!(r.body.contains("Your coursework is yours"));
    assert!(!r.body.contains("<script"));
}

#[tokio::test]
async fn nothing_unlisted_is_reachable_under_learn() {
    let (_, state) = Client::new().await;
    let mut g = guest(&state);
    for path in [
        "/learn/no-such-course/",
        "/learn/no-such-course/main.js",
        "/learn/COURSES.json",
        "/learn/..%2FMANIFEST.json",
        "/learn/opencampus/",
        "/learn/x/../../MANIFEST.json",
    ] {
        let r = g.get(path).await;
        assert!(
            r.status == StatusCode::NOT_FOUND || r.status.is_redirection(),
            "{path}: {}",
            r.status
        );
        assert!(!r.body.contains("\"files\""), "{path}");
    }
}

#[tokio::test]
async fn the_nav_links_learn() {
    let (_, state) = Client::new().await;
    let home = guest(&state).get("/").await;
    assert!(home.body.contains("href=\"/learn\""), "home");
}

/// LEARN.md §3 rules 1 and 4 for every listed course, checked on the files themselves: no inline
/// script or event handler (the CSP would block them), nothing loaded from another host (fonts,
/// scripts, styles, images: a reader's visit stays between them and n3xu5), every listed file
/// exists, and the course says what it describes.
#[test]
fn every_listed_course_meets_the_publishing_rules() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../static/learn");
    let list: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("COURSES.json")).unwrap()).unwrap();
    let handler = regex::Regex::new(r#"(?i)\son[a-z]+\s*="#).unwrap();
    let inline_script = regex::Regex::new(r"(?is)<script(?:\s[^>]*)?>").unwrap();
    let remote = regex::Regex::new(
        r#"(?i)(?:<(?:script|img|link|iframe|source|video|audio)\b[^>]*\b(?:src|href)\s*=\s*["']?\s*(?:https?:)?//|@import\s+url\(\s*["']?(?:https?:)?//|url\(\s*["']?(?:https?:)?//)"#,
    )
    .unwrap();
    for c in list["courses"].as_array().unwrap() {
        let slug = c["slug"].as_str().unwrap();
        assert!(
            !c["built_from"].as_str().unwrap_or("").is_empty(),
            "{slug}: built_from"
        );
        let mut files = vec!["index.html".to_string()];
        files.extend(
            c["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f.as_str().unwrap().to_string()),
        );
        for f in &files {
            let text = std::fs::read_to_string(root.join(slug).join(f))
                .unwrap_or_else(|_| panic!("{slug}/{f} is listed but missing"));
            assert!(
                !remote.is_match(&text),
                "{slug}/{f} loads something from another host"
            );
            if f.ends_with(".html") {
                assert!(
                    !handler.is_match(&text),
                    "{slug}/{f} has an inline event handler"
                );
                for m in inline_script.find_iter(&text) {
                    assert!(
                        m.as_str().to_ascii_lowercase().contains("src="),
                        "{slug}/{f}: inline <script>"
                    );
                }
            }
        }
    }
}
