//! The one trait every game implements (`docs/design/MAP-GAMES.md` §1), so the arena, the
//! ratings and the web pages treat checkers, the placing games and Collection Deck alike.

use crate::deck::Illegal;
use crate::seat::{Placing, Seat};

/// One game: its state, who acts, what they may do, and how it ends.
///
/// Phases need no support here: a game's `Action` carries its own `EndPhase`, as
/// [`crate::deck::Action`] does.
pub trait Play: Clone + Send {
    type Action: Clone + Send;
    /// What a seat sees of the game. The open games show everything, so it is `Self`.
    type View;

    /// How many seats play.
    fn seats(&self) -> u8;
    /// The seat to act, or `None` once the game is over.
    fn to_act(&self) -> Option<Seat>;
    /// Every action the seat to act may take.
    fn legal(&self) -> Vec<Self::Action>;
    /// Take an action, or say why not (the game is unchanged when it is refused).
    fn apply(&mut self, a: &Self::Action) -> Result<(), Illegal>;
    /// The game as `seat` may see it.
    fn view(&self, seat: Seat) -> Self::View;
    /// How the game ended, or `None` while it is still going.
    fn placing(&self) -> Option<Placing>;
    /// The game's own computer: its best action searching `depth` plies within `budget`
    /// positions. Games whose computer doesn't search take what fits and ignore the rest.
    fn engine_action(&self, depth: u32, budget: u32) -> Option<Self::Action>;
}

// ---------------------------------------------------------------------------------------------
// The existing games

use crate::place::{PlaceGame, PlaceMove};
use crate::{Game, Move, Outcome, Side};

fn placing_of(outcome: Option<Outcome>) -> Option<Placing> {
    outcome.map(Placing::from_outcome)
}

impl Play for Game {
    type Action = Move;
    type View = Game;

    fn seats(&self) -> u8 {
        2
    }

    fn to_act(&self) -> Option<Seat> {
        match Game::outcome(self) {
            Some(_) => None,
            None => Some(Seat::from(Game::turn(self))),
        }
    }

    fn legal(&self) -> Vec<Move> {
        Game::legal(self)
    }

    fn apply(&mut self, a: &Move) -> Result<(), Illegal> {
        if !Game::legal(self).contains(a) {
            return Err(Illegal("that move isn't legal here"));
        }
        Game::play(self, a);
        Ok(())
    }

    fn view(&self, _seat: Seat) -> Game {
        self.clone()
    }

    fn placing(&self) -> Option<Placing> {
        placing_of(Game::outcome(self))
    }

    fn engine_action(&self, depth: u32, budget: u32) -> Option<Move> {
        Game::best_move(self, depth, budget)
    }
}

impl Play for PlaceGame {
    type Action = PlaceMove;
    type View = PlaceGame;

    fn seats(&self) -> u8 {
        2
    }

    fn to_act(&self) -> Option<Seat> {
        match PlaceGame::outcome(self) {
            Some(_) => None,
            None => Some(Seat::from(PlaceGame::turn(self))),
        }
    }

    fn legal(&self) -> Vec<PlaceMove> {
        PlaceGame::legal(self)
    }

    fn apply(&mut self, a: &PlaceMove) -> Result<(), Illegal> {
        PlaceGame::play(self, *a).map(|_flipped| ())
    }

    fn view(&self, _seat: Seat) -> PlaceGame {
        self.clone()
    }

    fn placing(&self) -> Option<Placing> {
        placing_of(PlaceGame::outcome(self))
    }

    fn engine_action(&self, depth: u32, budget: u32) -> Option<PlaceMove> {
        PlaceGame::best_move(self, depth, budget)
    }
}

/// Collection Deck: the human is seat 0, the computer seat 1. Its view is still the whole game;
/// hidden hands come with the games that need them.
impl Play for crate::deck::Game {
    type Action = crate::deck::Action;
    type View = crate::deck::Game;

    fn seats(&self) -> u8 {
        2
    }

    fn to_act(&self) -> Option<Seat> {
        if crate::deck::Game::outcome(self).is_some() {
            return None;
        }
        Some(Seat::from(if self.turn == crate::deck::HUMAN {
            Side::First
        } else {
            Side::Second
        }))
    }

    fn legal(&self) -> Vec<crate::deck::Action> {
        crate::deck::Game::legal(self)
    }

    fn apply(&mut self, a: &crate::deck::Action) -> Result<(), Illegal> {
        crate::deck::Game::apply(self, *a).map(|_note| ())
    }

    fn view(&self, _seat: Seat) -> crate::deck::Game {
        self.clone()
    }

    fn placing(&self) -> Option<Placing> {
        crate::deck::Game::outcome(self).map(|outcome| {
            Placing::from_outcome(match outcome {
                crate::deck::Outcome::Human => Outcome::Won(Side::First),
                crate::deck::Outcome::Computer => Outcome::Won(Side::Second),
                crate::deck::Outcome::Draw => Outcome::Draw,
            })
        })
    }

    /// Collection Deck's computer doesn't search (ARENA.md §2): depth and budget are ignored.
    fn engine_action(&self, _depth: u32, _budget: u32) -> Option<crate::deck::Action> {
        Some(crate::deck::Game::computer_move(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::{Arena, Player};
    use crate::place::PlaceRules;
    use crate::{Rng, Rules};

    /// Run two random players through `Play` and check every game ends with a placing.
    fn finishes<G: Play>(start: G, key: &str) {
        assert_eq!(start.seats(), 2);
        assert_eq!(start.to_act(), Some(Seat(0)));
        assert!(start.placing().is_none());
        let report = Arena::new(vec![Player::<G>::random("a"), Player::<G>::random("b")])
            .games(3)
            .seed(9)
            .max_moves(5_000)
            .key(key)
            .run(start);
        assert_eq!(report.games, 6);
        assert!(report.pairs.iter().all(|p| p.capped == 0), "{key}");
    }

    #[test]
    fn every_game_runs_through_play() {
        finishes(Game::new(Rules::checkers()), "checkers/capture");
        finishes(PlaceGame::new(PlaceRules::four()), "four/line");
        finishes(PlaceGame::new(PlaceRules::reversi()), "reversi/majority");
        finishes(PlaceGame::new(PlaceRules::tic_tac_toe()), "ttt/line");
        finishes(PlaceGame::new(PlaceRules::four_3d()), "four3d/line");
        finishes(crate::deck::Game::new(42), "collection/race");
    }

    #[test]
    fn an_illegal_action_is_refused() {
        let mut g = PlaceGame::new(PlaceRules::tic_tac_toe());
        assert!(Play::apply(&mut g, &PlaceMove::At(0)).is_ok());
        assert!(Play::apply(&mut g, &PlaceMove::At(0)).is_err());
        assert_eq!(Play::to_act(&g), Some(Seat(1)));
        let mut c = Game::new(Rules::checkers());
        let bogus = Play::legal(&c).into_iter().next();
        assert!(bogus.is_some());
        if let Some(m) = bogus {
            assert!(Play::apply(&mut c, &m).is_ok());
            assert!(Play::apply(&mut c, &m).is_err());
        }
    }

    #[test]
    fn a_die_rolls_one_to_its_sides() {
        let mut rng = Rng::new(1);
        let mut seen = [false; 6];
        for _ in 0..200 {
            let r = rng.die(6);
            assert!((1..=6).contains(&r));
            seen[(r - 1) as usize] = true;
        }
        assert!(seen.iter().all(|&s| s));
        assert_eq!(rng.die(1), 1);
        assert_eq!(rng.die(0), 0);
    }
}
