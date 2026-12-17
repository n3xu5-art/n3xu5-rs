//! The sampling player (`docs/design/MAP-GAMES.md` §1, step 3): a computer for games with hidden
//! cards. From what its seat has seen it deals the unseen cards many ways, plays each legal action's
//! future out quickly with a fast rule, and takes the action that scores best on average.
//!
//! - **Only what the seat saw.** [`Sample::deal`] is the one place a game turns its true state into
//!   one the seat could be in: hidden cards dealt again at random and the game's own future
//!   randomness reseeded. The sampler reads nothing else of the true state.
//! - **Every action sees the same futures.** Playout `i` uses the same deal and the same rollout
//!   seed for every action (common random numbers), so a difference in score is the action's, not
//!   the luck of the deal.
//! - **The rule's choice among equals.** The rollout rule's own action is kept unless another
//!   scores strictly better, so a sampler is never worse than its rule only by breaking ties
//!   badly (a decided game, where every action scores the same, is played as the rule would).
//! - **Score.** A playout scores the seat's [`crate::seat::Placing::pairwise`] results against
//!   every other seat, averaged: 1 for placing above all of them, 0.5 for a tie, 0 below. A playout
//!   that hits the move cap scores 0.5.
//! - **Deterministic.** The choice is a function of the game and the `Rng` passed in.

use crate::Rng;
use crate::play::Play;
use crate::seat::Seat;

/// A game whose hidden information can be dealt again from one seat's point of view.
pub trait Sample: Play {
    /// A whole game `seat` could be in, given only what it has seen: every card it can't see
    /// dealt again at random among the places it could be, and the game's future randomness
    /// reseeded from `rng`. Its own hand and everything face up stay as they are.
    fn deal(&self, seat: Seat, rng: &mut Rng) -> Self;
}

/// The open games: nothing is hidden and nothing is left to chance, so every deal is the game
/// itself. The sampler then plays them as flat Monte Carlo search, which is what the arena
/// measures against the depth-search computers (`docs/design/ARENA.md`, "The sampling player").
impl Sample for crate::Game {
    fn deal(&self, _seat: Seat, _rng: &mut Rng) -> Self {
        self.clone()
    }
}

impl Sample for crate::place::PlaceGame {
    fn deal(&self, _seat: Seat, _rng: &mut Rng) -> Self {
        self.clone()
    }
}

/// How hard the sampler looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Futures played out for each legal action.
    pub playouts: u32,
    /// Actions a playout may take before it stops and scores a tie.
    pub max_moves: u32,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget {
            playouts: 32,
            max_moves: 20_000,
        }
    }
}

/// The action the seat to act should take, by sampling: for each legal action, `budget.playouts`
/// futures dealt from that seat's view, each played to the end with `rollout` for every seat.
/// Returns the legal action with the best mean score, the rollout's own choice among equals (else
/// the first), the only action without sampling when there is one, and `None` when the game is
/// over.
pub fn choose<G, R>(game: &G, budget: Budget, rollout: R, rng: &mut Rng) -> Option<G::Action>
where
    G: Sample,
    G::Action: PartialEq,
    R: Fn(&G, &mut Rng) -> Option<G::Action>,
{
    let seat = game.to_act()?;
    let mut actions = game.legal();
    if actions.len() <= 1 {
        return actions.pop();
    }
    let seeds: Vec<(u64, u64)> = (0..budget.playouts.max(1))
        .map(|_| (rng.next_u64(), rng.next_u64()))
        .collect();
    // The rollout's own choice goes first, so it is kept unless another action does strictly
    // better: when every future is already won or lost, the sampler plays as the rule would.
    let own = rollout(game, &mut Rng::new(seeds.first().map_or(0, |s| s.1)));
    if let Some(at) = own.and_then(|own| actions.iter().position(|a| *a == own)) {
        actions.swap(0, at);
    }
    let mut best: Option<(usize, f64)> = None;
    for (i, action) in actions.iter().enumerate() {
        let mut total = 0.0;
        for &(deal_seed, play_seed) in &seeds {
            let mut future = game.deal(seat, &mut Rng::new(deal_seed));
            if future.apply(action).is_err() {
                // An action the true game allows is legal in every deal; if a deal ever disagrees,
                // that future counts against the action rather than stopping the choice.
                continue;
            }
            total += playout(&mut future, seat, budget.max_moves, &rollout, play_seed);
        }
        let mean = total / seeds.len() as f64;
        if best.is_none_or(|(_, b)| mean > b) {
            best = Some((i, mean));
        }
    }
    let (i, _) = best?;
    Some(actions.swap_remove(i))
}

/// Play `game` to the end with `rollout` for every seat and score it for `seat`.
fn playout<G, R>(game: &mut G, seat: Seat, max_moves: u32, rollout: &R, seed: u64) -> f64
where
    G: Play,
    R: Fn(&G, &mut Rng) -> Option<G::Action>,
{
    let mut rng = Rng::new(seed);
    for _ in 0..max_moves {
        if game.to_act().is_none() {
            break;
        }
        let Some(a) = rollout(game, &mut rng) else {
            break;
        };
        if game.apply(&a).is_err() {
            break;
        }
    }
    score(game, seat)
}

/// The seat's mean pairwise score in a finished game; 0.5 for a game that hasn't finished.
pub fn score<G: Play>(game: &G, seat: Seat) -> f64 {
    let Some(placing) = game.placing() else {
        return 0.5;
    };
    let (mut sum, mut n) = (0.0, 0u32);
    for (a, b, s) in placing.pairwise() {
        if a == seat {
            sum += s;
            n += 1;
        } else if b == seat {
            sum += 1.0 - s;
            n += 1;
        }
    }
    if n == 0 { 0.5 } else { sum / f64::from(n) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seat::Placing;

    /// A tiny open game: seat 0 picks a number 0..=3, seat 1 must pass, and seat 0 wins only with
    /// a 2. The sampler must find the 2 whatever its rollout.
    #[derive(Debug, Clone)]
    struct Pick {
        picked: Option<u8>,
        passed: bool,
    }

    impl Play for Pick {
        type Action = u8;
        type View = Pick;
        fn seats(&self) -> u8 {
            2
        }
        fn to_act(&self) -> Option<Seat> {
            match (self.picked, self.passed) {
                (None, _) => Some(Seat(0)),
                (Some(_), false) => Some(Seat(1)),
                _ => None,
            }
        }
        fn legal(&self) -> Vec<u8> {
            match self.to_act() {
                Some(Seat(0)) => vec![0, 1, 2, 3],
                Some(_) => vec![0],
                None => vec![],
            }
        }
        fn apply(&mut self, a: &u8) -> Result<(), crate::deck::Illegal> {
            match self.to_act() {
                Some(Seat(0)) if *a < 4 => self.picked = Some(*a),
                Some(_) if *a == 0 => self.passed = true,
                _ => return Err(crate::deck::Illegal("no")),
            }
            Ok(())
        }
        fn view(&self, _: Seat) -> Pick {
            self.clone()
        }
        fn placing(&self) -> Option<Placing> {
            if !self.passed {
                return None;
            }
            Some(if self.picked == Some(2) {
                Placing::win(Seat(0), Seat(1))
            } else {
                Placing::win(Seat(1), Seat(0))
            })
        }
        fn engine_action(&self, _: u32, _: u32) -> Option<u8> {
            self.legal().into_iter().next()
        }
    }

    impl Sample for Pick {
        fn deal(&self, _: Seat, _: &mut Rng) -> Pick {
            self.clone()
        }
    }

    fn first(g: &Pick, _: &mut Rng) -> Option<u8> {
        g.legal().into_iter().next()
    }

    #[test]
    fn it_picks_the_action_whose_futures_win() {
        let g = Pick {
            picked: None,
            passed: false,
        };
        let budget = Budget {
            playouts: 4,
            max_moves: 10,
        };
        assert_eq!(choose(&g, budget, first, &mut Rng::new(1)), Some(2));
        // One legal action is taken without sampling; a finished game has none.
        let g = Pick {
            picked: Some(1),
            passed: false,
        };
        assert_eq!(choose(&g, budget, first, &mut Rng::new(1)), Some(0));
        let g = Pick {
            picked: Some(1),
            passed: true,
        };
        assert_eq!(choose(&g, budget, first, &mut Rng::new(1)), None);
    }

    #[test]
    fn a_score_is_the_mean_of_the_seats_pairs() {
        let g = Pick {
            picked: Some(2),
            passed: true,
        };
        assert_eq!(score(&g, Seat(0)), 1.0);
        assert_eq!(score(&g, Seat(1)), 0.0);
        let unfinished = Pick {
            picked: None,
            passed: false,
        };
        assert_eq!(score(&unfinished, Seat(0)), 0.5);
    }
}
