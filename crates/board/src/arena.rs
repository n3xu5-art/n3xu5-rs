//! The arena (`docs/design/ARENA.md`): play any [`Contest`] game between any players, many times
//! at once, and turn the results into a report and Elo ratings.
//!
//! Everything here is pure and deterministic: a run is a function of the seed, the start position
//! and the players, whatever the thread count. Randomness is [`crate::Rng`].

use std::collections::BTreeSet;
use std::fmt;
use std::time::Instant;

use crate::elo::Ladder;
use crate::place;
use crate::{Game, Outcome, Rng, Side};

/// One game the arena can run. Only ever called with legal moves.
pub trait Contest: Clone + Send {
    type Move: Clone + Send;
    /// Whose turn it is.
    fn to_move(&self) -> Side;
    fn legal(&self) -> Vec<Self::Move>;
    fn play(&mut self, m: &Self::Move);
    fn outcome(&self) -> Option<Outcome>;
    /// The game's own computer: its best move searching `depth` plies within `budget` positions.
    /// Games whose computer doesn't search take what fits and ignore the rest.
    fn engine_move(&self, depth: u32, budget: u32) -> Option<Self::Move>;
}

impl Contest for Game {
    type Move = crate::Move;

    fn to_move(&self) -> Side {
        Game::turn(self)
    }

    fn legal(&self) -> Vec<Self::Move> {
        Game::legal(self)
    }

    fn play(&mut self, m: &Self::Move) {
        Game::play(self, m);
    }

    fn outcome(&self) -> Option<Outcome> {
        Game::outcome(self)
    }

    fn engine_move(&self, depth: u32, budget: u32) -> Option<Self::Move> {
        Game::best_move(self, depth, budget)
    }
}

impl Contest for place::PlaceGame {
    type Move = place::PlaceMove;

    fn to_move(&self) -> Side {
        place::PlaceGame::turn(self)
    }

    fn legal(&self) -> Vec<Self::Move> {
        place::PlaceGame::legal(self)
    }

    fn play(&mut self, m: &Self::Move) {
        let _ = place::PlaceGame::play(self, *m);
    }

    fn outcome(&self) -> Option<Outcome> {
        place::PlaceGame::outcome(self)
    }

    fn engine_move(&self, depth: u32, budget: u32) -> Option<Self::Move> {
        place::PlaceGame::best_move(self, depth, budget)
    }
}

impl Contest for crate::deck::Game {
    type Move = crate::deck::Action;

    fn to_move(&self) -> Side {
        if self.turn == crate::deck::HUMAN {
            Side::First
        } else {
            Side::Second
        }
    }

    fn legal(&self) -> Vec<Self::Move> {
        crate::deck::Game::legal(self)
    }

    fn play(&mut self, m: &Self::Move) {
        let _ = crate::deck::Game::apply(self, *m);
    }

    fn outcome(&self) -> Option<Outcome> {
        crate::deck::Game::outcome(self).map(|outcome| match outcome {
            crate::deck::Outcome::Human => Outcome::Won(Side::First),
            crate::deck::Outcome::Computer => Outcome::Won(Side::Second),
            crate::deck::Outcome::Draw => Outcome::Draw,
        })
    }

    /// Collection Deck's computer doesn't search (ARENA.md §2): depth and budget are ignored.
    fn engine_move(&self, _depth: u32, _budget: u32) -> Option<Self::Move> {
        Some(crate::deck::Game::computer_move(self))
    }
}

/// One player: a name and a way to pick a move. A human, a remote bot or a Matrix room is a later
/// closure of the same type.
pub struct Player<G: Contest> {
    pub name: String,
    chooser: Chooser<G>,
}

type Chooser<G> = Box<dyn Fn(&G, &mut Rng) -> <G as Contest>::Move + Send + Sync>;

impl<G: Contest> Player<G> {
    /// A player whose choice is `chooser`.
    pub fn chooser<F>(name: &str, chooser: F) -> Player<G>
    where
        F: Fn(&G, &mut Rng) -> G::Move + Send + Sync + 'static,
    {
        Player {
            name: name.to_string(),
            chooser: Box::new(chooser),
        }
    }

    /// The first legal move.
    pub fn first(name: &str) -> Player<G> {
        Player::chooser(name, |game: &G, _| {
            game.legal()
                .into_iter()
                .next()
                .expect("a game that isn't over has a move")
        })
    }

    /// The game's own computer at `depth` plies within `budget` positions (ARENA.md §2). Falls back
    /// to the first legal move if the search finds none, so a game that isn't over always moves.
    pub fn engine(name: &str, depth: u32, budget: u32) -> Player<G> {
        Player::chooser(name, move |game: &G, _| {
            match game.engine_move(depth, budget) {
                Some(m) => m,
                None => game
                    .legal()
                    .into_iter()
                    .next()
                    .expect("a game that isn't over has a move"),
            }
        })
    }

    /// A seeded random legal move.
    pub fn random(name: &str) -> Player<G> {
        Player::chooser(name, |game: &G, rng| {
            let moves = game.legal();
            moves[rng.below(moves.len() as u64) as usize].clone()
        })
    }
}

/// A game's result, as the report counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GameResult {
    /// `None` for a draw, including a capped game.
    winner: Option<Side>,
    capped: bool,
    moves: u32,
}

/// The result of one run.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The base-rating key, e.g. `"four/line"`.
    pub key: String,
    /// The objective type, the part of the key after `/`.
    pub objective: String,
    pub threads: usize,
    /// Every game played, across all pairs.
    pub games: usize,
    /// Games per ordered pair.
    pub per_pair: usize,
    /// Every move played, across all games.
    pub moves: u64,
    pub seconds: f64,
    pub pairs: Vec<PairReport>,
    pub ratings: Vec<RatingReport>,
    /// The ladder after the run, so it can be carried into the next one.
    pub ladder: Ladder,
}

/// One ordered pair's games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairReport {
    /// The player who moved first in every game of this pair.
    pub first: String,
    /// The player who moved second.
    pub second: String,
    /// First's wins.
    pub wins: usize,
    /// Draws (including capped games).
    pub draws: usize,
    /// First's losses.
    pub losses: usize,
    /// Games that hit the move cap; a subset of `draws`.
    pub capped: usize,
    pub games: usize,
    pub moves: u64,
}

/// One player's ratings after the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingReport {
    pub player: String,
    pub anchor: bool,
    /// The base rating for this run's key.
    pub base: i32,
    /// Rated games at this run's key.
    pub games: u32,
    /// The objective-type average, when the ladder has enough for it.
    pub objective: Option<i32>,
    /// The general average, when the ladder has enough for it.
    pub general: Option<i32>,
}

/// Build and run a set of games.
pub struct Arena<G: Contest> {
    players: Vec<Player<G>>,
    games: usize,
    threads: usize,
    seed: u64,
    max_moves: u32,
    key: String,
    objective: String,
    ladder: Ladder,
}

impl<G: Contest> Arena<G> {
    pub fn new(players: Vec<Player<G>>) -> Arena<G> {
        Arena {
            players,
            games: 1,
            threads: 1,
            seed: 0,
            max_moves: 10_000,
            key: "game/line".to_string(),
            objective: "line".to_string(),
            ladder: Ladder::new(),
        }
    }

    /// Games per ordered pair.
    pub fn games(mut self, n: usize) -> Arena<G> {
        self.games = n;
        self
    }

    pub fn threads(mut self, t: usize) -> Arena<G> {
        self.threads = t.max(1);
        self
    }

    pub fn seed(mut self, seed: u64) -> Arena<G> {
        self.seed = seed;
        self
    }

    /// A game over this many moves is a capped draw.
    pub fn max_moves(mut self, moves: u32) -> Arena<G> {
        self.max_moves = moves;
        self
    }

    /// The base-rating key, like `"four/line"`; the objective type is its suffix.
    pub fn key(mut self, key: &str) -> Arena<G> {
        self.objective = key
            .rsplit_once('/')
            .map_or(key, |(_, kind)| kind)
            .to_string();
        self.key = key.to_string();
        self
    }

    /// Carry a ladder in from earlier runs.
    pub fn ladder(mut self, ladder: Ladder) -> Arena<G> {
        self.ladder = ladder;
        self
    }

    /// Pin a player's rating (the weakest computer level is anchored at 800).
    pub fn anchor(mut self, name: &str, rating: i32) -> Arena<G> {
        self.ladder.anchor(name, rating);
        self
    }

    /// Run `self.games` games per ordered pair from `start`.
    pub fn run(self, start: G) -> Report {
        let Arena {
            players,
            games: per_pair,
            threads,
            seed,
            max_moves,
            key,
            objective,
            mut ladder,
        } = self;

        let pairs = ordered_pairs(players.len());
        let total = pairs.len() * per_pair;
        let started = Instant::now();
        let results = if total == 0 {
            Vec::new()
        } else if threads <= 1 {
            (0..total)
                .map(|i| play_one(&players, &pairs, per_pair, seed, max_moves, i, &start))
                .collect()
        } else {
            run_parallel(
                &players,
                &pairs,
                per_pair,
                seed,
                max_moves,
                threads.min(total),
                &start,
            )
        };
        let seconds = started.elapsed().as_secs_f64();

        let mut pair_reports = Vec::with_capacity(pairs.len());
        for (p, &(a, b)) in pairs.iter().enumerate() {
            let slice = &results[p * per_pair..(p + 1) * per_pair];
            let mut report = PairReport {
                first: players[a].name.clone(),
                second: players[b].name.clone(),
                wins: 0,
                draws: 0,
                losses: 0,
                capped: 0,
                games: per_pair,
                moves: 0,
            };
            for result in slice {
                report.moves += result.moves as u64;
                if result.capped {
                    report.capped += 1;
                }
                match result.winner {
                    Some(Side::First) => report.wins += 1,
                    Some(Side::Second) => report.losses += 1,
                    None => report.draws += 1,
                }
            }
            pair_reports.push(report);
        }

        // Fold in game-index order, so the ratings repeat whatever the thread count.
        for (i, result) in results.iter().enumerate() {
            let (a, b) = pairs[i / per_pair];
            let score_a = match result.winner {
                Some(Side::First) => 1.0,
                Some(Side::Second) => 0.0,
                None => 0.5,
            };
            ladder.record(&key, &players[a].name, &players[b].name, score_a);
        }

        let mut ratings = Vec::new();
        let mut seen = BTreeSet::new();
        for player in &players {
            if !seen.insert(player.name.clone()) {
                continue;
            }
            ratings.push(RatingReport {
                player: player.name.clone(),
                anchor: ladder.is_anchor(&player.name),
                base: ladder.rating(&player.name, &key),
                games: ladder.games(&player.name, &key),
                objective: ladder.objective(&player.name, &objective),
                general: ladder.general(&player.name),
            });
        }

        Report {
            key,
            objective,
            threads,
            games: total,
            per_pair,
            moves: results.iter().map(|r| r.moves as u64).sum(),
            seconds,
            pairs: pair_reports,
            ratings,
            ladder,
        }
    }
}

/// Every ordered pair of distinct player indices: `(first, second)`.
fn ordered_pairs(n: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for a in 0..n {
        for b in 0..n {
            if a != b {
                out.push((a, b));
            }
        }
    }
    out
}

/// Play game `index` from `start`, choosing with the player whose side is to move.
fn play_one<G: Contest>(
    players: &[Player<G>],
    pairs: &[(usize, usize)],
    per_pair: usize,
    seed: u64,
    max_moves: u32,
    index: usize,
    start: &G,
) -> GameResult {
    let (a, b) = pairs[index / per_pair];
    let mut game = start.clone();
    let mut rng = Rng::new(seed ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut moves = 0u32;
    while game.outcome().is_none() && moves < max_moves {
        let player = if game.to_move() == Side::First {
            &players[a]
        } else {
            &players[b]
        };
        let m = (player.chooser)(&game, &mut rng);
        game.play(&m);
        moves += 1;
    }
    let outcome = game.outcome();
    GameResult {
        winner: match outcome {
            Some(Outcome::Won(side)) => Some(side),
            Some(Outcome::Draw) | None => None,
        },
        capped: outcome.is_none(),
        moves,
    }
}

/// Deal games round-robin to `threads` workers, then put the results back by index.
fn run_parallel<G: Contest>(
    players: &[Player<G>],
    pairs: &[(usize, usize)],
    per_pair: usize,
    seed: u64,
    max_moves: u32,
    threads: usize,
    start: &G,
) -> Vec<GameResult> {
    let total = pairs.len() * per_pair;
    let results: Vec<Option<GameResult>> = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        for worker in 0..threads {
            let tx = tx.clone();
            let start = start.clone();
            scope.spawn(move || {
                let mut index = worker;
                while index < total {
                    let result = play_one(players, pairs, per_pair, seed, max_moves, index, &start);
                    tx.send((index, result))
                        .expect("the report is collected before the workers finish");
                    index += threads;
                }
            });
        }
        drop(tx);
        let mut out = vec![None; total];
        for (index, result) in rx {
            out[index] = Some(result);
        }
        out
    });
    results
        .into_iter()
        .map(|result| result.expect("every game has a result"))
        .collect()
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.seconds.max(1e-9);
        writeln!(
            f,
            "{}: {} games per pair, {} threads",
            self.key, self.per_pair, self.threads
        )?;
        writeln!(
            f,
            "{} games in {:.3}s ({:.1} games/s, {:.1} moves/s)",
            self.games,
            self.seconds,
            self.games as f64 / seconds,
            self.moves as f64 / seconds
        )?;
        writeln!(f)?;
        writeln!(
            f,
            "{:<28} {:>5} {:>5} {:>6} {:>6} {:>10}",
            "pair", "wins", "draws", "losses", "capped", "mean moves"
        )?;
        for pair in &self.pairs {
            let mean = if pair.games == 0 {
                0.0
            } else {
                pair.moves as f64 / pair.games as f64
            };
            writeln!(
                f,
                "{:<28} {:>5} {:>5} {:>6} {:>6} {:>10.1}",
                format!("{} vs {}", pair.first, pair.second),
                pair.wins,
                pair.draws,
                pair.losses,
                pair.capped,
                mean
            )?;
        }
        writeln!(f)?;
        writeln!(
            f,
            "{:<20} {:>6} {:>6} {:>8} {:>8}",
            "player", "base", "games", "type", "general"
        )?;
        for rating in &self.ratings {
            let objective = rating
                .objective
                .map_or_else(|| "-".to_string(), |r| r.to_string());
            let general = rating
                .general
                .map_or_else(|| "-".to_string(), |r| r.to_string());
            let name = if rating.anchor {
                format!("{} (anchor)", rating.player)
            } else {
                rating.player.clone()
            };
            writeln!(
                f,
                "{:<20} {:>6} {:>6} {:>8} {:>8}",
                name, rating.base, rating.games, objective, general
            )?;
        }
        Ok(())
    }
}

impl Report {
    /// The report as JSON, written by hand so `crates/board` needs no serialiser.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!("  \"key\": \"{}\",\n", escape(&self.key)));
        out.push_str(&format!(
            "  \"objective\": \"{}\",\n",
            escape(&self.objective)
        ));
        out.push_str(&format!("  \"threads\": {},\n", self.threads));
        out.push_str(&format!("  \"games\": {},\n", self.games));
        out.push_str(&format!("  \"per_pair\": {},\n", self.per_pair));
        out.push_str(&format!("  \"moves\": {},\n", self.moves));
        out.push_str(&format!("  \"seconds\": {:.3},\n", self.seconds));
        out.push_str("  \"pairs\": [");
        for (i, pair) in self.pairs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let mean = if pair.games == 0 {
                0.0
            } else {
                pair.moves as f64 / pair.games as f64
            };
            out.push_str(&format!(
                "\n    {{\"first\":\"{}\",\"second\":\"{}\",\"wins\":{},\"draws\":{},\"losses\":{},\"capped\":{},\"games\":{},\"moves\":{},\"mean_moves\":{:.2}}}",
                escape(&pair.first),
                escape(&pair.second),
                pair.wins,
                pair.draws,
                pair.losses,
                pair.capped,
                pair.games,
                pair.moves,
                mean
            ));
        }
        out.push_str("\n  ],\n  \"ratings\": [");
        for (i, rating) in self.ratings.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "\n    {{\"player\":\"{}\",\"anchor\":{},\"base\":{},\"games\":{},\"objective\":{},\"general\":{}}}",
                escape(&rating.player),
                rating.anchor,
                rating.base,
                rating.games,
                option_json(rating.objective),
                option_json(rating.general)
            ));
        }
        out.push_str("\n  ]\n}\n");
        out
    }
}

fn option_json(value: Option<i32>) -> String {
    value.map_or_else(|| "null".to_string(), |v| v.to_string())
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::PlaceRules;

    fn four_players() -> Vec<Player<place::PlaceGame>> {
        vec![
            Player::engine("engine4", 4, 5_000),
            Player::random("random"),
        ]
    }

    #[test]
    fn the_same_seed_repeats_whatever_the_thread_count() {
        let start = || place::PlaceGame::new(PlaceRules::four());
        let players = || {
            vec![
                Player::<place::PlaceGame>::first("first"),
                Player::<place::PlaceGame>::random("random"),
            ]
        };
        let one = Arena::new(players())
            .games(20)
            .threads(1)
            .seed(7)
            .key("four/line")
            .run(start());
        let four = Arena::new(players())
            .games(20)
            .threads(4)
            .seed(7)
            .key("four/line")
            .run(start());
        assert_eq!(one.pairs, four.pairs);
        assert_eq!(one.ratings, four.ratings);
        assert_eq!(one.moves, four.moves);
        assert_eq!(one.games, four.games);
    }

    #[test]
    fn perfect_tic_tac_toe_is_always_a_draw() {
        let players = vec![
            Player::<place::PlaceGame>::engine("engine9a", 9, 2_000_000),
            Player::<place::PlaceGame>::engine("engine9b", 9, 2_000_000),
        ];
        let report = Arena::new(players)
            .games(100)
            .seed(1)
            .key("ttt/line")
            .run(place::PlaceGame::new(PlaceRules::tic_tac_toe()));
        assert_eq!(report.games, 200);
        assert_eq!(report.pairs.len(), 2);
        for pair in &report.pairs {
            assert_eq!(pair.draws, 100, "{} vs {}", pair.first, pair.second);
            assert_eq!(pair.capped, 0, "{} vs {}", pair.first, pair.second);
            assert_eq!(pair.wins + pair.draws + pair.losses, 100);
        }
    }

    #[test]
    fn the_engine_beats_random_at_four_in_a_row() {
        let report = Arena::new(four_players())
            .games(50)
            .seed(11)
            .key("four/line")
            .run(place::PlaceGame::new(PlaceRules::four()));
        let engine_wins: usize = report
            .pairs
            .iter()
            .map(|pair| {
                if pair.first == "engine4" {
                    pair.wins
                } else {
                    pair.losses
                }
            })
            .sum();
        assert_eq!(report.games, 100);
        assert!(engine_wins >= 90, "the engine won {engine_wins} of 100");
    }

    #[test]
    fn a_move_cap_turns_every_game_into_a_capped_draw() {
        let players = vec![Player::<Game>::first("a"), Player::<Game>::first("b")];
        let report = Arena::new(players)
            .games(10)
            .seed(3)
            .max_moves(5)
            .key("checkers/capture")
            .run(Game::new(crate::Rules::checkers()));
        assert_eq!(report.pairs.len(), 2);
        for pair in &report.pairs {
            assert_eq!(pair.capped, pair.games);
            assert_eq!(pair.draws, pair.games);
            assert_eq!(pair.moves, (pair.games * 5) as u64);
        }
    }

    #[test]
    fn a_collection_deck_game_runs_through_the_contest_impl() {
        let players = vec![
            Player::<crate::deck::Game>::random("a"),
            Player::<crate::deck::Game>::engine("b", 0, 0),
        ];
        let report = Arena::new(players)
            .games(5)
            .seed(2)
            .key("collection/race")
            .run(crate::deck::Game::new(42));
        assert_eq!(report.games, 10);
        assert!(report.pairs.iter().all(|p| p.capped == 0));
    }

    #[test]
    fn the_json_is_valid_shaped_text() {
        let report = Arena::new(four_players())
            .games(2)
            .seed(5)
            .key("four/line")
            .run(place::PlaceGame::new(PlaceRules::four()));
        let json = report.to_json();
        assert!(json.starts_with('{'));
        assert!(json.contains("\"key\": \"four/line\""));
        assert!(json.contains("\"pairs\": ["));
        assert!(json.trim_end().ends_with('}'));
    }
}
