//! One engine for every game played on a board (Nova, 2026-11-05: "always recycle assets").
//!
//! - **A board has any number of dimensions.** A cell is one index; [`Shape`] turns it into
//!   coordinates and back. Checkers is `[8, 8]`; the same rules run on `[8, 8, 2]`.
//! - **Pieces are data.** A [`Profile`] is one curve: seen from above it draws the 2D piece, spun
//!   around its axis it's the 3D one, so the two can't drift apart.
//! - **Rules are data** ([`Rules`]), and everything else (moves, captures, the computer player)
//!   works from them.
//!
//! No dependencies and no I/O, so it builds for the server, the browser and native clients.

pub mod arena;
pub mod commons;
pub mod conquest;
pub mod deck;
pub mod elo;
pub mod graph;
pub mod landlord;
pub mod place;
pub mod play;
pub mod sample;
pub mod seat;

/// SplitMix64: small, fast and the same on every machine. Not for secrets; a game's seed is in
/// its link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n` (`n` must be above 0), without modulo bias.
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "below(0)");
        let zone = u64::MAX - u64::MAX % n;
        loop {
            let x = self.next_u64();
            if x < zone {
                return x % n;
            }
        }
    }

    /// A die roll: a number in `1..=sides`. A die with no sides rolls 0.
    pub fn die(&mut self, sides: u32) -> u32 {
        if sides == 0 {
            return 0;
        }
        // `below` is under `sides`, so the sum fits in a u32.
        self.below(u64::from(sides)) as u32 + 1
    }

    /// Fisher–Yates.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
    }
}

/// The size of a board, in as many dimensions as it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    dims: Vec<usize>,
}

impl Shape {
    pub fn new(dims: &[usize]) -> Shape {
        Shape {
            dims: dims.to_vec(),
        }
    }

    pub fn dims(&self) -> &[usize] {
        &self.dims
    }

    pub fn cells(&self) -> usize {
        self.dims.iter().product()
    }

    pub fn coords(&self, mut cell: usize) -> Vec<usize> {
        self.dims
            .iter()
            .map(|d| {
                let c = cell % d;
                cell /= d;
                c
            })
            .collect()
    }

    pub fn cell(&self, coords: &[usize]) -> usize {
        coords
            .iter()
            .zip(&self.dims)
            .rev()
            .fold(0, |acc, (c, d)| acc * d + c)
    }

    /// `cell` moved by `offset`, or `None` off the board.
    pub fn offset(&self, cell: usize, offset: &[isize], times: isize) -> Option<usize> {
        let mut c = self.coords(cell);
        for (i, step) in offset.iter().enumerate() {
            let moved = c[i] as isize + step * times;
            if moved < 0 || moved >= self.dims[i] as isize {
                return None;
            }
            c[i] = moved as usize;
        }
        Some(self.cell(&c))
    }
}

/// The two players. `First` moves first, from the low end of axis 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    First,
    Second,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::First => Side::Second,
            Side::Second => Side::First,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub side: Side,
    pub crowned: bool,
}

/// A piece's shape: `(radius, height)` points up its axis, unit-sized. The 2D view uses the radii
/// and a 3D view would spin the same curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile(pub &'static [(f32, f32)]);

impl Profile {
    /// The rings seen from above, widest first.
    pub fn rings(&self) -> Vec<f32> {
        let mut radii: Vec<f32> = self.0.iter().map(|p| p.0).collect();
        radii.sort_by(|a, b| b.total_cmp(a));
        radii.dedup();
        radii
    }
}

pub const DISC: Profile = Profile(&[(0.8, 0.0), (0.8, 0.18), (0.62, 0.22), (0.62, 0.3)]);
pub const CROWNED_DISC: Profile = Profile(&[
    (0.8, 0.0),
    (0.8, 0.18),
    (0.62, 0.22),
    (0.62, 0.34),
    (0.38, 0.38),
    (0.38, 0.5),
]);

/// How a game of the checkers family plays. Moves are along axis 0 and one other axis at a time,
/// which on a flat board are the diagonals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub shape: Shape,
    /// How many rows of pieces each side starts with.
    pub rows: usize,
    /// A capture must be taken when there is one.
    pub must_capture: bool,
    /// Moves with no capture before the game is a draw.
    pub quiet_limit: u32,
}

impl Rules {
    pub fn checkers() -> Rules {
        Rules {
            shape: Shape::new(&[8, 8]),
            rows: 3,
            must_capture: true,
            quiet_limit: 80,
        }
    }

    /// The dark cells: the only ones pieces use.
    fn playable(&self, cell: usize) -> bool {
        self.shape.coords(cell).iter().sum::<usize>() % 2 == 1
    }

    fn directions(&self) -> Vec<Vec<isize>> {
        let axes = self.shape.dims().len();
        let mut out = Vec::new();
        for along in [1, -1] {
            for other in 1..axes {
                for side in [1, -1] {
                    let mut d = vec![0; axes];
                    d[0] = along;
                    d[other] = side;
                    out.push(d);
                }
            }
        }
        out
    }
}

/// One turn: the cells the piece touches, in order, and what it captures on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub path: Vec<usize>,
    pub captured: Vec<usize>,
}

impl Move {
    pub fn from(&self) -> usize {
        self.path[0]
    }

    pub fn to(&self) -> usize {
        self.path[self.path.len() - 1]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Won(Side),
    Draw,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    rules: Rules,
    cells: Vec<Option<Piece>>,
    turn: Side,
    quiet: u32,
}

impl Game {
    pub fn new(rules: Rules) -> Game {
        let last = rules.shape.dims()[0] - 1;
        let cells = (0..rules.shape.cells())
            .map(|cell| {
                let row = rules.shape.coords(cell)[0];
                if !rules.playable(cell) {
                    None
                } else if row < rules.rows {
                    Some(Piece {
                        side: Side::First,
                        crowned: false,
                    })
                } else if row > last - rules.rows {
                    Some(Piece {
                        side: Side::Second,
                        crowned: false,
                    })
                } else {
                    None
                }
            })
            .collect();
        Game {
            rules,
            cells,
            turn: Side::First,
            quiet: 0,
        }
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    pub fn turn(&self) -> Side {
        self.turn
    }

    pub fn at(&self, cell: usize) -> Option<Piece> {
        self.cells[cell]
    }

    fn may_go(&self, piece: Piece, direction: &[isize]) -> bool {
        let forward = if piece.side == Side::First { 1 } else { -1 };
        piece.crowned || direction[0] == forward
    }

    /// Every way to keep jumping from `at`, depth first. `taken` can't be jumped twice.
    fn jumps(
        &self,
        piece: Piece,
        path: &mut Vec<usize>,
        taken: &mut Vec<usize>,
        out: &mut Vec<Move>,
    ) {
        let at = path[path.len() - 1];
        let mut extended = false;
        for d in self.rules.directions() {
            if !self.may_go(piece, &d) {
                continue;
            }
            let (Some(over), Some(land)) = (
                self.rules.shape.offset(at, &d, 1),
                self.rules.shape.offset(at, &d, 2),
            ) else {
                continue;
            };
            let enemy = self.cells[over].is_some_and(|p| p.side != piece.side);
            let free = self.cells[land].is_none() || land == path[0];
            if enemy && free && !taken.contains(&over) {
                extended = true;
                path.push(land);
                taken.push(over);
                self.jumps(piece, path, taken, out);
                path.pop();
                taken.pop();
            }
        }
        if !extended && path.len() > 1 {
            out.push(Move {
                path: path.clone(),
                captured: taken.clone(),
            });
        }
    }

    pub fn legal(&self) -> Vec<Move> {
        let mut jumps = Vec::new();
        let mut steps = Vec::new();
        for cell in 0..self.cells.len() {
            let Some(piece) = self.cells[cell].filter(|p| p.side == self.turn) else {
                continue;
            };
            self.jumps(piece, &mut vec![cell], &mut Vec::new(), &mut jumps);
            for d in self.rules.directions() {
                if self.may_go(piece, &d)
                    && let Some(to) = self.rules.shape.offset(cell, &d, 1)
                    && self.cells[to].is_none()
                {
                    steps.push(Move {
                        path: vec![cell, to],
                        captured: Vec::new(),
                    });
                }
            }
        }
        if jumps.is_empty() {
            steps
        } else if self.rules.must_capture {
            jumps
        } else {
            jumps.extend(steps);
            jumps
        }
    }

    /// Play a move from [`Game::legal`].
    pub fn play(&mut self, m: &Move) {
        let piece = self.cells[m.from()].take();
        for c in &m.captured {
            self.cells[*c] = None;
        }
        let last = self.rules.shape.dims()[0] - 1;
        let row = self.rules.shape.coords(m.to())[0];
        self.cells[m.to()] = piece.map(|p| Piece {
            crowned: p.crowned || row == if p.side == Side::First { last } else { 0 },
            ..p
        });
        self.quiet = if m.captured.is_empty() {
            self.quiet.saturating_add(1)
        } else {
            0
        };
        self.turn = self.turn.other();
    }

    /// A side with no move has lost; too long with no capture is a draw.
    pub fn outcome(&self) -> Option<Outcome> {
        if self.legal().is_empty() {
            Some(Outcome::Won(self.turn.other()))
        } else if self.quiet >= self.rules.quiet_limit {
            Some(Outcome::Draw)
        } else {
            None
        }
    }

    /// The whole position as text, so a game can live in a link.
    pub fn encode(&self) -> String {
        let mut s: String = self
            .cells
            .iter()
            .map(|c| match c {
                None => '.',
                Some(Piece {
                    side: Side::First,
                    crowned: false,
                }) => 'a',
                Some(Piece {
                    side: Side::First,
                    crowned: true,
                }) => 'A',
                Some(Piece {
                    side: Side::Second,
                    crowned: false,
                }) => 'b',
                Some(Piece {
                    side: Side::Second,
                    crowned: true,
                }) => 'B',
            })
            .collect();
        s.push(if self.turn == Side::First { 'a' } else { 'b' });
        s.push_str(&self.quiet.to_string());
        s
    }

    /// The reverse of [`Game::encode`]. Anything that isn't a position on this board is `None`.
    pub fn decode(rules: Rules, text: &str) -> Option<Game> {
        let n = rules.shape.cells();
        if !text.is_ascii() || text.len() < n + 2 {
            return None;
        }
        let (board, rest) = text.split_at(n);
        let mut cells = Vec::with_capacity(n);
        for (cell, c) in board.chars().enumerate() {
            let piece = match c {
                '.' => None,
                'a' | 'A' => Some(Piece {
                    side: Side::First,
                    crowned: c == 'A',
                }),
                'b' | 'B' => Some(Piece {
                    side: Side::Second,
                    crowned: c == 'B',
                }),
                _ => return None,
            };
            if piece.is_some() && !rules.playable(cell) {
                return None;
            }
            cells.push(piece);
        }
        let (turn, quiet) = rest.split_at(1);
        let turn = match turn {
            "a" => Side::First,
            "b" => Side::Second,
            _ => return None,
        };
        let quiet = quiet.parse().ok()?;
        if quiet > rules.quiet_limit {
            return None;
        }
        Some(Game {
            rules,
            cells,
            turn,
            quiet,
        })
    }

    fn score(&self, side: Side) -> i32 {
        let last = self.rules.shape.dims()[0] - 1;
        let mut total = 0;
        for (cell, piece) in self.cells.iter().enumerate() {
            let Some(p) = piece else { continue };
            let row = self.rules.shape.coords(cell)[0];
            let advance = if p.side == Side::First {
                row
            } else {
                last - row
            } as i32;
            let value = if p.crowned { 180 } else { 100 + advance * 3 };
            total += if p.side == side { value } else { -value };
        }
        total
    }

    fn search(&self, depth: u32, mut alpha: i32, beta: i32, nodes: &mut u32) -> i32 {
        const WIN: i32 = 1_000_000;
        let moves = self.legal();
        if moves.is_empty() {
            return -WIN - depth as i32;
        }
        *nodes = nodes.saturating_sub(1);
        if depth == 0 || *nodes == 0 {
            return self.score(self.turn);
        }
        let mut best = -2 * WIN;
        for m in &moves {
            let mut next = self.clone();
            next.play(m);
            let value = -next.search(depth - 1, -beta, -alpha, nodes);
            best = best.max(value);
            alpha = alpha.max(value);
            if alpha >= beta {
                break;
            }
        }
        best
    }

    /// The computer's move: `depth` turns ahead, stopping early after `budget` positions, so one
    /// request can't run away with the server.
    pub fn best_move(&self, depth: u32, budget: u32) -> Option<Move> {
        let mut nodes = budget.max(1);
        let mut best = None;
        let mut alpha = -3_000_000;
        for m in self.legal() {
            let mut next = self.clone();
            next.play(&m);
            let value = -next.search(depth.saturating_sub(1), -3_000_000, -alpha, &mut nodes);
            if best.is_none() || value > alpha {
                alpha = value;
                best = Some(m);
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(g: &Game, row: usize, col: usize) -> usize {
        g.rules().shape.cell(&[row, col])
    }

    fn place(pieces: &[(usize, usize, Side, bool)], turn: Side) -> Game {
        let mut g = Game::new(Rules::checkers());
        g.cells.iter_mut().for_each(|c| *c = None);
        for &(row, col, side, crowned) in pieces {
            let cell = at(&g, row, col);
            g.cells[cell] = Some(Piece { side, crowned });
        }
        g.turn = turn;
        g
    }

    #[test]
    fn coordinates_round_trip_in_any_number_of_dimensions() {
        let s = Shape::new(&[8, 8, 2]);
        assert_eq!(s.cells(), 128);
        for cell in 0..s.cells() {
            assert_eq!(s.cell(&s.coords(cell)), cell);
        }
        assert_eq!(s.offset(0, &[-1, 0, 0], 1), None);
    }

    #[test]
    fn checkers_starts_with_twelve_a_side_and_seven_moves() {
        let g = Game::new(Rules::checkers());
        let count = |side| g.cells.iter().flatten().filter(|p| p.side == side).count();
        assert_eq!((count(Side::First), count(Side::Second)), (12, 12));
        assert_eq!(g.legal().len(), 7);
    }

    #[test]
    fn a_capture_must_be_taken_and_chains() {
        let g = place(
            &[
                (2, 1, Side::First, false),
                (3, 2, Side::Second, false),
                (5, 4, Side::Second, false),
                (0, 7, Side::First, false),
            ],
            Side::First,
        );
        let moves = g.legal();
        assert_eq!(moves.len(), 1, "{moves:?}");
        assert_eq!(moves[0].to(), at(&g, 6, 5));
        assert_eq!(moves[0].captured.len(), 2);
    }

    #[test]
    fn a_man_goes_forward_and_a_crowned_piece_both_ways() {
        let g = place(&[(3, 2, Side::First, false)], Side::First);
        assert_eq!(g.legal().len(), 2);
        let g = place(&[(3, 2, Side::First, true)], Side::First);
        assert_eq!(g.legal().len(), 4);
    }

    #[test]
    fn reaching_the_far_row_crowns() {
        let mut g = place(
            &[(6, 1, Side::First, false), (0, 1, Side::Second, false)],
            Side::First,
        );
        let m = g.legal().into_iter().next().unwrap();
        g.play(&m);
        assert!(g.at(m.to()).unwrap().crowned);
    }

    #[test]
    fn no_move_loses_and_too_long_a_quiet_spell_draws() {
        let g = place(&[(2, 1, Side::First, false)], Side::Second);
        assert_eq!(g.outcome(), Some(Outcome::Won(Side::First)));
        let mut g = place(
            &[(2, 1, Side::First, true), (5, 2, Side::Second, true)],
            Side::First,
        );
        g.quiet = 80;
        assert_eq!(g.outcome(), Some(Outcome::Draw));
    }

    #[test]
    fn a_game_survives_the_trip_through_a_link() {
        let mut g = Game::new(Rules::checkers());
        let m = g.legal().remove(0);
        g.play(&m);
        assert_eq!(Game::decode(Rules::checkers(), &g.encode()), Some(g));
    }

    #[test]
    fn nonsense_isnt_a_position() {
        let start = Game::new(Rules::checkers()).encode();
        assert!(Game::decode(Rules::checkers(), "").is_none());
        assert!(Game::decode(Rules::checkers(), &start.replacen('.', "x", 1)).is_none());
        assert!(Game::decode(Rules::checkers(), &start.replace(".", "é")).is_none());
        // A piece on a light square.
        assert!(Game::decode(Rules::checkers(), &start.replacen('.', "a", 1)).is_none());
    }

    #[test]
    fn a_quiet_counter_above_the_draw_limit_isnt_a_position() {
        let mut text = Game::new(Rules::checkers()).encode();
        text.pop();
        text.push_str(&u32::MAX.to_string());
        assert!(Game::decode(Rules::checkers(), &text).is_none());
    }

    #[test]
    fn the_computer_takes_a_free_piece_and_stops_on_budget() {
        let g = place(
            &[
                (2, 1, Side::First, false),
                (3, 2, Side::Second, false),
                (7, 0, Side::Second, false),
            ],
            Side::First,
        );
        assert_eq!(g.best_move(4, 10_000).unwrap().captured.len(), 1);
        assert!(Game::new(Rules::checkers()).best_move(30, 500).is_some());
    }

    #[test]
    fn the_same_rules_play_on_an_extra_dimension() {
        let mut g = Game::new(Rules {
            shape: Shape::new(&[8, 8, 2]),
            rows: 3,
            must_capture: true,
            quiet_limit: 80,
        });
        for _ in 0..40 {
            let Some(m) = g.best_move(2, 2_000) else {
                break;
            };
            g.play(&m);
            if g.outcome().is_some() {
                break;
            }
        }
        assert!(g.cells.iter().flatten().count() > 0);
    }

    #[test]
    fn one_profile_draws_both_views() {
        assert_eq!(DISC.rings(), [0.8, 0.62]);
        assert_eq!(CROWNED_DISC.rings(), [0.8, 0.62, 0.38]);
    }
}
