//! Commons at `/games/commons`: open to anyone, the whole game in the link.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_board::commons::{ALL, replay};
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;

async fn client() -> Client {
    let (_, state) = Client::new().await;
    let mut c = Client::on(&state);
    c.host = COOP.into();
    c
}

/// The links on a page that move the game on, unescaped.
fn links(page: &str) -> Vec<String> {
    page.split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(|h| h.replace("&amp;", "&"))
        .filter(|h| h.starts_with("/games/commons?g=") && h.contains("&p="))
        .collect()
}

#[tokio::test]
async fn a_new_game_redirects_to_a_link_and_the_page_names_every_card_in_the_hand() {
    let mut c = client().await;
    let start = c.get("/games/commons").await;
    assert!(start.status.is_redirection(), "{}", start.status);
    let to = start.location.expect("a redirect");
    let g = to.strip_prefix("/games/commons?g=").expect(&to);
    assert!(g.ends_with(".2."), "{g}");
    let page = c.get(&to).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("role=\"status\""), "{}", page.body);
    let game = replay(g).expect("a game");
    let view = game.view(Seat(0));
    assert_eq!(view.hand.len(), 5);
    for card in &view.hand {
        assert!(page.body.contains(card.name()), "{}", card.name());
        assert!(page.body.contains(card.text()), "{}", card.text());
    }
    // The market lists every hireable card with its effect.
    for card in ALL.iter().filter(|c| c.hireable()) {
        assert!(
            page.body
                .contains(&format!("<th scope=\"row\">{}</th>", card.name()))
        );
        assert!(page.body.contains(card.text()), "{}", card.text());
    }
    for heading in ["Your move", "Your hand", "The market", "The seats"] {
        assert!(
            page.body.contains(&format!("<h2>{heading}</h2>")),
            "{heading}"
        );
    }
    assert!(!links(&page.body).is_empty());
    assert!(!page.body.contains("<script"), "no JavaScript");
}

#[tokio::test]
async fn more_seats_are_asked_for_in_the_link() {
    let mut c = client().await;
    for seats in 2..=4 {
        let start = c.get(&format!("/games/commons?seats={seats}")).await;
        let to = start.location.expect("a redirect");
        assert!(to.contains(&format!(".{seats}.")), "{to}");
        let page = c.get(&to).await;
        assert_eq!(page.status, StatusCode::OK);
        if seats > 2 {
            assert!(page.body.contains("Computer 2"), "{}", page.body);
        }
    }
    for bad in [
        "/games/commons?seats=1",
        "/games/commons?seats=5",
        "/games/commons?seats=x",
    ] {
        assert_eq!(c.get(bad).await.status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn following_the_last_legal_link_plays_a_game_to_its_end() {
    let mut c = client().await;
    let mut at = c
        .get("/games/commons?seats=3")
        .await
        .location
        .expect("a redirect");
    for turn in 0..2_000 {
        let page = c.get(&at).await;
        assert_eq!(page.status, StatusCode::OK, "turn {turn}: {}", page.body);
        // The last link is a hire or the end of a phase, so the game moves on and finishes.
        let all = links(&page.body);
        let Some(next) = all.last().cloned() else {
            assert!(page.body.contains("The game is over"), "{}", page.body);
            assert!(page.body.contains("<h2>Result</h2>"));
            return;
        };
        let moved = c.get(&next).await;
        assert!(
            moved.status.is_redirection(),
            "turn {turn}: {}",
            moved.status
        );
        at = moved.location.expect("a redirect");
    }
    panic!("the game never ended");
}

#[tokio::test]
async fn a_move_changes_the_page_and_the_hire_phase_offers_the_market() {
    let mut c = client().await;
    let start = c.get("/games/commons").await.location.expect("a redirect");
    let page = c.get(&start).await;
    let end_act = links(&page.body)
        .into_iter()
        .find(|l| l.ends_with("&p=e"))
        .expect("end the act phase");
    let at = c.get(&end_act).await.location.expect("a redirect");
    let page = c.get(&at).await;
    assert!(page.body.contains("hire phase"), "{}", page.body);
    assert!(page.body.contains("End your turn"));
    let play = links(&page.body)
        .into_iter()
        .find(|l| l.contains("&p=p"))
        .expect("play a labour card");
    let at = c.get(&play).await.location.expect("a redirect");
    let page = c.get(&at).await;
    assert!(page.body.contains("1 labour to spend"), "{}", page.body);
}

#[tokio::test]
async fn hostile_links_are_refused_not_panicked_on() {
    let mut c = client().await;
    let good = c.get("/games/commons").await.location.expect("a redirect");
    let g = good
        .strip_prefix("/games/commons?g=")
        .expect(&good)
        .to_string();
    let long = "e".repeat(30_000);
    for bad in [
        "/games/commons?g=".to_string(),
        "/games/commons?g=!!".to_string(),
        "/games/commons?g=0000000000000001.2.zz".to_string(),
        "/games/commons?g=0000000000000001.2.hz".to_string(),
        "/games/commons?g=0000000000000001.9.e".to_string(),
        "/games/commons?g=0000000000000001.2.t9".to_string(),
        format!("/games/commons?g={g}h2"),
        format!("/games/commons?g={g}&p=zz"),
        format!("/games/commons?g={g}&p=p9"),
        format!("/games/commons?g={g}&p=ee"),
        format!("/games/commons?g={g}&p="),
        format!("/games/commons?g={g}{long}"),
    ] {
        let page = c.get(&bad).await;
        assert_eq!(
            page.status,
            StatusCode::BAD_REQUEST,
            "{bad:.80}: {}",
            page.status
        );
    }
}

#[tokio::test]
async fn the_games_list_links_to_commons_after_conquest() {
    let mut c = client().await;
    let page = c.get("/games").await;
    let commons = page.body.find("href=\"/games/commons\"").expect(&page.body);
    let conquest = page
        .body
        .find("href=\"/games/conquest\"")
        .expect(&page.body);
    assert!(commons > conquest, "after Conquest's link");
}
