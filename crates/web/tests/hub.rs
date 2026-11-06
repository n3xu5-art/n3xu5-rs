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
async fn games_are_open_to_anyone() {
    let (_, state) = Client::new().await;
    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    let page = nobody.get("/games").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Five Dollar Wrench"), "{}", page.body);
    assert!(page.body.contains("/games/checkers"), "{}", page.body);
}

fn hrefs(page: &str, needle: &str) -> Vec<String> {
    page.split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .filter(|h| h.contains(needle))
        .map(|h| h.replace("&amp;", "&"))
        .collect()
}

#[tokio::test]
async fn a_game_of_checkers_plays_through_links() {
    let (_, state) = Client::new().await;
    let mut c = Client::on(&state);
    c.host = COOP.into();
    let start = c.get("/games/checkers").await.body;
    assert!(start.contains("Your move"), "{start}");
    let picks = hrefs(&start, "pick=");
    assert_eq!(picks.len(), 4, "{start}"); // The front row: four pieces, seven moves.

    let page = c.get(&picks[0]).await.body;
    let moves = hrefs(&page, "to=");
    assert!(!moves.is_empty(), "{page}");

    // The move redirects to the position after the computer's reply: red to move again.
    let after = c.get(&moves[0]).await;
    let next = after.location.expect("a redirect");
    let page = c.get(&next).await.body;
    assert!(page.contains("Your move"), "{page}");
}

#[tokio::test]
async fn an_impossible_move_or_position_changes_nothing() {
    let (_, state) = Client::new().await;
    let mut c = Client::on(&state);
    c.host = COOP.into();
    let bad = c.get("/games/checkers?s=nonsense").await;
    assert_eq!(bad.location.as_deref(), Some("/games/checkers"));
    let start = c.get("/games/checkers").await.body;
    let pick = hrefs(&start, "pick=").remove(0);
    let illegal = pick.split("&pick=").next().unwrap().to_string() + "&from=0&to=63";
    let res = c.get(&illegal).await;
    assert!(res.location.is_some_and(|l| !l.contains("to=")));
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

#[tokio::test]
async fn a_checkers_move_is_shown_happening_and_a_forged_trail_changes_nothing() {
    let (_, state) = Client::new().await;
    let mut c = Client::on(&state);
    c.host = COOP.into();
    let start = c.get("/games/checkers").await.body;
    let picked = c.get(&hrefs(&start, "pick=")[0]).await.body;
    let moved = c.get(&hrefs(&picked, "to=")[0]).await;
    let next = moved.location.expect("a move redirects");
    assert!(next.contains("&m1=") && next.contains("&m2="), "{next}");
    let page = c.get(&next).await.body;
    assert!(
        page.contains("ck-go ck-s1") && page.contains("ck-go ck-s2"),
        "{page}"
    );
    for bad in ["99999-1", "x", "-", "1", "0-0-0-0"] {
        let same = c.get(&format!("/games/checkers?m1={bad}")).await;
        assert_eq!(same.status, StatusCode::OK, "{bad}");
    }
}
