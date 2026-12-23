//! `/games`: the games list, and the games n3xu5 runs itself. They're public, need no account and
//! no JavaScript: a game's whole position lives in the link, and the server only works out the
//! next one (`n3xu5-board`). Nothing is stored.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{FromRequestParts, OriginalUri, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use n3xu5_board::deck::Illegal;
use n3xu5_board::{CROWNED_DISC, DISC, Game, Move, Outcome, Profile, Rules, Side};

use super::App;
use crate::ratelimit::Bucket;
use crate::state::AppState;
use crate::{AppError, ClientIp};

/// The gate on a game page that computes: replaying a link and the computers' moves are CPU
/// work for anyone, signed in or not, so each address gets `RL_GAME` (120 a minute by default; audit
/// 2026-12-23 §3.2). A handler that takes it runs its work through [`off_thread`].
pub struct Computed;

impl FromRequestParts<AppState> for Computed {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let ip = parts
            .extensions
            .get::<ClientIp>()
            .map_or("", |c| c.0.as_str());
        if state.limiters().await.allow(Bucket::Game, ip) {
            Ok(Computed)
        } else {
            Err(AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response())
        }
    }
}

/// Run a game page's work on the blocking pool, not on the async workers, so a burst of game
/// requests can't stall sign-in and mail on the same server (audit 2026-12-23 §3.2).
pub(super) async fn off_thread(work: impl FnOnce() -> Response + Send + 'static) -> Response {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| {
        AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "the game page failed").into_response()
    })
}

/// How far ahead the computer looks, and how many positions one request may examine.
const DEPTH: u32 = 6;
const BUDGET: u32 = 40_000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/games", get(list))
        .route("/games/checkers", get(checkers))
        .route("/games/collection", get(super::collection::page))
        .route("/games/commons", get(super::commons::page))
        .route("/games/conquest", get(super::conquest::page))
        .route("/games/four", get(super::place::four))
        .route("/games/reversi", get(super::place::reversi))
        .route("/games/tictactoe", get(super::place::tictactoe))
        .route("/games/gomoku", get(super::place::gomoku))
}

async fn list(app: App, State(_): State<AppState>) -> Response {
    let body = format!(
        "<h1>games</h1>
<p class=\"sub\">Free to play, with no account.</p>
<div class=\"hub\"><a href=\"/games/checkers\"><strong>checkers</strong><span>against the computer or a friend beside you</span></a><a href=\"/games/collection\"><strong>Collection Deck</strong><span>collection methods against intelligence problems, against the computer</span></a><a href=\"/games/conquest\"><strong>Conquest</strong><span>area control on a map, against the computer</span></a><a href=\"/games/commons\"><strong>Commons</strong><span>build a co-op from a deck of cards, against the computer</span></a><a href=\"/games/four\"><strong>four-in-a-row</strong><span>drop discs, four in a line wins, against the computer or a friend</span></a><a href=\"/games/reversi\"><strong>reversi</strong><span>flip the other side's discs, against the computer or a friend</span></a><a href=\"/games/tictactoe\"><strong>tic-tac-toe</strong><span>three in a line, against the computer or a friend</span></a><a href=\"/games/gomoku\"><strong>gomoku</strong><span>five in a line on a big board, against the computer or a friend</span></a><a href=\"https://n0v4-n3xu5.art/games/5dw/\"><strong>Five Dollar Wrench</strong><span>open alpha</span></a></div>
<p class=\"hint\">{}</p>",
        super::collection::CREDIT_FIRST
    );
    super::doc("games", &body, StatusCode::OK, app.session.as_ref(), "")
}

pub(super) fn query(uri: &axum::http::Uri, key: &str) -> Option<String> {
    crate::util::query_pairs(uri)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// A replayed game's link longer than this is refused before replaying (a long game is a few
/// thousand). Commons and Conquest share it.
pub(super) const MAX_G: usize = 24_000;

/// A seat's name in a replayed game: seat 0 is you, the rest are computers.
pub(super) fn seat_name(seat: n3xu5_board::seat::Seat) -> String {
    if seat.0 == 0 {
        "you".to_string()
    } else {
        format!("computer {}", seat.0)
    }
}

/// `s` with its first letter in upper case.
pub(super) fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// A new game's seed, from the OS, else the clock.
pub(super) fn fresh_seed() -> u64 {
    let mut bytes = [0u8; 8];
    if getrandom::getrandom(&mut bytes).is_ok() {
        return u64::from_le_bytes(bytes);
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// The 400 page of a replayed game, saying why its link can't be played on: `title` is the
/// heading, `name` the document name, `path` the page a new game starts from.
pub(super) fn refused(app: &App, title: &str, name: &str, path: &str, why: &str) -> Response {
    let body = format!(
        "<h1>{title}</h1>\n<p class=\"hint\" role=\"status\">That game can't be played on: {}.</p>\n<p class=\"hint\"><a href=\"{path}\">new game</a> · <a href=\"/games\">all games</a></p>",
        super::esc(why)
    );
    super::doc(
        name,
        &body,
        StatusCode::BAD_REQUEST,
        app.session.as_ref(),
        "",
    )
}

/// What a replayed game's link (`?g=`, with an optional move in `?p=`) comes to.
pub(super) enum Replayed<T> {
    /// `?p=` was one legal action: go to the link with it added.
    Moved(Response),
    /// The game as the link has it.
    Game(T),
}

/// The part every replayed game's page shares: refuse an over-long link, add the one action in
/// `?p=` and redirect, else replay `?g=`. The error says why the link was refused.
pub(super) fn replayed<T, A>(
    path: &str,
    g: &str,
    p: Option<String>,
    decode_actions: fn(&str) -> Result<Vec<A>, Illegal>,
    replay: fn(&str) -> Result<T, Illegal>,
) -> Result<Replayed<T>, &'static str> {
    if g.len() > MAX_G {
        return Err("the link is too long");
    }
    if let Some(p) = p {
        match decode_actions(&p) {
            Ok(one) if one.len() == 1 => {}
            Ok(_) => return Err("that isn't one action"),
            Err(e) => return Err(e.0),
        }
        let next = format!("{g}{p}");
        return match replay(&next) {
            Ok(_) => Ok(Replayed::Moved(
                Redirect::to(&format!("{path}?g={next}")).into_response(),
            )),
            Err(e) => Err(e.0),
        };
    }
    replay(g).map(Replayed::Game).map_err(|e| e.0)
}

fn link(game: &Game, two: bool, extra: &str) -> String {
    let mode = if two { "&two=1" } else { "" };
    format!("/games/checkers?s={}{mode}{extra}", game.encode())
}

pub(super) fn disc(profile: Profile, side: Side) -> String {
    let class = if side == Side::First { "ck-a" } else { "ck-b" };
    let rings: String = profile
        .rings()
        .iter()
        .map(|r| format!("<circle cx=\"50\" cy=\"50\" r=\"{:.0}\"/>", r * 50.0))
        .collect();
    format!("<svg viewBox=\"0 0 100 100\" class=\"{class}\" aria-hidden=\"true\">{rings}</svg>")
}

/// `(row, column)`, counted from 1 as a person would say them.
fn name(game: &Game, cell: usize) -> String {
    let c = game.rules().shape.coords(cell);
    format!("row {}, column {}", c[0] + 1, c[1] + 1)
}

/// A move as link text, `from-to[-taken…]`, so the next page can show it happening. Only ever
/// decoration: the position comes from `s`, and a made-up trail just animates something odd.
fn trail(m: &Move) -> String {
    let mut cells = vec![m.from(), m.to()];
    cells.extend(&m.captured);
    cells
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("-")
}

/// How the last moves are drawn: a piece sliding in from where it was, and the pieces it took
/// fading out. `step` is the CSS class that says when: 1 for your move, 2 for the reply after it.
#[derive(Default)]
struct Replay {
    slides: HashMap<usize, (i64, i64, u8)>,
    ghosts: HashMap<usize, (Side, u8)>,
}

impl Replay {
    fn add(&mut self, game: &Game, text: Option<String>, step: u8) {
        let shape = &game.rules().shape;
        let (rows, cols) = (shape.dims()[0], shape.dims()[1]);
        let cells: Vec<usize> = text
            .iter()
            .flat_map(|t| t.split('-'))
            .filter_map(|c| c.parse().ok())
            .filter(|c| *c < rows * cols)
            .collect();
        let [from, to, taken @ ..] = cells.as_slice() else {
            return;
        };
        let Some(piece) = game.at(*to) else {
            return;
        };
        let (a, b) = (shape.coords(*from), shape.coords(*to));
        // The board is drawn top row first, so a higher row number is further up the screen.
        let (dx, dy) = (a[1] as i64 - b[1] as i64, b[0] as i64 - a[0] as i64);
        self.slides.insert(*to, (dx, dy, step));
        let other = if piece.side == Side::First {
            Side::Second
        } else {
            Side::First
        };
        for cell in taken.iter().filter(|c| game.at(**c).is_none()) {
            self.ghosts.insert(*cell, (other, step));
        }
    }
}

fn board(
    game: &Game,
    two: bool,
    picked: Option<usize>,
    moves: &[Move],
    live: bool,
    replay: &Replay,
) -> String {
    let shape = &game.rules().shape;
    let (rows, cols) = (shape.dims()[0], shape.dims()[1]);
    let mut out = String::from("<table class=\"ck\" aria-label=\"checkers board\">");
    for row in (0..rows).rev() {
        out.push_str("<tr>");
        for col in 0..cols {
            let cell = shape.cell(&[row, col]);
            let dark = (row + col) % 2 == 1;
            let piece = game.at(cell);
            let inner = piece.map_or(String::new(), |p| {
                let drawn = disc(if p.crowned { CROWNED_DISC } else { DISC }, p.side);
                match replay.slides.get(&cell) {
                    Some((dx, dy, step)) => format!(
                        "<span class=\"ck-go ck-s{step}\" style=\"--dx:{dx};--dy:{dy}\">{drawn}</span>"
                    ),
                    None => drawn,
                }
            });
            let inner = match replay.ghosts.get(&cell).filter(|_| piece.is_none()) {
                Some((side, step)) => format!(
                    "<span class=\"ck-ghost ck-s{step}\">{}</span>",
                    disc(DISC, *side)
                ),
                None => inner,
            };
            let who = piece.map_or("empty", |p| match (p.side, p.crowned) {
                (Side::First, false) => "red piece",
                (Side::First, true) => "red crowned piece",
                (Side::Second, false) => "white piece",
                (Side::Second, true) => "white crowned piece",
            });
            let label = format!("{}, {who}", name(game, cell));
            let target =
                picked.filter(|p| live && moves.iter().any(|m| m.from() == *p && m.to() == cell));
            let can_pick = live && moves.iter().any(|m| m.from() == cell);
            let class = match (dark, picked == Some(cell), target.is_some()) {
                (false, _, _) => "ck-l",
                (true, true, _) => "ck-d ck-picked",
                (true, _, true) => "ck-d ck-to",
                (true, _, _) => "ck-d",
            };
            let body = if let Some(from) = target {
                format!(
                    "<a href=\"{}\" aria-label=\"move here: {label}\">{inner}</a>",
                    super::esc(&link(game, two, &format!("&from={from}&to={cell}")))
                )
            } else if can_pick {
                format!(
                    "<a href=\"{}\" aria-label=\"choose {label}\">{inner}</a>",
                    super::esc(&link(game, two, &format!("&pick={cell}")))
                )
            } else if dark {
                format!("<span role=\"img\" aria-label=\"{label}\">{inner}</span>")
            } else {
                String::new()
            };
            out.push_str(&format!("<td class=\"{class}\">{body}</td>"));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    out
}

fn side_name(side: Side) -> &'static str {
    if side == Side::First { "Red" } else { "White" }
}

async fn checkers(app: App, OriginalUri(uri): OriginalUri, _: Computed) -> Response {
    off_thread(move || checkers_now(app, uri)).await
}

fn checkers_now(app: App, uri: axum::http::Uri) -> Response {
    let two = query(&uri, "two").is_some();
    let mut game = match query(&uri, "s") {
        None => Game::new(Rules::checkers()),
        Some(s) => match Game::decode(Rules::checkers(), &s) {
            Some(g) => g,
            None => return Redirect::to("/games/checkers").into_response(),
        },
    };
    let number = |key: &str| query(&uri, key).and_then(|v| v.parse::<usize>().ok());
    let mut note = "";
    if let (Some(from), Some(to)) = (number("from"), number("to")) {
        let legal = game.legal();
        let Some(m) = legal.iter().find(|m| m.from() == from && m.to() == to) else {
            return Redirect::to(&link(&game, two, "")).into_response();
        };
        let took = !m.captured.is_empty();
        let mut shown = format!("&m1={}", trail(m));
        game.play(m);
        if !two && game.outcome().is_none() {
            if let Some(reply) = game.best_move(DEPTH, BUDGET) {
                game.play(&reply);
                shown.push_str(&format!("&m2={}", trail(&reply)));
                note = if reply.captured.is_empty() {
                    ""
                } else {
                    "The computer took a piece."
                };
            }
        } else if took {
            note = "Piece taken.";
        }
        let took = if note.is_empty() { "" } else { "&took=1" };
        return Redirect::to(&link(&game, two, &format!("{took}{shown}"))).into_response();
    }
    if query(&uri, "took").is_some() {
        note = "A piece was taken.";
    }
    let mut replay = Replay::default();
    replay.add(&game, query(&uri, "m1"), 1);
    replay.add(&game, query(&uri, "m2"), 2);
    let outcome = game.outcome();
    let moves = game.legal();
    let picked = number("pick").filter(|p| moves.iter().any(|m| m.from() == *p));
    let status = match outcome {
        Some(Outcome::Won(side)) => format!("{} wins.", side_name(side)),
        Some(Outcome::Draw) => "A draw.".to_string(),
        None if picked.is_some() => "Now choose where it goes.".to_string(),
        None if two => format!("{} to move.", side_name(game.turn())),
        None => "Your move: you're red.".to_string(),
    };
    let must = outcome.is_none() && moves.iter().any(|m| !m.captured.is_empty());
    let rule = if must {
        " A capture must be taken."
    } else {
        ""
    };
    let other = if two {
        "<a href=\"/games/checkers\">play the computer</a>"
    } else {
        "<a href=\"/games/checkers?two=1\">two players on this device</a>"
    };
    let new = if two {
        "/games/checkers?two=1"
    } else {
        "/games/checkers"
    };
    let body = format!(
        "<h1>checkers</h1>
<p class=\"hint\" role=\"status\">{status}{rule} {note}</p>
{board}
<p class=\"hint\"><a href=\"{new}\">new game</a> · {other} · <a href=\"/games\">all games</a></p>
<p class=\"hint\">Red moves first, up the board. Reach the far row to crown a piece, which then moves both ways. Nothing is saved: the game lives in this page's link, so bookmark it to come back.</p>",
        board = board(&game, two, picked, &moves, outcome.is_none(), &replay),
    );
    super::doc("checkers", &body, StatusCode::OK, app.session.as_ref(), "")
}
