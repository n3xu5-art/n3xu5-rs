//! `/games/conquest` (`docs/design/CONQUEST.md` §9): area control against the computer. Like the
//! other games nothing is stored: the link holds the seed, the map, the seat count and your
//! actions (`?g=`), and the server replays them, the computers answering as they go
//! (`n3xu5_board::conquest`).
//!
//! The map is drawn (`crate::map`) from the map file's positions, and each territory on it is a
//! link to the most natural action of the phase: place a troop, choose where to attack or move
//! from, attack with the most dice, move all but one. Under it the same game stays in words: the
//! regions as headed lists of territories (owner, troops, borders) and every legal action as a
//! link, so the page works without JavaScript and reads in order with a screen reader.
//!
//! The same board, seen from any seat, is Conquest with friends ([`super::friends`]).

use axum::extract::OriginalUri;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::conquest::{
    Action, Conquest, MapId, Phase, ROUND_LIMIT, compare, decode_actions, encode, encode_action,
    replay,
};
use n3xu5_board::deck::Illegal;
use n3xu5_board::graph::Node;
use n3xu5_board::play::Play;
use n3xu5_board::seat::{MAX_SEATS, Seat};

use super::App;
use super::friends::Hosted;
use super::games::{self, Computed, Eyes, Replayed, capital, fresh_seed, query, replayed};
use crate::map::{Group, Map, Place};

const PATH: &str = "/games/conquest";

fn map_title(map: MapId) -> &'static str {
    match map {
        MapId::Ring => "Ring",
        MapId::Isles => "Isles",
    }
}

fn troops_word(n: u32) -> String {
    if n == 1 {
        "1 troop".to_string()
    } else {
        format!("{n} troops")
    }
}

fn refused(app: &App, why: &str) -> Response {
    games::refused(app, "Conquest", "conquest", PATH, why)
}

pub async fn page(app: App, OriginalUri(uri): OriginalUri, Computed(l): Computed) -> Response {
    games::off_thread(move || page_now(app, uri, &l)).await
}

fn page_now(app: App, uri: axum::http::Uri, l: &crate::limits::GameLimits) -> Response {
    let Some(g) = query(&uri, "g") else {
        let map = match query(&uri, "map") {
            None => MapId::Isles,
            Some(name) => match MapId::from_name(&name) {
                Some(m) => m,
                None => return refused(&app, "there is no such map"),
            },
        };
        let seats = match query(&uri, "seats") {
            None => 2,
            Some(s) => match s.parse::<u8>() {
                Ok(n) if (2..=MAX_SEATS).contains(&n) => n,
                _ => return refused(&app, "two to six seats"),
            },
        };
        let to = format!("{PATH}?g={}", encode(fresh_seed(), map, seats, &[]));
        return Redirect::to(&to).into_response();
    };
    let game = match replayed(l, PATH, &g, query(&uri, "p"), decode_actions, replay) {
        Ok(Replayed::Game(game)) => game,
        Ok(Replayed::Moved(to)) => return to,
        Err(why) => return refused(&app, why),
    };
    let eyes = Eyes::alone(format!("{PATH}?g={g}&"), game.seats());
    let body = body(&game, &eyes, picked(&uri));
    super::doc("conquest", &body, StatusCode::OK, app.session.as_ref(), "")
}

fn picked(uri: &axum::http::Uri) -> Option<Node> {
    query(uri, "from").and_then(|v| v.parse().ok()).map(Node)
}

/// A territory's name as players read it: the map file's `reef-1` is "Reef 1".
fn name_of(game: &Conquest, node: Node) -> String {
    capital(
        &game
            .graph()
            .name(node)
            .unwrap_or_default()
            .replace('-', " "),
    )
}

/// `name (owner, troops)`, as a link's words.
fn describe(game: &Conquest, eyes: &Eyes, node: Node) -> String {
    let who = game.owner(node).map_or("", |s| eyes.name(s));
    format!(
        "{} ({who}, {})",
        name_of(game, node),
        troops_word(game.troops(node))
    )
}

/// An action in words, before it's taken.
fn words(game: &Conquest, eyes: &Eyes, a: &Action) -> String {
    match *a {
        Action::Place(n) => format!("Place a troop on {}", describe(game, eyes, n)),
        Action::Attack { from, to, dice } => format!(
            "Attack {} from {} with {}",
            describe(game, eyes, to),
            describe(game, eyes, from),
            dice_word(dice)
        ),
        Action::Move { from, to, n } => format!(
            "Move {}{} from {} to {}",
            troops_word(u32::from(n)),
            if n > 1 && u32::from(n) + 1 == game.troops(from) {
                " (all but one)"
            } else {
                ""
            },
            name_of(game, from),
            describe(game, eyes, to)
        ),
        Action::EndPhase => match game.phase() {
            Phase::Move(_) => "End your turn".to_string(),
            _ => "End attacks and go on to moving".to_string(),
        },
    }
}

fn dice_word(n: u8) -> String {
    format!("{n} {}", if n == 1 { "die" } else { "dice" })
}

fn status(game: &Conquest, eyes: &Eyes) -> String {
    if let Some(placing) = game.placing() {
        return eyes.over(&placing);
    }
    let whose = capital(&eyes.whose(game.to_act().unwrap_or(eyes.me)));
    let step = match game.phase() {
        Phase::Reinforce(n) => format!("reinforce, {} left to place", troops_word(n)),
        Phase::Attack => "attack, as often as you like".to_string(),
        Phase::Move(false) => "move once, or end your turn".to_string(),
        Phase::Move(true) => "end your turn".to_string(),
    };
    format!(
        "Round {} of {ROUND_LIMIT}. {whose} turn: {step}.",
        game.round()
    )
}

fn armies(game: &Conquest, eyes: &Eyes) -> String {
    let mut out = String::from("<h2>Armies</h2>\n<ul>");
    for s in 0..game.seats() {
        let seat = Seat(s);
        let held = game.territories(seat).len();
        let out_note = if game.alive(seat) { "" } else { ", out" };
        out.push_str(&format!(
            "<li>{}: {held} territories, {}{out_note}</li>",
            super::esc(&capital(eyes.name(seat))),
            troops_word(game.army(seat))
        ));
    }
    out.push_str("</ul>");
    out
}

fn placings(game: &Conquest, eyes: &Eyes) -> String {
    let Some(placing) = game.placing() else {
        return String::new();
    };
    let mut out = String::from("<h2>Result</h2>\n<ol>");
    for group in placing.groups() {
        let names: Vec<String> = group.iter().map(|&s| capital(eyes.name(s))).collect();
        out.push_str(&format!("<li>{}</li>", super::esc(&names.join(", "))));
    }
    out.push_str("</ol>");
    out
}

/// The territories the phase's actions start from, in map order.
fn sources(legal: &[Action]) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for a in legal {
        if let Action::Attack { from, .. } | Action::Move { from, .. } = a
            && !out.contains(from)
        {
            out.push(*from);
        }
    }
    out
}

/// The legal actions of the phase, one control each (§9): with none picked, a move or an attack
/// starts by picking where from.
fn actions(game: &Conquest, eyes: &Eyes, picked: Option<Node>) -> String {
    if game.to_act() != Some(eyes.me) {
        return String::new();
    }
    let legal = game.legal();
    let from = sources(&legal);
    let picked = picked.filter(|p| from.contains(p));
    let mut items: Vec<String> = Vec::new();
    for a in &legal {
        let shown = match a {
            Action::Place(_) | Action::EndPhase => true,
            Action::Attack { from, .. } => picked == Some(*from),
            // One troop, or all but one: the numbers between are for links made by hand.
            Action::Move { from, n, .. } => {
                picked == Some(*from) && (*n == 1 || u32::from(*n) + 1 == game.troops(*from))
            }
        };
        if !shown {
            continue;
        }
        let mut item = eyes.act(&encode_action(a), &words(game, eyes, a));
        // A form may carry several actions, so a whole army lands in one go.
        if let (true, Action::Place(_), Phase::Reinforce(n)) = (eyes.form, a, game.phase())
            && n > 1
        {
            item.push(' ');
            item.push_str(&eyes.act(&encode_action(a).repeat(n as usize), &format!("All {n}")));
        }
        items.push(item);
    }
    if picked.is_none() {
        let verb = match game.phase() {
            Phase::Attack => "Attack from",
            _ => "Move troops from",
        };
        for (at, n) in from.into_iter().enumerate() {
            let item = format!(
                "<a href=\"{}\">{verb} {}</a>",
                super::esc(&eyes.href("from", &n.0.to_string())),
                super::esc(&describe(game, eyes, n))
            );
            items.insert(at, item);
        }
    }
    let list: String = items.iter().map(|i| format!("<li>{i}</li>")).collect();
    let class = if eyes.form { " class=\"moves\"" } else { "" };
    format!("<h2 id=\"move\" tabindex=\"-1\">Your move</h2>\n<ul{class}>{list}</ul>")
}

/// The drawn map, each territory a link to the phase's most natural action for it.
fn drawn(game: &Conquest, eyes: &Eyes, picked: Option<Node>) -> String {
    let graph = game.graph();
    if !graph.drawable() {
        return String::new();
    }
    let mine = game.to_act() == Some(eyes.me);
    let legal = if mine { game.legal() } else { Vec::new() };
    let act = |a: &Action| eyes.href("p", &encode_action(a));
    let pick = |n: Node| eyes.href("from", &n.0.to_string());
    let unpick = eyes.plain().to_string();

    let mut doing: std::collections::BTreeMap<Node, (String, String)> = Default::default();
    match game.phase() {
        Phase::Reinforce(_) => {
            for a in &legal {
                if let Action::Place(n) = a {
                    doing.insert(*n, (act(a), "place a troop here".to_string()));
                }
            }
        }
        Phase::Attack => {
            let sources = sources(&legal);
            match picked.filter(|p| sources.contains(p)) {
                Some(from) => {
                    doing.insert(from, (unpick.clone(), "choose again".to_string()));
                    for a in &legal {
                        if let Action::Attack { from: f, to, dice } = a
                            && *f == from
                            && !legal.iter().any(|b| {
                                matches!(b, Action::Attack { from: f2, to: t2, dice: d2 }
                                    if *f2 == from && t2 == to && d2 > dice)
                            })
                        {
                            let what = format!(
                                "attack here from {} with {}",
                                name_of(game, from),
                                dice_word(*dice)
                            );
                            doing.insert(*to, (act(a), what));
                        }
                    }
                }
                None => {
                    for n in sources {
                        doing.insert(n, (pick(n), "attack from here".to_string()));
                    }
                }
            }
        }
        Phase::Move(false) => {
            let sources = sources(&legal);
            match picked.filter(|p| sources.contains(p)) {
                Some(from) => {
                    doing.insert(from, (unpick.clone(), "choose again".to_string()));
                    let n = u16::try_from(game.troops(from).saturating_sub(1))
                        .unwrap_or(1)
                        .max(1);
                    for a in &legal {
                        if let Action::Move { from: f, to, .. } = a
                            && *f == from
                        {
                            let all = Action::Move { from, to: *to, n };
                            doing.insert(
                                *to,
                                (
                                    act(&all),
                                    format!(
                                        "move {} here from {}",
                                        troops_word(u32::from(n)),
                                        name_of(game, from)
                                    ),
                                ),
                            );
                        }
                    }
                }
                None => {
                    for n in sources {
                        doing.insert(n, (pick(n), "move troops from here".to_string()));
                    }
                }
            }
        }
        Phase::Move(true) => {}
    }

    let places: Vec<Place> = graph
        .nodes()
        .map(|n| {
            let (x, y) = graph.position(n).unwrap_or_default();
            let who = game.owner(n).map_or("", |s| eyes.name(s));
            Place {
                x,
                y,
                name: name_of(game, n),
                count: Some(game.troops(n)),
                tone: game.owner(n).map(|s| s.0),
                state: format!("{who}, {}", troops_word(game.troops(n))),
                action: doing.remove(&n),
                chosen: picked == Some(n),
            }
        })
        .collect();
    let mut links = Vec::new();
    for n in graph.nodes() {
        for &m in graph.neighbours(n) {
            if n < m {
                links.push((n.0 as usize, m.0 as usize));
            }
        }
    }
    let groups = game
        .regions()
        .iter()
        .map(|(name, nodes)| Group {
            name: name.clone(),
            places: nodes.iter().map(|n| n.0 as usize).collect(),
        })
        .collect();
    let legend = (0..game.seats())
        .map(|i| (Some(i), capital(eyes.name(Seat(i)))))
        .collect();
    let title = format!(
        "The map of {}. Territories you can act on are links; the same moves are listed below.",
        map_title(game.map_id())
    );
    Map {
        title,
        places,
        links,
        groups,
        legend,
    }
    .svg()
}

fn regions(game: &Conquest, eyes: &Eyes) -> String {
    let mut out = String::from(
        "<details class=\"cq-words\"><summary>The map in words: every territory, its holder and its borders</summary>\n",
    );
    for (name, nodes) in game.regions() {
        let first = nodes.first().and_then(|&n| game.owner(n));
        let whole = first.filter(|&s| nodes.iter().all(|&n| game.owner(n) == Some(s)));
        let note = match whole {
            Some(s) => format!(", held whole by {}", super::esc(eyes.name(s))),
            None => String::new(),
        };
        out.push_str(&format!(
            "<h3>{}{}</h3>\n<ul>",
            super::esc(&capital(name)),
            note
        ));
        for &n in nodes {
            let who = game.owner(n).map_or("", |s| eyes.name(s));
            let near: Vec<String> = game
                .graph()
                .neighbours(n)
                .iter()
                .map(|&m| name_of(game, m))
                .collect();
            out.push_str(&format!(
                "<li>{}: {}, {}; borders {}</li>",
                super::esc(&name_of(game, n)),
                super::esc(who),
                troops_word(game.troops(n)),
                super::esc(&near.join(", "))
            ));
        }
        out.push_str("</ul>\n");
    }
    out.push_str("</details>\n");
    out
}

/// The board from one seat: the map, the actions, the result, the armies, and the map in words.
fn board(game: &Conquest, eyes: &Eyes, picked: Option<Node>) -> String {
    format!(
        "{}{}{}{}\n{}",
        drawn(game, eyes, picked),
        actions(game, eyes, picked),
        placings(game, eyes),
        armies(game, eyes),
        regions(game, eyes)
    )
}

/// How to play, in a few sentences.
fn rules() -> String {
    format!(
        "Each turn you reinforce (place troops on your own territories), attack as often as you like, then move troops once between territories joined by a path of your own. Hold every territory to win, or the most when round {ROUND_LIMIT} ends. Holding a whole region gives bonus troops."
    )
}

fn body(game: &Conquest, eyes: &Eyes, picked: Option<Node>) -> String {
    let map = game.map_id();
    let mut new = String::new();
    for m in [MapId::Isles, MapId::Ring] {
        for seats in 2..=3 {
            new.push_str(&format!(
                " · <a href=\"{PATH}?map={}&amp;seats={seats}\">{} with {seats} seats</a>",
                m.name(),
                map_title(m)
            ));
        }
    }
    format!(
        "<h1>Conquest</h1>
<p class=\"hint\" role=\"status\">{status}</p>
{board}<p class=\"hint\">You are playing on {map}, seat 1 of {seats}. {rules} Nothing is saved: the game lives in this page's link, so bookmark it to come back.</p>
<p class=\"hint\"><a href=\"{PATH}?map={map_name}&amp;seats={seats}\">new game</a>{new} · <a href=\"/games/friends\">play with friends</a> · <a href=\"/games\">all games</a></p>",
        status = super::esc(&status(game, eyes)),
        board = board(game, eyes, picked),
        rules = rules(),
        map = map_title(map),
        map_name = map.name(),
        seats = game.seats(),
    )
}

/// `6 4 2`: dice as they lie.
fn dice(rolled: &[u32]) -> String {
    let all: Vec<String> = rolled.iter().map(u32::to_string).collect();
    all.join(" ")
}

impl Hosted for Conquest {
    const KIND: &'static str = "conquest";
    const TITLE: &'static str = "Conquest";
    const PATH: &'static str = PATH;
    const SETUPS: &'static [(&'static str, &'static str)] = &[
        ("isles", "Isles, 24 territories"),
        ("ring", "Ring, 12 territories (shorter)"),
    ];

    fn deal(seed: u64, setup: &str, seats: u8) -> Result<Conquest, Illegal> {
        let map = MapId::from_name(setup).ok_or(Illegal("there is no such map"))?;
        Conquest::new(seed, map, seats)
    }

    fn reseed(&mut self, seed: u64) {
        Conquest::reseed(self, seed);
    }

    fn write(a: &Action) -> String {
        encode_action(a)
    }

    fn read(s: &str) -> Result<Vec<Action>, Illegal> {
        decode_actions(s)
    }

    fn reveals(&self, a: &Action) -> bool {
        matches!(a, Action::Attack { .. })
    }

    fn alive(&self, seat: Seat) -> bool {
        Conquest::alive(self, seat)
    }

    fn status(&self, eyes: &Eyes) -> String {
        status(self, eyes)
    }

    fn board(&self, eyes: &Eyes, uri: &axum::http::Uri) -> String {
        board(self, eyes, picked(uri))
    }

    fn rules() -> String {
        rules()
    }

    fn words(&self, eyes: &Eyes, a: &Action) -> String {
        words(self, eyes, a)
    }

    fn happened(&self, eyes: &Eyes, a: &Action, after: &Conquest) -> Option<String> {
        let actor = self.to_act()?;
        let who = capital(eyes.name(actor));
        Some(match *a {
            Action::Place(n) => format!("{who} placed a troop on {}", name_of(self, n)),
            Action::Move { from, to, n } => format!(
                "{who} moved {} from {} to {}",
                troops_word(u32::from(n)),
                name_of(self, from),
                name_of(self, to)
            ),
            Action::EndPhase => return None,
            Action::Attack { from, to, .. } => {
                let defender = self.owner(to)?;
                let rolled = after.rolled()?;
                let took = after.owner(to) == Some(actor);
                let (lost, felled) = compare(&rolled.attack, &rolled.defence);
                let mut s = format!(
                    "{who} attacked {} from {}, rolling {} against {} {}",
                    name_of(self, to),
                    name_of(self, from),
                    dice(&rolled.attack),
                    eyes.whose(defender),
                    dice(&rolled.defence)
                );
                if took {
                    s.push_str(", and took it");
                } else {
                    s.push_str(&format!(
                        ": {} lost {lost}, {} lost {felled}",
                        eyes.name(actor),
                        eyes.name(defender)
                    ));
                }
                if !after.alive(defender) {
                    s.push_str(&format!(". {} is out", capital(eyes.name(defender))));
                }
                s
            }
        })
    }
}
