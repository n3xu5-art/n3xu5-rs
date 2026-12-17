//! The arena (`docs/design/ARENA.md`): play any [`Play`] game between any players, many times
//! at once, and turn the results into a report and Elo ratings.
//!
//! Everything here is pure and deterministic: a run is a function of the seed, the start position
//! and the players, whatever the thread count. Randomness is [`crate::Rng`].

use std::collections::BTreeSet;
use std::fmt;
use std::time::Instant;

use crate::elo::Ladder;
use crate::play::Play;
use crate::seat::Seat;
#[cfg(test)]
use crate::{Game, place};
use crate::{Rng, Side};

/// One player: a name and a way to pick an action. A human, a remote bot or a Matrix room is a
/// later closure of the same type.
pub struct Player<G: Play> {
    pub name: String,
    chooser: Chooser<G>,
}

/// Picks an action, or `None` when there is nothing to pick (the arena then stops that game).
type Chooser<G> = Box<dyn Fn(&G, &mut Rng) -> Option<<G as Play>::Action> + Send + Sync>;

impl<G: Play> Player<G> {
    /// A player whose choice is `chooser`.
    pub fn chooser<F>(name: &str, chooser: F) -> Player<G>
    where
        F: Fn(&G, &mut Rng) -> G::Action + Send + Sync + 'static,
    {
        Player::optional(name, move |game, rng| Some(chooser(game, rng)))
    }

    fn optional<F>(name: &str, chooser: F) -> Player<G>
    where
        F: Fn(&G, &mut Rng) -> Option<G::Action> + Send + Sync + 'static,
    {
        Player {
            name: name.to_string(),
            chooser: Box::new(chooser),
        }
    }

    /// The first legal action.
    pub fn first(name: &str) -> Player<G> {
        Player::optional(name, |game: &G, _| game.legal().into_iter().next())
    }

    /// The game's own computer at `depth` plies within `budget` positions (ARENA.md §2). Falls back
    /// to the first legal action if the search finds none, so a game that isn't over always moves.
    pub fn engine(name: &str, depth: u32, budget: u32) -> Player<G> {
        Player::optional(name, move |game: &G, _| {
            game.engine_action(depth, budget)
                .or_else(|| game.legal().into_iter().next())
        })
    }

    /// The sampling player ([`crate::sample::choose`]) at `budget`, playing every future out with
    /// random legal actions. Only for games that can be dealt from a seat's view.
    pub fn sampler(name: &str, budget: crate::sample::Budget) -> Player<G>
    where
        G: crate::sample::Sample + Sync,
        G::Action: PartialEq,
    {
        Player::optional(name, move |game: &G, rng| {
            crate::sample::choose(game, budget, random_action, rng)
        })
    }

    /// A seeded random legal action.
    pub fn random(name: &str) -> Player<G> {
        Player::optional(name, |game: &G, rng| random_action(game, rng))
    }
}

/// A seeded random legal action of `game`, or `None` when it is over.
fn random_action<G: Play>(game: &G, rng: &mut Rng) -> Option<G::Action> {
    let mut actions = game.legal();
    if actions.is_empty() {
        return None;
    }
    let pick = rng.below(actions.len() as u64) as usize;
    Some(actions.swap_remove(pick))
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
pub struct Arena<G: Play> {
    players: Vec<Player<G>>,
    games: usize,
    threads: usize,
    seed: u64,
    max_moves: u32,
    key: String,
    objective: String,
    ladder: Ladder,
}

impl<G: Play> Arena<G> {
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

/// A game that never ran: counted as a capped draw.
const NOT_PLAYED: GameResult = GameResult {
    winner: None,
    capped: true,
    moves: 0,
};

/// Play game `index` from `start`, choosing with the player whose seat is to act: seat 0 is the
/// pair's first player and every other seat is its second (the arena runs two-seat games).
fn play_one<G: Play>(
    players: &[Player<G>],
    pairs: &[(usize, usize)],
    per_pair: usize,
    seed: u64,
    max_moves: u32,
    index: usize,
    start: &G,
) -> GameResult {
    let Some(&(a, b)) = pairs.get(index / per_pair.max(1)) else {
        return NOT_PLAYED;
    };
    let (Some(first), Some(second)) = (players.get(a), players.get(b)) else {
        return NOT_PLAYED;
    };
    let mut game = start.clone();
    let mut rng = Rng::new(seed ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut moves = 0u32;
    while moves < max_moves {
        let Some(seat) = game.to_act() else {
            break;
        };
        let player = if seat == Seat(0) { first } else { second };
        let Some(action) = (player.chooser)(&game, &mut rng) else {
            break;
        };
        if game.apply(&action).is_err() {
            break;
        }
        moves += 1;
    }
    let placing = game.placing();
    GameResult {
        winner: placing.as_ref().and_then(winner_of),
        capped: placing.is_none(),
        moves,
    }
}

/// The side that placed above the other in a two-seat placing; `None` for a tie.
fn winner_of(placing: &crate::seat::Placing) -> Option<Side> {
    placing.pairwise().into_iter().find_map(|(a, b, score)| {
        if score != 1.0 {
            return None;
        }
        match (a, b) {
            (Seat(0), Seat(1)) => Some(Side::First),
            (Seat(1), Seat(0)) => Some(Side::Second),
            _ => None,
        }
    })
}

/// Deal games round-robin to `threads` workers, then put the results back by index.
fn run_parallel<G: Play>(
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
                    if tx.send((index, result)).is_err() {
                        return;
                    }
                    index += threads;
                }
            });
        }
        drop(tx);
        let mut out = vec![None; total];
        for (index, result) in rx {
            if let Some(slot) = out.get_mut(index) {
                *slot = Some(result);
            }
        }
        out
    });
    results
        .into_iter()
        .map(|result| result.unwrap_or(NOT_PLAYED))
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

    /// The sampler's wins, draws and losses against `rival`, over both seat orders.
    fn tally(report: &Report, me: &str) -> (usize, usize, usize) {
        report.pairs.iter().fold((0, 0, 0), |(w, d, l), p| {
            if p.first == me {
                (w + p.wins, d + p.draws, l + p.losses)
            } else {
                (w + p.losses, d + p.draws, l + p.wins)
            }
        })
    }

    /// Flat sampling with random futures assumes the rival plays at random, so it can still walk
    /// into a fork now and then; it wins nearly every game all the same.
    #[test]
    fn the_sampler_beats_random_at_tic_tac_toe() {
        let budget = crate::sample::Budget {
            playouts: 48,
            max_moves: 20,
        };
        let players = vec![
            Player::<place::PlaceGame>::sampler("sampler", budget),
            Player::<place::PlaceGame>::random("random"),
        ];
        let report = Arena::new(players)
            .games(20)
            .seed(4)
            .key("ttt/line")
            .run(place::PlaceGame::new(PlaceRules::tic_tac_toe()));
        let (w, d, l) = tally(&report, "sampler");
        assert_eq!(w + d + l, 40);
        assert!(w >= 35 && l <= 2, "won {w}, drew {d}, lost {l}");
    }

    /// MAP-GAMES step 3's proof: the sampler, which only plays futures out at random, against the
    /// depth-search computers on the open games (ARENA.md, "The sampling player"). Prints a table:
    /// `cargo test --release -p n3xu5-board sampler_against_search -- --ignored --nocapture`.
    /// `SAMPLER_GAMES` (default 20) games per seat order; `SAMPLER_PLAYOUTS` (default 64).
    #[test]
    #[ignore = "prints the comparison"]
    fn sampler_against_search_numbers() {
        let env = |k: &str, d: u64| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let games = env("SAMPLER_GAMES", 20) as usize;
        let budget = crate::sample::Budget {
            playouts: env("SAMPLER_PLAYOUTS", 64) as u32,
            max_moves: 400,
        };
        fn row<G>(
            label: &str,
            start: G,
            rival: Player<G>,
            games: usize,
            budget: crate::sample::Budget,
        ) where
            G: crate::sample::Sample + Sync + 'static,
            G::Action: PartialEq,
        {
            let rival_name = rival.name.clone();
            let t = std::time::Instant::now();
            let report = Arena::new(vec![Player::sampler("sampler", budget), rival])
                .games(games)
                .seed(17)
                .max_moves(400)
                .key(label)
                .run(start);
            let (w, d, l) = tally(&report, "sampler");
            println!(
                "| {label} | {rival_name} | {w} | {d} | {l} | {:.0} s |",
                t.elapsed().as_secs_f64()
            );
        }
        println!("| Game | Rival | W | D | L | Time |\n|---|---|---|---|---|---|");
        let ttt = || place::PlaceGame::new(PlaceRules::tic_tac_toe());
        row("ttt/line", ttt(), Player::random("random"), games, budget);
        row(
            "ttt/line",
            ttt(),
            Player::engine("depth 2", 2, 2_000_000),
            games,
            budget,
        );
        row(
            "ttt/line",
            ttt(),
            Player::engine("depth 9", 9, 2_000_000),
            games,
            budget,
        );
        let four = || place::PlaceGame::new(PlaceRules::four());
        row("four/line", four(), Player::random("random"), games, budget);
        row(
            "four/line",
            four(),
            Player::engine("depth 2", 2, 50_000),
            games,
            budget,
        );
        row(
            "four/line",
            four(),
            Player::engine("depth 4", 4, 50_000),
            games,
            budget,
        );
        row(
            "four/line",
            four(),
            Player::engine("depth 6", 6, 200_000),
            games,
            budget,
        );
        let ck = || Game::new(crate::Rules::checkers());
        row(
            "checkers/capture",
            ck(),
            Player::random("random"),
            games,
            budget,
        );
        row(
            "checkers/capture",
            ck(),
            Player::engine("depth 2", 2, 50_000),
            games,
            budget,
        );
        row(
            "checkers/capture",
            ck(),
            Player::engine("depth 4", 4, 50_000),
            games,
            budget,
        );
    }
}
