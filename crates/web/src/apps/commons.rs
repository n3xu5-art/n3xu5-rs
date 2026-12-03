//! `/games/commons` (`docs/design/DECKBUILDER.md` §8): a deck-builder against the computer. Like the
//! other games nothing is stored: the link holds the seed, the seat count and your actions
//! (`?g=`), and the server replays them, the computers answering as they go
//! (`n3xu5_board::commons`).
//!
//! No drawing and no JavaScript: your hand is a list of cards with their effects in words, the
//! market is a table, and the legal actions are links, so the page reads in order.

use axum::extract::OriginalUri;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::commons::{
    Action, Card, Commons, Kind, MAX_SEATS, MIN_SEATS, Phase, Step, View, decode_actions, encode,
    encode_action, replay,
};
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;

use super::App;
use super::games::query;

const PATH: &str = "/games/commons";
/// A game link longer than this is refused before replaying (a long game is a few thousand).
const MAX_G: usize = 24_000;

fn seat_name(seat: Seat) -> String {
    if seat.0 == 0 {
        "you".to_string()
    } else {
        format!("computer {}", seat.0)
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn plural(n: u32, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Labour => "labour card",
        Kind::Action => "action card",
        Kind::Goodwill => "goodwill card",
    }
}

fn refused(app: &App, why: &str) -> Response {
    let body = format!(
        "<h1>Commons</h1>\n<p class=\"hint\" role=\"status\">That game can't be played on: {}.</p>\n<p class=\"hint\"><a href=\"{PATH}\">new game</a> · <a href=\"/games\">all games</a></p>",
        super::esc(why)
    );
    super::doc(
        "commons",
        &body,
        StatusCode::BAD_REQUEST,
        app.session.as_ref(),
        "",
    )
}

fn fresh_seed() -> u64 {
    let mut bytes = [0u8; 8];
    if getrandom::getrandom(&mut bytes).is_ok() {
        return u64::from_le_bytes(bytes);
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

pub async fn page(app: App, OriginalUri(uri): OriginalUri) -> Response {
    let Some(g) = query(&uri, "g") else {
        let seats = match query(&uri, "seats") {
            None => 2,
            Some(s) => match s.parse::<u8>() {
                Ok(n) if (MIN_SEATS..=MAX_SEATS).contains(&n) => n,
                _ => return refused(&app, "two to four seats"),
            },
        };
        let to = format!("{PATH}?g={}", encode(fresh_seed(), seats, &[]));
        return Redirect::to(&to).into_response();
    };
    if g.len() > MAX_G {
        return refused(&app, "the link is too long");
    }
    if let Some(p) = query(&uri, "p") {
        match decode_actions(&p) {
            Ok(one) if one.len() == 1 => {}
            Ok(_) => return refused(&app, "that isn't one action"),
            Err(e) => return refused(&app, e.0),
        }
        let next = format!("{g}{p}");
        return match replay(&next) {
            Ok(_) => Redirect::to(&format!("{PATH}?g={next}")).into_response(),
            Err(e) => refused(&app, e.0),
        };
    }
    let game = match replay(&g) {
        Ok(game) => game,
        Err(e) => return refused(&app, e.0),
    };
    let body = body(&game, &g);
    super::doc("commons", &body, StatusCode::OK, app.session.as_ref(), "")
}

fn act_link(g: &str, action: &Action, text: &str) -> String {
    format!(
        "<a href=\"{}\">{}</a>",
        super::esc(&format!("{PATH}?g={g}&p={}", encode_action(action))),
        super::esc(text)
    )
}

fn status(game: &Commons, view: &View) -> String {
    if let Some(placing) = game.placing() {
        let first = placing.groups().first();
        return match first {
            Some(group) if group.len() > 1 && group.contains(&Seat(0)) => {
                "The game is over: you tie for first.".to_string()
            }
            Some(group) if group.contains(&Seat(0)) => "The game is over: you win.".to_string(),
            Some(group) => match group.first() {
                Some(&s) => format!("The game is over: {} wins.", seat_name(s)),
                None => "The game is over.".to_string(),
            },
            None => "The game is over.".to_string(),
        };
    }
    let step = match view.pending {
        Some(Step::Trash(n)) => format!(
            "choose up to {} to trash from your hand, or none",
            plural(u32::from(n), "card", "cards")
        ),
        Some(Step::Gain(max)) => format!("take a card costing up to {max} for free"),
        _ => match view.phase {
            Phase::Act => format!(
                "act phase, {} left",
                plural(view.actions, "action", "actions")
            ),
            Phase::Hire => format!(
                "hire phase, {} to spend and {} left",
                plural(view.labour, "labour", "labour"),
                plural(view.hires, "hire", "hires")
            ),
        },
    };
    format!("Your turn: {step}.")
}

/// The legal actions of the moment, as links.
fn actions(game: &Commons, view: &View, g: &str) -> String {
    if game.to_act() != Some(Seat(0)) {
        return String::new();
    }
    let mut items: Vec<String> = Vec::new();
    for a in game.legal() {
        let text = match &a {
            Action::Play(i) => match view.hand.get(*i) {
                Some(&c) => format!("Play {}: {}", c.name(), c.text()),
                None => continue,
            },
            Action::Hire(c) => format!(
                "Hire {} for {} labour ({} left): {}",
                c.name(),
                c.cost(),
                game.left(*c),
                c.text()
            ),
            Action::Gain(c) => format!(
                "Take {} for free ({} left): {}",
                c.name(),
                game.left(*c),
                c.text()
            ),
            Action::Trash(places) if places.is_empty() => "Trash nothing".to_string(),
            Action::Trash(places) => {
                let names: Vec<&str> = places
                    .iter()
                    .filter_map(|&i| view.hand.get(i))
                    .map(|c| c.name())
                    .collect();
                format!("Trash {} from your hand", names.join(" and "))
            }
            Action::EndPhase => match view.phase {
                Phase::Act => "End the act phase and go on to hiring".to_string(),
                Phase::Hire => "End your turn".to_string(),
            },
        };
        items.push(act_link(g, &a, &text));
    }
    let list: String = items.iter().map(|i| format!("<li>{i}</li>")).collect();
    format!("<h2>Your move</h2>\n<ul>{list}</ul>")
}

fn hand(view: &View) -> String {
    let mut out = String::from("<h2>Your hand</h2>\n");
    if view.hand.is_empty() {
        out.push_str("<p>Your hand is empty.</p>");
        return out;
    }
    out.push_str("<ul>");
    for &card in &view.hand {
        out.push_str(&format!(
            "<li><strong>{}</strong> ({}, costs {}): {}</li>",
            super::esc(card.name()),
            kind_word(card.kind()),
            card.cost(),
            super::esc(card.text())
        ));
    }
    out.push_str("</ul>");
    out
}

fn market(view: &View) -> String {
    let mut out = String::from(
        "<h2>The market</h2>\n<table>\n<caption>Cards anyone may hire, with how many are left</caption>\n<thead><tr><th scope=\"col\">Card</th><th scope=\"col\">Cost</th><th scope=\"col\">Left</th><th scope=\"col\">Effect</th></tr></thead>\n<tbody>\n",
    );
    for &(card, left) in &view.market {
        out.push_str(&format!(
            "<tr><th scope=\"row\">{}</th><td>{}</td><td>{left}</td><td>{}</td></tr>\n",
            super::esc(card.name()),
            card.cost(),
            super::esc(card.text())
        ));
    }
    out.push_str("</tbody>\n</table>");
    out
}

/// A pile of cards as counts: `3 Volunteer, 1 Neighbour`.
fn counts(cards: &[Card]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut sorted = cards.to_vec();
    sorted.sort();
    let mut at = 0;
    while let Some(&card) = sorted.get(at) {
        let n = sorted.iter().skip(at).take_while(|&&c| c == card).count();
        parts.push(format!("{n} {}", card.name()));
        at += n;
    }
    if parts.is_empty() {
        "empty".to_string()
    } else {
        parts.join(", ")
    }
}

fn seats(view: &View) -> String {
    let mut out = String::from("<h2>The seats</h2>\n<ul>");
    for s in &view.seats {
        let turn = if view.to_act == Some(s.seat) {
            ", to act"
        } else {
            ""
        };
        out.push_str(&format!(
            "<li>{}: {} so far, {} taken{turn}; {}, {} in the draw pile; discard: {}",
            capital(&seat_name(s.seat)),
            plural(s.goodwill, "goodwill", "goodwill"),
            plural(s.turns, "turn", "turns"),
            if s.seat == view.seat {
                format!("{} in hand", s.hand)
            } else {
                format!("{} in hand (not shown)", s.hand)
            },
            s.draw,
            super::esc(&counts(&s.discard)),
        ));
        if !s.played.is_empty() {
            out.push_str(&format!("; played: {}", super::esc(&counts(&s.played))));
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
    out
}

fn result(game: &Commons) -> String {
    let Some(placing) = game.placing() else {
        return String::new();
    };
    let mut out = String::from("<h2>Result</h2>\n<ol>");
    for group in placing.groups() {
        let names: Vec<String> = group
            .iter()
            .map(|&s| {
                format!(
                    "{} ({})",
                    capital(&seat_name(s)),
                    plural(game.goodwill(s), "goodwill", "goodwill")
                )
            })
            .collect();
        out.push_str(&format!("<li>{}</li>", names.join(", ")));
    }
    out.push_str("</ol>");
    out
}

fn body(game: &Commons, g: &str) -> String {
    let view = game.view(Seat(0));
    let status = status(game, &view);
    let n = game.seats();
    let mut new = String::new();
    for seats in MIN_SEATS..=MAX_SEATS {
        new.push_str(&format!(
            " · <a href=\"{PATH}?seats={seats}\">{seats} seats</a>"
        ));
    }
    format!(
        "<h1>Commons</h1>
<p class=\"hint\" role=\"status\">{status}</p>
{actions}{result}{hand}
{market}
{seats}
<p class=\"hint\">You are seat 1 of {n}. Every seat starts with seven Volunteers and three Neighbours. Each turn you draw five cards, play action cards (you start with one action), then play labour cards and hire one card from the market with your labour. What you hire joins your deck. Goodwill counts at the end, from every card you own. The game ends after the turn in which three piles of the market are empty or the Charter pile is empty; most goodwill wins, then fewer turns taken. Nothing is saved: the game lives in this page's link, so bookmark it to come back. The shuffle is in the link too, so looking at it only spoils your own game.</p>
<p class=\"hint\"><a href=\"{PATH}?seats={n}\">new game</a>{new} · <a href=\"/games\">all games</a></p>",
        status = super::esc(&status),
        actions = actions(game, &view, g),
        result = result(game),
        hand = hand(&view),
        market = market(&view),
        seats = seats(&view),
    )
}
