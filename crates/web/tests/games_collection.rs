//! Collection Deck at `/games/collection`: open to anyone, the whole game in the link.

mod common;

use axum::http::StatusCode;
use common::*;

async fn client() -> Client {
    let (_, state) = Client::new().await;
    let mut c = Client::on(&state);
    c.host = COOP.into();
    c
}

/// The links on a page that move the game on.
fn moves(page: &str) -> Vec<String> {
    page.split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .filter(|h| h.starts_with("/games/collection?g="))
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn a_new_game_redirects_to_a_link_holding_the_seed() {
    let mut c = client().await;
    let start = c.get("/games/collection").await;
    assert!(start.status.is_redirection(), "{}", start.status);
    let to = start.location.expect("a redirect");
    let g = to.strip_prefix("/games/collection?g=").expect(&to);
    assert_eq!(g.len(), 17, "16 hex digits and a dot: {g}");
    let page = c.get(&to).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Problems"), "{}", page.body);
    assert!(page.body.contains("role=\"status\""), "{}", page.body);
    assert!(!moves(&page.body).is_empty(), "{}", page.body);
}

#[tokio::test]
async fn following_the_first_legal_link_twenty_times_keeps_returning_200() {
    let mut c = client().await;
    let mut at = c.get("/games/collection").await.location.unwrap();
    for turn in 0..20 {
        let page = c.get(&at).await;
        assert_eq!(page.status, StatusCode::OK, "turn {turn}: {}", page.body);
        let Some(next) = moves(&page.body).into_iter().next() else {
            assert!(page.body.contains("The game is over"), "{}", page.body);
            return;
        };
        at = next;
    }
    assert_eq!(c.get(&at).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_made_up_move_is_refused() {
    let mut c = client().await;
    let start = c.get("/games/collection").await.location.unwrap();
    // Slot 3 doesn't exist (as a commit or an obstacle), "zz" isn't a move, "5" is half of one.
    // (Not "50": with a Leak dealt first it's legal, and the seed is random.)
    for junk in ["03", "53", "zz", "5"] {
        let page = c.get(&format!("{start}{junk}")).await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST, "{junk}");
        assert!(
            page.body.contains("href=\"/games/collection\""),
            "a way to a new game: {}",
            page.body
        );
    }
    let page = c.get("/games/collection?g=nonsense").await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_very_long_link_is_refused() {
    let mut c = client().await;
    let g = format!("0000000000000001.{}", "00".repeat(292));
    assert_eq!(g.len(), 601);
    let page = c.get(&format!("/games/collection?g={g}")).await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_games_list_has_it_with_the_credit() {
    let mut c = client().await;
    let list = c.get("/games").await;
    assert_eq!(list.status, StatusCode::OK);
    assert!(
        list.body.contains("href=\"/games/collection\""),
        "{}",
        list.body
    );
    assert!(list.body.contains("David Clopper"), "{}", list.body);
}

#[tokio::test]
async fn the_credit_line_is_on_the_page() {
    let mut c = client().await;
    let at = c.get("/games/collection").await.location.unwrap();
    let page = c.get(&at).await.body;
    for part in [
        "designed by David Clopper for the CIA",
        "Mitchell Kolter and Douglas Palmer (public domain, 17 U.S.C. § 105)",
        "Aretskin-Hariton Games (CC BY)",
        "Techdirt, Diegetic Games and Randy Lubin",
        "n3xu5 edition rules and cards: GPL-3.0-or-later.",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
}

#[test]
fn the_page_says_what_your_own_move_did() {
    // The engine records the human's move in words, solves included, for the status line.
    let mut g = n3xu5_board::deck::Game::new(7);
    let a = g.legal()[0];
    g.play(a).unwrap();
    assert!(
        g.human_note
            .as_deref()
            .is_some_and(|n| n.starts_with("You "))
    );
}
