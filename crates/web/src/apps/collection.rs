//! `/games/collection`: Collection Deck, n3xu5 edition (`docs/design/COLLECTION-DECK.md`), against
//! the computer. Same pattern as checkers: no account, no JavaScript, nothing stored. The link
//! holds the whole game (`?g=<seed>.<moves>`), the server replays it with `n3xu5_board::deck`,
//! and every legal action on the page is a link to the next position.
//!
//! The link isn't sealed: anyone can read the deck order from the seed. That's deliberate (§3 of
//! the design): nothing is at stake and nothing is saved.

use axum::extract::OriginalUri;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::deck::{
    Action, COMPUTER, Card, Game, HUMAN, Kind, METHODS, OBSTACLES, Outcome, PROBLEMS, SLOTS,
    aspect_names, decode, encode, slot_letter,
};

use super::games::{Computed, off_thread};
use super::{App, esc};

/// The longest `g` read at all: a full game is about 200 characters.
const MAX_G: usize = 600;

/// The credit's first sentence (shown on `/games` too), as markup.
pub const CREDIT_FIRST: &str = "Based on <em>Collection Deck</em>, designed by David Clopper for the CIA and released through FOIA requests by Mitchell Kolter and Douglas Palmer (public domain, 17 U.S.C. § 105).";

/// The rest of the credit line, exactly as §6 of the design has it.
const CREDIT_REST: &str = "With thanks to the 2018 editions by Aretskin-Hariton Games (CC BY) and by Techdirt, Diegetic Games and Randy Lubin (<em>CIA: Collect It All</em>, CC0). n3xu5 edition rules and cards: GPL-3.0-or-later.";

fn link(seed: u64, actions: &[Action]) -> String {
    format!("/games/collection?g={}", encode(seed, actions))
}

fn footer() -> String {
    format!("<footer><p class=\"hint\">{CREDIT_FIRST} {CREDIT_REST}</p></footer>")
}

fn refused(app: &App, why: &str) -> Response {
    let body = format!(
        "<h1>Collection Deck</h1>
<p class=\"hint\" role=\"status\">That game link can't be used: {}.</p>
<p class=\"hint\"><a href=\"/games/collection\">new game</a> · <a href=\"/games\">all games</a></p>
{}",
        esc(why),
        footer()
    );
    super::doc(
        "collection deck",
        &body,
        StatusCode::BAD_REQUEST,
        app.session.as_ref(),
        "",
    )
}

fn names(list: &[usize]) -> String {
    if list.is_empty() {
        "nothing".to_string()
    } else {
        list.iter()
            .map(|m| esc(METHODS[*m].name))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn problems(game: &Game) -> String {
    let mut out = String::from("<h2>Problems</h2>\n<ul>\n");
    for slot in 0..SLOTS {
        let Some(s) = &game.slots[slot] else {
            out.push_str(&format!(
                "<li><strong>{}</strong>: none left.</li>\n",
                slot_letter(slot)
            ));
            continue;
        };
        let p = &PROBLEMS[s.problem];
        let have = game.covered(HUMAN, slot) & p.need;
        let deception = |side: usize| match s.deception[side] {
            0 => String::new(),
            n => format!(" (counts {} less)", 2 * n),
        };
        let covered = if have == 0 {
            "none yet".to_string()
        } else {
            aspect_names(have)
        };
        out.push_str(&format!(
            "<li><strong>{}: {}</strong>, worth {} point{}. {} Target effort {}; aspects needed: {}; you cover {}. \
Your effort {}{}, the computer's {}{}. You have committed {}; the computer has committed {}. Favoured discipline: {}.</li>\n",
            slot_letter(slot),
            esc(p.name),
            p.points,
            if p.points == 1 { "" } else { "s" },
            esc(p.text),
            p.target,
            aspect_names(p.need),
            covered,
            game.effort(HUMAN, slot),
            deception(HUMAN),
            game.effort(COMPUTER, slot),
            deception(COMPUTER),
            names(&s.committed[HUMAN]),
            names(&s.committed[COMPUTER]),
            p.favoured.label(),
        ));
    }
    out.push_str("</ul>\n");
    out
}

/// The human's hand: one `<li>` per card, with a link for each thing that card can do.
fn hand(game: &Game, seed: u64, moves: &[Action]) -> String {
    let legal = game.legal();
    let next = |a: Action| {
        let mut all = moves.to_vec();
        all.push(a);
        esc(&link(seed, &all))
    };
    let mut out = String::from("<h2>Your cards</h2>\n<ul>\n");
    for (i, card) in game.hands[HUMAN].iter().enumerate() {
        let mut acts: Vec<String> = Vec::new();
        for a in &legal {
            match *a {
                Action::Commit { hand, slot } if hand == i => acts.push(format!(
                    "<a href=\"{}\">commit to {}</a>",
                    next(*a),
                    slot_letter(slot)
                )),
                Action::Obstacle { hand, slot } if hand == i => {
                    let text = match card {
                        Card::Obstacle(o) if OBSTACLES[*o].kind == Kind::Leak => {
                            "play it".to_string()
                        }
                        _ => format!("play against {}", slot_letter(slot)),
                    };
                    acts.push(format!("<a href=\"{}\">{text}</a>", next(*a)));
                }
                Action::Refresh { first, second } if first == i => {
                    let text = match second {
                        None => "swap this card".to_string(),
                        Some(j) => format!("swap this and {}", esc(game.hands[HUMAN][j].name())),
                    };
                    acts.push(format!("<a href=\"{}\">{text}</a>", next(*a)));
                }
                _ => {}
            }
        }
        let label = match *card {
            Card::Method(m) => {
                let m = &METHODS[m];
                format!(
                    "<strong>{}</strong> ({}, {}, {}): {}",
                    esc(m.name),
                    m.discipline.label(),
                    aspect_names(m.aspects),
                    m.strength,
                    esc(m.text)
                )
            }
            Card::Obstacle(o) => {
                let o = &OBSTACLES[o];
                format!(
                    "<strong>{}</strong> ({}): {}",
                    esc(o.name),
                    o.kind.label(),
                    esc(o.text)
                )
            }
        };
        out.push_str(&format!("<li>{label} {}</li>\n", acts.join(" · ")));
    }
    if legal.contains(&Action::Pass) {
        out.push_str(&format!(
            "<li><strong>Nothing to commit or swap</strong>: <a href=\"{}\">pass</a></li>\n",
            next(Action::Pass)
        ));
    }
    out.push_str("</ul>\n");
    out
}

fn status(game: &Game) -> String {
    let mut text = String::new();
    for note in [&game.human_note, &game.computer_note]
        .into_iter()
        .flatten()
    {
        text.push_str(&esc(note));
        text.push(' ');
    }
    text.push_str(match game.outcome() {
        Some(Outcome::Human) => "The game is over: you win.",
        Some(Outcome::Computer) => "The game is over: the computer wins.",
        Some(Outcome::Draw) => "The game is over: a draw.",
        None if game.human_note.is_none() => {
            "Your move. Commit a method to a problem that shares an aspect with it, play an obstacle, or swap cards."
        }
        None => "",
    });
    format!(
        "<p role=\"status\">{} Score: you {}, the computer {}.</p>",
        text.trim(),
        game.score[HUMAN],
        game.score[COMPUTER]
    )
}

pub async fn page(app: App, OriginalUri(uri): OriginalUri, _: Computed) -> Response {
    off_thread(move || page_now(app, uri)).await
}

fn page_now(app: App, uri: axum::http::Uri) -> Response {
    let g = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "g")
        .map(|(_, v)| v);
    let Some(g) = g else {
        let mut seed = [0u8; 8];
        getrandom::getrandom(&mut seed).expect("OS RNG unavailable");
        return Redirect::to(&link(u64::from_le_bytes(seed), &[])).into_response();
    };
    if g.len() > MAX_G {
        return refused(&app, "it is too long");
    }
    let Ok((seed, moves)) = decode(&g) else {
        return refused(&app, "it isn't a game link");
    };
    let mut game = Game::new(seed);
    for a in &moves {
        if game.play(*a).is_err() {
            return refused(&app, "it holds a move that isn't legal");
        }
    }
    let cards = if game.outcome().is_some() {
        String::new()
    } else {
        hand(&game, seed, &moves)
    };
    let body = format!(
        "<h1>Collection Deck</h1>
{status}
{problems}{cards}<p class=\"hint\">The computer holds {held} cards; {pile} cards are left to draw.</p>
<p class=\"hint\"><a href=\"/games/collection\">new game</a> · <a href=\"/games\">all games</a></p>
<p class=\"hint\">Each method has a discipline, the aspects it speaks to and a strength. Solve a problem by committing methods that cover every aspect it needs and add up to its effort. Nothing is saved: the game lives in this page's link, so bookmark it to come back.</p>
{footer}",
        status = status(&game),
        problems = problems(&game),
        held = game.hands[COMPUTER].len(),
        pile = game.draw.len(),
        footer = footer(),
    );
    super::doc(
        "collection deck",
        &body,
        StatusCode::OK,
        app.session.as_ref(),
        "",
    )
}
