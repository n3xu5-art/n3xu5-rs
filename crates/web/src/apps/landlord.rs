//! `/games/late-stage-capitalism` (`docs/design/LANDLORDS-GAME.md` §10): the 1904 patent's game, against
//! the computer or with friends ([`super::friends`]). Alone, nothing is stored: the link holds the
//! seed, the setup, the seat count and your actions (`?g=`), and the server replays them
//! (`n3xu5_board::landlord`).
//!
//! The title is ours, because the patent game's name is somebody's trademark today: it stands only
//! in [`rules`], in one sentence of fact. The board is drawn by the stylesheet from one list of the
//! forty spaces: a square where there's room for one, two columns on a phone.

use axum::extract::OriginalUri;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::deck::Illegal;
use n3xu5_board::landlord::{
    Action, FINE, FIVE, INTEREST, JAIL, LEGACY, LUXURY, LUXURY_COUNTS, Landlord, MAX_SEATS,
    MIN_SEATS, NOTE, Note, Phase, Purse, ROUND_LIMIT, SECURITY, SPACES, Setup, Space, Step,
    TICKETS, WAGES, Way, decode, decode_actions, encode, encode_action, replay_each, space,
};
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;

use super::App;
use super::friends::{Hosted, News};
use super::games::{self, Computed, Eyes, Replayed, capital, fresh_seed, listed, query, replayed};

const PATH: &str = "/games/late-stage-capitalism";
const TITLE: &str = "Late Stage Capitalism";

/// What the game can be set up as, here and with friends.
const SETUPS: &[(&str, &str)] = &[
    (
        "tickets5",
        "2 to 4 players, the full game, lot tickets first",
    ),
    ("tickets3", "three times around, lot tickets first"),
    ("tickets2", "twice around, lot tickets first"),
    ("tickets1", "once around, lot tickets first (the shortest)"),
    ("open5", "five times around, $100 each and no tickets"),
    ("open3", "three times around, $100 each and no tickets"),
    ("open2", "twice around, $100 each and no tickets"),
    ("open1", "once around, $100 each and no tickets"),
];

fn setup(name: &str) -> Result<Setup, Illegal> {
    let known = SETUPS.iter().find(|(v, _)| *v == name);
    known
        .and_then(|(v, _)| Setup::from_name(v))
        .ok_or(Illegal("there is no such game"))
}

pub async fn page(app: App, OriginalUri(uri): OriginalUri, Computed(l): Computed) -> Response {
    games::off_thread(move || page_now(app, uri, &l)).await
}

fn page_now(app: App, uri: Uri, l: &crate::limits::GameLimits) -> Response {
    let refused = |why| games::refused(&app, TITLE, TITLE, PATH, why);
    let Some(g) = query(&uri, "g") else {
        let asked = query(&uri, "setup").map_or(Ok(Setup::PATENT), |name| setup(&name));
        let seats = query(&uri, "seats").map_or(Ok(3), |n| n.parse::<u8>());
        return match (asked, seats) {
            (Err(why), _) => refused(why.0),
            (Ok(setup), Ok(n)) if (MIN_SEATS..=MAX_SEATS).contains(&n) => {
                let g = encode(fresh_seed(), setup, n, &[]);
                Redirect::to(&format!("{PATH}?g={g}")).into_response()
            }
            _ => refused("two to four seats"),
        };
    };
    match replayed(l, PATH, &g, query(&uri, "p"), decode_actions, told) {
        Ok(Replayed::Game((game, news))) => {
            let eyes = Eyes::alone(format!("{PATH}?g={g}&"), game.seats());
            let body = body(&game, &eyes, &news);
            super::doc(TITLE, &body, StatusCode::OK, app.session.as_ref(), "")
        }
        Ok(Replayed::Moved(to)) => to,
        Err(why) => refused(why),
    }
}

/// The game in a link, and all that happened in it.
fn told(g: &str) -> Result<(Landlord, News), Illegal> {
    let eyes = Eyes::alone(String::new(), decode(g)?.2);
    let mut news = News::default();
    let game = replay_each(g, |before, a, after| {
        news.tell(happened(before, &eyes, a, after));
    })?;
    Ok((game, news))
}

// ── words ────────────────────────────────────────────────────────────────────────────────

/// A space as a sentence has it: `Lot 9`, `the light franchise`.
fn place(at: u8) -> String {
    let name = space(at).name();
    match space(at) {
        Space::Franchise(_) | Space::PublicPark | Space::Legacy => {
            format!("the {}", name.to_lowercase())
        }
        Space::Luxury => "a luxury".into(),
        // There are four, each with a lot right after it.
        Space::Railroad => format!("the railroad before {}", space(at + 1).name()),
        Space::NoTrespassing("No trespassing") => "the no-trespassing land".into(),
        _ => name,
    }
}

/// What stopping at the end of `step` does, for the seat to act: `, for sale at $90`.
fn leads(game: &Landlord, eyes: &Eyes, step: Step) -> String {
    let mut out = String::new();
    if step.around {
        out.push_str(&format!(", with ${WAGES} wages for going around"));
    }
    if game.last(step) {
        return out + ", and the game ends there";
    }
    let (to, amount) = game.bill(step.to);
    let short = amount > game.cash_after(step);
    let credit = game.credit(eyes.me) > 0;
    let price = space(step.to).price();
    if price > 0 && game.owner(step.to).is_none() {
        out.push_str(&format!(", for sale at ${price}"));
        if price <= game.cash_after(step) + game.credit(eyes.me) * NOTE {
            return out;
        }
        out.push_str(", more than you could raise");
    }
    if short && !credit && space(step.to) == Space::Luxury {
        return format!("{out}, a luxury for ${LUXURY} you don't have, so you'd lose the move");
    }
    out.push_str(&match (space(step.to), game.owner(step.to)) {
        (Space::Luxury, _) => format!(". Pay ${LUXURY} for it or lose the move"),
        (Space::Franchise(_), None) => ", and its charter is yours for nothing".into(),
        (Space::NoTrespassing(_), _) => ", and so to jail".into(),
        (Space::Legacy, _) => format!(", for ${LEGACY}"),
        (_, Some(_)) if amount == 0 => ", which is yours".into(),
        _ if amount == 0 => ", where nothing is asked".into(),
        _ => format!(", and pay {}", owed(game, eyes, step.to, to, amount)),
    });
    match (short, credit) {
        (true, true) => out.push_str(". You'd borrow from the Bank for it"),
        (true, false) => out.push_str(". You can't pay, so it would be the poorhouse"),
        _ => {}
    }
    out
}

/// What is paid at a space, to whom and why: `$9 rent to @bob`, `$5 tax on bread`.
fn owed(game: &Landlord, eyes: &Eyes, at: u8, to: Purse, amount: i64) -> String {
    match (space(at), to) {
        (s @ Space::Lot(_), Purse::Player(p)) => {
            // Half the rent of a lot of $1 is all of it.
            let half = game.owner(at) != Some(p) || amount < s.rent();
            let why = if half {
                ", half the rent, for coming second"
            } else {
                " rent"
            };
            format!("{} ${amount}{why}", eyes.name(p))
        }
        (Space::Lot(_), _) => format!("the public treasury ${amount} rent"),
        (Space::Railroad, _) => format!("the ${amount} fare"),
        (Space::Luxury, _) => format!("${amount} for it"),
        (Space::Franchise(name), Purse::Player(p)) => format!(
            "{} ${amount} for {}",
            eyes.name(p),
            name.trim_end_matches(" franchise").to_lowercase()
        ),
        (s, _) => format!("${amount} tax on {}", s.name().to_lowercase()),
    }
}

/// An action of the seat to act, before it's taken.
fn words(game: &Landlord, eyes: &Eyes, a: &Action) -> String {
    let me = eyes.me;
    let cash = game.purse(Purse::Player(me));
    let at = game.players().get(usize::from(me.0)).map_or(0, |p| p.at);
    match (*a, game.phase()) {
        (Action::Throw, _) => "Throw the dice".into(),
        (Action::PayFine, _) => format!("Pay the ${FINE} fine and leave jail before you throw"),
        (Action::Borrow, _) => {
            format!("Borrow ${NOTE} from the Bank, for ${INTEREST} each time you're paid wages")
        }
        (Action::Repay, _) => format!("Pay back ${NOTE}, leaving you ${}", cash - NOTE),
        (Action::Move(way), Phase::Move(a, b)) => {
            let Some(step) = game.step(way) else {
                return String::new();
            };
            let how = match way {
                Way { pass: true, back } => format!(
                    "Move {}{} and ride the railroad on",
                    a + b,
                    if back { " back" } else { "" }
                ),
                Way { back: true, .. } => format!("Move {} back", a + b),
                Way { back: false, .. } => format!("Move {}", a + b),
            };
            let full = step.full.map_or(String::new(), |lot| {
                format!(" (short of {}, which is full)", place(lot))
            });
            format!(
                "{how} to {}{full}{}",
                place(step.to),
                leads(game, eyes, step)
            )
        }
        (Action::Move(_), _) => "Move".into(),
        (Action::Buy, Phase::Luxury(step)) => format!(
            "Buy the luxury for ${LUXURY} and move there, leaving you ${}. It counts ${LUXURY_COUNTS} at the end",
            game.cash_after(step) - LUXURY
        ),
        (Action::Buy, phase) => {
            let lot = if let Phase::Ticket(lot) = phase {
                lot
            } else {
                at
            };
            let price = space(lot).price();
            format!(
                "Buy {} for ${price}, leaving you ${}",
                place(lot),
                cash - price
            )
        }
        (Action::Decline, Phase::Ticket(_)) => "Put the ticket back".into(),
        (Action::Decline, Phase::Luxury(_)) => {
            format!("Leave it, lose the move and stay on {}", place(at))
        }
        (Action::Decline, _) => {
            let (to, amount) = game.bill(at);
            format!("Don't buy, and pay {}", owed(game, eyes, at, to, amount))
        }
    }
}

fn dice(a: u8, b: u8) -> String {
    if a == b {
        format!("a double {a}")
    } else {
        format!("{a} and {b}")
    }
}

/// Whose turn it is and what they do now, or who won.
fn status(game: &Landlord, eyes: &Eyes) -> String {
    if let Some(placing) = game.placing() {
        return eyes.over(&placing);
    }
    let seat = game.to_act().unwrap_or(eyes.me);
    let player = game.players().get(usize::from(seat.0));
    let step = match game.phase() {
        Phase::Ticket(at) => {
            let (s, left) = (space(at), game.tickets(seat).len() - 1);
            let more = match left {
                0 => "the last ticket".to_string(),
                n => format!("{n} more to come"),
            };
            format!(
                "a ticket for {}, ${} with a rent of ${} ({more}). Buy the lot or put the ticket back",
                s.name(),
                s.price(),
                s.rent()
            )
        }
        Phase::Throw if player.is_some_and(|p| p.jailed) => {
            "in jail, throw a double to come out".into()
        }
        Phase::Throw if player.is_some_and(|p| p.poor) => {
            "in the poorhouse, throw a move that can be paid for".into()
        }
        Phase::Throw => "throw the dice".into(),
        Phase::Move(a, b) => format!("{} thrown, choose how to move", dice(a, b)),
        Phase::Lot => {
            let at = player.map_or(0, |p| p.at);
            format!("{} is for sale at ${}", place(at), space(at).price())
        }
        Phase::Luxury(step) => format!(
            "the throw ends on a luxury. Buy it for ${LUXURY}{}, or lose the move",
            if step.around {
                ", with wages on the way"
            } else {
                ""
            }
        ),
        Phase::Over => String::new(),
    };
    format!("{} turn: {step}.", capital(&eyes.whose(seat)))
}

/// What `a` did, from the engine's own notes: `@bob threw 3 and 4, moved to Lot 9 and paid you $9
/// rent`.
fn happened(before: &Landlord, eyes: &Eyes, a: &Action, after: &Landlord) -> Option<String> {
    let actor = before.to_act()?;
    let was = before.players().get(usize::from(actor.0))?;
    let now = after.players().get(usize::from(actor.0))?;
    let mut at = was.at;
    let mut full = None;
    let mut price = None;
    let mut did: Vec<String> = Vec::new();
    for note in after.notes() {
        did.push(match *note {
            Note::Threw(a, b) => format!("threw {}", dice(a, b)),
            Note::Full(lot) => {
                full = Some(lot);
                continue;
            }
            Note::Moved(to) => {
                at = to;
                let how = match a {
                    Action::Move(Way { pass: true, .. }) => "rode the railroad on to",
                    Action::Move(Way { back: true, .. }) => "moved back to",
                    _ => "moved to",
                };
                let short = full.map_or(String::new(), |lot| {
                    format!(" (one short of {}, which was full)", place(lot))
                });
                format!("{how} {}{short}", place(to))
            }
            Note::Paid { from, to, amount } => match (from, to, a) {
                (Purse::Wages, ..) => format!(
                    "went around ({} of {}) for ${amount} wages",
                    now.laps,
                    after.setup().laps
                ),
                (Purse::Bank, _, a) if *a != Action::Borrow && now.legacies > was.legacies => {
                    format!("came into ${amount}")
                }
                (Purse::Bank, ..) => format!("borrowed ${amount} from the Bank"),
                (_, Purse::Bank, Action::Repay) => format!("paid the Bank back ${amount}"),
                (_, Purse::Bank, _) => format!("paid the Bank ${amount} interest"),
                (.., Action::PayFine) => format!("paid the ${amount} fine and left jail"),
                (.., Action::Buy) if !matches!(before.phase(), Phase::Luxury(_)) => {
                    price = Some(amount);
                    continue;
                }
                _ => format!("paid {}", owed(before, eyes, at, to, amount)),
            },
            Note::Bought(lot) => {
                format!("bought {} for ${}", place(lot), price.unwrap_or_default())
            }
            Note::Charter(_) => format!("took its charter, so others now pay ${FIVE} there"),
            Note::LostMove if *a == Action::Decline => "left a luxury and lost the move".into(),
            Note::LostMove => "lost the move, which ended on a luxury too dear to buy".into(),
            Note::ToJail => "went to jail for trespassing".into(),
            Note::Released => "came out of jail".into(),
            Note::ToPoorhouse => "went to the poorhouse, unable to pay".into(),
            Note::Stayed if was.jailed => "stayed in jail".into(),
            Note::Stayed => "stayed in the poorhouse".into(),
        });
    }
    if let (true, Phase::Ticket(lot)) = (did.is_empty(), before.phase()) {
        did.push(format!("put back the ticket for {}", place(lot)));
    }
    (!did.is_empty()).then(|| format!("{} {}", capital(eyes.name(actor)), listed(&did)))
}

// ── the board ────────────────────────────────────────────────────────────────────────────

/// A seat's letter, in a square for an owner and a round for a checker, and what it says aloud.
fn mark(seat: Seat, class: &str, says: &str) -> String {
    format!(
        "<span role=\"img\" class=\"{class} fta-t{}\" aria-label=\"{}\">{}</span>",
        seat.0,
        super::esc(says),
        char::from(b'A' + seat.0)
    )
}

/// Where a space is drawn, as (column, row) from 1: from the top left corner, clockwise.
fn cell(at: u8) -> (u8, u8) {
    match (at / 10, at % 10) {
        (0, n) => (n + 1, 1),
        (1, n) => (11, n + 1),
        (2, n) => (11 - n, 11),
        (_, n) => (1, 11 - n),
    }
}

/// What a space asks or gives, in the fewest words.
fn terms(at: u8, owned: bool) -> String {
    match space(at) {
        Space::MotherEarth => format!("${WAGES} wages"),
        s @ Space::Lot(_) if owned => format!("rent ${}", s.rent()),
        s @ Space::Lot(_) => format!("${}", s.price()),
        Space::Necessity(_) if at == JAIL => format!("${FIVE} tax. The jail"),
        Space::Necessity(_) => format!("${FIVE} tax"),
        Space::NoTrespassing(_) => "to jail".into(),
        Space::Railroad => format!("${FIVE} fare"),
        Space::Luxury => format!("${LUXURY}"),
        Space::Franchise(_) if owned => format!("${FIVE} toll"),
        Space::Franchise(_) => "free charter".into(),
        Space::PublicPark => "free. The poorhouse".into(),
        Space::Legacy => format!("${LEGACY} for you"),
    }
}

fn spaces(game: &Landlord, eyes: &Eyes) -> String {
    let checkers = |at| {
        let all = (0..).map(Seat).zip(game.players());
        all.filter(move |(_, p)| p.at == at).map(|(s, _)| {
            let is = if s == eyes.me { "are" } else { "is" };
            mark(s, "fta-on", &format!("{} {is} here", eyes.name(s)))
        })
    };
    (0..SPACES)
        .map(|at| {
            let owner = game.owner(at).map_or(String::new(), |s| {
                mark(s, "fta-own", &format!("owned by {}", eyes.name(s)))
            });
                        let me = game.players().get(usize::from(eyes.me.0));
            let kind = match (space(at).rent() > 0, me.is_some_and(|p| p.at == at)) {
                (true, true) => " class=\"fta-here\"",
                (true, false) => "",
                (false, true) => " class=\"fta-else fta-here\"",
                (false, false) => " class=\"fta-else\"",
            };

            let (column, row) = cell(at);
            format!(
                "<li{kind} style=\"--c:{column};--r:{row}\"><b>{}</b> <span>{}</span> {owner}{}</li>\n",
                space(at).name(),
                terms(at, !owner.is_empty()),
                checkers(at).collect::<String>()
            )
        })
        .collect()
}

/// Where everyone is, and what they have.
fn players(game: &Landlord, eyes: &Eyes) -> String {
    let rows: String = (0..)
        .map(Seat)
        .zip(game.players())
        .map(|(s, p)| {
            let mut now = match () {
                () if p.jailed => "in jail".to_string(),
                () if p.poor => "in the poorhouse".to_string(),
                () => format!("on {}", place(p.at)),
            };
            if p.luxuries > 0 {
                now.push_str(&format!(", luxuries: {}", p.luxuries));
            }
            format!(
                "<tr><th scope=\"row\"><span aria-hidden=\"true\" class=\"fta-on fta-t{}\">{}</span> {}<small>{now}</small></th><td>${}</td><td>{} of {}</td><td>${}</td><td>${}</td></tr>",
                s.0,
                char::from(b'A' + s.0),
                super::esc(&capital(eyes.name(s))),
                p.cash,
                p.laps,
                game.setup().laps,
                p.notes * NOTE,
                game.worth(s)
            )
        })
        .collect();
    format!(
        "<h2>Where everyone stands</h2>
<table class=\"fta-players\"><thead><tr><th scope=\"col\">Player</th><th scope=\"col\">Cash</th><th scope=\"col\">Around</th><th scope=\"col\">Owes</th><th scope=\"col\">Worth</th></tr></thead><tbody>{rows}</tbody></table>
<p class=\"hint\">So far the public treasury has taken ${} and the railroad ${}. On the board, a square letter owns the space and a round one stands on it.</p>",
        game.purse(Purse::Treasury),
        game.purse(Purse::Railroad)
    )
}

/// The decision, one button for each real choice.
fn actions(game: &Landlord, eyes: &Eyes) -> String {
    if !eyes.to_move(game.to_act()) {
        return String::new();
    }
    let items: String = game
        .legal()
        .iter()
        .map(|a| {
            format!(
                "<li>{}</li>",
                eyes.act(&encode_action(a), &words(game, eyes, a))
            )
        })
        .collect();
    format!(
        "<h2 id=\"move\" tabindex=\"-1\">Your move, with ${} in hand</h2>\n<ul class=\"moves\">{items}</ul>\n",
        game.purse(Purse::Player(eyes.me))
    )
}

fn result(game: &Landlord, eyes: &Eyes) -> String {
    let Some(placing) = game.placing() else {
        return String::new();
    };
    let mut out = String::from("<h2>Result</h2>\n<ol>");
    for group in placing.groups() {
        for &s in group {
            let Some(p) = game.players().get(usize::from(s.0)) else {
                continue;
            };
            out.push_str(&format!(
                "<li value=\"{}\">{}: ${}. That is ${} in lots, ${} in cash and ${} in luxuries, less ${} owed.</li>",
                placing.groups().iter().take_while(|g| !g.contains(&s)).map(Vec::len).sum::<usize>() + 1,
                super::esc(&capital(eyes.name(s))),
                game.worth(s),
                game.lots(s),
                p.cash,
                p.luxuries * LUXURY_COUNTS,
                p.notes * NOTE
            ));
        }
    }
    out + "</ol>\n"
}

/// The same facts as the board, as a table.
fn lots(game: &Landlord, eyes: &Eyes) -> String {
    let rows: String = (0..SPACES)
        .filter_map(|at| {
            let (price, rent) = match space(at) {
                s @ Space::Lot(_) => (format!("${}", s.price()), s.rent()),
                Space::Franchise(_) => ("free".to_string(), FIVE),
                _ => return None,
            };
            let owner = game.owner(at).map_or("nobody", |s| eyes.name(s));
            Some(format!(
                "<tr><th scope=\"row\">{}</th><td>{price}</td><td>${rent}</td><td>{}</td></tr>",
                space(at).name(),
                super::esc(owner)
            ))
        })
        .collect();
    format!(
        "<details><summary>Every lot and franchise: price, rent and owner</summary>
<table><thead><tr><th scope=\"col\">Space</th><th scope=\"col\">Price</th><th scope=\"col\">Rent</th><th scope=\"col\">Owner</th></tr></thead><tbody>{rows}</tbody></table></details>\n"
    )
}

fn how_to_play(setup: Setup) -> String {
    let start = if setup.tickets {
        format!(
            "Everyone starts with ${}. {TICKETS} tickets are dealt round, each for one lot. Buy the lot at its price or put the ticket back; a lot put back stays for sale on the board.",
            setup.cash()
        )
    } else {
        format!(
            "Everyone starts with ${}, and buys lots by stopping on them.",
            setup.cash()
        )
    };
    format!(
        "<details><summary>How to play</summary>
<ul class=\"fta-rules\">
<li><strong>The aim.</strong> Be worth the most when the last player has gone around for the last time: lots at their price, cash, and ${LUXURY_COUNTS} for each luxury, less what you owe the Bank.</li>
<li><strong>The start.</strong> {start}</li>
<li><strong>A turn</strong> is one throw of two dice. A double doesn't throw again.</li>
<li><strong>Lots.</strong> Stop on one for sale and you buy it, or pay its rent to the public treasury. Stop on somebody's and you pay them. The rent is a tenth of the price.</li>
<li><strong>Sharing a lot.</strong> The second to stand there pays the first half the rent, whoever owns it. Two fill it: a third stops one space short.</li>
<li><strong>Bread, coal, shelter and clothing</strong> cost ${FIVE} tax, and the railroad a ${FIVE} fare.</li>
<li><strong>A double that goes by a railroad</strong> may ride to the next one, ten spaces on, and finish the count from there.</li>
<li><strong>Light and water.</strong> The first to stop there gets the charter for nothing. After that everyone else pays them ${FIVE}.</li>
<li><strong>Luxuries</strong> cost ${LUXURY} and count ${LUXURY_COUNTS}. You decide before you move. Leave one and the move doesn't happen: you stay where you were, with no wages if the throw had taken you around.</li>
<li><strong>No trespassing.</strong> Stop there and you're in jail, on the coal corner, until you throw a double or pay ${FINE} before a throw.</li>
<li><strong>Mother Earth</strong> pays ${WAGES} wages each time you reach or pass it: \"Labor upon Mother Earth produces wages\", as the board of 1904 has it. The legacy pays ${LEGACY}.</li>
<li><strong>The Bank</strong> lends ${NOTE} for each full ${SECURITY} of lots you own, for ${INTEREST} each time you're paid wages. A bill you can't pay is borrowed for by itself.</li>
<li><strong>The poorhouse</strong> is for a bill you can't pay or borrow for. The bill is dropped and you keep your turns, but you move only on a throw whose space you can pay for.</li>
<li><strong>After your last time around</strong> you play on without wages until everyone is done, and may move either way if you owe nothing.</li>
<li>A game nobody finishes is counted up after {ROUND_LIMIT} rounds.</li>
</ul></details>\n"
    )
}

/// The game from one seat: what they may do, the board with everyone's money in the middle, the
/// result, and the folded words.
fn board(game: &Landlord, eyes: &Eyes) -> String {
    format!(
        "{}<div class=\"fta\"><div class=\"fta-mid\">{}{}</div>
<ol start=\"0\" aria-label=\"The board, from Mother Earth around\">
{}</ol></div>
{}{}",
        result(game, eyes),
        actions(game, eyes),
        players(game, eyes),
        spaces(game, eyes),
        lots(game, eyes),
        how_to_play(game.setup())
    )
}

/// The one place the patent game's name stands: a sentence of fact.
fn rules() -> String {
    "Go around the board, buy lots and collect their rent; whoever is worth the most at the end wins. The rules of US patent 748,626 (1904), The Landlord's Game, by Lizzie J. Magie. No tie to any other game of a similar name.".into()
}

fn body(game: &Landlord, eyes: &Eyes, news: &News) -> String {
    let now = game.setup().name();
    let options = |all: Vec<(String, String)>, picked: &str| -> String {
        let each = all.iter().map(|(v, words)| {
            let on = if v == picked { " selected" } else { "" };
            format!("<option value=\"{v}\"{on}>{words}</option>")
        });
        each.collect()
    };
    let setups = SETUPS.iter().map(|&(v, w)| (v.to_string(), w.to_string()));
    let seats = (MIN_SEATS..=MAX_SEATS).map(|n| {
        let others = if n == 2 { "computer" } else { "computers" };
        (n.to_string(), format!("you and {} {others}", n - 1))
    });
    format!(
        "<h1>{TITLE}</h1>
<p class=\"hint\" role=\"status\">{status}</p>
{news}{board}
<p class=\"hint\">{rules} Nothing is saved: the game lives in this page's link, so bookmark it to come back. The dice are in the link too, so looking ahead only spoils your own game.</p>
<h2>A new game</h2>
<form action=\"{PATH}\"><label for=\"setup\">Game</label><select id=\"setup\" name=\"setup\">{setups}</select>
<label for=\"seats\">Players</label><select id=\"seats\" name=\"seats\">{seats}</select>
<p><button>Start again</button></p></form>
<p class=\"hint\"><a href=\"/games/friends\">play with friends</a> · <a href=\"/games\">all games</a></p>",
        status = super::esc(&status(game, eyes)),
        news = news.html(),
        board = board(game, eyes),
        rules = rules(),
        setups = options(setups.collect(), &now),
        seats = options(seats.collect(), &game.seats().to_string()),
    )
}

impl Hosted for Landlord {
    const KIND: &'static str = "late-stage-capitalism";
    const TITLE: &'static str = TITLE;
    const PATH: &'static str = PATH;
    const SETUPS: &'static [(&'static str, &'static str)] = SETUPS;

    fn deal(seed: u64, name: &str, seats: u8) -> Result<Landlord, Illegal> {
        Landlord::new(seed, setup(name)?, seats)
    }

    fn reseed(&mut self, seed: u64) {
        Landlord::reseed(self, seed);
    }

    fn write(a: &Action) -> String {
        encode_action(a)
    }

    fn read(s: &str) -> Result<Vec<Action>, Illegal> {
        decode_actions(s)
    }

    /// The tickets are open, so only a throw shows anything new.
    fn reveals(&self, a: &Action) -> bool {
        *a == Action::Throw
    }

    fn alive(&self, seat: Seat) -> bool {
        Landlord::alive(self, seat)
    }

    fn status(&self, eyes: &Eyes) -> String {
        status(self, eyes)
    }

    fn board(&self, eyes: &Eyes, _uri: &Uri) -> String {
        board(self, eyes)
    }

    fn rules() -> String {
        rules()
    }

    fn words(&self, eyes: &Eyes, a: &Action) -> String {
        words(self, eyes, a)
    }

    fn happened(&self, eyes: &Eyes, a: &Action, after: &Landlord) -> Option<String> {
        happened(self, eyes, a, after)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use n3xu5_board::Rng;

    fn eyes(me: u8, seats: u8) -> Eyes {
        let name = |s| match s {
            s if s == me => "you".to_string(),
            s => format!("@p{s}"),
        };
        Eyes {
            me: Seat(me),
            names: (0..seats).map(name).collect(),
            base: "/x?".into(),
            form: true,
            away: false,
        }
    }

    /// Games of every setup and size at random, each action shown as (before, action, after).
    fn played(each: &mut dyn FnMut(&Landlord, &Action, &Landlord)) {
        for seed in 0..240 {
            let mut rng = Rng::new(seed);
            let (name, _) = SETUPS[seed as usize % SETUPS.len()];
            let mut game: Landlord = Hosted::deal(seed, name, 2 + (seed / 8 % 3) as u8).unwrap();
            while Play::to_act(&game).is_some() {
                let legal = Play::legal(&game);
                // The computer's choice now and then, so somebody has money and somebody doesn't.
                let a = match game.engine_action(0, 0) {
                    Some(a) if rng.below(3) == 0 => a,
                    _ => legal[rng.below(legal.len() as u64) as usize],
                };
                let before = Landlord::clone(&game);
                game.apply(&a).unwrap();
                each(&before, &a, &game);
            }
        }
    }

    /// Which of the engine's notes this is, for counting that each has been told.
    fn kind(note: &Note, before: &Landlord, a: &Action) -> String {
        match note {
            Note::Paid { from, to, .. } => {
                let of = |p: &Purse| match p {
                    Purse::Player(_) => "player".to_string(),
                    p => format!("{p:?}"),
                };
                format!("Paid {} {}", of(from), of(to))
            }
            Note::Stayed if before.players()[usize::from(before.to_act().unwrap().0)].poor => {
                "Stayed poor".into()
            }
            Note::LostMove => format!("LostMove {}", *a == Action::Decline),
            n => format!("{n:?}").split('(').next().unwrap().to_string(),
        }
    }

    #[test]
    fn every_note_is_told_to_every_reader_from_their_own_side() {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        played(&mut |before, a, after| {
            let actor = before.to_act().unwrap();
            let seats = before.seats();
            let lines: Vec<Option<String>> = (0..seats)
                .map(|me| happened(before, &eyes(me, seats), a, after))
                .collect();
            let notes = after.notes();
            let ticket = matches!(before.phase(), Phase::Ticket(_));
            assert_eq!(
                lines[0].is_some(),
                !notes.is_empty() || ticket,
                "{a:?} {notes:?}"
            );
            for (me, line) in (0..seats).zip(&lines) {
                let Some(line) = line else { continue };
                let who = if me == actor.0 {
                    "You".into()
                } else {
                    format!("@p{}", actor.0)
                };
                assert!(line.starts_with(&format!("{who} ")), "{me}: {line}");
                assert!(!line.contains("  ") && !line.ends_with(' '), "{line}");
                let mut to_me = false;
                for note in notes {
                    if let Note::Paid { from, to, amount } = note {
                        assert!(line.contains(&format!("${amount}")), "{notes:?}: {line}");
                        if let (Purse::Player(_), Purse::Player(p)) = (from, to) {
                            to_me |= p.0 == me;
                            let payee = if p.0 == me {
                                "you".into()
                            } else {
                                format!("@p{}", p.0)
                            };
                            assert!(line.contains(&format!("paid {payee} ${amount}")), "{line}");
                        }
                    }
                    if me == 1 {
                        seen.insert(kind(note, before, a), line.clone());
                    }
                }
                assert_eq!(line.contains(" you"), to_me, "seat {me}: {line}");
                // Nobody else's side of it differs in anything but the names.
                let plain = |l: &str, me: u8| {
                    let l = l.replacen("You ", &format!("@p{me} "), usize::from(me == actor.0));
                    l.replace(" you", &format!(" @p{me}"))
                };
                assert_eq!(plain(line, me), plain(lines[0].as_ref().unwrap(), 0));
            }
        });
        let kinds: Vec<&str> = seen.keys().map(String::as_str).collect();
        assert_eq!(
            kinds,
            [
                "Bought",
                "Charter",
                "Full",
                "LostMove false",
                "LostMove true",
                "Moved",
                "Paid Bank player",
                "Paid Wages player",
                "Paid player Bank",
                "Paid player Railroad",
                "Paid player Treasury",
                "Paid player player",
                "Released",
                "Stayed",
                "Stayed poor",
                "Threw",
                "ToJail",
                "ToPoorhouse",
            ],
            "{seen:#?}"
        );
        for (kind, words) in [
            ("Bought", "bought Lot "),
            ("Charter", "took its charter, so others now pay $5 there"),
            ("Full", " (one short of Lot "),
            (
                "LostMove false",
                "lost the move, which ended on a luxury too dear to buy",
            ),
            ("LostMove true", "left a luxury and lost the move"),
            ("Paid Wages player", "went around ("),
            ("Released", "threw a double "),
            ("Stayed", "stayed in jail"),
            ("Stayed poor", "stayed in the poorhouse"),
            ("ToJail", "went to jail for trespassing"),
            ("ToPoorhouse", "went to the poorhouse, unable to pay"),
        ] {
            assert!(seen[kind].contains(words), "{kind}: {}", seen[kind]);
        }
    }

    #[test]
    fn each_payment_is_called_what_it_was() {
        let mut seen = [0; 11];
        played(&mut |before, a, after| {
            let line = happened(before, &eyes(9, before.seats()), a, after).unwrap_or_default();
            let was = &before.players()[usize::from(before.to_act().unwrap().0)];
            let now = &after.players()[usize::from(before.to_act().unwrap().0)];
            let owned = |g: &Landlord| (0..SPACES).filter(|&at| g.owner(at).is_some()).count();
            for (i, (said, true_of_it)) in [
                ("borrowed $100", now.notes > was.notes),
                ("paid the Bank back $100", now.notes < was.notes),
                ("came into $100", now.legacies > was.legacies),
                (
                    "paid $50 for it",
                    now.luxuries > was.luxuries && now.laps == was.laps,
                ),
                ("paid the $50 fine", *a == Action::PayFine),
                (
                    "fare",
                    after.purse(Purse::Railroad) > before.purse(Purse::Railroad),
                ),
                ("bought ", *a == Action::Buy && now.luxuries == was.luxuries),
                ("went around", now.laps > was.laps),
                ("went to jail", now.jailed && !was.jailed),
                (
                    "came out of jail",
                    was.jailed && *a == Action::Throw && !now.jailed,
                ),
                (
                    "its charter",
                    owned(after) > owned(before) && *a != Action::Buy,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                // A luxury bought at the very end of the game pays for nothing but itself.
                if after.phase() != Phase::Over && !(i == 3 && now.laps != was.laps) {
                    assert_eq!(line.contains(said), true_of_it, "{said}: {line}");
                    seen[i] += i32::from(true_of_it);
                }
            }
        });
        assert!(seen.iter().all(|&n| n > 5), "{seen:?}");
    }

    /// What a button says will happen is what happens.
    #[test]
    fn a_button_keeps_its_word() {
        let mut seen = [0; 7];
        played(&mut |before, a, after| {
            let me = before.to_act().unwrap();
            let line = words(before, &eyes(me.0, before.seats()), a);
            assert!(!line.is_empty());
            let was = &before.players()[usize::from(me.0)];
            let now = &after.players()[usize::from(me.0)];
            if let Some((_, left)) = line.split_once("leaving you $") {
                let left: String = left.chars().take_while(char::is_ascii_digit).collect();
                assert_eq!(left, now.cash.to_string(), "{line}");
            }
            let Action::Move(_) = a else { return };
            let over = after.phase() == Phase::Over;
            let lost = after.notes().contains(&Note::LostMove);
            let asked = matches!(after.phase(), Phase::Luxury(_)) && after.to_act() == Some(me);
            for (i, (said, came)) in [
                ("the game ends there", over),
                (", and so to jail", now.jailed),
                ("it would be the poorhouse", now.poor),
                ("so you'd lose the move", lost),
                ("or lose the move", asked),
                (
                    "its charter is yours",
                    after.notes().iter().any(|n| matches!(n, Note::Charter(_))),
                ),
                (
                    "which is full",
                    after.notes().iter().any(|n| matches!(n, Note::Full(_))),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                // The move onto a luxury is only made once it's bought.
                if i < 6 || !(asked || lost) {
                    assert_eq!(
                        line.contains(said),
                        came,
                        "{said}: {line} {:?}",
                        after.notes()
                    );
                    seen[i] += i32::from(came);
                }
            }
            if !asked && !lost && !over {
                assert_eq!(line.contains("wages"), now.laps > was.laps, "{line}");
                assert_eq!(line.contains("borrow"), now.notes > was.notes, "{line}");
                let paid = after.notes().iter().find_map(|n| match n {
                    Note::Paid {
                        from: Purse::Player(_),
                        to,
                        amount,
                    } if *to != Purse::Bank => Some(amount),
                    _ => None,
                });
                assert_eq!(
                    line.contains(", and pay "),
                    paid.is_some() || now.poor,
                    "{line}"
                );
                if let Some(amount) = paid {
                    assert!(line.contains(&format!("${amount}")), "{line}");
                }
            }
        });
        assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
    }

    #[test]
    fn a_railroad_is_told_from_the_others_by_the_lot_after_it() {
        let all: Vec<String> = [5, 15, 25, 35].map(place).into();
        let lots = [3, 9, 15, 21].map(|n| format!("the railroad before Lot {n}"));
        assert_eq!(all, lots);
    }

    #[test]
    fn the_board_is_a_ring_of_forty_different_cells() {
        let cells: Vec<(u8, u8)> = (0..SPACES).map(cell).collect();
        for (i, &(c, r)) in cells.iter().enumerate() {
            assert!(c == 1 || c == 11 || r == 1 || r == 11, "{c} {r}");
            let (c2, r2) = cells[(i + 1) % cells.len()];
            assert_eq!(c.abs_diff(c2) + r.abs_diff(r2), 1, "{i}");
        }
    }
}
