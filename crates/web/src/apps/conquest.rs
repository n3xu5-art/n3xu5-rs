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

use axum::extract::OriginalUri;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::conquest::{
    Action, Conquest, MapId, Phase, ROUND_LIMIT, decode_actions, encode, encode_action, replay,
};
use n3xu5_board::graph::Node;
use n3xu5_board::play::Play;
use n3xu5_board::seat::{MAX_SEATS, Seat};

use super::App;
use super::games::{self, Computed, Replayed, capital, fresh_seed, query, replayed, seat_name};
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
    let picked = query(&uri, "from")
        .and_then(|v| v.parse::<u32>().ok())
        .map(Node);
    let body = body(&game, &g, picked);
    super::doc("conquest", &body, StatusCode::OK, app.session.as_ref(), "")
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
fn describe(game: &Conquest, node: Node) -> String {
    let who = game.owner(node).map_or(String::new(), seat_name);
    format!(
        "{} ({who}, {})",
        name_of(game, node),
        troops_word(game.troops(node))
    )
}

fn act_link(g: &str, action: &Action, text: &str) -> String {
    format!(
        "<a href=\"{}\">{}</a>",
        super::esc(&format!("{PATH}?g={g}&p={}", encode_action(action))),
        super::esc(text)
    )
}

fn pick_link(g: &str, node: Node, text: &str) -> String {
    format!(
        "<a href=\"{}\">{}</a>",
        super::esc(&format!("{PATH}?g={g}&from={}", node.0)),
        super::esc(text)
    )
}

fn status(game: &Conquest) -> String {
    if let Some(placing) = game.placing() {
        let first = placing
            .groups()
            .first()
            .and_then(|grp| grp.first())
            .copied();
        return match first {
            Some(Seat(0)) => "The game is over: you win.".to_string(),
            Some(s) => format!("The game is over: {} wins.", seat_name(s)),
            None => "The game is over.".to_string(),
        };
    }
    let step = match game.phase() {
        Phase::Reinforce(n) => format!("reinforce, {} left to place", troops_word(n)),
        Phase::Attack => "attack, as often as you like".to_string(),
        Phase::Move(false) => "move once, or end your turn".to_string(),
        Phase::Move(true) => "end your turn".to_string(),
    };
    format!(
        "Round {} of {ROUND_LIMIT}. Your turn: {step}.",
        game.round()
    )
}

fn armies(game: &Conquest) -> String {
    let mut out = String::from("<h2>Armies</h2>\n<ul>");
    for s in 0..game.seats() {
        let seat = Seat(s);
        let held = game.territories(seat).len();
        let out_note = if game.alive(seat) { "" } else { ", out" };
        out.push_str(&format!(
            "<li>{}: {held} territories, {}{out_note}</li>",
            capital(&seat_name(seat)),
            troops_word(game.army(seat))
        ));
    }
    out.push_str("</ul>");
    out
}

fn placings(game: &Conquest) -> String {
    let Some(placing) = game.placing() else {
        return String::new();
    };
    let mut out = String::from("<h2>Result</h2>\n<ol>");
    for group in placing.groups() {
        let names: Vec<String> = group.iter().map(|&s| capital(&seat_name(s))).collect();
        out.push_str(&format!("<li>{}</li>", names.join(", ")));
    }
    out.push_str("</ol>");
    out
}

/// The legal actions of the phase, as links (§9).
fn actions(game: &Conquest, g: &str, picked: Option<Node>) -> String {
    if game.to_act() != Some(Seat(0)) {
        return String::new();
    }
    let legal = game.legal();
    let mut items: Vec<String> = Vec::new();
    match game.phase() {
        Phase::Reinforce(_) => {
            for a in &legal {
                if let Action::Place(n) = a {
                    items.push(act_link(
                        g,
                        a,
                        &format!("Place a troop on {}", describe(game, *n)),
                    ));
                }
            }
        }
        Phase::Attack => {
            let mut sources: Vec<Node> = Vec::new();
            for a in &legal {
                if let Action::Attack { from, .. } = a
                    && !sources.contains(from)
                {
                    sources.push(*from);
                }
            }
            match picked.filter(|p| sources.contains(p)) {
                Some(from) => {
                    for a in &legal {
                        if let Action::Attack { from: f, to, dice } = a
                            && *f == from
                        {
                            let word = if *dice == 1 { "die" } else { "dice" };
                            items.push(act_link(
                                g,
                                a,
                                &format!(
                                    "Attack {} from {} with {dice} {word}",
                                    describe(game, *to),
                                    name_of(game, from)
                                ),
                            ));
                        }
                    }
                }
                None => {
                    for from in sources {
                        items.push(pick_link(
                            g,
                            from,
                            &format!("Attack from {}", describe(game, from)),
                        ));
                    }
                }
            }
            items.push(act_link(
                g,
                &Action::EndPhase,
                "End attacks and go on to moving",
            ));
        }
        Phase::Move(moved) => {
            if !moved {
                let mut sources: Vec<Node> = Vec::new();
                for a in &legal {
                    if let Action::Move { from, .. } = a
                        && !sources.contains(from)
                    {
                        sources.push(*from);
                    }
                }
                match picked.filter(|p| sources.contains(p)) {
                    Some(from) => {
                        let most = game.troops(from).saturating_sub(1);
                        let mut tos: Vec<Node> = Vec::new();
                        for a in &legal {
                            if let Action::Move { from: f, to, .. } = a
                                && *f == from
                                && !tos.contains(to)
                            {
                                tos.push(*to);
                            }
                        }
                        for to in tos {
                            let one = Action::Move { from, to, n: 1 };
                            items.push(act_link(
                                g,
                                &one,
                                &format!(
                                    "Move 1 troop from {} to {}",
                                    name_of(game, from),
                                    describe(game, to)
                                ),
                            ));
                            if let Ok(n) = u16::try_from(most)
                                && n > 1
                            {
                                let all = Action::Move { from, to, n };
                                items.push(act_link(
                                    g,
                                    &all,
                                    &format!(
                                        "Move {n} troops (all but one) from {} to {}",
                                        name_of(game, from),
                                        describe(game, to)
                                    ),
                                ));
                            }
                        }
                    }
                    None => {
                        for from in sources {
                            items.push(pick_link(
                                g,
                                from,
                                &format!("Move troops from {}", describe(game, from)),
                            ));
                        }
                    }
                }
            }
            items.push(act_link(g, &Action::EndPhase, "End your turn"));
        }
    }
    let list: String = items
        .iter()
        .map(|i| format!("<li>{i}</li>"))
        .collect::<Vec<_>>()
        .join("");
    format!("<h2>Your move</h2>\n<ul>{list}</ul>")
}

/// The drawn map, each territory a link to the phase's most natural action for it.
fn drawn(game: &Conquest, g: &str, picked: Option<Node>) -> String {
    let graph = game.graph();
    if !graph.drawable() {
        return String::new();
    }
    let mine = game.to_act() == Some(Seat(0));
    let legal = if mine { game.legal() } else { Vec::new() };
    let act = |a: &Action| format!("{PATH}?g={g}&p={}", encode_action(a));
    let pick = |n: Node| format!("{PATH}?g={g}&from={}", n.0);
    let unpick = format!("{PATH}?g={g}");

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
            let sources: Vec<Node> = legal
                .iter()
                .filter_map(|a| match a {
                    Action::Attack { from, .. } => Some(*from),
                    _ => None,
                })
                .collect();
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
                            let word = if *dice == 1 { "die" } else { "dice" };
                            let what = format!(
                                "attack here from {} with {dice} {word}",
                                name_of(game, from)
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
            let sources: Vec<Node> = legal
                .iter()
                .filter_map(|a| match a {
                    Action::Move { from, .. } => Some(*from),
                    _ => None,
                })
                .collect();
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
            let who = game.owner(n).map_or(String::new(), seat_name);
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
        .map(|i| (Some(i), capital(&seat_name(Seat(i)))))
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

fn regions(game: &Conquest) -> String {
    let mut out = String::from(
        "<details class=\"cq-words\"><summary>The map in words: every territory, its holder and its borders</summary>\n",
    );
    for (name, nodes) in game.regions() {
        let first = nodes.first().and_then(|&n| game.owner(n));
        let whole = first.filter(|&s| nodes.iter().all(|&n| game.owner(n) == Some(s)));
        let note = match whole {
            Some(s) => format!(", held whole by {}", seat_name(s)),
            None => String::new(),
        };
        out.push_str(&format!(
            "<h3>{}{}</h3>\n<ul>",
            super::esc(&capital(name)),
            note
        ));
        for &n in nodes {
            let who = game.owner(n).map_or(String::new(), seat_name);
            let near: Vec<String> = game
                .graph()
                .neighbours(n)
                .iter()
                .map(|&m| name_of(game, m))
                .collect();
            out.push_str(&format!(
                "<li>{}: {who}, {}; borders {}</li>",
                super::esc(&name_of(game, n)),
                troops_word(game.troops(n)),
                super::esc(&near.join(", "))
            ));
        }
        out.push_str("</ul>\n");
    }
    out.push_str("</details>\n");
    out
}

fn body(game: &Conquest, g: &str, picked: Option<Node>) -> String {
    let status = status(game);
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
{drawn}{actions}{result}{armies}
{regions}<p class=\"hint\">You are playing on {map}, seat 1 of {seats}. Each turn you reinforce (place troops on your own territories), attack as often as you like, then move troops once between territories joined by a path of your own. Hold every territory to win, or the most when round {limit} ends. Holding a whole region gives bonus troops. Nothing is saved: the game lives in this page's link, so bookmark it to come back.</p>
<p class=\"hint\"><a href=\"{PATH}?map={map_name}&amp;seats={seats}\">new game</a>{new} · <a href=\"/games\">all games</a></p>",
        status = super::esc(&status),
        drawn = drawn(game, g, picked),
        actions = actions(game, g, picked),
        result = placings(game),
        armies = armies(game),
        regions = regions(game),
        map = map_title(map),
        map_name = map.name(),
        seats = game.seats(),
        limit = ROUND_LIMIT,
    )
}
