//! `/games/commons` (`docs/design/DECKBUILDER.md` §8): a deck-builder against the computer. Like the
//! other games nothing is stored: the link holds the seed, the seat count and your actions
//! (`?g=`), and the server replays them, the computers answering as they go
//! (`n3xu5_board::commons`).
//!
//! No drawing and no JavaScript: your hand is a list of cards with their effects in words, the
//! market is a table, and the legal actions are links, so the page reads in order.
//!
//! The same page, from any seat, is Commons with friends ([`super::friends`]). It's made from
//! [`View`], what one seat may see, so it has no other hand to show.

use axum::extract::OriginalUri;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::commons::{
    Action, Card, Commons, Kind, MAX_SEATS, MIN_SEATS, Phase, Step, View, decode_actions, encode,
    encode_action, replay,
};
use n3xu5_board::deck::Illegal;
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;

use super::App;
use super::friends::Hosted;
use super::games::{self, Computed, Eyes, Replayed, capital, fresh_seed, query, replayed};

const PATH: &str = "/games/commons";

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
    games::refused(app, "Commons", "commons", PATH, why)
}

pub async fn page(app: App, OriginalUri(uri): OriginalUri, Computed(l): Computed) -> Response {
    games::off_thread(move || page_now(app, uri, &l)).await
}

fn page_now(app: App, uri: axum::http::Uri, l: &crate::limits::GameLimits) -> Response {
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
    let game = match replayed(l, PATH, &g, query(&uri, "p"), decode_actions, replay) {
        Ok(Replayed::Game(game)) => game,
        Ok(Replayed::Moved(to)) => return to,
        Err(why) => return refused(&app, why),
    };
    let eyes = Eyes::alone(format!("{PATH}?g={g}&"), game.seats());
    let body = body(&game, &eyes);
    super::doc("commons", &body, StatusCode::OK, app.session.as_ref(), "")
}

fn status(view: &View, eyes: &Eyes) -> String {
    if let Some(placing) = &view.placing {
        return eyes.over(placing);
    }
    let step = match (view.pending, view.phase) {
        (Some(_), _) if view.to_act != Some(eyes.me) => {
            "choosing a card, to finish the one they played".to_string()
        }
        (Some(Step::Trash(n)), _) => format!(
            "choose up to {} to trash from your hand, or none",
            plural(u32::from(n), "card", "cards")
        ),
        (Some(Step::Gain(max)), _) => format!("take a card costing up to {max} for free"),
        (_, Phase::Act) => format!(
            "act phase, {} left",
            plural(view.actions, "action", "actions")
        ),
        (_, Phase::Hire) => format!(
            "hire phase, {} to spend and {} left",
            plural(view.labour, "labour", "labour"),
            plural(view.hires, "hire", "hires")
        ),
    };
    let whose = capital(&eyes.whose(view.to_act.unwrap_or(eyes.me)));
    format!("{whose} turn: {step}.")
}

/// `a, b and c`.
fn listed(cards: &[Card]) -> String {
    let names: Vec<&str> = cards.iter().map(|c| c.name()).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// The cards at these places of a hand.
fn at(hand: &[Card], places: &[usize]) -> Vec<Card> {
    let found = places.iter().filter_map(|&i| hand.get(i));
    found.copied().collect()
}

/// An action of this seat's in words, before it's taken.
fn words(view: &View, a: &Action) -> String {
    let played = |i: usize| view.hand.get(i).map_or(("", ""), |c| (c.name(), c.text()));
    match a {
        Action::Play(i) => format!("Play {}: {}", played(*i).0, played(*i).1),
        Action::Hire(c) => format!(
            "Hire {} for {} labour ({} left): {}",
            c.name(),
            c.cost(),
            view.left(*c),
            c.text()
        ),
        Action::Gain(c) => format!(
            "Take {} for free ({} left): {}",
            c.name(),
            view.left(*c),
            c.text()
        ),
        Action::Trash(places) if places.is_empty() => "Trash nothing".to_string(),
        Action::Trash(places) => {
            format!("Trash {} from your hand", listed(&at(&view.hand, places)))
        }
        Action::EndPhase => match view.phase {
            Phase::Act => "End the act phase and go on to hiring".to_string(),
            Phase::Hire => "End your turn".to_string(),
        },
    }
}

/// The legal actions of the moment, one control each.
fn actions(view: &View, eyes: &Eyes, legal: &[Action]) -> String {
    if !eyes.to_move(view.to_act) {
        return String::new();
    }
    let mut items: Vec<String> = legal
        .iter()
        .map(|a| eyes.act(&encode_action(a), &words(view, a)))
        .collect();
    // A form may carry several actions, so all the labour in a hand is one press. It's played from
    // the hand's end, so the places before it keep their numbers.
    let labour: Vec<Action> = (0..view.hand.len())
        .rev()
        .filter(|&i| view.hand.get(i).is_some_and(|c| c.kind() == Kind::Labour))
        .map(Action::Play)
        .collect();
    if eyes.form && view.pending.is_none() && labour.len() > 1 {
        let all: String = labour.iter().map(encode_action).collect();
        let cards = format!("all {} labour cards", labour.len());
        items.push(match view.phase {
            Phase::Act => eyes.act(
                &format!("{}{all}", encode_action(&Action::EndPhase)),
                &format!("Go on to hiring and play {cards}"),
            ),
            Phase::Hire => eyes.act(&all, &format!("Play {cards}")),
        });
    }
    let list: String = items.iter().map(|i| format!("<li>{i}</li>")).collect();
    let (head, class) = if eyes.form {
        (" id=\"move\" tabindex=\"-1\"", " class=\"moves\"")
    } else {
        ("", "")
    };
    format!("<h2{head}>Your move</h2>\n<ul{class}>{list}</ul>")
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

fn seats(view: &View, eyes: &Eyes) -> String {
    let mut out = String::from("<h2>The seats</h2>\n<ul>");
    for s in &view.seats {
        let turn = if view.to_act == Some(s.seat) {
            ", to act"
        } else {
            ""
        };
        out.push_str(&format!(
            "<li>{}: {} so far, {} taken{turn}; {}, {} in the draw pile; discard: {}",
            super::esc(&capital(eyes.name(s.seat))),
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

fn result(view: &View, eyes: &Eyes) -> String {
    let Some(placing) = &view.placing else {
        return String::new();
    };
    let mut out = String::from("<h2>Result</h2>\n<ol>");
    for group in placing.groups() {
        let names: Vec<String> = view
            .seats
            .iter()
            .filter(|s| group.contains(&s.seat))
            .map(|s| {
                format!(
                    "{} ({})",
                    capital(eyes.name(s.seat)),
                    plural(s.goodwill, "goodwill", "goodwill")
                )
            })
            .collect();
        out.push_str(&format!("<li>{}</li>", super::esc(&names.join(", "))));
    }
    out.push_str("</ol>");
    out
}

/// The game from one seat: its actions, the result, its hand, the market and the seats.
fn board(game: &Commons, eyes: &Eyes) -> String {
    let view = game.view(eyes.me);
    format!(
        "{}{}{}\n{}\n{}",
        actions(&view, eyes, &game.legal()),
        result(&view, eyes),
        hand(&view),
        market(&view),
        seats(&view, eyes)
    )
}

const RULES: &str = "Every seat starts with seven Volunteers and three Neighbours. Each turn you draw five cards, play action cards (you start with one action), then play labour cards and hire one card from the market with your labour. What you hire joins your deck. Goodwill counts at the end, from every card you own. The game ends after the turn in which three piles of the market are empty or the Charter pile is empty; most goodwill wins, then fewer turns taken.";

fn body(game: &Commons, eyes: &Eyes) -> String {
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
{board}
<p class=\"hint\">You are seat 1 of {n}. {RULES} Nothing is saved: the game lives in this page's link, so bookmark it to come back. The shuffle is in the link too, so looking at it only spoils your own game.</p>
<p class=\"hint\"><a href=\"{PATH}?seats={n}\">new game</a>{new} · <a href=\"/games/friends\">play with friends</a> · <a href=\"/games\">all games</a></p>",
        status = super::esc(&status(&game.view(eyes.me), eyes)),
        board = board(game, eyes),
    )
}

/// `a Garden`.
fn one(card: Card) -> String {
    let a = match card {
        Card::MutualAid => "",
        Card::Organiser | Card::Assembly => "an ",
        _ => "a ",
    };
    format!("{a}{}", card.name())
}

/// What `after` holds that `before` didn't.
fn drawn(before: &[Card], after: &[Card]) -> Vec<Card> {
    let mut had = before.to_vec();
    let mut new = after.to_vec();
    new.retain(|c| match had.iter().position(|h| h == c) {
        Some(i) => {
            had.remove(i);
            false
        }
        None => true,
    });
    new
}

impl Hosted for Commons {
    const KIND: &'static str = "commons";
    const TITLE: &'static str = "Commons";
    const PATH: &'static str = PATH;
    const SETUPS: &'static [(&'static str, &'static str)] = &[("standard", "2 to 4 players")];

    fn deal(seed: u64, setup: &str, seats: u8) -> Result<Commons, Illegal> {
        if setup != "standard" {
            return Err(Illegal("there is no such game"));
        }
        Commons::new(seed, seats)
    }

    fn reseed(&mut self, seed: u64) {
        Commons::reseed(self, seed);
    }

    fn write(a: &Action) -> String {
        encode_action(a)
    }

    fn read(s: &str) -> Result<Vec<Action>, Illegal> {
        decode_actions(s)
    }

    fn reveals(&self, a: &Action) -> bool {
        self.draws(a)
    }

    /// Everybody plays to the end.
    fn alive(&self, _seat: Seat) -> bool {
        true
    }

    fn status(&self, eyes: &Eyes) -> String {
        status(&self.view(eyes.me), eyes)
    }

    fn board(&self, eyes: &Eyes, _uri: &axum::http::Uri) -> String {
        board(self, eyes)
    }

    fn rules() -> String {
        RULES.to_string()
    }

    fn words(&self, eyes: &Eyes, a: &Action) -> String {
        words(&self.view(eyes.me), a)
    }

    /// Cards played, hired, taken and trashed are face up, so they're named to everyone; cards drawn
    /// are named only to whoever drew them.
    fn happened(&self, eyes: &Eyes, a: &Action, after: &Commons) -> Option<String> {
        let actor = self.to_act()?;
        let who = capital(eyes.name(actor));
        // The actor's hand, for the cards that leave it by this action, which everyone sees.
        let mut held = self.view(actor).hand;
        Some(match a {
            Action::EndPhase if self.phase() == Phase::Hire && self.hires_left() > 0 => {
                format!("{who} hired nobody")
            }
            Action::EndPhase => return None,
            Action::Hire(c) => format!("{who} hired {}", one(*c)),
            Action::Gain(c) => format!("{who} took {} for free", one(*c)),
            Action::Trash(places) if places.is_empty() => format!("{who} trashed nothing"),
            Action::Trash(places) => format!("{who} trashed {}", listed(&at(&held, places))),
            Action::Play(i) => {
                let card = *held.get(*i)?;
                held.remove(*i);
                let mut line = format!("{who} played {}", card.name());
                let mine = after.view(eyes.me);
                if actor == eyes.me {
                    let new = drawn(&held, &mine.hand);
                    if !new.is_empty() {
                        line.push_str(&format!(" and drew {}", listed(&new)));
                    }
                } else {
                    let holds = mine.seats.iter().find(|s| s.seat == actor)?.hand;
                    let n = u32::try_from(holds.saturating_sub(held.len())).ok()?;
                    if n > 0 {
                        line.push_str(&format!(" and drew {}", plural(n, "card", "cards")));
                    }
                    let new = drawn(&self.view(eyes.me).hand, &mine.hand);
                    if !new.is_empty() {
                        line.push_str(&format!(". You drew {} from it", listed(&new)));
                    }
                }
                line
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use n3xu5_board::Rng;
    use n3xu5_board::sample::Sample;

    /// A player's page is the same whatever the cards they can't see are: the hidden cards dealt
    /// again change no word of it, nor of what they're told happened.
    #[test]
    fn a_page_is_made_only_from_what_its_seat_may_see() {
        let uri = axum::http::Uri::from_static("/");
        let mut hidden = 0;
        for seed in 0..10 {
            let mut rng = Rng::new(seed);
            let seats = 2 + (seed % 3) as u8;
            let mut game = Commons::new(seed, seats).unwrap();
            for _ in 0..200 {
                let legal = game.legal();
                // Anything but the last, the end of the phase, while there's anything else.
                let some = legal.len().saturating_sub(1).max(1) as u64;
                let Some(a) = legal.get(rng.below(some) as usize) else {
                    break;
                };
                let before = game.clone();
                Hosted::reseed(&mut game, rng.next_u64());
                game.apply(a).unwrap();
                for me in (0..seats).map(Seat) {
                    let eyes = Eyes {
                        me,
                        names: (0..seats).map(|s| format!("@{s}")).collect(),
                        base: "/x?".into(),
                        form: true,
                        away: false,
                    };
                    let other = game.deal(me, &mut rng);
                    let all = (0..seats).map(Seat);
                    hidden += i32::from(all.clone().any(|s| other.view(s) != game.view(s)));
                    assert_eq!(other.board(&eyes, &uri), game.board(&eyes, &uri));
                    assert_eq!(Hosted::status(&other, &eyes), game.status(&eyes));
                    assert_eq!(
                        before.happened(&eyes, a, &other),
                        before.happened(&eyes, a, &game)
                    );
                }
            }
        }
        assert!(hidden > 2000, "{hidden}");
    }
}
