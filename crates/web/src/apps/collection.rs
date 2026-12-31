//! `/games/collection`: Collection Deck, n3xu5 edition (`docs/design/COLLECTION-DECK.md`), against
//! the computer. Same pattern as checkers: no account, no JavaScript, nothing stored. The link
//! holds the whole game (`?g=<seed>.<moves>`), the server replays it with `n3xu5_board::deck`,
//! and every legal action on the page is a link to the next position.
//!
//! The link isn't sealed: anyone can read the deck order from the seed. That's deliberate (§3 of
//! the design): nothing is at stake and nothing is saved.

//!
//! The same table, from either seat, is Collection Deck with friends ([`super::friends`]). It's made
//! from [`View`], what one seat may see, so it has no other hand to show.

use axum::extract::OriginalUri;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::deck::{
    Action, Card, Game, Illegal, Kind, METHODS, OBSTACLES, PROBLEMS, View, aspect_names, decode,
    decode_actions, encode, encode_action, slot_letter,
};
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;

use super::friends::Hosted;
use super::games::{Computed, Eyes, capital, off_thread, query};
use super::{App, esc};

const PATH: &str = "/games/collection";

/// The credit's first sentence (shown on `/games` too), as markup.
pub const CREDIT_FIRST: &str = "Based on <em>Collection Deck</em>, designed by David Clopper for the CIA and released through FOIA requests by Mitchell Kolter and Douglas Palmer (public domain, 17 U.S.C. § 105).";

/// The rest of the credit line, exactly as §6 of the design has it.
const CREDIT_REST: &str = "With thanks to the 2018 editions by Aretskin-Hariton Games (CC BY) and by Techdirt, Diegetic Games and Randy Lubin (<em>CIA: Collect It All</em>, CC0). n3xu5 edition: the rules are CC0, the cards and the code are MIT OR Apache-2.0.";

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

/// The other seat.
fn them(eyes: &Eyes) -> Seat {
    Seat(1 - eyes.me.0.min(1))
}

fn problems(view: &View, eyes: &Eyes) -> String {
    let (me, them) = (eyes.me, them(eyes));
    let mut out = String::from("<h2>Problems</h2>\n<ul>\n");
    for (slot, s) in view.slots.iter().enumerate() {
        let Some(s) = s else {
            out.push_str(&format!(
                "<li><strong>{}</strong>: none left.</li>\n",
                slot_letter(slot)
            ));
            continue;
        };
        let p = &PROBLEMS[s.problem];
        let have = s.covered(usize::from(me.0)) & p.need;
        let effort = |seat: Seat| {
            let seat = usize::from(seat.0);
            let less = match s.deception[seat] {
                0 => String::new(),
                n => format!(" (counts {} less)", 2 * n),
            };
            format!("{}{less}", s.effort(seat))
        };
        let covered = if have == 0 {
            "none yet".to_string()
        } else {
            aspect_names(have)
        };
        out.push_str(&format!(
            "<li><strong>{}: {}</strong>, worth {} point{}. {} Target effort {}; aspects needed: {}; you cover {}. \
Your effort {}, {} {}. You have committed {}; {} has committed {}. Favoured discipline: {}.</li>\n",
            slot_letter(slot),
            esc(p.name),
            p.points,
            if p.points == 1 { "" } else { "s" },
            esc(p.text),
            p.target,
            aspect_names(p.need),
            covered,
            effort(me),
            esc(&eyes.whose(them)),
            effort(them),
            names(&s.committed[usize::from(me.0)]),
            esc(eyes.name(them)),
            names(&s.committed[usize::from(them.0)]),
            p.favoured.label(),
        ));
    }
    out.push_str("</ul>\n");
    out
}

/// The control that takes `a`, with the `card` it starts from (none for a pass). In a link the action
/// joins the moves already there: this page reads no `p`, as [`Eyes::act`]'s links have it.
fn act(eyes: &Eyes, a: &Action, text: &str, card: &str) -> String {
    if eyes.form && card.is_empty() {
        return eyes.act(&encode_action(a), text);
    }
    if eyes.form {
        // Five buttons that all say "swap this card" are told apart by the card's name.
        let p = encode_action(a);
        let (text, card) = (esc(text), esc(card));
        return format!(
            "<button form=\"mv\" name=\"p\" value=\"{p}\" aria-label=\"{text}: {card}\">{text}</button>"
        );
    }
    format!(
        "<a href=\"{}{}\">{}</a>",
        esc(&eyes.base),
        encode_action(a),
        esc(text)
    )
}

/// What an action does with the card it starts from, in words.
fn does(view: &View, a: &Action) -> String {
    match *a {
        Action::Commit { slot, .. } => format!("commit to {}", slot_letter(slot)),
        Action::Obstacle { hand, slot } => match view.hand.get(hand) {
            Some(Card::Obstacle(o)) if OBSTACLES[*o].kind == Kind::Leak => "play it".to_string(),
            _ => format!("play against {}", slot_letter(slot)),
        },
        Action::Refresh { second: None, .. } => "swap this card".to_string(),
        Action::Refresh {
            second: Some(j), ..
        } => format!("swap this and {}", card_name(&view.hand, j)),
        Action::Pass => "pass".to_string(),
    }
}

fn card_name(hand: &[Card], at: usize) -> &'static str {
    hand.get(at).map_or("a card", |c| c.name())
}

/// The seat's hand: one `<li>` per card, with a control for each thing that card can do.
fn hand(view: &View, eyes: &Eyes, legal: &[Action]) -> String {
    let (head, class, between) = match (eyes.form, legal.is_empty()) {
        (false, _) => ("", "", " · "),
        (true, true) => ("", "", ""),
        (true, false) => (" id=\"move\" tabindex=\"-1\"", " class=\"moves\"", " "),
    };
    let mut out = format!("<h2{head}>Your cards</h2>\n<ul{class}>\n");
    for (i, card) in view.hand.iter().enumerate() {
        let from = |a: &&Action| match **a {
            Action::Commit { hand, .. } | Action::Obstacle { hand, .. } => hand == i,
            Action::Refresh { first, .. } => first == i,
            Action::Pass => false,
        };
        let acts = legal.iter().filter(from);
        let name = card_name(&view.hand, i);
        let acts: Vec<String> = acts.map(|a| act(eyes, a, &does(view, a), name)).collect();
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
        out.push_str(&format!("<li>{label} {}</li>\n", acts.join(between)));
    }
    if legal.contains(&Action::Pass) {
        out.push_str(&format!(
            "<li><strong>Nothing to commit or swap</strong>: {}</li>\n",
            act(eyes, &Action::Pass, "pass", "")
        ));
    }
    out.push_str("</ul>\n");
    out
}

/// The table from one seat: the problems, its hand with what it may do, and what's hidden, counted.
fn board(game: &Game, eyes: &Eyes) -> String {
    let view = game.view(eyes.me);
    let legal = if eyes.to_move(view.to_act) {
        game.legal()
    } else {
        Vec::new()
    };
    let cards = if view.placing.is_some() {
        String::new()
    } else {
        hand(&view, eyes, &legal)
    };
    format!(
        "{}{cards}<p class=\"hint\">{} holds {} cards; {} cards are left to draw.</p>",
        problems(&view, eyes),
        esc(&capital(eyes.name(them(eyes)))),
        view.held[usize::from(them(eyes).0)],
        view.pile,
    )
}

fn score(view: &View, eyes: &Eyes) -> String {
    let them = them(eyes);
    format!(
        "Score: you {}, {} {}.",
        view.score[usize::from(eyes.me.0)],
        eyes.name(them),
        view.score[usize::from(them.0)]
    )
}

const TO_DO: &str =
    "commit a method to a problem that shares an aspect with it, play an obstacle, or swap cards.";

fn over(view: &View, eyes: &Eyes) -> Option<String> {
    let placing = view.placing.as_ref()?;
    Some(match placing.groups() {
        [_] => "The game is over: a draw.".to_string(),
        _ => eyes.over(placing),
    })
}

/// The status line of a game in a link: what the last move and its reply did, and the score.
fn status(view: &View, eyes: &Eyes, said: &[String]) -> String {
    let mut text: Vec<String> = said.iter().map(|s| format!("{s}.")).collect();
    if let Some(over) = over(view, eyes) {
        text.push(over);
    } else if said.is_empty() {
        text.push(format!("Your move. {}", capital(TO_DO)));
    }
    text.push(score(view, eyes));
    format!("<p role=\"status\">{}</p>", esc(&text.join(" ")))
}

const RULES: &str = "Each method has a discipline, the aspects it speaks to and a strength. Solve a problem by committing methods that cover every aspect it needs and add up to its effort.";

pub async fn page(app: App, OriginalUri(uri): OriginalUri, Computed(l): Computed) -> Response {
    off_thread(move || page_now(app, uri, &l)).await
}

fn page_now(app: App, uri: Uri, l: &crate::limits::GameLimits) -> Response {
    let Some(g) = query(&uri, "g") else {
        let mut seed = [0u8; 8];
        getrandom::getrandom(&mut seed).expect("OS RNG unavailable");
        let to = format!("{PATH}?g={}", encode(u64::from_le_bytes(seed), &[]));
        return Redirect::to(&to).into_response();
    };
    if g.len() > l.max_collection_chars {
        return refused(&app, "it is too long");
    }
    let Ok((seed, moves)) = decode(&g) else {
        return refused(&app, "it isn't a game link");
    };
    let mut game = Game::new(seed);
    let mut last = Vec::new();
    for a in &moves {
        let Ok(done) = game.play(a) else {
            return refused(&app, "it holds a move that isn't legal");
        };
        last = done;
    }
    let eyes = Eyes {
        names: vec!["you".into(), "the computer".into()],
        ..Eyes::alone(format!("{PATH}?g={g}"), 2)
    };
    let afters = last.iter().skip(1).map(|(g, _)| g).chain([&game]);
    let said: Vec<String> = last
        .iter()
        .zip(afters)
        .filter_map(|((before, a), after)| before.happened(&eyes, a, after))
        .collect();
    let body = format!(
        "<h1>Collection Deck</h1>
{status}
{board}
<p class=\"hint\"><a href=\"{PATH}\">new game</a> · <a href=\"/games/friends\">play with friends</a> · <a href=\"/games\">all games</a></p>
<p class=\"hint\">{RULES} Nothing is saved: the game lives in this page's link, so bookmark it to come back.</p>
{footer}",
        status = status(&game.view(eyes.me), &eyes, &said),
        board = board(&game, &eyes),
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

impl Hosted for Game {
    const KIND: &'static str = "collection";
    const TITLE: &'static str = "Collection Deck";
    const PATH: &'static str = PATH;
    const SETUPS: &'static [(&'static str, &'static str)] = &[("standard", "2 players")];

    fn deal(seed: u64, setup: &str, seats: u8) -> Result<Game, Illegal> {
        match (setup, seats) {
            ("standard", 2) => Ok(Game::new(seed)),
            ("standard", _) => Err(Illegal("two seats, no more and no fewer")),
            _ => Err(Illegal("there is no such game")),
        }
    }

    fn reseed(&mut self, seed: u64) {
        Game::reseed(self, seed);
    }

    fn write(a: &Action) -> String {
        encode_action(a)
    }

    fn read(s: &str) -> Result<Vec<Action>, Illegal> {
        decode_actions(s)
    }

    /// A turn is one action, and draws back up to five cards.
    fn reveals(&self, _a: &Action) -> bool {
        true
    }

    /// Both play to the end.
    fn alive(&self, _seat: Seat) -> bool {
        true
    }

    fn status(&self, eyes: &Eyes) -> String {
        let view = self.view(eyes.me);
        let now = over(&view, eyes).unwrap_or_else(|| {
            if view.to_act == Some(eyes.me) {
                format!("Your turn: {TO_DO}")
            } else {
                format!("{} turn: one action.", capital(&eyes.whose(them(eyes))))
            }
        });
        format!("{now} {}", score(&view, eyes))
    }

    fn board(&self, eyes: &Eyes, _uri: &Uri) -> String {
        board(self, eyes)
    }

    fn rules() -> String {
        format!(
            "{RULES} A turn is one action, and then you draw back up to five cards while there are any. The most points wins when no problem is left, or when neither of you can do anything. {CREDIT_FIRST} {CREDIT_REST}"
        )
    }

    fn words(&self, eyes: &Eyes, a: &Action) -> String {
        let view = self.view(eyes.me);
        let from = match *a {
            Action::Commit { hand, .. } | Action::Obstacle { hand, .. } => hand,
            Action::Refresh { first, .. } => first,
            Action::Pass => return "Pass".to_string(),
        };
        format!("{}: {}", card_name(&view.hand, from), does(&view, a))
    }

    /// Cards played, and cards taken by a Denial or a Leak, are face up, so they're named to both.
    /// Cards swapped go face down, and cards drawn are nobody else's business: only how many.
    fn happened(&self, eyes: &Eyes, a: &Action, after: &Game) -> Option<String> {
        let actor = self.to_act()?;
        let who = capital(eyes.name(actor));
        let other = Seat(1 - actor.0);
        // The actor's hand, for the card that leaves it to lie face up.
        let hand = self.view(actor).hand;
        let after = after.view(eyes.me);
        let lost = after.lost.map_or("a card", Card::name);
        Some(match *a {
            Action::Pass => format!("{who} passed"),
            Action::Refresh { second, .. } => format!(
                "{who} swapped {} from hand",
                if second.is_some() {
                    "2 cards"
                } else {
                    "1 card"
                }
            ),
            Action::Commit { hand: at, slot } => {
                let card = card_name(&hand, at);
                let mut line = format!("{who} committed {card} to {}", slot_letter(slot));
                if after.solved.len() > self.view(eyes.me).solved.len()
                    && let Some(p) = after.solved.last().map(|(p, _)| &PROBLEMS[*p])
                {
                    let s = if p.points == 1 { "" } else { "s" };
                    line.push_str(&format!(
                        ". {who} solved {} for {} point{s}",
                        p.name, p.points
                    ));
                }
                line
            }
            Action::Obstacle { hand: at, slot } => {
                let Some(Card::Obstacle(o)) = hand.get(at) else {
                    return None;
                };
                let (name, whose) = (OBSTACLES[*o].name, eyes.whose(other));
                let at = slot_letter(slot);
                match OBSTACLES[*o].kind {
                    Kind::Denial => format!(
                        "{who} played {name} against {whose} commitment on {at}: {lost} was discarded"
                    ),
                    Kind::Deception => format!(
                        "{who} played {name} against {whose} effort on {at}: it counts 2 less until solved"
                    ),
                    Kind::Leak => {
                        format!("{who} played {name}: {} discarded {lost}", eyes.name(other))
                    }
                }
            }
        })
    }
}
