//! Elo ratings (`docs/design/GAME-RATINGS.md` §3–§5): the base formula, the K schedule, and the
//! ladder that carries a player's base ratings and works out the objective-type and general
//! numbers.
//!
//! Only the base ratings move with games. The objective-type and general numbers are weighted
//! averages of a player's base ratings, so anyone can recompute them by hand from the base
//! ratings.

use std::collections::BTreeMap;

use crate::seat::Placing;

/// Where every rating starts.
pub const START: i32 = 1200;
/// A rating never falls below this.
pub const FLOOR: i32 = 100;
/// The most weight one base rating carries in an average.
const WEIGHT_CAP: u32 = 30;
/// A base rating joins an average once it has this many games.
const SHOWN_AFTER: u32 = 2;
/// Fewer games than this and K is 40; otherwise 20.
const PROVISIONAL_GAMES: u32 = 30;

/// A's expected score against B, from 0 to 1.
pub fn expected(ra: i32, rb: i32) -> f64 {
    1.0 / (1.0 + 10f64.powf((rb - ra) as f64 / 400.0))
}

/// A rating after one game: `score` is 1, 0.5 or 0, `expected` comes from [`expected`]. Rounded
/// to the nearest whole number, never below [`FLOOR`].
pub fn update(r: i32, k: f64, score: f64, expected: f64) -> i32 {
    ((r as f64 + k * (score - expected)).round() as i32).max(FLOOR)
}

/// Fold a finished game with any number of seats into `ratings` (indexed by seat), §3: each seat
/// is scored as a pairwise result against every other seat in the placing, and its change is the
/// average of those changes, all worked out from the ratings before the game. With two seats this
/// is exactly [`update`] for both. A seat with no entry in `ratings` is skipped, and a rating
/// never goes below [`FLOOR`].
pub fn update_placing(ratings: &mut [i32], placing: &Placing, k: f64) {
    let before: Vec<i32> = ratings.to_vec();
    let mut change = vec![0.0f64; before.len()];
    let mut pairs = vec![0u32; before.len()];
    for (a, b, score) in placing.pairwise() {
        let (ia, ib) = (usize::from(a.0), usize::from(b.0));
        let (Some(&ra), Some(&rb)) = (before.get(ia), before.get(ib)) else {
            continue;
        };
        let ea = expected(ra, rb);
        let eb = 1.0 - ea;
        let da = f64::from(update(ra, k, score, ea) - ra);
        let db = f64::from(update(rb, k, 1.0 - score, eb) - rb);
        for (i, d) in [(ia, da), (ib, db)] {
            if let (Some(c), Some(n)) = (change.get_mut(i), pairs.get_mut(i)) {
                *c += d;
                *n += 1;
            }
        }
    }
    for (i, rating) in ratings.iter_mut().enumerate() {
        let n = pairs.get(i).copied().unwrap_or(0);
        if n > 0 {
            let total = change.get(i).copied().unwrap_or(0.0);
            *rating = (*rating + (total / f64::from(n)).round() as i32).max(FLOOR);
        }
    }
}

/// K for a player with `games_played` rated games of this game: 40 while provisional, then 20.
pub fn k_for(games_played: u32) -> f64 {
    if games_played < PROVISIONAL_GAMES {
        40.0
    } else {
        20.0
    }
}

/// One base rating: the rating and how many rated games made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Base {
    rating: i32,
    games: u32,
}

/// Every player's base ratings, and the players whose ratings never move (the computer levels).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ladder {
    /// Player name → base-rating key (`"four/line"`) → that base rating.
    players: BTreeMap<String, BTreeMap<String, Base>>,
    /// Player name → the fixed rating an anchor keeps for every key.
    anchors: BTreeMap<String, i32>,
}

impl Ladder {
    pub fn new() -> Ladder {
        Ladder::default()
    }

    /// Pin `name` at `rating` for every base rating. Their games still count; their rating never
    /// moves (§5: the weakest computer level is anchored at 800).
    pub fn anchor(&mut self, name: &str, rating: i32) {
        self.anchors.insert(name.to_string(), rating);
        self.players.entry(name.to_string()).or_default();
    }

    pub fn is_anchor(&self, name: &str) -> bool {
        self.anchors.contains_key(name)
    }

    /// `name`'s base rating for `key`, [`START`] until a game is played there.
    pub fn rating(&self, name: &str, key: &str) -> i32 {
        self.base(name, key).rating
    }

    /// Rated games `name` has played at `key`.
    pub fn games(&self, name: &str, key: &str) -> u32 {
        self.base(name, key).games
    }

    fn base(&self, name: &str, key: &str) -> Base {
        let stored = self.players.get(name).and_then(|bases| bases.get(key));
        match (self.anchors.get(name), stored) {
            (Some(&rating), Some(base)) => Base {
                rating,
                games: base.games,
            },
            (Some(&rating), None) => Base { rating, games: 0 },
            (None, Some(base)) => *base,
            (None, None) => Base {
                rating: START,
                games: 0,
            },
        }
    }

    /// Fold one game into `key`: `score_a` is 1 for a win by `a`, 0.5 for a draw, 0 for a loss.
    /// Both sides update from the same game, except an anchor, which never moves.
    pub fn record(&mut self, key: &str, a: &str, b: &str, score_a: f64) {
        let base_a = self.base(a, key);
        let base_b = self.base(b, key);
        let ea = expected(base_a.rating, base_b.rating);
        let a_new = if self.is_anchor(a) {
            base_a.rating
        } else {
            update(base_a.rating, k_for(base_a.games), score_a, ea)
        };
        let b_new = if self.is_anchor(b) {
            base_b.rating
        } else {
            update(base_b.rating, k_for(base_b.games), 1.0 - score_a, 1.0 - ea)
        };
        self.bump(a, key, a_new);
        self.bump(b, key, b_new);
    }

    fn bump(&mut self, name: &str, key: &str, rating: i32) {
        let base = self
            .players
            .entry(name.to_string())
            .or_default()
            .entry(key.to_string())
            .or_insert(Base { rating, games: 0 });
        base.rating = rating;
        base.games += 1;
    }

    /// The objective type in a base-rating key: `"four/line"` → `"line"`.
    fn objective_of(key: &str) -> &str {
        key.rsplit_once('/').map_or(key, |(_, kind)| kind)
    }

    /// §4's weighted average: base ratings with at least [`SHOWN_AFTER`] games, each weighted by
    /// its games capped at [`WEIGHT_CAP`]. `None` until there is one such base rating; with one it
    /// equals that rating, which is §4's "it equals the one base rating and says so".
    fn weighted(bases: &BTreeMap<String, Base>, keep: impl Fn(&str) -> bool) -> Option<i32> {
        let mut sum = 0i64;
        let mut weight = 0u64;
        let mut count = 0usize;
        for (key, base) in bases {
            if base.games < SHOWN_AFTER || !keep(key) {
                continue;
            }
            let w = base.games.min(WEIGHT_CAP) as u64;
            sum += base.rating as i64 * w as i64;
            weight += w;
            count += 1;
        }
        if count == 0 || weight == 0 {
            None
        } else {
            Some((sum as f64 / weight as f64).round() as i32)
        }
    }

    /// The player's rating for one objective type, across games (§4).
    pub fn objective(&self, name: &str, objective_type: &str) -> Option<i32> {
        let bases = self.players.get(name)?;
        Self::weighted(bases, |key| Self::objective_of(key) == objective_type)
    }

    /// The player's rating across every game (§4).
    pub fn general(&self, name: &str) -> Option<i32> {
        let bases = self.players.get(name)?;
        Self::weighted(bases, |_| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ladder_with(rows: &[(&str, &str, i32, u32)]) -> Ladder {
        let mut ladder = Ladder::new();
        for &(name, key, rating, games) in rows {
            ladder
                .players
                .entry(name.to_string())
                .or_default()
                .insert(key.to_string(), Base { rating, games });
        }
        ladder
    }

    #[test]
    fn the_expected_score_splits_evenly_between_equals() {
        assert_eq!(expected(1200, 1200), 0.5);
        assert!(expected(1400, 1200) > 0.5);
        assert!((expected(1200, 1400) - (1.0 - expected(1400, 1200))).abs() < 1e-12);
    }

    #[test]
    fn a_win_moves_two_1200s_to_1220_and_1180() {
        let mut ladder = Ladder::new();
        ladder.record("ttt/line", "a", "b", 1.0);
        assert_eq!(ladder.rating("a", "ttt/line"), 1220);
        assert_eq!(ladder.rating("b", "ttt/line"), 1180);
        assert_eq!(ladder.games("a", "ttt/line"), 1);
        assert_eq!(ladder.games("b", "ttt/line"), 1);
    }

    #[test]
    fn the_floor_holds() {
        assert_eq!(update(100, 40.0, 0.0, 0.99), 100);
        assert_eq!(update(105, 40.0, 0.0, 0.9), 100);
        assert!(update(1200, 40.0, 0.0, 0.5) > FLOOR);
    }

    #[test]
    fn an_anchor_never_moves() {
        let mut ladder = Ladder::new();
        ladder.anchor("cpu", 800);
        ladder.record("ttt/line", "a", "cpu", 1.0);
        assert_eq!(ladder.rating("cpu", "ttt/line"), 800);
        assert!(ladder.is_anchor("cpu"));
        ladder.record("ttt/line", "cpu", "a", 0.0);
        assert_eq!(ladder.rating("cpu", "ttt/line"), 800);
    }

    #[test]
    fn the_thirtieth_game_switches_k() {
        assert_eq!(k_for(0), 40.0);
        assert_eq!(k_for(29), 40.0);
        assert_eq!(k_for(30), 20.0);
        assert_eq!(k_for(1000), 20.0);
    }

    #[test]
    fn objective_and_general_weight_with_the_thirty_game_cap() {
        let ladder = ladder_with(&[
            ("p", "four/line", 1400, 100),
            ("p", "ttt/line", 1300, 10),
            ("p", "checkers/capture", 1200, 5),
            ("p", "reversi/majority", 1100, 1),
        ]);
        // line: (1400*30 + 1300*10) / 40 = 1375.
        assert_eq!(ladder.objective("p", "line"), Some(1375));
        // general: (1400*30 + 1300*10 + 1200*5) / 45 = 1355.56, rounded.
        assert_eq!(ladder.general("p"), Some(1356));
        // One established base rating equals that rating.
        assert_eq!(ladder.objective("p", "capture"), Some(1200));
        // A single game isn't shown yet.
        assert_eq!(ladder.objective("p", "majority"), None);
        // An unknown player has nothing to average.
        assert_eq!(ladder.general("nobody"), None);
    }

    #[test]
    fn one_established_base_rating_is_its_own_average() {
        let ladder = ladder_with(&[("p", "four/line", 1400, 100)]);
        assert_eq!(ladder.objective("p", "line"), Some(1400));
        assert_eq!(ladder.general("p"), Some(1400));
        // A single game is not enough, even for one base rating.
        let provisional = ladder_with(&[("p", "four/line", 1400, 1)]);
        assert_eq!(provisional.objective("p", "line"), None);
        assert_eq!(provisional.general("p"), None);
    }

    #[test]
    fn a_placing_of_two_seats_is_the_plain_update() {
        use crate::seat::{Placing, Seat};
        let mut ratings = [1300, 1100];
        update_placing(&mut ratings, &Placing::win(Seat(1), Seat(0)), 40.0);
        let ea = expected(1300, 1100);
        assert_eq!(ratings[0], update(1300, 40.0, 0.0, ea));
        assert_eq!(ratings[1], update(1100, 40.0, 1.0, 1.0 - ea));

        let mut tied = [1200, 1200];
        update_placing(&mut tied, &Placing::draw(Seat(0), Seat(1)), 40.0);
        assert_eq!(tied, [1200, 1200]);
    }

    #[test]
    fn a_placing_with_a_missing_rating_is_skipped_not_panicked_on() {
        use crate::seat::{Placing, Seat};
        let mut ratings = [1200];
        update_placing(&mut ratings, &Placing::win(Seat(0), Seat(5)), 40.0);
        assert_eq!(ratings, [1200]);
        let mut low = [FLOOR, 1200];
        update_placing(&mut low, &Placing::win(Seat(1), Seat(0)), 40.0);
        assert!(low[0] >= FLOOR);
    }
}
