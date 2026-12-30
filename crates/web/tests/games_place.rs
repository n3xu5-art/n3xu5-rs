//! Four-in-a-row and reversi at `/games/four` and `/games/reversi`: open to anyone, the whole
//! game in the link.

mod common;

use axum::http::StatusCode;
use common::*;

/// The links on a page that make a move.
fn moves(page: &str, path: &str) -> Vec<String> {
    page.split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(|h| h.replace("&amp;", "&"))
        .filter(|h| h.starts_with(&format!("{path}?m=")) && h.contains("&p="))
        .collect()
}

fn m_of(link: &str) -> String {
    link.split("m=")
        .nth(1)
        .unwrap_or("")
        .split('&')
        .next()
        .unwrap_or("")
        .to_string()
}

#[tokio::test]
async fn both_games_start_with_no_moves() {
    let mut c = coop_guest().await;
    for path in [
        "/games/four",
        "/games/reversi",
        "/games/tictactoe",
        "/games/gomoku",
    ] {
        let page = c.get(path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.body.contains("role=\"status\""), "{}", page.body);
        assert!(
            page.body.contains("<table class=\"ck pl\""),
            "{path}: {}",
            page.body
        );
        assert!(!moves(&page.body, path).is_empty(), "{path}: {}", page.body);
    }
}

#[tokio::test]
async fn a_tic_tac_toe_or_gomoku_move_link_replays() {
    let mut c = coop_guest().await;
    for path in ["/games/tictactoe", "/games/gomoku"] {
        let page = c.get(path).await;
        let next = moves(&page.body, path)
            .into_iter()
            .next()
            .expect("a first move");
        let moved = c.get(&next).await;
        assert!(moved.status.is_redirection(), "{path}: {}", moved.status);
        let to = moved.location.expect("a redirect");
        let after = c.get(&to).await;
        assert_eq!(after.status, StatusCode::OK, "{path}: {}", after.body);
        assert_eq!(m_of(&to).len(), 4, "{path}: {to}");
    }
}

#[tokio::test]
async fn following_the_first_move_keeps_the_game_going() {
    let mut c = coop_guest().await;
    for path in ["/games/four", "/games/reversi"] {
        let mut page = c.get(path).await;
        for turn in 0..15 {
            let Some(next) = moves(&page.body, path).into_iter().next() else {
                break; // the game ended
            };
            let moved = c.get(&next).await;
            assert!(
                moved.status.is_redirection(),
                "{path} turn {turn}: {}",
                moved.status
            );
            let to = moved.location.expect("a redirect");
            // You and the computer: two moves longer each turn, unless the game just ended.
            assert!(m_of(&to).len() >= m_of(&next).len() + 2, "{to}");
            page = c.get(&to).await;
            assert_eq!(
                page.status,
                StatusCode::OK,
                "{path} turn {turn}: {}",
                page.body
            );
        }
    }
}

#[tokio::test]
async fn the_computer_answers_and_says_what_it_did() {
    let mut c = coop_guest().await;
    // Cells count up axis 0 first, so column 4's bottom square is cell 3 × 6 = 18, "0i".
    let to = c
        .get("/games/four?m=&p=0i")
        .await
        .location
        .expect("a redirect");
    assert_eq!(m_of(&to).len(), 4, "{to}");
    let page = c.get(&to).await;
    assert!(
        page.body.contains("The computer dropped in column"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn two_players_on_one_device_get_no_computer_move() {
    let mut c = coop_guest().await;
    let to = c
        .get("/games/four?m=&two=1&p=0i")
        .await
        .location
        .expect("a redirect");
    assert_eq!(m_of(&to), "0i", "{to}");
    assert!(to.contains("two=1"), "{to}");
}

#[tokio::test]
async fn made_up_and_overlong_moves_are_refused() {
    let mut c = coop_guest().await;
    // Reversi's a1 (cell 0) flips nothing at the start.
    let page = c.get("/games/reversi?m=00").await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);
    assert!(
        page.body.contains("href=\"/games/reversi\""),
        "{}",
        page.body
    );
    let page = c.get("/games/four?m=!!").await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);
    let page = c.get("/games/four?m=&p=0").await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);
    let long = "0".repeat(301);
    let page = c.get(&format!("/games/four?m={long}")).await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_games_list_has_both() {
    let mut c = coop_guest().await;
    let page = c.get("/games").await;
    assert!(page.body.contains("href=\"/games/four\""), "{}", page.body);
    assert!(
        page.body.contains("href=\"/games/reversi\""),
        "{}",
        page.body
    );
    assert!(
        page.body.contains("href=\"/games/tictactoe\""),
        "{}",
        page.body
    );
    assert!(
        page.body.contains("href=\"/games/gomoku\""),
        "{}",
        page.body
    );
}

/// Game pages that compute are limited per address (audit 2026-12-23 §3.2), 120 a minute by
/// default; the games list, which computes nothing, isn't. The flow tests' seed lifts the limit
/// to `GAME_LIMIT`, so the test spends that budget first.
#[tokio::test]
async fn computing_game_pages_are_limited_per_address() {
    let game = n3xu5_web::config::RateLimits::default().game;
    assert_eq!((game.limit, game.period), (120, 60));

    let (_, state) = Client::new().await;
    let mut guest = Client::on(&state);
    guest.host = COOP.into();
    assert_eq!(guest.get("/games/tictactoe").await.status, StatusCode::OK);
    let limiters = state.limiters().await;
    // `GAME_LIMIT` gives one request back each 6 ms, and a slow computer can take longer than that
    // between the empty budget and the page. Then empty it again.
    let mut last = StatusCode::OK;
    for _ in 0..100 {
        while limiters.allow(n3xu5_web::ratelimit::Bucket::Game, "unknown") {}
        last = guest.get("/games/four").await.status;
        if last == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
    }
    assert_eq!(
        last,
        StatusCode::TOO_MANY_REQUESTS,
        "one budget across the games"
    );
    assert_eq!(guest.get("/games").await.status, StatusCode::OK);
}
