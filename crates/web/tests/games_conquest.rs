//! Conquest at `/games/conquest`: open to anyone, the whole game in the link.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_board::conquest::{MapId, replay};

/// The links on a page that move the game on, unescaped.
fn links(page: &str) -> Vec<String> {
    page.split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(|h| h.replace("&amp;", "&"))
        .filter(|h| h.starts_with("/games/conquest?g="))
        .collect()
}

#[tokio::test]
async fn a_new_game_redirects_to_a_link_and_the_page_lists_every_territory() {
    let mut c = coop_guest().await;
    let start = c.get("/games/conquest").await;
    assert!(start.status.is_redirection(), "{}", start.status);
    let to = start.location.expect("a redirect");
    let g = to.strip_prefix("/games/conquest?g=").expect(&to);
    assert!(g.contains(".isles.2."), "{g}");
    let page = c.get(&to).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("role=\"status\""), "{}", page.body);
    let game = replay(g).expect("a game");
    for node in game.graph().nodes() {
        let name = shown(&game.graph().name(node).expect("named"));
        assert!(page.body.contains(&format!("{name}:")), "{name} missing");
    }
    for (region, _) in game.regions() {
        let region = shown(region);
        assert!(page.body.contains(&format!("<h3>{region}")), "{region}");
    }
    assert!(page.body.contains("<h2>Your move</h2>"));
    assert!(!links(&page.body).is_empty());
}

#[tokio::test]
async fn the_ring_and_more_seats_are_asked_for_in_the_link() {
    let mut c = coop_guest().await;
    let start = c.get("/games/conquest?map=ring&seats=3").await;
    let to = start.location.expect("a redirect");
    assert!(to.contains(".ring.3."), "{to}");
    let page = c.get(&to).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Computer 2"), "{}", page.body);
    let g = to.strip_prefix("/games/conquest?g=").expect(&to);
    let game = replay(g).expect("a game");
    assert_eq!(game.map_id(), MapId::Ring);
    for bad in [
        "/games/conquest?map=mars",
        "/games/conquest?seats=1",
        "/games/conquest?seats=9",
    ] {
        assert_eq!(c.get(bad).await.status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn following_the_first_legal_link_keeps_the_game_going() {
    let mut c = coop_guest().await;
    let mut at = c
        .get("/games/conquest?map=ring")
        .await
        .location
        .expect("a redirect");
    for turn in 0..120 {
        let page = c.get(&at).await;
        assert_eq!(page.status, StatusCode::OK, "turn {turn}: {}", page.body);
        // Prefer ending the phase when we can, so turns pass; otherwise the first link.
        let all = links(&page.body);
        let Some(next) = all
            .iter()
            .find(|l| l.ends_with("&p=e"))
            .or_else(|| all.first())
            .cloned()
        else {
            assert!(page.body.contains("The game is over"), "{}", page.body);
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
}

#[tokio::test]
async fn a_picked_territory_lists_its_attacks_and_moves() {
    let mut c = coop_guest().await;
    let start = c
        .get("/games/conquest?map=ring")
        .await
        .location
        .expect("redirect");
    let page = c.get(&start).await;
    // Place every starting troop, then the attack phase offers territories to attack from.
    let mut at = page;
    for _ in 0..40 {
        let Some(next) = links(&at.body).into_iter().find(|l| l.contains("&p=p")) else {
            break;
        };
        let to = c.get(&next).await.location.expect("redirect");
        at = c.get(&to).await;
    }
    let pick = links(&at.body).into_iter().find(|l| l.contains("&from="));
    let pick = pick.expect(&at.body);
    let picked = c.get(&pick).await;
    assert_eq!(picked.status, StatusCode::OK);
    assert!(picked.body.contains("with 1 die"), "{}", picked.body);
    assert!(picked.body.contains("with 2 dice"), "{}", picked.body);
    assert!(!picked.body.contains("dies"), "the plural of die is dice");
}

#[tokio::test]
async fn hostile_links_are_refused_not_panicked_on() {
    let mut c = coop_guest().await;
    let good = c.get("/games/conquest").await.location.expect("a redirect");
    let g = good
        .strip_prefix("/games/conquest?g=")
        .expect(&good)
        .to_string();
    let long = "e".repeat(30_000);
    for bad in [
        "/games/conquest?g=".to_string(),
        "/games/conquest?g=!!".to_string(),
        "/games/conquest?g=0000000000000001.isles.2.zz".to_string(),
        "/games/conquest?g=0000000000000001.isles.2.pzz".to_string(),
        format!("/games/conquest?g={g}e"),
        format!("/games/conquest?g={g}&p=zz"),
        format!("/games/conquest?g={g}&p=pa0"),
        format!("/games/conquest?g={g}&p="),
        format!("/games/conquest?g={g}{long}"),
    ] {
        let page = c.get(&bad).await;
        assert_eq!(
            page.status,
            StatusCode::BAD_REQUEST,
            "{bad:.80}: {}",
            page.status
        );
    }
    // A pick that isn't an option is ignored.
    let page = c.get(&format!("{good}&from=9999")).await;
    assert_eq!(page.status, StatusCode::OK);
}

#[tokio::test]
async fn the_games_list_links_to_conquest() {
    let mut c = coop_guest().await;
    let page = c.get("/games").await;
    assert!(
        page.body.contains("href=\"/games/conquest\""),
        "{}",
        page.body
    );
}

/// A map file's name as the page shows it: `reef-1` is "Reef 1".
fn shown(name: &str) -> String {
    let name = name.replace('-', " ");
    let mut c = name.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The links on the drawn map only, unescaped.
fn map_links(page: &str) -> Vec<String> {
    page.split("<a class=\"mp-place")
        .skip(1)
        .filter_map(|s| s.split("href=\"").nth(1))
        .filter_map(|s| s.split('"').next())
        .map(|h| h.replace("&amp;", "&"))
        .collect()
}

#[tokio::test]
async fn the_map_is_drawn_and_every_territory_link_on_it_is_a_legal_step() {
    let mut c = coop_guest().await;
    for map in ["isles", "ring"] {
        let mut at = c
            .get(&format!("/games/conquest?map={map}&seats=3"))
            .await
            .location
            .expect("a redirect");
        let first = c.get(&at).await.body;
        assert!(
            first.contains("<figure class=\"mp mp-acting\">"),
            "{map}: no map"
        );
        let game = replay(at.strip_prefix("/games/conquest?g=").expect(&at)).expect("a game");
        assert_eq!(
            first.matches("class=\"mp-disc\"").count(),
            game.graph().len() + 3
        );
        // Follow map links (falling back to ending the phase), choosing by a fixed stride so the
        // walk takes in reinforcing, choosing a source, attacking, moving and choosing again.
        for step in 0..200usize {
            let page = c.get(&at).await;
            assert_eq!(page.status, StatusCode::OK, "{map} step {step}: {at}");
            let on_map = map_links(&page.body);
            let next = if on_map.is_empty() || step % 7 == 6 {
                links(&page.body).into_iter().find(|l| l.ends_with("&p=e"))
            } else {
                on_map.get(step % on_map.len()).cloned()
            };
            let Some(next) = next else { break };
            let to = c.get(&next).await;
            at = match to.location {
                Some(l) => l,
                None => {
                    assert_eq!(to.status, StatusCode::OK, "{map} step {step}: {next}");
                    next
                }
            };
        }
    }
}
