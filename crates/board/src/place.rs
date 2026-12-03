//! Placing games (`docs/design/PLACING-GAMES.md`): four-in-a-row, reversi, tic-tac-toe and the
//! rest of the family, where a move puts a piece down and nothing moves after. Three switches in
//! [`PlaceRules`] tell them apart, and they share [`Shape`] and [`Side`] with checkers, so any
//! number of dimensions works: four-in-a-row on a `[4, 4, 4]` cube is the same code.

use crate::deck::Illegal;
use crate::{Outcome, Shape, Side};

/// How a placing game plays (§2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceRules {
    pub shape: Shape,
    /// A placed piece falls along axis 0 to the lowest empty cell.
    pub gravity: bool,
    /// This many in a line, in any direction through any axes, wins.
    pub line: Option<usize>,
    /// A placement must sandwich at least one straight run of the opponent's pieces between it
    /// and one of the mover's, and flips every such run.
    pub flips: bool,
    /// Pieces on the board at the start.
    pub start: Vec<(usize, Side)>,
}

impl PlaceRules {
    /// Six rows (axis 0, row 0 at the bottom) by seven columns, four in a line.
    pub fn four() -> PlaceRules {
        PlaceRules {
            shape: Shape::new(&[6, 7]),
            gravity: true,
            line: Some(4),
            flips: false,
            start: Vec::new(),
        }
    }

    /// Eight by eight; axis 0 is the row (row 0 is "1", at the top), axis 1 the column (a–h).
    /// d4 and e5 start as Second's, d5 and e4 as First's, and First moves first.
    pub fn reversi() -> PlaceRules {
        let shape = Shape::new(&[8, 8]);
        let at = |row: usize, col: usize| shape.cell(&[row, col]);
        let start = vec![
            (at(3, 3), Side::Second),
            (at(4, 4), Side::Second),
            (at(4, 3), Side::First),
            (at(3, 4), Side::First),
        ];
        PlaceRules {
            shape,
            gravity: false,
            line: None,
            flips: true,
            start,
        }
    }

    /// Tic-tac-toe: `[3, 3]`, three in a line.
    pub fn tic_tac_toe() -> PlaceRules {
        PlaceRules {
            shape: Shape::new(&[3, 3]),
            gravity: false,
            line: Some(3),
            flips: false,
            start: Vec::new(),
        }
    }

    /// Four-in-a-row in a `[4, 4, 4]` cube, pieces falling along axis 0.
    pub fn four_3d() -> PlaceRules {
        PlaceRules {
            shape: Shape::new(&[4, 4, 4]),
            gravity: true,
            line: Some(4),
            flips: false,
            start: Vec::new(),
        }
    }

    /// Gomoku: a `[15, 15]` grid, pieces stay where they're put, five or more in a line wins.
    pub fn gomoku() -> PlaceRules {
        PlaceRules {
            shape: Shape::new(&[15, 15]),
            gravity: false,
            line: Some(5),
            flips: false,
            start: Vec::new(),
        }
    }
}

/// A move: a piece lands on a cell, or (only under `flips`, with no placement) the turn passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceMove {
    At(usize),
    Pass,
}

/// Every offset in {-1, 0, 1}^d but all zeros.
fn directions(d: usize) -> Vec<Vec<isize>> {
    let mut out = Vec::new();
    for n in 0..3usize.pow(d as u32) {
        let mut rest = n;
        let dir: Vec<isize> = (0..d)
            .map(|_| {
                let v = (rest % 3) as isize - 1;
                rest /= 3;
                v
            })
            .collect();
        if dir.iter().any(|v| *v != 0) {
            out.push(dir);
        }
    }
    out
}

/// One of each pair of opposite directions: the first non-zero step is positive.
fn half(dirs: &[Vec<isize>]) -> Vec<Vec<isize>> {
    dirs.iter()
        .filter(|d| d.iter().find(|v| **v != 0) == Some(&1))
        .cloned()
        .collect()
}

const WIN: i32 = 1_000_000;
const INF: i32 = 3_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceGame {
    rules: PlaceRules,
    cells: Vec<Option<Side>>,
    turn: Side,
    winner: Option<Side>,
    dirs: Vec<Vec<isize>>,
}

impl PlaceGame {
    pub fn new(rules: PlaceRules) -> PlaceGame {
        let mut cells = vec![None; rules.shape.cells()];
        for (cell, side) in &rules.start {
            cells[*cell] = Some(*side);
        }
        let dirs = directions(rules.shape.dims().len());
        PlaceGame {
            rules,
            cells,
            turn: Side::First,
            winner: None,
            dirs,
        }
    }

    pub fn rules(&self) -> &PlaceRules {
        &self.rules
    }

    pub fn turn(&self) -> Side {
        self.turn
    }

    pub fn at(&self, cell: usize) -> Option<Side> {
        self.cells[cell]
    }

    /// How many pieces each side has: `(First, Second)`.
    pub fn count(&self) -> (usize, usize) {
        let first = self
            .cells
            .iter()
            .filter(|c| **c == Some(Side::First))
            .count();
        let second = self
            .cells
            .iter()
            .filter(|c| **c == Some(Side::Second))
            .count();
        (first, second)
    }

    /// The opponent's runs a piece of `side` on `cell` would flip, each run's cells in order.
    fn flips_from(&self, cell: usize, side: Side) -> Vec<usize> {
        let shape = &self.rules.shape;
        let mut out = Vec::new();
        for dir in &self.dirs {
            let mut run = Vec::new();
            let mut times = 1;
            while let Some(next) = shape.offset(cell, dir, times) {
                match self.cells[next] {
                    Some(s) if s == side.other() => run.push(next),
                    Some(_) => {
                        out.extend(&run);
                        break;
                    }
                    None => break,
                }
                times += 1;
            }
        }
        out
    }

    /// Where `side` could put a piece, in cell order, whoever's turn it is.
    fn placements(&self, side: Side) -> Vec<usize> {
        let shape = &self.rules.shape;
        (0..self.cells.len())
            .filter(|&cell| self.cells[cell].is_none())
            .filter(|&cell| {
                !self.rules.gravity || {
                    let c = shape.coords(cell);
                    c[0] == 0
                        || self.cells[shape.offset(cell, &down(c.len()), 1).unwrap()].is_some()
                }
            })
            .filter(|&cell| !self.rules.flips || !self.flips_from(cell, side).is_empty())
            .collect()
    }

    pub fn outcome(&self) -> Option<Outcome> {
        if let Some(side) = self.winner {
            return Some(Outcome::Won(side));
        }
        if self.rules.flips {
            if !self.placements(self.turn).is_empty()
                || !self.placements(self.turn.other()).is_empty()
            {
                return None;
            }
            let (first, second) = self.count();
            return Some(match first.cmp(&second) {
                std::cmp::Ordering::Greater => Outcome::Won(Side::First),
                std::cmp::Ordering::Less => Outcome::Won(Side::Second),
                std::cmp::Ordering::Equal => Outcome::Draw,
            });
        }
        if self.cells.iter().all(Option::is_some) {
            return Some(Outcome::Draw);
        }
        None
    }

    pub fn legal(&self) -> Vec<PlaceMove> {
        if self.outcome().is_some() {
            return Vec::new();
        }
        let places = self.placements(self.turn);
        if places.is_empty() && self.rules.flips {
            return vec![PlaceMove::Pass];
        }
        places.into_iter().map(PlaceMove::At).collect()
    }

    /// The longest line through `cell` of its own side's pieces.
    fn line_through(&self, cell: usize) -> usize {
        let Some(side) = self.cells[cell] else {
            return 0;
        };
        let shape = &self.rules.shape;
        half(&self.dirs)
            .iter()
            .map(|dir| {
                let mut n = 1;
                for sign in [1, -1] {
                    let mut times = sign;
                    while let Some(next) = shape.offset(cell, dir, times) {
                        if self.cells[next] != Some(side) {
                            break;
                        }
                        n += 1;
                        times += sign;
                    }
                }
                n
            })
            .max()
            .unwrap_or(1)
    }

    /// Plays a legal move and returns how many pieces it flipped.
    pub fn play(&mut self, m: PlaceMove) -> Result<usize, Illegal> {
        if !self.legal().contains(&m) {
            return Err(Illegal("that move isn't legal here"));
        }
        let PlaceMove::At(cell) = m else {
            self.turn = self.turn.other();
            return Ok(0);
        };
        let flipped = if self.rules.flips {
            self.flips_from(cell, self.turn)
        } else {
            Vec::new()
        };
        self.cells[cell] = Some(self.turn);
        for c in &flipped {
            self.cells[*c] = Some(self.turn);
        }
        if let Some(line) = self.rules.line
            && self.line_through(cell) >= line
        {
            self.winner = Some(self.turn);
        }
        self.turn = self.turn.other();
        Ok(flipped.len())
    }

    /// How good the position is for the side to move, without looking ahead (§3).
    fn evaluate(&self) -> i32 {
        let me = self.turn;
        let mut score = 0;
        if let Some(line) = self.rules.line {
            let shape = &self.rules.shape;
            for start in 0..self.cells.len() {
                for dir in half(&self.dirs) {
                    if shape.offset(start, &dir, line as isize - 1).is_none() {
                        continue;
                    }
                    let (mut mine, mut theirs) = (0u32, 0u32);
                    for t in 0..line as isize {
                        match self.cells[shape.offset(start, &dir, t).unwrap()] {
                            Some(s) if s == me => mine += 1,
                            Some(_) => theirs += 1,
                            None => {}
                        }
                    }
                    if theirs == 0 && mine > 0 {
                        score += 8i32.pow(mine - 1);
                    } else if mine == 0 && theirs > 0 {
                        score -= 8i32.pow(theirs - 1);
                    }
                }
            }
        }
        if self.rules.flips {
            let shape = &self.rules.shape;
            let dims = shape.dims();
            for (cell, piece) in self.cells.iter().enumerate() {
                let Some(side) = piece else { continue };
                let corner = shape
                    .coords(cell)
                    .iter()
                    .zip(dims)
                    .all(|(c, d)| *c == 0 || *c == d - 1);
                let worth = if corner { 26 } else { 1 };
                score += if *side == me { worth } else { -worth };
            }
            score += self.placements(me).len() as i32 - self.placements(me.other()).len() as i32;
        }
        score
    }

    fn search(&self, depth: u32, mut alpha: i32, beta: i32, nodes: &mut u32) -> i32 {
        match self.outcome() {
            Some(Outcome::Won(side)) => {
                let value = WIN + depth as i32;
                return if side == self.turn { value } else { -value };
            }
            Some(Outcome::Draw) => return 0,
            None => {}
        }
        if depth == 0 || *nodes == 0 {
            return self.evaluate();
        }
        *nodes -= 1;
        let mut best = -INF;
        for m in self.legal() {
            let mut next = self.clone();
            next.play(m).expect("legal moves play");
            let value = -next.search(depth - 1, -beta, -alpha, nodes);
            best = best.max(value);
            alpha = alpha.max(value);
            if alpha >= beta {
                break;
            }
        }
        best
    }

    /// The computer's move: `depth` turns ahead, stopping early after `budget` positions. Moves
    /// are tried in cell order and a tie keeps the first, so the same position always gets the
    /// same answer.
    pub fn best_move(&self, depth: u32, budget: u32) -> Option<PlaceMove> {
        let mut nodes = budget.max(1);
        let mut best = None;
        let mut alpha = -INF;
        for m in self.legal() {
            let mut next = self.clone();
            next.play(m).expect("legal moves play");
            let value = -next.search(depth.saturating_sub(1), -INF, -alpha, &mut nodes);
            if best.is_none() || value > alpha {
                alpha = value;
                best = Some(m);
            }
        }
        best
    }
}

/// One step down axis 0.
fn down(d: usize) -> Vec<isize> {
    let mut v = vec![0; d];
    v[0] = -1;
    v
}

const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const PASS: usize = 36 * 36 - 1;

/// Two characters per move from `[0-9a-z]` (the cell in base 36), `zz` for a pass (§4).
pub fn encode_moves(moves: &[PlaceMove]) -> String {
    let mut out = String::with_capacity(moves.len() * 2);
    for m in moves {
        let n = match m {
            PlaceMove::At(cell) => *cell,
            PlaceMove::Pass => PASS,
        };
        out.push(DIGITS[n / 36] as char);
        out.push(DIGITS[n % 36] as char);
    }
    out
}

/// Plays `text`'s moves from the start, refusing the first one that can't be read or isn't legal.
pub fn replay(rules: PlaceRules, text: &str) -> Result<(PlaceGame, Vec<PlaceMove>), Illegal> {
    if !text.len().is_multiple_of(2) {
        return Err(Illegal("the moves can't be read"));
    }
    let digit = |b: u8| {
        DIGITS
            .iter()
            .position(|d| *d == b)
            .ok_or(Illegal("the moves can't be read"))
    };
    let mut game = PlaceGame::new(rules);
    let mut moves = Vec::new();
    for pair in text.as_bytes().chunks(2) {
        let n = digit(pair[0])? * 36 + digit(pair[1])?;
        let m = if n == PASS {
            PlaceMove::Pass
        } else {
            PlaceMove::At(n)
        };
        game.play(m)?;
        moves.push(m);
    }
    Ok((game, moves))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four-in-a-row's landing cell in column `col`.
    fn drop(game: &PlaceGame, col: usize) -> usize {
        game.legal()
            .into_iter()
            .find_map(|m| match m {
                PlaceMove::At(c) if game.rules().shape.coords(c)[1] == col => Some(c),
                _ => None,
            })
            .expect("the column has room")
    }

    fn drops(game: &mut PlaceGame, cols: &[usize]) {
        for col in cols {
            let cell = drop(game, *col);
            game.play(PlaceMove::At(cell)).unwrap();
        }
    }

    #[test]
    fn four_in_a_row_sees_every_kind_of_line() {
        // Horizontal: First on columns 0–3 of the bottom row, Second stacked on 6.
        let mut g = PlaceGame::new(PlaceRules::four());
        drops(&mut g, &[0, 6, 1, 6, 2, 6, 3]);
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
        // Vertical.
        let mut g = PlaceGame::new(PlaceRules::four());
        drops(&mut g, &[0, 1, 0, 1, 0, 1, 0]);
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
        // Rising diagonal: First at (0,0) (1,1) (2,2) (3,3).
        let mut g = PlaceGame::new(PlaceRules::four());
        drops(&mut g, &[0, 1, 1, 2, 2, 3, 2, 3, 3, 6, 3]);
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
        // Falling diagonal: First at (3,0) (2,1) (1,2) (0,3).
        let mut g = PlaceGame::new(PlaceRules::four());
        drops(&mut g, &[3, 2, 2, 1, 1, 0, 1, 0, 0, 6, 0]);
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
    }

    #[test]
    fn a_full_column_is_not_legal() {
        let mut g = PlaceGame::new(PlaceRules::four());
        drops(&mut g, &[0, 0, 0, 0, 0, 0]);
        let shape = g.rules().shape.clone();
        assert!(g.legal().iter().all(|m| match m {
            PlaceMove::At(c) => shape.coords(*c)[1] != 0,
            PlaceMove::Pass => false,
        }));
        assert!(g.play(PlaceMove::At(shape.cell(&[5, 0]))).is_err());
    }

    #[test]
    fn reversis_opening_has_four_moves_that_flip_one_each() {
        let g = PlaceGame::new(PlaceRules::reversi());
        let moves = g.legal();
        assert_eq!(moves.len(), 4);
        for m in moves {
            let mut next = g.clone();
            assert_eq!(next.play(m).unwrap(), 1);
            assert_eq!(next.count(), (4, 1));
        }
    }

    #[test]
    fn a_placement_that_flips_nothing_is_refused() {
        let mut g = PlaceGame::new(PlaceRules::reversi());
        assert!(g.play(PlaceMove::At(0)).is_err());
        assert!(g.play(PlaceMove::Pass).is_err());
    }

    #[test]
    fn a_forced_pass_is_the_only_move_and_the_game_ends_when_nobody_can_move() {
        // A 1×4 board: First _ Second _ … First at 0, Second at 1; First places at 2, flipping 1.
        let rules = PlaceRules {
            shape: Shape::new(&[1, 4]),
            gravity: false,
            line: None,
            flips: true,
            start: vec![(0, Side::First), (1, Side::Second)],
        };
        let mut g = PlaceGame::new(rules);
        assert_eq!(g.legal(), vec![PlaceMove::At(2)]);
        g.play(PlaceMove::At(2)).unwrap();
        // All First now: Second has no piece to sandwich with, and neither side can place.
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
        assert!(g.legal().is_empty());

        // A pass: F S _ _ S F. First plays 2, leaving F F F _ S F: Second can't sandwich
        // anything, First still can (3), so Second's only move is to pass.
        let rules = PlaceRules {
            shape: Shape::new(&[1, 6]),
            gravity: false,
            line: None,
            flips: true,
            start: vec![
                (0, Side::First),
                (1, Side::Second),
                (4, Side::Second),
                (5, Side::First),
            ],
        };
        let mut g = PlaceGame::new(rules);
        g.play(PlaceMove::At(2)).unwrap();
        assert_eq!(g.outcome(), None);
        assert_eq!(g.legal(), vec![PlaceMove::Pass]);
        g.play(PlaceMove::Pass).unwrap();
        assert_eq!(g.play(PlaceMove::At(3)).unwrap(), 1);
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
    }

    #[test]
    fn tic_tac_toe_between_perfect_players_is_a_draw() {
        let mut g = PlaceGame::new(PlaceRules::tic_tac_toe());
        while g.outcome().is_none() {
            let m = g.best_move(9, 10_000_000).unwrap();
            g.play(m).unwrap();
        }
        assert_eq!(g.outcome(), Some(Outcome::Draw));
    }

    /// Put a piece on `row, col`, whatever the turn.
    fn put(game: &mut PlaceGame, row: usize, col: usize) {
        let cell = game.rules().shape.cell(&[row, col]);
        game.play(PlaceMove::At(cell)).unwrap();
    }

    #[test]
    fn tic_tac_toe_can_be_won_and_drawn() {
        let mut g = PlaceGame::new(PlaceRules::tic_tac_toe());
        for (row, col) in [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2)] {
            put(&mut g, row, col);
        }
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));

        let mut g = PlaceGame::new(PlaceRules::tic_tac_toe());
        for (row, col) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (0, 2),
            (2, 0),
            (1, 0),
            (1, 2),
            (2, 1),
            (0, 1),
        ] {
            put(&mut g, row, col);
        }
        assert_eq!(g.outcome(), Some(Outcome::Draw));
    }

    #[test]
    fn gomoku_five_and_six_in_a_line_win() {
        // Five in a row.
        let mut g = PlaceGame::new(PlaceRules::gomoku());
        for (row, col) in [
            (0, 0),
            (2, 3),
            (0, 1),
            (5, 7),
            (0, 2),
            (9, 1),
            (0, 3),
            (12, 6),
            (0, 4),
        ] {
            put(&mut g, row, col);
        }
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));

        // A sixth stone joins two runs: 0–2 and 4–5 become 0–5.
        let mut g = PlaceGame::new(PlaceRules::gomoku());
        for (row, col) in [
            (0, 0),
            (2, 3),
            (0, 1),
            (5, 7),
            (0, 2),
            (9, 1),
            (0, 4),
            (12, 6),
            (0, 5),
            (14, 10),
            (0, 3),
        ] {
            put(&mut g, row, col);
        }
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
    }

    #[test]
    fn a_line_along_all_three_axes_of_the_cube_is_seen() {
        // First's pieces at (z, y, x) = (0,0,0) (1,1,1) (2,2,2) (3,3,3): a space diagonal.
        let mut g = PlaceGame::new(PlaceRules::four_3d());
        let s = g.rules().shape.clone();
        // Build the towers under each diagonal cell with Second's and First's filler moves.
        let plan: &[(usize, usize)] = &[
            (0, 0), // F (0,0,0)
            (1, 1), // S (0,1,1)
            (1, 1), // F (1,1,1)
            (2, 2), // S (0,2,2)
            (2, 2), // F (1,2,2)
            (3, 3), // S (0,3,3)
            (2, 2), // F (2,2,2)
            (3, 3), // S (1,3,3)
            (0, 3), // F filler
            (3, 3), // S (2,3,3)
            (3, 3), // F (3,3,3)
        ];
        for (y, x) in plan {
            let cell = g
                .legal()
                .into_iter()
                .find_map(|m| match m {
                    PlaceMove::At(c) if s.coords(c)[1] == *y && s.coords(c)[2] == *x => Some(c),
                    _ => None,
                })
                .expect("the tower has room");
            g.play(PlaceMove::At(cell)).unwrap();
        }
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
    }

    #[test]
    fn moves_round_trip_through_the_link() {
        let mut g = PlaceGame::new(PlaceRules::reversi());
        let mut moves = Vec::new();
        for _ in 0..10 {
            let m = g.best_move(1, 1000).unwrap();
            g.play(m).unwrap();
            moves.push(m);
        }
        let text = encode_moves(&moves);
        assert_eq!(text.len(), 20);
        let (again, read) = replay(PlaceRules::reversi(), &text).unwrap();
        assert_eq!(read, moves);
        assert_eq!(again, g);
        assert_eq!(encode_moves(&[PlaceMove::Pass]), "zz");
        assert!(replay(PlaceRules::reversi(), "0").is_err());
        assert!(replay(PlaceRules::reversi(), "00").is_err());
        assert!(replay(PlaceRules::reversi(), "!!").is_err());
    }

    fn self_play(rules: PlaceRules, games: usize) {
        for i in 0..games {
            let mut g = PlaceGame::new(rules.clone());
            let first = g.legal();
            g.play(first[i % first.len()]).unwrap();
            let mut moves = 1;
            while g.outcome().is_none() {
                let m = g
                    .best_move(2, 5_000)
                    .expect("a game that isn't over has a move");
                g.play(m).unwrap();
                moves += 1;
                assert!(moves <= g.rules().shape.cells() * 2, "game {i} never ended");
            }
        }
    }

    #[test]
    fn computer_against_computer_always_ends() {
        self_play(PlaceRules::four(), 50);
        self_play(PlaceRules::reversi(), 50);
    }

    #[test]
    fn the_computer_takes_a_win_and_blocks_a_loss() {
        // First has three on the bottom row (columns 0–2); it's First's turn: it plays column 3.
        let mut g = PlaceGame::new(PlaceRules::four());
        drops(&mut g, &[0, 6, 1, 6, 2, 5]);
        let m = g.best_move(2, 10_000).unwrap();
        assert_eq!(m, PlaceMove::At(drop(&g, 3)));
        // Second has three on the bottom row; First must block column 3.
        let mut g = PlaceGame::new(PlaceRules::four());
        drops(&mut g, &[6, 0, 6, 1, 5, 2]);
        let m = g.best_move(2, 10_000).unwrap();
        assert_eq!(m, PlaceMove::At(drop(&g, 3)));
    }
}
