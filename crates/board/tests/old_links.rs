//! Links people may have kept: each must go on replaying to the very game it was (pinned 2026-12-24,
//! before games with friends came to Commons and Collection Deck).

use n3xu5_board::commons;
use n3xu5_board::deck;
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;

/// A replayed game of Commons in short: seat 0's hand by card number and labour, each seat's
/// goodwill, turns, and cards in hand, draw pile, discard and play; the market; who won.
fn commons_state(link: &str) -> String {
    let v = commons::replay(link).expect("an old link").view(Seat(0));
    let hand: Vec<u8> = v.hand.iter().map(|c| c.id()).collect();
    let seats: Vec<_> = v
        .seats
        .iter()
        .map(|s| {
            let piles = (s.hand, s.draw, s.discard.len(), s.played.len());
            (s.goodwill, s.turns, piles)
        })
        .collect();
    let left: Vec<u8> = v.market.iter().map(|m| m.1).collect();
    let won = v.placing.map(|p| p.groups()[0].clone());
    format!("{hand:?} {} {seats:?} {left:?} {won:?}", v.labour)
}

#[test]
fn commons_links_replay_to_the_same_game() {
    for (link, state) in [
        (
            "0000000000000001.2.ep0p0p0h4p0eep0p0p0h2ep4ep0p0p0h4p0eep0p0h4p0ep4ep0h4p0ep4ep0p0p0h4eep0p0p0h2p0ep2ep0p0h4ep2p2p2eh2p0e",
            "[0, 0, 1, 1, 4] 0 [(3, 9, (5, 8, 6, 0)), (11, 9, (5, 4, 8, 0))] [6, 6, 4, 10, 10, 10, 10, 10, 8, 6, 8] None",
        ),
        (
            "00000000feedbeef.3.ep0p0h4p0p0eep0p0p0h4eep0p0p0h2p0ep3p3eh4p0ep4ep0p0p0h4p0ep2p2p2eh4p0ep3p3eh4p0p0p0ep2p2p2eh2ep4ep0p0h4p0p0ep3p3eh4p0p0ep1p1p1p1ehap0ep3p3ep0h2ep2ep0p0h4p0",
            "[4, 4, 4] 1 [(5, 12, (3, 9, 7, 4)), (14, 12, (5, 14, 0, 0)), (19, 12, (5, 8, 6, 0))] [6, 0, 1, 10, 10, 10, 9, 10, 11, 7, 11] None",
        ),
        (
            "000000000000002a.4.ep0p0h4p0p0eep0p0h4p0eep0p0h4p0p0ep4ep0h4p0p0ep4ep0p0h2ep2p2p2ep0p0h9eep0p0p0h4ep2p2eh4p0p1p0ep3p3p2ep3h4p0p0ep3p3ep0p0h4",
            "[1] 2 [(3, 9, (1, 6, 9, 4)), (11, 9, (5, 5, 7, 0)), (18, 9, (5, 5, 8, 0)), (14, 9, (5, 4, 6, 0))] [6, 0, 2, 10, 10, 10, 10, 9, 12, 7, 10] None",
        ),
        (
            "0000000000000007.2.ep0p0p0p0h2eep0p0p0ep4ep0p0p0p0h3eep0p0p0p0h3eep0p0p2h3ep2ep0p0p0p0p0p0hceep0p0p2h3eep0p0p0p1h3eep0p0p0p0hbep4ep0p0p0p0eep0p1p1eep0p0p0p0p0hcep1ep0p2eep0p0p0p0hbeep0p0p1p1hbeep0p0p0eep0p1p1p1hbep3ep0p0p0p1eep0p0eep0p0p0p1ep3ep0p0p1p1haeep0p0eep0p0p1eep0p0p0p0eep0p0p0p0haeep0ep1ep0p0p0eep0p0eep1p1eep0p0p0p0haeep0p1eep0p0p0p0eep0p0eep0p0p0p0haep1ep1p1eep0p0p0eep0p0p0eep0p0eep0p0p0eep0p0p0eep0p1eep1p1ep2ep0p0p1eep0p0p0eep0p0p0p0hae",
            "[] 2 [(43, 45, (0, 9, 18, 0)), (32, 44, (5, 9, 10, 0))] [8, 0, 10, 10, 10, 10, 10, 10, 0, 0, 5] Some([Seat(0)])",
        ),
        (
            "0000000000000005.2.ep0p0h4eep0p0p0p0h5p0ep3p3t13ep0p0h4p0eep0p0h4p0ep4ep0h4p0p0ep4t10p3ep0p0h4ep4ep0p0h2p0ep4t12p2p2ep0h4ep3p3ep0h4p0p0ep3p3p2ep0h2p0ep4t14ep0p0p0h4ep4p3ep0h4p0p0ep1eep3p3t0p3ep0h2p0p0ep4ep0p0p0p0h5ep2p2p2eh2p0p0ep1p1p1p1eh6ep3p2ep0h4p0ep1ep0ep2p2p2ep0h6p0ep4t10p2p0eep2p1ep0ep4g6ep0ep4g6ep0p0p0h2ep0p0p1t11p0eep0ep0ep3gaep0e",
            "[0, 2, 4, 4, 5] 0 [(4, 27, (5, 15, 6, 0)), (48, 27, (5, 6, 19, 0))] [4, 0, 0, 8, 6, 10, 10, 10, 7, 2, 5] None",
        ),
    ] {
        assert_eq!(commons_state(link), state, "{link}");
    }
}

/// A replayed game of Collection Deck in short: the score, each problem solved and by whom, the
/// cards left to draw, both hands and who won.
fn deck_state(link: &str) -> String {
    let game = deck::replay(link).expect("an old link");
    let v = game.view(Seat(0));
    let hands = [0, 1].map(|s| {
        let names: Vec<&str> = game.view(Seat(s)).hand.iter().map(|c| c.name()).collect();
        names.join(", ")
    });
    let won = v.placing.map(|p| p.groups()[0].clone());
    format!(
        "{:?} {:?} {} [{}] [{}] {won:?}",
        v.score, v.solved, v.pile, hands[0], hands[1]
    )
}

#[test]
fn collection_deck_links_replay_to_the_same_game() {
    for (link, state) in [
        (
            "0000000000000001.31214000413031229140204081613101713250111102f0",
            "[2, 13] [(11, 0), (1, 1), (3, 1), (2, 1), (0, 1)] 0 [] [] Some([Seat(1)])",
        ),
        (
            "0000000000000002.11714151814132127022501242122222027250220000f0",
            "[6, 15] [(11, 0), (9, 1), (6, 1), (4, 1), (3, 0), (5, 1), (1, 1)] 0 [] [Shipping manifests, Port imagery] Some([Seat(1)])",
        ),
        (
            "00000000deadbeef.1122024011524010004141413102325092922110f0",
            "[5, 20] [(2, 1), (10, 1), (11, 1), (0, 1), (1, 1), (4, 0), (5, 1), (3, 1)] 0 [Press leak, Counter-surveillance sweep] [Source exposed, Stolen laptop, Disinformation campaign] Some([Seat(1)])",
        ),
        (
            "0000000000000063.304131305221324132401190",
            "[3, 4] [(0, 1), (2, 0), (11, 1)] 8 [Planted false documents, Satellite pass, Night-lights imagery, Press monitoring, Recruited official] [Cultivated journalist, Shipping manifests, Telemetry intercept, Allied service exchange, Intercepted call] None",
        ),
    ] {
        assert_eq!(deck_state(link), state, "{link}");
    }
}
