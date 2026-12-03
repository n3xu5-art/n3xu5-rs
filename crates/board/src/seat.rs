//! Seats and placings (`docs/design/MAP-GAMES.md` §1): who plays, and how a game ends for them.
//!
//! A two-player game keeps [`Side`] as the names for seats 0 and 1. A result is a [`Placing`]:
//! an order of seats, ties allowed, scored as pairwise results (`docs/design/GAME-RATINGS.md` §3).

use crate::{Outcome, Side};

/// The most seats any game has.
pub const MAX_SEATS: u8 = 6;

/// One player's place at the table, counted from 0 in turn order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seat(pub u8);

impl From<Side> for Seat {
    fn from(side: Side) -> Seat {
        match side {
            Side::First => Seat(0),
            Side::Second => Seat(1),
        }
    }
}

impl Seat {
    /// The side this seat is in a two-player game: `None` for seat 2 and above.
    pub fn side(self) -> Option<Side> {
        match self.0 {
            0 => Some(Side::First),
            1 => Some(Side::Second),
            _ => None,
        }
    }
}

/// How a finished game ranks the seats: groups best first, and a group of more than one is a tie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placing(Vec<Vec<Seat>>);

impl Placing {
    /// `winner` first, `loser` second.
    pub fn win(winner: Seat, loser: Seat) -> Placing {
        Placing(vec![vec![winner], vec![loser]])
    }

    /// `a` and `b` tied.
    pub fn draw(a: Seat, b: Seat) -> Placing {
        Placing(vec![vec![a, b]])
    }

    /// A two-seat result: seat 0 is [`Side::First`], seat 1 is [`Side::Second`].
    pub fn from_outcome(outcome: Outcome) -> Placing {
        let (first, second) = (Seat::from(Side::First), Seat::from(Side::Second));
        match outcome {
            Outcome::Won(Side::First) => Placing::win(first, second),
            Outcome::Won(Side::Second) => Placing::win(second, first),
            Outcome::Draw => Placing::draw(first, second),
        }
    }

    /// Every pair of seats once, with the first seat's score against the second: 1 if its group
    /// places above, 0.5 if they are tied, 0 if below. Pairs come in placing order, so the first
    /// seat of a decided pair is always the one that placed higher (score 1).
    pub fn pairwise(&self) -> Vec<(Seat, Seat, f64)> {
        let mut out = Vec::new();
        for (i, group) in self.0.iter().enumerate() {
            for (k, &a) in group.iter().enumerate() {
                for &b in group.iter().skip(k + 1) {
                    out.push((a, b, 0.5));
                }
                for lower in self.0.iter().skip(i + 1) {
                    for &b in lower {
                        out.push((a, b, 1.0));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seat_and_side_round_trip() {
        for side in [Side::First, Side::Second] {
            assert_eq!(Seat::from(side).side(), Some(side));
        }
        assert_eq!(Seat::from(Side::First), Seat(0));
        assert_eq!(Seat::from(Side::Second), Seat(1));
        assert_eq!(Seat(2).side(), None);
        assert_eq!(Seat(255).side(), None);
    }

    #[test]
    fn a_two_seat_placing_has_one_pair() {
        assert_eq!(
            Placing::win(Seat(0), Seat(1)).pairwise(),
            vec![(Seat(0), Seat(1), 1.0)]
        );
        assert_eq!(
            Placing::win(Seat(1), Seat(0)).pairwise(),
            vec![(Seat(1), Seat(0), 1.0)]
        );
        assert_eq!(
            Placing::draw(Seat(0), Seat(1)).pairwise(),
            vec![(Seat(0), Seat(1), 0.5)]
        );
        assert_eq!(
            Placing::from_outcome(Outcome::Won(Side::Second)),
            Placing::win(Seat(1), Seat(0))
        );
        assert_eq!(
            Placing::from_outcome(Outcome::Draw),
            Placing::draw(Seat(0), Seat(1))
        );
    }

    #[test]
    fn a_three_seat_tie_scores_each_pair_once() {
        // Seat 2 first, seats 0 and 1 tied for second.
        let placing = Placing(vec![vec![Seat(2)], vec![Seat(0), Seat(1)]]);
        assert_eq!(
            placing.pairwise(),
            vec![
                (Seat(2), Seat(0), 1.0),
                (Seat(2), Seat(1), 1.0),
                (Seat(0), Seat(1), 0.5),
            ]
        );
    }
}
