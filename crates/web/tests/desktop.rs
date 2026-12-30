//! `/desktop`: where a person finds the desktop app (`docs/design/DESKTOP.md`, D-4).

mod common;

use axum::http::StatusCode;
use common::*;

/// The page names the files that `packaging/desktop` makes, or a member presses a dead link.
#[tokio::test]
async fn anyone_finds_the_app_and_each_link_is_a_file_that_we_make() {
    let mut guest = coop_guest().await;
    let page = guest.get("/desktop").await;
    assert_eq!(page.status, StatusCode::OK);
    let linked: Vec<&str> = page
        .body
        .split("/releases/latest/download/")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/desktop");
    let scripts: String = ["linux.sh", "macos.sh", "windows.iss"]
        .iter()
        .map(|f| std::fs::read_to_string(format!("{root}/{f}")).unwrap())
        .collect();
    assert_eq!(linked.len(), 6);
    for name in linked {
        let made = name.replace("x86_64", "$ARCH").replace("aarch64", "$ARCH");
        let made = made.trim_end_matches(".exe");
        assert!(scripts.contains(made), "{name} is not made by the scripts");
    }
    for words in ["100 MB", "Run anyway", "Open Anyway", "href=\"/join\""] {
        assert!(page.body.contains(words), "{words}");
    }
}

#[tokio::test]
async fn the_pages_that_it_replaces_lead_to_it() {
    let (_, state) = Client::new().await;
    sqlx::query("UPDATE users SET js_enabled = 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut alice = member(&state, "alice");
    for path in ["/cal", "/drive"] {
        let page = alice.get(path).await;
        assert!(page.body.contains("href=\"/desktop\""), "{path}");
    }
    let home = include_str!("../static-pages/home.html");
    assert!(home.contains("<h3><a href=\"/desktop\">"));
}
