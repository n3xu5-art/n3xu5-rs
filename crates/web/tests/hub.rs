//! The signed-in home page and the bar on every page: the apps can be found without knowing
//! their addresses, and each role sees only what it can use.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::state::AppState;

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

#[tokio::test]
async fn home_shows_every_app_a_member_can_use() {
    let (_, state) = Client::new().await;
    let page = member(&state, "bob").get("/sso").await.body;
    for href in [
        "/mail",
        "/drive",
        "/cal",
        "/boards",
        "https://forum.n3xu5.art",
        "/games",
        "/apps",
        "/credits",
        "/project",
        "/account",
        "/finances",
        "/support",
    ] {
        assert!(
            page.contains(&format!("<a href=\"{href}\"")),
            "{href}: {page}"
        );
    }
    for app in ["documents", "spreadsheets", "presentations", "PDFs"] {
        assert!(page.contains(&format!("<strong>{app}</strong>")), "{app}");
    }
    assert!(!page.contains("href=\"/admin\""), "{page}");
}

#[tokio::test]
async fn the_admin_link_is_only_for_admins() {
    let (_, state) = Client::new().await;
    let page = member(&state, "root").get("/sso").await.body;
    assert!(page.contains("href=\"/admin\""), "{page}");
}

#[tokio::test]
async fn the_bar_on_every_page_reaches_the_forum_and_games() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    for path in ["/sso", "/mail", "/files", "/cal"] {
        let page = bob.get(path).await.body;
        let bar = cap(&page, r#"(?s)<nav class="app-nav">(.*?)</nav>"#);
        assert!(bar.contains("https://forum.n3xu5.art"), "{path}: {bar}");
        assert!(bar.contains("href=\"/games\""), "{path}: {bar}");
    }
}

#[tokio::test]
async fn games_lists_what_exists_and_needs_a_session() {
    let (_, state) = Client::new().await;
    let page = member(&state, "bob").get("/games").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Five Dollar Wrench"), "{}", page.body);

    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    assert!(
        !nobody
            .get("/games")
            .await
            .body
            .contains("Five Dollar Wrench")
    );
}

#[tokio::test]
async fn credits_are_public_and_list_every_locked_library() {
    let (_, state) = Client::new().await;
    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    let page = nobody.get("/credits").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("github.com/storytold"), "{}", page.body);

    let lock = std::fs::read_to_string(format!("{ROOT}/Cargo.lock")).unwrap();
    for block in lock.split("[[package]]").skip(1) {
        let name = cap(block, r#"name = "([^"]+)""#);
        if block.contains("source = ") {
            assert!(
                page.body.contains(&format!(">{name}</a>")),
                "{name}: run scripts/credits.py"
            );
        }
    }
}

#[tokio::test]
async fn apps_needs_a_session_and_shows_nothing_broken_without_an_office_host() {
    let (_, state) = Client::new().await;
    let page = member(&state, "bob").get("/apps").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("<h1>apps</h1>"), "{}", page.body);

    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    assert!(!nobody.get("/apps").await.body.contains("<h1>apps</h1>"));
}
