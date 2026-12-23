//! `/games/four` and `/games/reversi` (`docs/design/PLACING-GAMES.md` §5): the placing games,
//! against the computer or two people on one device. Like checkers, nothing is stored: the link
//! holds every move from the start (`?m=`), and the server replays them.

use axum::extract::OriginalUri;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use n3xu5_board::place::{PlaceGame, PlaceMove, PlaceRules, encode_moves, replay};
use n3xu5_board::{DISC, Outcome, Side};

use super::App;
use super::games::{Computed, disc, off_thread, query};

/// Longer than any real game (64 moves is 128 characters); refused before replaying.
const MAX_M: usize = 300;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Four,
    Reversi,
    TicTacToe,
    Gomoku,
}

impl Kind {
    fn rules(self) -> PlaceRules {
        match self {
            Kind::Four => PlaceRules::four(),
            Kind::Reversi => PlaceRules::reversi(),
            Kind::TicTacToe => PlaceRules::tic_tac_toe(),
            Kind::Gomoku => PlaceRules::gomoku(),
        }
    }

    fn path(self) -> &'static str {
        match self {
            Kind::Four => "/games/four",
            Kind::Reversi => "/games/reversi",
            Kind::TicTacToe => "/games/tictactoe",
            Kind::Gomoku => "/games/gomoku",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Kind::Four => "four-in-a-row",
            Kind::Reversi => "reversi",
            Kind::TicTacToe => "tic-tac-toe",
            Kind::Gomoku => "gomoku",
        }
    }

    /// How far ahead the computer looks, and how many positions one request may examine (§3).
    ///
    /// Gomoku's 15×15 board makes a deep search far too slow, so it looks one move ahead: the
    /// position score already sees runs of four and takes or blocks them.
    fn search(self) -> (u32, u32) {
        match self {
            Kind::Four => (6, 40_000),
            Kind::Reversi => (4, 40_000),
            Kind::TicTacToe => (9, 100_000),
            Kind::Gomoku => (1, 8_000),
        }
    }
}

pub async fn four(app: App, OriginalUri(uri): OriginalUri, _: Computed) -> Response {
    off_thread(move || page(app, &uri, Kind::Four)).await
}

pub async fn reversi(app: App, OriginalUri(uri): OriginalUri, _: Computed) -> Response {
    off_thread(move || page(app, &uri, Kind::Reversi)).await
}

pub async fn tictactoe(app: App, OriginalUri(uri): OriginalUri, _: Computed) -> Response {
    off_thread(move || page(app, &uri, Kind::TicTacToe)).await
}

pub async fn gomoku(app: App, OriginalUri(uri): OriginalUri, _: Computed) -> Response {
    off_thread(move || page(app, &uri, Kind::Gomoku)).await
}

fn link(kind: Kind, moves: &[PlaceMove], two: bool) -> String {
    let mode = if two { "&two=1" } else { "" };
    format!("{}?m={}{mode}", kind.path(), encode_moves(moves))
}

/// A move's link: the moves so far plus this one in `p`, which the server plays (and answers)
/// before redirecting to the plain `?m=` link.
fn move_link(kind: Kind, moves: &[PlaceMove], m: PlaceMove, two: bool) -> String {
    format!("{}&p={}", link(kind, moves, two), encode_moves(&[m]))
}

fn side_name(side: Side) -> &'static str {
    if side == Side::First { "red" } else { "white" }
}

/// Reversi's square name: columns a–h left to right, rows 1–8 from the top.
fn square(game: &PlaceGame, cell: usize) -> String {
    let c = game.rules().shape.coords(cell);
    format!("{}{}", (b'a' + c[1] as u8) as char, c[0] + 1)
}

/// The last move in words, and who made it.
fn said(kind: Kind, moves: &[PlaceMove], two: bool) -> String {
    let Some((last, before)) = moves.split_last() else {
        return String::new();
    };
    let Ok((mut game, _)) = replay(kind.rules(), &encode_moves(before)) else {
        return String::new();
    };
    let who = game.turn();
    let flipped = game.play(*last).unwrap_or(0);
    let mover = if !two && who == Side::Second {
        "The computer".to_string()
    } else if !two {
        "You".to_string()
    } else {
        let name = side_name(who);
        let mut c = name.chars();
        c.next()
            .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    };
    let what = match (kind, last) {
        (_, PlaceMove::Pass) => "passed".to_string(),
        (Kind::Four, PlaceMove::At(cell)) => format!(
            "dropped in column {}",
            game.rules().shape.coords(*cell)[1] + 1
        ),
        (Kind::Reversi, PlaceMove::At(cell)) => {
            let s = if flipped == 1 { "" } else { "s" };
            format!(
                "placed at {} and flipped {flipped} piece{s}",
                square(&game, *cell)
            )
        }
        (Kind::TicTacToe | Kind::Gomoku, PlaceMove::At(cell)) => {
            let c = game.rules().shape.coords(*cell);
            format!("placed at row {}, column {}", c[0] + 1, c[1] + 1)
        }
    };
    format!("{mover} {what}.")
}

fn refused(app: &App, kind: Kind, why: &str) -> Response {
    let body = format!(
        "<h1>{}</h1>\n<p class=\"hint\" role=\"status\">That game can't be played on: {}.</p>\n<p class=\"hint\"><a href=\"{}\">new game</a> · <a href=\"/games\">all games</a></p>",
        kind.title(),
        super::esc(why),
        kind.path()
    );
    super::doc(
        kind.title(),
        &body,
        StatusCode::BAD_REQUEST,
        app.session.as_ref(),
        "",
    )
}

fn page(app: App, uri: &axum::http::Uri, kind: Kind) -> Response {
    let two = query(uri, "two").is_some();
    let m = query(uri, "m").unwrap_or_default();
    if m.len() > MAX_M {
        return refused(&app, kind, "the link is too long");
    }
    let (mut game, mut moves) = match replay(kind.rules(), &m) {
        Ok(v) => v,
        Err(e) => return refused(&app, kind, e.0),
    };
    if let Some(p) = query(uri, "p") {
        let mine = match replay(kind.rules(), &format!("{m}{p}")) {
            Ok((_, all)) if all.len() == moves.len() + 1 => all[moves.len()],
            Ok(_) => return refused(&app, kind, "that isn't one move"),
            Err(e) => return refused(&app, kind, e.0),
        };
        game.play(mine).expect("replay already played it");
        moves.push(mine);
        if !two && game.outcome().is_none() {
            let (depth, budget) = kind.search();
            if let Some(reply) = game.best_move(depth, budget) {
                game.play(reply).expect("the computer's move is legal");
                moves.push(reply);
            }
        }
        return Redirect::to(&link(kind, &moves, two)).into_response();
    }

    let legal = game.legal();
    let outcome = game.outcome();
    let (red, white) = game.count();
    let tally = if kind == Kind::Reversi {
        format!(" Red {red}, white {white}.")
    } else {
        String::new()
    };
    let turn = match outcome {
        Some(Outcome::Won(side)) if !two => {
            if side == Side::First {
                "You win.".to_string()
            } else {
                "The computer wins.".to_string()
            }
        }
        Some(Outcome::Won(side)) => format!("{} wins.", side_name(side)),
        Some(Outcome::Draw) => "A draw.".to_string(),
        None if legal == [PlaceMove::Pass] => "No move but to pass.".to_string(),
        None if two => format!("{} to move.", side_name(game.turn())),
        None => "Your move: you're red.".to_string(),
    };
    let status = format!("{} {turn}{tally}", said(kind, &moves, two));

    let board = match kind {
        Kind::Four => four_board(&game, &moves, &legal, two),
        Kind::Reversi => reversi_board(&game, &moves, &legal, two),
        Kind::TicTacToe | Kind::Gomoku => grid_board(kind, &game, &moves, &legal, two),
    };
    let pass = if legal == [PlaceMove::Pass] {
        format!(
            "<p class=\"hint\"><a href=\"{}\">pass</a></p>",
            super::esc(&move_link(kind, &moves, PlaceMove::Pass, two))
        )
    } else {
        String::new()
    };
    let (new, other) = if two {
        (
            format!("{}?two=1", kind.path()),
            format!("<a href=\"{}\">play the computer</a>", kind.path()),
        )
    } else {
        (
            kind.path().to_string(),
            format!(
                "<a href=\"{}?two=1\">two players on this device</a>",
                kind.path()
            ),
        )
    };
    let how = match kind {
        Kind::Four => {
            "Drop a disc into a column; it falls to the lowest free space. Four in a line, across, up or diagonally, wins."
        }
        Kind::Reversi => {
            "Place a disc so it traps a straight line of the other side's discs between it and one of yours; they all turn over. With no such place, you pass. Most discs when neither side can move wins."
        }
        Kind::TicTacToe => {
            "Take turns putting a piece in an empty square. Three in a line, across, up or diagonally, wins."
        }
        Kind::Gomoku => {
            "Take turns putting a stone on the grid. Five in a line, across, up or diagonally, wins."
        }
    };
    let body = format!(
        "<h1>{title}</h1>
<p class=\"hint\" role=\"status\">{status}</p>
{board}{pass}
<p class=\"hint\"><a href=\"{new}\">new game</a> · {other} · <a href=\"/games\">all games</a></p>
<p class=\"hint\">{how} Red moves first. Nothing is saved: the game lives in this page's link, so bookmark it to come back.</p>",
        title = kind.title(),
        status = super::esc(status.trim()),
    );
    super::doc(
        kind.title(),
        &body,
        StatusCode::OK,
        app.session.as_ref(),
        "",
    )
}

fn piece(side: Option<Side>) -> String {
    side.map_or(String::new(), |s| disc(DISC, s))
}

fn who(side: Option<Side>) -> &'static str {
    match side {
        Some(Side::First) => "red",
        Some(Side::Second) => "white",
        None => "empty",
    }
}

/// Tic-tac-toe and gomoku: a plain grid, every empty cell a link, every piece where it was put.
fn grid_board(
    kind: Kind,
    game: &PlaceGame,
    moves: &[PlaceMove],
    legal: &[PlaceMove],
    two: bool,
) -> String {
    let shape = &game.rules().shape;
    let (rows, cols) = (shape.dims()[0], shape.dims()[1]);
    let mut out = format!(
        "<table class=\"ck pl\" aria-label=\"{}, {} rows by {} columns\"><tr><th class=\"pl-drop\"></th>",
        kind.title(),
        rows,
        cols
    );
    for col in 0..cols {
        out.push_str(&format!("<th class=\"pl-drop\">{}</th>", col + 1));
    }
    out.push_str("</tr>");
    for row in 0..rows {
        out.push_str(&format!("<tr><th class=\"pl-drop\">{}</th>", row + 1));
        for col in 0..cols {
            let cell = shape.cell(&[row, col]);
            let at = game.at(cell);
            let body = if legal.contains(&PlaceMove::At(cell)) {
                format!(
                    "<a href=\"{}\" aria-label=\"place at row {}, column {}\"><span class=\"pl-hint\" aria-hidden=\"true\"></span></a>",
                    super::esc(&move_link(kind, moves, PlaceMove::At(cell), two)),
                    row + 1,
                    col + 1
                )
            } else {
                format!(
                    "<span role=\"img\" aria-label=\"row {}, column {}, {}\">{}</span>",
                    row + 1,
                    col + 1,
                    who(at),
                    piece(at)
                )
            };
            out.push_str(&format!("<td class=\"ck-l\">{body}</td>"));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    out
}

fn four_board(game: &PlaceGame, moves: &[PlaceMove], legal: &[PlaceMove], two: bool) -> String {
    let shape = &game.rules().shape;
    let (rows, cols) = (shape.dims()[0], shape.dims()[1]);
    let mut out = String::from(
        "<table class=\"ck pl\" aria-label=\"four-in-a-row board, columns 1 to 7\"><tr>",
    );
    for col in 0..cols {
        let landing = legal.iter().find_map(|m| match m {
            PlaceMove::At(c) if shape.coords(*c)[1] == col => Some(*m),
            _ => None,
        });
        let cell = match landing {
            Some(m) => format!(
                "<a href=\"{}\" aria-label=\"drop in column {n}\">{n}</a>",
                super::esc(&move_link(Kind::Four, moves, m, two)),
                n = col + 1
            ),
            None => String::new(),
        };
        out.push_str(&format!("<th class=\"pl-drop\">{cell}</th>"));
    }
    out.push_str("</tr>");
    for row in (0..rows).rev() {
        out.push_str("<tr>");
        for col in 0..cols {
            let cell = shape.cell(&[row, col]);
            let at = game.at(cell);
            out.push_str(&format!(
                "<td class=\"ck-l\"><span role=\"img\" aria-label=\"row {}, column {}, {}\">{}</span></td>",
                row + 1,
                col + 1,
                who(at),
                piece(at)
            ));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    out
}

fn reversi_board(game: &PlaceGame, moves: &[PlaceMove], legal: &[PlaceMove], two: bool) -> String {
    let shape = &game.rules().shape;
    let (rows, cols) = (shape.dims()[0], shape.dims()[1]);
    let mut out =
        String::from("<table class=\"ck pl\" aria-label=\"reversi board, a1 at the top left\">");
    for row in 0..rows {
        out.push_str("<tr>");
        for col in 0..cols {
            let cell = shape.cell(&[row, col]);
            let at = game.at(cell);
            let name = square(game, cell);
            let body = if legal.contains(&PlaceMove::At(cell)) {
                format!(
                    "<a href=\"{}\" aria-label=\"place at {name}\"><span class=\"pl-hint\" aria-hidden=\"true\"></span></a>",
                    super::esc(&move_link(Kind::Reversi, moves, PlaceMove::At(cell), two))
                )
            } else {
                format!(
                    "<span role=\"img\" aria-label=\"{name}, {}\">{}</span>",
                    who(at),
                    piece(at)
                )
            };
            out.push_str(&format!("<td class=\"ck-d\">{body}</td>"));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    out
}
