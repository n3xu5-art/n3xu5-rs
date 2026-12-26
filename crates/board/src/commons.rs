//! Commons (`docs/design/DECKBUILDER.md`): a deck-builder about building a co-op. Two to four seats
//! start from the same ten cards, hire people from a shared market and turn labour into goodwill.
//!
//! Card effects are data: each card is an entry of [`TABLE`] with a list of [`Step`]s, and one
//! interpreter ([`Commons`]'s `run`) carries them out for the rules and for the computer alike.
//!
//! The game is a pure function of its seed and the actions taken: setup, every shuffle and every
//! draw come from one [`Rng`], so a link holding the seed, the seat count and the person's actions
//! replays the whole game ([`replay`]), and an illegal action in a link is refused, never played.
//!
//! Rule readings where DECKBUILDER.md leaves room (each keeps the game deterministic from the seed):
//! - The three goodwill cards (Garden, Cooperative, Charter) each have 8 copies with 2 seats and 12
//!   with 3 or 4; the Neighbour and Volunteer are never in the market. Eleven piles in all.
//! - Setup: each seat in turn order shuffles its ten cards and draws five. Cards are drawn from the
//!   end of the draw pile, and a hand is kept sorted by card so its indices are the same everywhere.
//! - Both phases end only with an explicit `EndPhase`, even when nothing can be played.
//! - Labour cards are played in the hire phase only; action cards in the act phase only.
//! - `Trash` takes up to the step's number of cards and may take none; `Gain` is not optional while
//!   a pile of that cost or less has cards left, and the card goes to the discard. Trashed cards
//!   leave the game (and the seat's goodwill).
//! - Hiring and gaining go to the discard. Mutual aid's draws for the other seats go to their
//!   hands, which are already drawn, so they hold six cards next turn.
//! - The turn's clean-up discards hand and played cards first, then draws five (so the played cards
//!   can be shuffled into the new draw pile). When the game ends the clean-up discards but draws
//!   nothing.
//! - The end is checked when a seat's turn finishes, and the game stops there, so the seats after
//!   it in turn order have taken one turn fewer: that is the "fewer turns taken" tie-break.
//! - The computer (§6): at 6 or more labour it hires the most expensive goodwill card it can pay
//!   for, and only if every goodwill pile is empty the Commons fund; "one engine card" is one
//!   Organiser or Assembly in the whole deck (the Assembly at 5 labour or more, else the Organiser
//!   at 3 or more); otherwise a Tool library at 3 or more. It plays all labour cards first, plays
//!   the action card that gives the most actions first, trashes nothing and, if it ever gains a
//!   card, takes the dearest goodwill card (else the dearest card) it may.
//! - The sampling player ([`Commons::sampler_action`], DECKBUILDER.md §10 round 4) plays labour
//!   first and ranks every other choice by [`crate::sample::choose`], dealing from its own view
//!   (see the [`Sample`] impl for what a seat is taken to know) with §6's rule in the playouts.
//! - Page links hold only the person's actions (seat 0); the computers' turns are played by the
//!   replay, as in Conquest.

use crate::Rng;
use crate::deck::Illegal;
use crate::play::Play;
use crate::sample::{self, Budget, Sample};
use crate::seat::{Placing, Seat};

/// The fewest seats a game has.
pub const MIN_SEATS: u8 = 2;
/// The most seats a game has.
pub const MAX_SEATS: u8 = 4;
/// Cards in a hand after clean-up.
pub const HAND: u32 = 5;
/// The longest link text [`decode`] reads, in bytes.
pub const MAX_LINK: usize = 100_000;
/// A safety stop for the computers' actions between two of the person's: far above any real turn.
const MAX_COMPUTER_STEPS: u32 = 1_000_000;
/// Empty piles that end the game (§5).
const PILES_TO_END: usize = 3;

// ---------------------------------------------------------------------------------------------
// Cards (§2)

/// The thirteen cards, in the order of the table in §2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Card {
    Volunteer,
    Neighbour,
    Organiser,
    ToolLibrary,
    Potluck,
    Mentor,
    Workshop,
    MutualAid,
    Assembly,
    CommonsFund,
    Garden,
    Cooperative,
    Charter,
}

/// Every card, in order.
pub const ALL: [Card; 13] = [
    Card::Volunteer,
    Card::Neighbour,
    Card::Organiser,
    Card::ToolLibrary,
    Card::Potluck,
    Card::Mentor,
    Card::Workshop,
    Card::MutualAid,
    Card::Assembly,
    Card::CommonsFund,
    Card::Garden,
    Card::Cooperative,
    Card::Charter,
];

/// What a card is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Played in the hire phase for labour.
    Labour,
    /// Played in the act phase, for an action.
    Action,
    /// Never played: counts at the end.
    Goodwill,
}

/// One step of an effect, the whole vocabulary of §3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Draw this many cards.
    Cards(u8),
    /// This many more actions.
    Actions(u8),
    /// This much more labour.
    Labour(u8),
    /// Goodwill, counted at the end from the card wherever it is in the deck.
    Goodwill(u8),
    /// Trash up to this many cards from the hand, chosen.
    Trash(u8),
    /// Take a card costing at most this from the market, chosen, to the discard.
    Gain(u8),
    /// Every other seat draws this many cards.
    OthersDraw(u8),
}

/// A card's entry in the table.
#[derive(Debug, Clone, Copy)]
pub struct Def {
    pub card: Card,
    pub name: &'static str,
    pub cost: u8,
    pub kind: Kind,
    pub steps: &'static [Step],
    /// The effect in words, as the table of §2 has it.
    pub text: &'static str,
}

const fn def(
    card: Card,
    name: &'static str,
    cost: u8,
    kind: Kind,
    steps: &'static [Step],
    text: &'static str,
) -> Def {
    Def {
        card,
        name,
        cost,
        kind,
        steps,
        text,
    }
}

static VOLUNTEER: Def = def(
    Card::Volunteer,
    "Volunteer",
    0,
    Kind::Labour,
    &[Step::Labour(1)],
    "+1 labour",
);
static NEIGHBOUR: Def = def(
    Card::Neighbour,
    "Neighbour",
    0,
    Kind::Goodwill,
    &[Step::Goodwill(1)],
    "+1 goodwill at the end",
);
static ORGANISER: Def = def(
    Card::Organiser,
    "Organiser",
    3,
    Kind::Action,
    &[Step::Cards(2)],
    "+2 cards",
);
static TOOL_LIBRARY: Def = def(
    Card::ToolLibrary,
    "Tool library",
    4,
    Kind::Labour,
    &[Step::Labour(2)],
    "+2 labour",
);
static POTLUCK: Def = def(
    Card::Potluck,
    "Potluck",
    2,
    Kind::Action,
    &[Step::Actions(1), Step::Labour(1)],
    "+1 action, +1 labour",
);
static MENTOR: Def = def(
    Card::Mentor,
    "Mentor",
    4,
    Kind::Action,
    &[Step::Cards(1), Step::Actions(1), Step::Trash(1)],
    "+1 card, +1 action, trash a card from your hand (optional)",
);
static WORKSHOP: Def = def(
    Card::Workshop,
    "Workshop",
    4,
    Kind::Action,
    &[Step::Gain(4)],
    "hire a card costing up to 4 for free",
);
static MUTUAL_AID: Def = def(
    Card::MutualAid,
    "Mutual aid",
    5,
    Kind::Action,
    &[Step::Cards(2), Step::OthersDraw(1)],
    "+2 cards; every other seat draws 1",
);
static ASSEMBLY: Def = def(
    Card::Assembly,
    "Assembly",
    5,
    Kind::Action,
    &[Step::Cards(1), Step::Actions(2), Step::Labour(1)],
    "+1 card, +2 actions, +1 labour",
);
static COMMONS_FUND: Def = def(
    Card::CommonsFund,
    "Commons fund",
    5,
    Kind::Labour,
    &[Step::Labour(3)],
    "+3 labour",
);
static GARDEN: Def = def(
    Card::Garden,
    "Garden",
    4,
    Kind::Goodwill,
    &[Step::Goodwill(2)],
    "+2 goodwill at the end",
);
static COOPERATIVE: Def = def(
    Card::Cooperative,
    "Cooperative",
    6,
    Kind::Goodwill,
    &[Step::Goodwill(4)],
    "+4 goodwill at the end",
);
static CHARTER: Def = def(
    Card::Charter,
    "Charter",
    8,
    Kind::Goodwill,
    &[Step::Goodwill(7)],
    "+7 goodwill at the end",
);

/// The table of §2: every card as data, in card order.
pub static TABLE: [&Def; 13] = [
    &VOLUNTEER,
    &NEIGHBOUR,
    &ORGANISER,
    &TOOL_LIBRARY,
    &POTLUCK,
    &MENTOR,
    &WORKSHOP,
    &MUTUAL_AID,
    &ASSEMBLY,
    &COMMONS_FUND,
    &GARDEN,
    &COOPERATIVE,
    &CHARTER,
];

impl Card {
    /// This card's entry in the table.
    pub fn def(self) -> &'static Def {
        match self {
            Card::Volunteer => &VOLUNTEER,
            Card::Neighbour => &NEIGHBOUR,
            Card::Organiser => &ORGANISER,
            Card::ToolLibrary => &TOOL_LIBRARY,
            Card::Potluck => &POTLUCK,
            Card::Mentor => &MENTOR,
            Card::Workshop => &WORKSHOP,
            Card::MutualAid => &MUTUAL_AID,
            Card::Assembly => &ASSEMBLY,
            Card::CommonsFund => &COMMONS_FUND,
            Card::Garden => &GARDEN,
            Card::Cooperative => &COOPERATIVE,
            Card::Charter => &CHARTER,
        }
    }

    pub fn name(self) -> &'static str {
        self.def().name
    }

    pub fn cost(self) -> u32 {
        u32::from(self.def().cost)
    }

    pub fn kind(self) -> Kind {
        self.def().kind
    }

    pub fn text(self) -> &'static str {
        self.def().text
    }

    /// The card's place in [`ALL`], which is also its number in a link.
    pub fn id(self) -> u8 {
        ALL.iter().position(|&c| c == self).map_or(0, |p| p as u8)
    }

    /// The card with this number.
    pub fn from_id(id: u8) -> Option<Card> {
        ALL.get(usize::from(id)).copied()
    }

    /// Whether the market sells this card (everything but the starting two).
    pub fn hireable(self) -> bool {
        !matches!(self, Card::Volunteer | Card::Neighbour)
    }

    /// The goodwill this card counts at the end.
    pub fn goodwill(self) -> u32 {
        self.def()
            .steps
            .iter()
            .map(|s| match s {
                Step::Goodwill(n) => u32::from(*n),
                _ => 0,
            })
            .sum()
    }

    /// The actions this card gives when played.
    pub fn gives_actions(self) -> u32 {
        self.def()
            .steps
            .iter()
            .map(|s| match s {
                Step::Actions(n) => u32::from(*n),
                _ => 0,
            })
            .sum()
    }
}

/// Copies of each goodwill card in the market (§2).
pub fn goodwill_pile(seats: u8) -> u8 {
    if seats <= 2 { 8 } else { 12 }
}

/// Copies of every other hireable card in the market (§2).
pub const PILE: u8 = 10;

// ---------------------------------------------------------------------------------------------
// The game

/// Where a turn is (§4); the clean-up is automatic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Act,
    Hire,
}

/// What a seat may do (§7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Play the card at this place in the hand.
    Play(usize),
    /// Trash the cards at these places in the hand (possibly none).
    Trash(Vec<usize>),
    /// Take this card from the market for free.
    Gain(Card),
    /// Hire this card from the market, paying its cost.
    Hire(Card),
    EndPhase,
}

/// A choice an effect is waiting for: the effect's remaining steps, the first of which is the
/// choice.
#[derive(Debug, Clone, Copy)]
struct Pending {
    rest: &'static [Step],
}

#[derive(Debug, Clone, Default)]
struct Player {
    hand: Vec<Card>,
    /// The next card is the last.
    draw: Vec<Card>,
    discard: Vec<Card>,
    /// Played this turn.
    played: Vec<Card>,
    turns: u32,
}

impl Player {
    fn owned(&self) -> impl Iterator<Item = &Card> {
        self.hand
            .iter()
            .chain(&self.draw)
            .chain(&self.discard)
            .chain(&self.played)
    }
}

/// Which buying rule plays a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Computer {
    /// The rule of §6.
    Rule,
    /// Hire only engine and labour cards ([`BUILD_ORDER`]) for the seat's first `n` turns, then
    /// follow §6 (DECKBUILDER.md §10, round 2).
    Builder(u32),
}

/// The builder's fixed priority: draw and actions first, then labour, then the rest. All eight
/// are used; none is dropped as useless.
pub const BUILD_ORDER: [Card; 8] = [
    Card::Assembly,
    Card::Organiser,
    Card::CommonsFund,
    Card::ToolLibrary,
    Card::Workshop,
    Card::MutualAid,
    Card::Potluck,
    Card::Mentor,
];

/// A game in progress or finished.
#[derive(Debug, Clone)]
pub struct Commons {
    seed: u64,
    seats: u8,
    rng: Rng,
    /// Copies left, by [`Card::id`].
    market: Vec<u8>,
    players: Vec<Player>,
    turn: u8,
    phase: Phase,
    actions: u32,
    labour: u32,
    hires: u32,
    pending: Option<Pending>,
    placing: Option<Placing>,
    /// What each card costs here, by [`Card::id`]: the table's costs unless a balance study
    /// changed them ([`Commons::with_costs`]).
    costs: [u8; ALL.len()],
}

impl Commons {
    /// A new game: every seat gets the starting deck, shuffled, and draws five. Refuses a seat
    /// count outside 2 to 4.
    pub fn new(seed: u64, seats: u8) -> Result<Commons, Illegal> {
        if !(MIN_SEATS..=MAX_SEATS).contains(&seats) {
            return Err(Illegal("two to four seats"));
        }
        let market = ALL
            .iter()
            .map(|&c| match c.kind() {
                _ if !c.hireable() => 0,
                Kind::Goodwill => goodwill_pile(seats),
                _ => PILE,
            })
            .collect();
        let mut game = Commons {
            seed,
            seats,
            rng: Rng::new(seed),
            market,
            players: Vec::new(),
            turn: 0,
            phase: Phase::Act,
            actions: 1,
            labour: 0,
            hires: 1,
            pending: None,
            placing: None,
            costs: ALL.map(|c| c.def().cost),
        };
        for seat in 0..usize::from(seats) {
            let mut deck: Vec<Card> = std::iter::repeat_n(Card::Volunteer, 7)
                .chain(std::iter::repeat_n(Card::Neighbour, 3))
                .collect();
            game.rng.shuffle(&mut deck);
            game.players.push(Player {
                draw: deck,
                ..Player::default()
            });
            game.draw(seat, HAND);
        }
        Ok(game)
    }

    // ---- reading the state ------------------------------------------------------------

    /// What `card` costs in this game.
    pub fn cost(&self, card: Card) -> u32 {
        self.costs
            .get(usize::from(card.id()))
            .map_or_else(|| card.cost(), |&c| u32::from(c))
    }

    /// The same game with some cards' costs changed, for balance studies in the arena. A link
    /// replays only the table's costs, so a page never plays this.
    #[cfg(test)]
    pub(crate) fn with_costs(mut self, changes: &[(Card, u8)]) -> Commons {
        for &(card, cost) in changes {
            if let Some(c) = self.costs.get_mut(usize::from(card.id())) {
                *c = cost;
            }
        }
        self
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// From here on every shuffle and draw comes from `seed`, and from nothing earlier: the draw piles
    /// are put in order and shuffled again with it. A server that reseeds before each action never
    /// holds a draw decided before it's made.
    /// A link's replay doesn't use this.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
        for p in &mut self.players {
            p.draw.sort();
            self.rng.shuffle(&mut p.draw);
        }
    }

    /// Whether taking `a` now draws cards, for any seat.
    pub fn draws(&self, a: &Action) -> bool {
        let steps = match a {
            Action::Play(i) => self
                .me()
                .and_then(|p| p.hand.get(*i))
                .map_or(&[][..], |c| c.def().steps),
            Action::Trash(_) | Action::Gain(_) => self.pending.map_or(&[][..], |p| p.rest),
            Action::Hire(_) => return false,
            Action::EndPhase => return self.phase == Phase::Hire,
        };
        steps
            .iter()
            .any(|s| matches!(s, Step::Cards(_) | Step::OthersDraw(_)))
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn actions_left(&self) -> u32 {
        self.actions
    }

    pub fn labour(&self) -> u32 {
        self.labour
    }

    pub fn hires_left(&self) -> u32 {
        self.hires
    }

    /// The choice the seat to act owes an effect, if any.
    pub fn pending(&self) -> Option<Step> {
        self.pending
            .and_then(|p| p.rest.first().copied())
            .filter(|s| matches!(s, Step::Trash(_) | Step::Gain(_)))
    }

    /// Copies of `card` left in the market.
    pub fn left(&self, card: Card) -> u8 {
        self.market
            .get(usize::from(card.id()))
            .copied()
            .unwrap_or(0)
    }

    /// Turns the seat has finished.
    pub fn turns(&self, seat: Seat) -> u32 {
        self.player(seat).map_or(0, |p| p.turns)
    }

    /// A seat's goodwill, counted from every card it owns, wherever it is (§3).
    pub fn goodwill(&self, seat: Seat) -> u32 {
        self.player(seat)
            .map_or(0, |p| p.owned().map(|c| c.goodwill()).sum())
    }

    /// How many of `card` a seat owns, wherever they are.
    pub fn owns(&self, seat: Seat, card: Card) -> usize {
        self.player(seat)
            .map_or(0, |p| p.owned().filter(|&&c| c == card).count())
    }

    /// Cards in a seat's whole deck.
    pub fn deck_size(&self, seat: Seat) -> usize {
        self.player(seat).map_or(0, |p| p.owned().count())
    }

    fn player(&self, seat: Seat) -> Option<&Player> {
        self.players.get(usize::from(seat.0))
    }

    fn me(&self) -> Option<&Player> {
        self.players.get(usize::from(self.turn))
    }

    /// The market's piles that have run out.
    pub fn empty_piles(&self) -> usize {
        ALL.iter()
            .filter(|c| c.hireable() && self.left(**c) == 0)
            .count()
    }

    fn game_ended(&self) -> bool {
        self.empty_piles() >= PILES_TO_END || self.left(Card::Charter) == 0
    }

    // ---- the interpreter (§3) -----------------------------------------------------------

    /// Draw `n` cards into a seat's hand, shuffling its discard into a new draw pile only when the
    /// draw pile is empty, and keep the hand sorted.
    fn draw(&mut self, seat: usize, n: u32) {
        for _ in 0..n {
            let Some(p) = self.players.get_mut(seat) else {
                return;
            };
            if p.draw.is_empty() && !p.discard.is_empty() {
                let mut pile = std::mem::take(&mut p.discard);
                self.rng.shuffle(&mut pile);
                p.draw = pile;
            }
            match p.draw.pop() {
                Some(card) => p.hand.push(card),
                None => break,
            }
        }
        if let Some(p) = self.players.get_mut(seat) {
            p.hand.sort();
        }
    }

    fn gainable(&self, max_cost: u8) -> bool {
        ALL.iter()
            .any(|&c| c.hireable() && self.cost(c) <= u32::from(max_cost) && self.left(c) > 0)
    }

    /// Carry out steps in order for the seat to act, stopping at a choice only the seat can make.
    fn run(&mut self, steps: &'static [Step]) {
        let seat = usize::from(self.turn);
        let mut rest = steps;
        while let Some((step, tail)) = rest.split_first() {
            match *step {
                Step::Cards(n) => self.draw(seat, u32::from(n)),
                Step::Actions(n) => self.actions = self.actions.saturating_add(u32::from(n)),
                Step::Labour(n) => self.labour = self.labour.saturating_add(u32::from(n)),
                // Counted at the end, from the card wherever it is.
                Step::Goodwill(_) => {}
                Step::OthersDraw(n) => {
                    for other in 0..usize::from(self.seats) {
                        if other != seat {
                            self.draw(other, u32::from(n));
                        }
                    }
                }
                Step::Trash(_) => {
                    if self.me().is_some_and(|p| !p.hand.is_empty()) {
                        self.pending = Some(Pending { rest });
                        return;
                    }
                }
                Step::Gain(max) => {
                    if self.gainable(max) {
                        self.pending = Some(Pending { rest });
                        return;
                    }
                }
            }
            rest = tail;
        }
    }

    // ---- taking actions -------------------------------------------------------------------

    fn play_card(&mut self, at: usize, kind: Kind) -> Result<(), Illegal> {
        let Some(card) = self.me().and_then(|p| p.hand.get(at).copied()) else {
            return Err(Illegal("there is no such card in your hand"));
        };
        if card.kind() != kind {
            return Err(Illegal(match kind {
                Kind::Action => "play action cards in the act phase",
                _ => "play labour cards in the hire phase",
            }));
        }
        if kind == Kind::Action && self.actions == 0 {
            return Err(Illegal("you have no actions left"));
        }
        let Some(p) = self.players.get_mut(usize::from(self.turn)) else {
            return Err(Illegal("no such seat"));
        };
        p.hand.remove(at);
        p.played.push(card);
        if kind == Kind::Action {
            self.actions -= 1;
        }
        self.run(card.def().steps);
        Ok(())
    }

    fn hire(&mut self, card: Card) -> Result<(), Illegal> {
        if self.hires == 0 {
            return Err(Illegal("you have no hires left"));
        }
        if self.left(card) == 0 {
            return Err(Illegal("that pile is empty"));
        }
        if self.cost(card) > self.labour {
            return Err(Illegal("you don't have the labour for that"));
        }
        self.labour -= self.cost(card);
        self.hires -= 1;
        self.take_from_market(card);
        Ok(())
    }

    /// One copy of `card` from the market to the discard of the seat to act.
    fn take_from_market(&mut self, card: Card) {
        if let Some(n) = self.market.get_mut(usize::from(card.id())) {
            *n = n.saturating_sub(1);
        }
        if let Some(p) = self.players.get_mut(usize::from(self.turn)) {
            p.discard.push(card);
        }
    }

    fn resolve(&mut self, pending: Pending, a: &Action) -> Result<(), Illegal> {
        let Some((step, tail)) = pending.rest.split_first() else {
            self.pending = None;
            return Ok(());
        };
        match (step, a) {
            (Step::Trash(up_to), Action::Trash(places)) => {
                let hand_len = self.me().map_or(0, |p| p.hand.len());
                let mut sorted = places.clone();
                sorted.sort_unstable();
                sorted.dedup();
                if sorted.len() != places.len() || places.len() > usize::from(*up_to) {
                    return Err(Illegal("trash up to the number the card allows"));
                }
                if sorted.last().is_some_and(|&last| last >= hand_len) {
                    return Err(Illegal("there is no such card in your hand"));
                }
                if let Some(p) = self.players.get_mut(usize::from(self.turn)) {
                    for &i in sorted.iter().rev() {
                        p.hand.remove(i);
                    }
                }
            }
            (Step::Gain(max), Action::Gain(card)) => {
                if !card.hireable() || self.cost(*card) > u32::from(*max) || self.left(*card) == 0 {
                    return Err(Illegal("you can't take that card"));
                }
                self.take_from_market(*card);
            }
            _ => return Err(Illegal("finish the card you played first")),
        }
        self.pending = None;
        self.run(tail);
        Ok(())
    }

    /// The clean-up of §4, then the end of the game or the next seat's turn.
    fn end_turn(&mut self) {
        let seat = usize::from(self.turn);
        if let Some(p) = self.players.get_mut(seat) {
            p.turns += 1;
            let hand = std::mem::take(&mut p.hand);
            let played = std::mem::take(&mut p.played);
            p.discard.extend(hand);
            p.discard.extend(played);
        }
        if self.game_ended() {
            self.finish();
            return;
        }
        self.draw(seat, HAND);
        self.turn = u8::try_from((seat + 1) % usize::from(self.seats)).unwrap_or(0);
        self.phase = Phase::Act;
        self.actions = 1;
        self.labour = 0;
        self.hires = 1;
    }

    /// Place the seats by goodwill, then by fewer turns taken; equal on both is a tie (§5).
    fn finish(&mut self) {
        let mut seats: Vec<(u32, u32, Seat)> = (0..self.seats)
            .map(|s| (self.goodwill(Seat(s)), self.turns(Seat(s)), Seat(s)))
            .collect();
        seats.sort_by_key(|&(goodwill, turns, seat)| (std::cmp::Reverse(goodwill), turns, seat));
        let mut groups: Vec<Vec<Seat>> = Vec::new();
        let mut last: Option<(u32, u32)> = None;
        for (goodwill, turns, seat) in seats {
            if last == Some((goodwill, turns)) {
                if let Some(group) = groups.last_mut() {
                    group.push(seat);
                }
            } else {
                groups.push(vec![seat]);
                last = Some((goodwill, turns));
            }
        }
        self.placing = Some(Placing::ranked(groups));
    }

    // ---- the computer (§6) ----------------------------------------------------------------

    /// The first card of each kind in the hand, by place: the same card twice is one choice.
    fn distinct(hand: &[Card], kind: Kind) -> Vec<usize> {
        let mut seen: Vec<Card> = Vec::new();
        let mut out = Vec::new();
        for (i, &c) in hand.iter().enumerate() {
            if c.kind() == kind && !seen.contains(&c) {
                seen.push(c);
                out.push(i);
            }
        }
        out
    }

    fn computer(&self) -> Option<Action> {
        self.computer_for(Computer::Rule)
    }

    /// The action `who` would take now: the same interpreter, a different buying rule.
    pub fn computer_for(&self, who: Computer) -> Option<Action> {
        if self.placing.is_some() {
            return None;
        }
        let me = self.me()?;
        if let Some(pending) = self.pending {
            return match pending.rest.first() {
                Some(Step::Gain(max)) => {
                    if let Some(c) = self.builder_gain(who, u32::from(*max)) {
                        return Some(Action::Gain(c));
                    }
                    let dearest = |goodwill: bool| {
                        ALL.iter()
                            .copied()
                            .filter(|&c| {
                                c.hireable()
                                    && self.cost(c) <= u32::from(*max)
                                    && self.left(c) > 0
                                    && (!goodwill || c.kind() == Kind::Goodwill)
                            })
                            .max_by_key(|&c| self.cost(c))
                    };
                    dearest(true).or_else(|| dearest(false)).map(Action::Gain)
                }
                _ => Some(Action::Trash(Vec::new())),
            };
        }
        match self.phase {
            Phase::Act => {
                if self.actions == 0 {
                    return Some(Action::EndPhase);
                }
                // The card that gives the most actions first; the earliest of equals.
                let mut best: Option<(usize, u32)> = None;
                for i in Self::distinct(&me.hand, Kind::Action) {
                    let gives = me.hand.get(i).map_or(0, |c| c.gives_actions());
                    if best.is_none_or(|(_, g)| gives > g) {
                        best = Some((i, gives));
                    }
                }
                Some(best.map_or(Action::EndPhase, |(i, _)| Action::Play(i)))
            }
            Phase::Hire => {
                if let Some(i) = me.hand.iter().position(|c| c.kind() == Kind::Labour) {
                    return Some(Action::Play(i));
                }
                Some(match who {
                    Computer::Builder(n) if self.turns(Seat(self.turn)) < n => self.builder_hire(),
                    _ => self.computer_hire(Seat(self.turn)),
                })
            }
        }
    }

    /// While building: the first of [`BUILD_ORDER`] that is in the market and costs at most
    /// `max`, if `who` is still building.
    fn builder_gain(&self, who: Computer, max: u32) -> Option<Card> {
        match who {
            Computer::Builder(n) if self.turns(Seat(self.turn)) < n => BUILD_ORDER
                .into_iter()
                .find(|&c| self.left(c) > 0 && self.cost(c) <= max),
            _ => None,
        }
    }

    /// The building rule: hire the first of [`BUILD_ORDER`] that can be afforded, else nothing.
    fn builder_hire(&self) -> Action {
        let labour = self.labour;
        BUILD_ORDER
            .into_iter()
            .find(|&c| self.hires > 0 && self.left(c) > 0 && self.cost(c) <= labour)
            .map_or(Action::EndPhase, Action::Hire)
    }

    /// The buying rule of §6, with the labour the seat has now.
    fn computer_hire(&self, seat: Seat) -> Action {
        let labour = self.labour;
        let can = |c: Card| self.hires > 0 && self.left(c) > 0 && self.cost(c) <= labour;
        if labour >= 6 {
            let goodwill = [Card::Charter, Card::Cooperative, Card::Garden]
                .into_iter()
                .find(|&c| can(c));
            if let Some(c) = goodwill {
                return Action::Hire(c);
            }
            if can(Card::CommonsFund) {
                return Action::Hire(Card::CommonsFund);
            }
        }
        if self.owns(seat, Card::Organiser) + self.owns(seat, Card::Assembly) == 0 {
            for engine in [Card::Assembly, Card::Organiser] {
                if can(engine) {
                    return Action::Hire(engine);
                }
            }
        }
        if can(Card::ToolLibrary) {
            return Action::Hire(Card::ToolLibrary);
        }
        Action::EndPhase
    }

    /// Play every turn that isn't seat 0's, with the computer, until seat 0 is to act or the game
    /// is over.
    pub fn play_computers(&mut self) -> Result<(), Illegal> {
        for _ in 0..MAX_COMPUTER_STEPS {
            match self.to_act() {
                None | Some(Seat(0)) => return Ok(()),
                Some(_) => {
                    let Some(action) = self.computer() else {
                        return Err(Illegal("the computer has no action"));
                    };
                    self.apply(&action)?;
                }
            }
        }
        Err(Illegal("the computers play too long"))
    }

    /// The sampling player's action (MAP-GAMES.md step 3, DECKBUILDER.md §6): labour cards are
    /// played first, since playing one only adds labour; every other choice is ranked by
    /// [`sample::choose`], dealing from this seat's view, with §6's rule playing every seat in
    /// the playouts.
    pub fn sampler_action(&self, budget: Budget, rng: &mut Rng) -> Option<Action> {
        if self.placing.is_some() {
            return None;
        }
        let labour = self
            .me()
            .and_then(|p| p.hand.iter().position(|c| c.kind() == Kind::Labour));
        if let (None, Phase::Hire, Some(i)) = (self.pending, self.phase, labour) {
            return Some(Action::Play(i));
        }
        sample::choose(self, budget, |g, _| g.computer(), rng)
    }
}

/// Dealing from a seat's view. A seat remembers the starting deck and every hire, gain and trash
/// (all face up), so it knows which cards each other seat holds between its hand and its draw
/// pile, but not which are where; of its own cards it knows its hand and which are in its draw
/// pile, but not their order. So: each other seat's hand and draw pile are shuffled together and
/// dealt again at their sizes, its own draw pile is shuffled, and the game's future shuffles get a
/// new seed. Discards, played cards and the market are face up and stay.
impl Sample for Commons {
    fn deal(&self, seat: Seat, rng: &mut Rng) -> Commons {
        let mut g = self.clone();
        g.rng = Rng::new(rng.next_u64());
        for (i, p) in g.players.iter_mut().enumerate() {
            if i == usize::from(seat.0) {
                rng.shuffle(&mut p.draw);
                continue;
            }
            let in_hand = p.hand.len();
            let mut pool: Vec<Card> = p.hand.drain(..).chain(p.draw.drain(..)).collect();
            rng.shuffle(&mut pool);
            p.hand = pool.split_off(pool.len().saturating_sub(in_hand));
            p.hand.sort();
            p.draw = pool;
        }
        g
    }
}

// ---------------------------------------------------------------------------------------------
// What a seat sees (§6)

/// What everyone sees of one seat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatView {
    pub seat: Seat,
    /// How many cards are in its hand, not which.
    pub hand: usize,
    /// How many cards are in its draw pile, not in what order or which.
    pub draw: usize,
    pub discard: Vec<Card>,
    pub played: Vec<Card>,
    pub goodwill: u32,
    pub turns: u32,
}

/// The game as one seat may see it: its own hand, and of everyone else only what is face up. It
/// holds no other seat's hand and no draw pile's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub seat: Seat,
    pub to_act: Option<Seat>,
    pub phase: Phase,
    pub actions: u32,
    pub labour: u32,
    pub hires: u32,
    pub pending: Option<Step>,
    /// This seat's own hand.
    pub hand: Vec<Card>,
    pub seats: Vec<SeatView>,
    /// Copies left of each hireable card, in card order.
    pub market: Vec<(Card, u8)>,
    pub placing: Option<Placing>,
}

impl View {
    /// Copies of `card` left in the market.
    pub fn left(&self, card: Card) -> u8 {
        let pile = self.market.iter().find(|(c, _)| *c == card);
        pile.map_or(0, |&(_, left)| left)
    }
}

impl Play for Commons {
    type Action = Action;
    type View = View;

    fn seats(&self) -> u8 {
        self.seats
    }

    fn to_act(&self) -> Option<Seat> {
        match self.placing {
            Some(_) => None,
            None => Some(Seat(self.turn)),
        }
    }

    fn legal(&self) -> Vec<Action> {
        if self.placing.is_some() {
            return Vec::new();
        }
        let Some(me) = self.me() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(pending) = self.pending {
            match pending.rest.first() {
                Some(Step::Trash(up_to)) => {
                    for places in trash_choices(&me.hand, usize::from(*up_to)) {
                        out.push(Action::Trash(places));
                    }
                }
                Some(Step::Gain(max)) => {
                    for c in ALL {
                        if c.hireable() && self.cost(c) <= u32::from(*max) && self.left(c) > 0 {
                            out.push(Action::Gain(c));
                        }
                    }
                }
                _ => {}
            }
            return out;
        }
        match self.phase {
            Phase::Act => {
                if self.actions > 0 {
                    for i in Self::distinct(&me.hand, Kind::Action) {
                        out.push(Action::Play(i));
                    }
                }
            }
            Phase::Hire => {
                for i in Self::distinct(&me.hand, Kind::Labour) {
                    out.push(Action::Play(i));
                }
                if self.hires > 0 {
                    for c in ALL {
                        if c.hireable() && self.left(c) > 0 && self.cost(c) <= self.labour {
                            out.push(Action::Hire(c));
                        }
                    }
                }
            }
        }
        out.push(Action::EndPhase);
        out
    }

    fn apply(&mut self, a: &Action) -> Result<(), Illegal> {
        if self.placing.is_some() {
            return Err(Illegal("the game is over"));
        }
        if let Some(pending) = self.pending {
            return self.resolve(pending, a);
        }
        match (self.phase, a) {
            (Phase::Act, Action::Play(i)) => self.play_card(*i, Kind::Action),
            (Phase::Hire, Action::Play(i)) => self.play_card(*i, Kind::Labour),
            (Phase::Act, Action::EndPhase) => {
                self.phase = Phase::Hire;
                Ok(())
            }
            (Phase::Hire, Action::Hire(card)) => self.hire(*card),
            (Phase::Hire, Action::EndPhase) => {
                self.end_turn();
                Ok(())
            }
            (Phase::Act, _) => Err(Illegal("play an action card or end the phase")),
            (Phase::Hire, _) => Err(Illegal("play labour, hire a card or end your turn")),
        }
    }

    fn view(&self, seat: Seat) -> View {
        let seats = (0..self.seats)
            .filter_map(|s| {
                let p = self.player(Seat(s))?;
                Some(SeatView {
                    seat: Seat(s),
                    hand: p.hand.len(),
                    draw: p.draw.len(),
                    discard: p.discard.clone(),
                    played: p.played.clone(),
                    goodwill: self.goodwill(Seat(s)),
                    turns: p.turns,
                })
            })
            .collect();
        View {
            seat,
            to_act: self.to_act(),
            phase: self.phase,
            actions: self.actions,
            labour: self.labour,
            hires: self.hires,
            pending: self.pending(),
            hand: self.player(seat).map_or_else(Vec::new, |p| p.hand.clone()),
            seats,
            market: ALL
                .iter()
                .filter(|c| c.hireable())
                .map(|&c| (c, self.left(c)))
                .collect(),
            placing: self.placing.clone(),
        }
    }

    fn placing(&self) -> Option<Placing> {
        self.placing.clone()
    }

    /// The buying rule of §6; it doesn't search, so depth and budget are ignored.
    fn engine_action(&self, _depth: u32, _budget: u32) -> Option<Action> {
        self.computer()
    }
}

/// Every choice of up to `k` cards from the hand, as places: the empty choice first, and two
/// choices of the same cards count once.
fn trash_choices(hand: &[Card], k: usize) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new()];
    let mut seen: Vec<Vec<Card>> = vec![Vec::new()];
    let mut frontier: Vec<Vec<usize>> = vec![Vec::new()];
    for _ in 0..k.min(hand.len()) {
        let mut next = Vec::new();
        for combo in &frontier {
            let start = combo.last().map_or(0, |&l| l + 1);
            for i in start..hand.len() {
                let mut chosen = combo.clone();
                chosen.push(i);
                let cards: Vec<Card> = chosen
                    .iter()
                    .filter_map(|&j| hand.get(j).copied())
                    .collect();
                if seen.contains(&cards) {
                    continue;
                }
                seen.push(cards);
                out.push(chosen.clone());
                next.push(chosen);
            }
        }
        frontier = next;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Links

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn digit(c: u8) -> Option<usize> {
    DIGITS.iter().position(|d| *d == c)
}

fn push_digit(out: &mut String, v: usize) {
    out.push(DIGITS.get(v).map_or('-', |&b| b as char));
}

/// An action as text: `p<place>`, `t<count><places>`, `g<card>`, `h<card>` or `e`, with places and
/// card numbers in base 36. A number too big for that encodes to a `-`, which no link decodes.
pub fn encode_action(a: &Action) -> String {
    let mut out = String::new();
    match a {
        Action::Play(i) => {
            out.push('p');
            push_digit(&mut out, *i);
        }
        Action::Trash(places) => {
            out.push('t');
            push_digit(&mut out, places.len());
            for &i in places {
                push_digit(&mut out, i);
            }
        }
        Action::Gain(c) => {
            out.push('g');
            push_digit(&mut out, usize::from(c.id()));
        }
        Action::Hire(c) => {
            out.push('h');
            push_digit(&mut out, usize::from(c.id()));
        }
        Action::EndPhase => out.push('e'),
    }
    out
}

/// Read actions from text made by [`encode_action`].
pub fn decode_actions(s: &str) -> Result<Vec<Action>, Illegal> {
    let bytes = s.as_bytes();
    let mut at = 0;
    let mut out = Vec::new();
    let take = |at: &mut usize| -> Result<usize, Illegal> {
        let v = bytes
            .get(*at)
            .and_then(|&c| digit(c))
            .ok_or(Illegal("bad move"))?;
        *at += 1;
        Ok(v)
    };
    let card = |v: usize| {
        u8::try_from(v)
            .ok()
            .and_then(Card::from_id)
            .ok_or(Illegal("no such card"))
    };
    while let Some(&tag) = bytes.get(at) {
        at += 1;
        let action = match tag {
            b'p' => Action::Play(take(&mut at)?),
            b't' => {
                let n = take(&mut at)?;
                let mut places = Vec::new();
                for _ in 0..n {
                    places.push(take(&mut at)?);
                }
                Action::Trash(places)
            }
            b'g' => Action::Gain(card(take(&mut at)?)?),
            b'h' => Action::Hire(card(take(&mut at)?)?),
            b'e' => Action::EndPhase,
            _ => return Err(Illegal("not a move")),
        };
        out.push(action);
    }
    Ok(out)
}

/// A game link: the seed in 16 hex digits, the seat count and the person's actions.
pub fn encode(seed: u64, seats: u8, actions: &[Action]) -> String {
    let mut out = format!("{seed:016x}.{seats}.");
    for a in actions {
        out.push_str(&encode_action(a));
    }
    out
}

/// What a link holds.
pub type Link = (u64, u8, Vec<Action>);

pub fn decode(s: &str) -> Result<Link, Illegal> {
    if s.len() > MAX_LINK {
        return Err(Illegal("the link is too long"));
    }
    let mut parts = s.splitn(3, '.');
    let (Some(seed), Some(seats), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(Illegal("not a game link"));
    };
    if seed.len() != 16 || !seed.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Illegal("bad seed"));
    }
    let seed = u64::from_str_radix(seed, 16).map_err(|_| Illegal("bad seed"))?;
    let seats: u8 = seats.parse().map_err(|_| Illegal("bad seat count"))?;
    Ok((seed, seats, decode_actions(rest)?))
}

/// Decode `s` and play it: seat 0 takes each action in turn, the computers answer, and the first
/// illegal action is refused. The game comes back with seat 0 to act, or over.
pub fn replay(s: &str) -> Result<Commons, Illegal> {
    let (seed, seats, actions) = decode(s)?;
    let mut game = Commons::new(seed, seats)?;
    game.play_computers()?;
    for a in &actions {
        if game.to_act() != Some(Seat(0)) {
            return Err(Illegal("the game is over"));
        }
        game.apply(a)?;
        game.play_computers()?;
    }
    Ok(game)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(seats: u8) -> Commons {
        Commons::new(7, seats).expect("a game")
    }

    /// Give the seat to act exactly this hand, an empty draw pile and an empty discard.
    fn give(g: &mut Commons, hand: &[Card]) {
        let p = &mut g.players[usize::from(g.turn)];
        p.hand = hand.to_vec();
        p.hand.sort();
        p.draw.clear();
        p.discard.clear();
        p.played.clear();
    }

    fn hand(g: &Commons, seat: u8) -> Vec<Card> {
        g.players[usize::from(seat)].hand.clone()
    }

    fn play(g: &mut Commons, card: Card) {
        let at = hand(g, g.turn)
            .iter()
            .position(|&c| c == card)
            .expect("in hand");
        g.apply(&Action::Play(at)).expect("playable");
    }

    #[test]
    fn the_table_is_the_cards_of_the_design() {
        let want = [
            ("Volunteer", 0),
            ("Neighbour", 0),
            ("Organiser", 3),
            ("Tool library", 4),
            ("Potluck", 2),
            ("Mentor", 4),
            ("Workshop", 4),
            ("Mutual aid", 5),
            ("Assembly", 5),
            ("Commons fund", 5),
            ("Garden", 4),
            ("Cooperative", 6),
            ("Charter", 8),
        ];
        for ((card, def), (name, cost)) in ALL.iter().zip(TABLE).zip(want) {
            assert_eq!(def.card, *card);
            assert_eq!((card.name(), card.def().cost), (name, cost));
            assert_eq!(Card::from_id(card.id()), Some(*card));
        }
        assert_eq!(Card::from_id(13), None);
        assert_eq!(
            Card::Mentor.text(),
            "+1 card, +1 action, trash a card from your hand (optional)"
        );
    }

    /// Every position of some games played at random, all sorts of cards hired, with the game before
    /// each action.
    fn positions(mut each: impl FnMut(&Commons, &mut Rng)) {
        for seed in 0..12 {
            let mut rng = Rng::new(seed);
            let mut g = Commons::new(seed, 2 + (seed % 3) as u8).expect("a game");
            for _ in 0..250 {
                each(&g, &mut rng);
                let mut legal = g.legal();
                if legal.len() > 1 && legal.last() == Some(&Action::EndPhase) {
                    legal.pop();
                }
                if legal.is_empty() {
                    break;
                }
                let a = &legal[rng.below(legal.len() as u64) as usize];
                g.reseed(rng.next_u64());
                g.apply(a).expect("legal");
            }
        }
    }

    fn everyones(g: &Commons) -> Vec<View> {
        (0..g.seats).map(|s| g.view(Seat(s))).collect()
    }

    #[test]
    fn an_action_says_beforehand_whether_it_draws() {
        let mut drew = [0; 2];
        positions(|g, _| {
            for a in g.legal() {
                let after = |seed| {
                    let mut g = g.clone();
                    g.reseed(seed);
                    g.apply(&a).expect("legal");
                    everyones(&g)
                };
                let first = after(1);
                let varies = (2..6).any(|seed| after(seed) != first);
                assert!(g.draws(&a) || !varies, "{a:?} draws and doesn't say so");
                drew[usize::from(varies)] += 1;
            }
        });
        assert!(drew[0] > 500 && drew[1] > 500, "{drew:?}");
    }

    #[test]
    fn after_a_reseed_nothing_earlier_decides_a_draw() {
        let mut same = 0;
        let mut all = 0;
        positions(|g, _| {
            if g.phase != Phase::Hire || g.pending.is_some() {
                return;
            }
            let next = |history: u64, seed: u64| {
                let mut g = g.clone();
                g.reseed(history);
                g.reseed(seed);
                g.apply(&Action::EndPhase).expect("legal");
                everyones(&g)
            };
            assert_eq!(next(1, 9), next(2, 9));
            all += 1;
            same += i32::from((0..20).all(|s| next(1, s) == next(1, 9)));
        });
        // A pile of five or fewer is drawn whole; the rest differ from seed to seed.
        assert!(all > 300 && same * 4 < all, "{same} of {all}");
    }

    #[test]
    fn trying_moves_shows_nothing_a_seat_cannot_see() {
        let everything: Vec<Action> = (0..12)
            .map(Action::Play)
            .chain((0..12).map(|i| Action::Trash(vec![i])))
            .chain([Action::Trash(vec![]), Action::Trash(vec![0, 1])])
            .chain(ALL.map(Action::Gain))
            .chain(ALL.map(Action::Hire))
            .chain([Action::EndPhase])
            .collect();
        let mut refused = 0;
        positions(|g, rng| {
            let Some(me) = g.to_act() else { return };
            let dealt = g.deal(me, rng);
            for a in &everything {
                let no = |g: &Commons| g.clone().apply(a).err();
                assert_eq!(no(g), no(&dealt), "{a:?}");
                refused += i32::from(no(g).is_some());
                assert_eq!(g.draws(a), dealt.draws(a), "{a:?}");
            }
        });
        assert!(refused > 10_000, "{refused}");
    }

    #[test]
    fn the_computer_plays_from_what_its_seat_can_see() {
        let mut other_hands = 0;
        positions(|g, rng| {
            let Some(me) = g.to_act() else { return };
            let dealt = g.deal(me, rng);
            assert_eq!(dealt.view(me), g.view(me));
            other_hands += i32::from(everyones(&dealt) != everyones(g));
            assert_eq!(dealt.engine_action(1, 1), g.engine_action(1, 1));
        });
        assert!(other_hands > 1000, "{other_hands}");
    }

    #[test]
    fn the_starting_deck_and_first_hand_come_from_the_seed() {
        for seats in 2..=4 {
            let g = Commons::new(42, seats).expect("a game");
            for s in 0..seats {
                let seat = Seat(s);
                assert_eq!(g.deck_size(seat), 10);
                assert_eq!(g.owns(seat, Card::Volunteer), 7);
                assert_eq!(g.owns(seat, Card::Neighbour), 3);
                assert_eq!(hand(&g, s).len(), 5);
                assert_eq!(g.players[usize::from(s)].draw.len(), 5);
            }
            let again = Commons::new(42, seats).expect("a game");
            assert_eq!(hand(&g, 0), hand(&again, 0));
            assert_eq!(g.players[0].draw, again.players[0].draw);
        }
        let hands: Vec<Vec<Card>> = (0..20)
            .map(|seed| hand(&Commons::new(seed, 2).expect("a game"), 0))
            .collect();
        assert!(hands.iter().any(|h| h != &hands[0]), "the seed matters");
        assert!(Commons::new(1, 1).is_err());
        assert!(Commons::new(1, 5).is_err());
    }

    #[test]
    fn the_market_has_its_piles() {
        let two = game(2);
        assert_eq!(two.left(Card::Organiser), 10);
        assert_eq!(two.left(Card::Garden), 8);
        assert_eq!(two.left(Card::Charter), 8);
        assert_eq!(two.left(Card::Volunteer), 0);
        assert_eq!(game(3).left(Card::Cooperative), 12);
        assert_eq!(game(4).left(Card::Charter), 12);
        assert_eq!(game(4).left(Card::Workshop), 10);
    }

    #[test]
    fn each_effect_step_on_its_own() {
        // Cards, Actions, Labour and Goodwill.
        let mut g = game(2);
        give(&mut g, &[]);
        g.players[0].draw = vec![Card::Garden, Card::Neighbour, Card::Potluck];
        g.run(&[Step::Cards(2)]);
        assert_eq!(hand(&g, 0), vec![Card::Neighbour, Card::Potluck]);
        g.run(&[Step::Actions(2), Step::Labour(3), Step::Goodwill(9)]);
        assert_eq!((g.actions, g.labour), (3, 3));
        assert_eq!(
            g.goodwill(Seat(0)),
            1 + 2,
            "a Goodwill step scores nothing by itself"
        );
        // OthersDraw: every other seat, not the one playing.
        let mut g = game(3);
        let before: Vec<usize> = (0..3).map(|s| hand(&g, s).len()).collect();
        g.run(&[Step::OthersDraw(1)]);
        let after: Vec<usize> = (0..3).map(|s| hand(&g, s).len()).collect();
        assert_eq!(after, vec![before[0], before[1] + 1, before[2] + 1]);
        // Trash waits for a choice, then removes the chosen cards and goes on.
        let mut g = game(2);
        give(&mut g, &[Card::Neighbour, Card::Volunteer, Card::Volunteer]);
        g.run(&[Step::Trash(1), Step::Labour(1)]);
        assert_eq!(g.pending(), Some(Step::Trash(1)));
        assert_eq!(g.labour, 0);
        assert!(g.apply(&Action::EndPhase).is_err());
        assert!(g.apply(&Action::Trash(vec![0, 1])).is_err(), "only one");
        assert!(g.apply(&Action::Trash(vec![5])).is_err());
        g.apply(&Action::Trash(vec![2]))
            .expect("trash the Neighbour");
        assert_eq!(hand(&g, 0), vec![Card::Volunteer, Card::Volunteer]);
        assert_eq!(g.labour, 1, "the steps after the choice ran");
        assert_eq!(g.pending(), None);
        // Trash may take nothing, and is skipped with an empty hand.
        let mut g = game(2);
        give(&mut g, &[Card::Volunteer]);
        g.run(&[Step::Trash(1)]);
        g.apply(&Action::Trash(Vec::new())).expect("none");
        assert_eq!(hand(&g, 0).len(), 1);
        give(&mut g, &[]);
        g.run(&[Step::Trash(1)]);
        assert_eq!(g.pending(), None);
        // Gain takes a card of that cost or less from the market to the discard.
        let mut g = game(2);
        g.run(&[Step::Gain(4), Step::Labour(2)]);
        assert_eq!(g.pending(), Some(Step::Gain(4)));
        assert!(g.apply(&Action::Gain(Card::Charter)).is_err(), "too dear");
        assert!(g.apply(&Action::Gain(Card::Volunteer)).is_err(), "not sold");
        g.apply(&Action::Gain(Card::Garden)).expect("a Garden");
        assert_eq!(g.left(Card::Garden), 7);
        assert!(g.players[0].discard.contains(&Card::Garden));
        assert_eq!(
            (g.labour, g.hires),
            (2, 1),
            "gaining is free and not a hire"
        );
        // Nothing to gain: skipped.
        let mut g = game(2);
        for c in [Card::Organiser, Card::Potluck, Card::Garden] {
            g.market[usize::from(c.id())] = 0;
        }
        for c in ALL {
            if c.hireable() && c.cost() <= 4 {
                g.market[usize::from(c.id())] = 0;
            }
        }
        g.run(&[Step::Gain(4), Step::Labour(1)]);
        assert_eq!((g.pending(), g.labour), (None, 1));
    }

    #[test]
    fn an_action_spends_an_action_and_a_hire_spends_labour() {
        let mut g = game(2);
        give(&mut g, &[Card::Organiser, Card::Organiser, Card::Volunteer]);
        g.players[0].draw = vec![Card::Neighbour; 4];
        assert!(
            g.apply(&Action::Play(0)).is_err(),
            "labour waits for the hire phase"
        );
        play(&mut g, Card::Organiser);
        assert_eq!(g.actions, 0);
        assert_eq!(hand(&g, 0).len(), 4, "played one, drew two");
        let before = hand(&g, 0);
        assert!(g.apply(&Action::Play(0)).is_err(), "no actions left");
        assert_eq!(hand(&g, 0), before, "a refused action changes nothing");
        assert!(
            g.apply(&Action::Hire(Card::Garden)).is_err(),
            "not the hire phase"
        );
        g.apply(&Action::EndPhase).expect("to the hire phase");
        let organiser = hand(&g, 0).iter().position(|&c| c == Card::Organiser);
        assert!(
            organiser.is_some_and(|i| g.apply(&Action::Play(i)).is_err()),
            "no action cards now"
        );
        play(&mut g, Card::Volunteer);
        assert_eq!(g.labour, 1);
        assert!(g.apply(&Action::Hire(Card::Potluck)).is_err(), "costs 2");
        g.labour = 5;
        g.apply(&Action::Hire(Card::Potluck)).expect("hire");
        assert_eq!((g.labour, g.hires), (3, 0));
        assert_eq!(g.left(Card::Potluck), 9);
        assert!(
            g.apply(&Action::Hire(Card::Potluck)).is_err(),
            "one hire a turn"
        );
        // Potluck's two steps: +1 action, +1 labour.
        let mut g = game(2);
        give(&mut g, &[Card::Potluck]);
        play(&mut g, Card::Potluck);
        assert_eq!((g.actions, g.labour), (1, 1));
    }

    #[test]
    fn the_draw_pile_is_shuffled_only_when_it_runs_out() {
        let mut g = game(2);
        give(&mut g, &[]);
        g.players[0].draw = vec![Card::Garden, Card::Potluck, Card::Mentor];
        g.players[0].discard = vec![Card::Charter, Card::Charter];
        g.draw(0, 3);
        assert_eq!(
            hand(&g, 0),
            vec![Card::Potluck, Card::Mentor, Card::Garden],
            "drawn from the pile in order, the discard untouched"
        );
        assert_eq!(g.players[0].discard.len(), 2);
        g.draw(0, 1);
        assert_eq!(hand(&g, 0).len(), 4, "now the discard became the pile");
        assert_eq!(g.players[0].discard.len(), 0);
        assert_eq!(g.players[0].draw, vec![Card::Charter]);
        // With nothing anywhere, drawing stops.
        give(&mut g, &[]);
        g.draw(0, 3);
        assert!(hand(&g, 0).is_empty());
        // Played cards join the shuffle at clean-up.
        let mut g = game(2);
        give(&mut g, &[Card::Volunteer, Card::Volunteer]);
        g.players[0].draw = vec![Card::Neighbour];
        g.apply(&Action::EndPhase).expect("hire");
        play(&mut g, Card::Volunteer);
        g.apply(&Action::EndPhase).expect("end");
        assert_eq!(g.turn, 1);
        assert_eq!(hand(&g, 0).len(), 3, "one from the pile, two shuffled in");
        assert_eq!(g.players[0].turns, 1);
    }

    #[test]
    fn the_game_ends_on_three_empty_piles_or_the_charter_pile() {
        let finish_turn = |g: &mut Commons| {
            g.apply(&Action::EndPhase).expect("act");
            g.apply(&Action::EndPhase).expect("hire");
        };
        let mut g = game(2);
        for c in [Card::Organiser, Card::Potluck] {
            g.market[usize::from(c.id())] = 0;
        }
        finish_turn(&mut g);
        assert!(g.placing().is_none(), "two empty piles are not the end");
        g.market[usize::from(Card::Mentor.id())] = 0;
        finish_turn(&mut g);
        assert!(g.placing().is_some());
        assert_eq!(g.to_act(), None);
        assert!(g.legal().is_empty());
        assert!(g.apply(&Action::EndPhase).is_err());

        let mut g = game(3);
        g.market[usize::from(Card::Charter.id())] = 0;
        finish_turn(&mut g);
        assert!(g.placing().is_some());
        // Not a Charter pile that merely has few left.
        let mut g = game(2);
        g.market[usize::from(Card::Charter.id())] = 1;
        finish_turn(&mut g);
        assert!(g.placing().is_none());
    }

    #[test]
    fn placings_are_goodwill_then_fewer_turns_then_tied() {
        let mut g = game(3);
        g.players[0].discard = vec![Card::Charter];
        g.players[1].discard = vec![Card::Charter];
        g.players[2].discard = vec![Card::Cooperative];
        g.players[0].turns = 5;
        g.players[1].turns = 4;
        g.players[2].turns = 4;
        g.finish();
        let placing = g.placing().expect("placed");
        assert_eq!(
            placing.groups(),
            &[vec![Seat(1)], vec![Seat(0)], vec![Seat(2)]]
        );
        g.players[0].turns = 4;
        g.finish();
        let placing = g.placing().expect("placed");
        assert_eq!(placing.groups(), &[vec![Seat(0), Seat(1)], vec![Seat(2)]]);
    }

    #[test]
    fn goodwill_counts_every_card_a_seat_owns() {
        let mut g = game(2);
        assert_eq!(g.goodwill(Seat(0)), 3, "the three Neighbours");
        let p = &mut g.players[0];
        p.hand = vec![Card::Garden];
        p.draw = vec![Card::Cooperative];
        p.discard = vec![Card::Charter];
        p.played = vec![Card::Neighbour];
        assert_eq!(g.goodwill(Seat(0)), 2 + 4 + 7 + 1);
        assert_eq!(g.goodwill(Seat(1)), 3);
        // Trashing a Neighbour costs its goodwill.
        let mut g = game(2);
        give(&mut g, &[Card::Neighbour]);
        g.players[0].discard = vec![Card::Neighbour];
        g.run(&[Step::Trash(1)]);
        g.apply(&Action::Trash(vec![0])).expect("trash");
        assert_eq!(g.goodwill(Seat(0)), 1);
    }

    #[test]
    fn a_view_shows_no_other_hand_and_no_draw_order() {
        let g = game(3);
        let view = g.view(Seat(0));
        assert_eq!(view.hand, hand(&g, 0));
        assert_eq!(view.seats.len(), 3);
        assert_eq!(view.seats[1].hand, 5);
        assert_eq!(view.seats[1].draw, 5);
        // Change seat 1's hand, draw pile and its order, keeping the sizes and the cards it owns:
        // what seat 0 sees must not change.
        let mut other = g.clone();
        {
            let p = &mut other.players[1];
            std::mem::swap(&mut p.hand, &mut p.draw);
            p.draw.reverse();
        }
        assert_ne!(
            hand(&g, 1),
            hand(&other, 1),
            "the test must change something"
        );
        assert_eq!(other.view(Seat(0)), view);
        // Seat 1 does see its own hand.
        assert_eq!(g.view(Seat(1)).hand, hand(&g, 1));
        assert_ne!(other.view(Seat(1)), g.view(Seat(1)));
        // What is face up is shown.
        let mut g = g;
        g.players[1].discard = vec![Card::Garden];
        assert_eq!(g.view(Seat(0)).seats[1].discard, vec![Card::Garden]);
    }

    #[test]
    fn the_links_replay_and_illegal_actions_are_refused() {
        let g = replay(&encode(9, 2, &[])).expect("a game");
        assert_eq!(g.to_act(), Some(Seat(0)));
        // Play a real game by the first legal action of the person.
        let mut actions = Vec::new();
        let mut game = Commons::new(9, 3).expect("a game");
        game.play_computers().expect("computers");
        for _ in 0..400 {
            let Some(a) = game
                .legal()
                .into_iter()
                .rev()
                .find(|a| !matches!(a, Action::Trash(_)))
                .or_else(|| game.legal().into_iter().next())
            else {
                break;
            };
            game.apply(&a).expect("legal");
            actions.push(a);
            game.play_computers().expect("computers");
        }
        let link = encode(9, 3, &actions);
        let again = replay(&link).expect("replays");
        assert_eq!(again.players[0].hand, game.players[0].hand);
        assert_eq!(again.market, game.market);
        assert_eq!(again.turn, game.turn);
        assert_eq!(again.placing(), game.placing());
        let (seed, seats, back) = decode(&link).expect("decodes");
        assert_eq!((seed, seats), (9, 3));
        assert_eq!(encode(seed, seats, &back), link);
        // Illegal actions.
        assert!(replay(&encode(9, 2, &[Action::Hire(Card::Charter)])).is_err());
        assert!(replay(&encode(9, 2, &[Action::Play(9)])).is_err());
        assert!(replay(&encode(9, 2, &[Action::Gain(Card::Garden)])).is_err());
        assert!(
            replay(&encode(
                9,
                2,
                &[Action::EndPhase, Action::Hire(Card::Charter)]
            ))
            .is_err()
        );
        assert!(replay(&encode(9, 2, &[Action::EndPhase, Action::EndPhase])).is_ok());
        assert!(replay(&encode(9, 2, &[Action::Trash(vec![0])])).is_err());
        if game.placing().is_some() {
            let mut more = actions.clone();
            more.push(Action::EndPhase);
            assert!(
                replay(&encode(9, 3, &more)).is_err(),
                "nothing after the end"
            );
        }
    }

    #[test]
    fn hostile_links_are_errors_not_panics() {
        let mut rng = Rng::new(5);
        let chars = b"0123456789abcdefghijklmnopqrstuvwxyz.-_ ptghe";
        for _ in 0..3_000 {
            let len = rng.below(40) as usize;
            let tail: String = (0..len)
                .map(|_| chars[rng.below(chars.len() as u64) as usize] as char)
                .collect();
            let _ = replay(&format!("0000000000000009.2.{tail}"));
            let _ = replay(&tail);
        }
        for bad in [
            "",
            ".",
            "..",
            "0000000000000009.2",
            "0000000000000009.9.e",
            "0000000000000009.x.e",
            "000000000000009.2.e",
            "0000000000000009.2.p",
            "0000000000000009.2.ph",
            "0000000000000009.2.t9",
            "0000000000000009.2.hz",
            "0000000000000009.2.h-",
            "0000000000000009.2.é",
            "ffffffffffffffff.4.eeeeeeee",
        ] {
            let _ = replay(bad);
        }
        assert!(replay("0000000000000009.9.e").is_err());
        assert!(decode(&"e".repeat(MAX_LINK + 1)).is_err());
    }

    fn computer_game(seed: u64, seats: u8) -> Commons {
        let mut g = Commons::new(seed, seats).expect("a game");
        for _ in 0..50_000 {
            let Some(a) = g.engine_action(0, 0) else {
                break;
            };
            g.apply(&a).expect("the computer plays legally");
        }
        g
    }

    #[test]
    fn a_computer_game_ends_with_two_three_and_four_seats() {
        for seats in 2..=4 {
            for seed in 1..=10 {
                let g = computer_game(seed, seats);
                let placing = g.placing().expect("the game ended");
                let placed: usize = placing.groups().iter().map(Vec::len).sum();
                assert_eq!(placed, usize::from(seats), "{seats} seats, seed {seed}");
                assert!(g.empty_piles() >= 3 || g.left(Card::Charter) == 0);
            }
        }
        // The same seed plays the same game.
        let (a, b) = (computer_game(3, 3), computer_game(3, 3));
        assert_eq!(a.placing(), b.placing());
        assert_eq!(a.market, b.market);
    }

    #[test]
    fn the_computer_follows_its_buying_rule() {
        let hire = |labour: u32, tweak: &dyn Fn(&mut Commons)| {
            let mut g = game(2);
            g.phase = Phase::Hire;
            g.labour = labour;
            give(&mut g, &[]);
            tweak(&mut g);
            g.computer()
        };
        let none = |_: &mut Commons| {};
        assert_eq!(hire(8, &none), Some(Action::Hire(Card::Charter)));
        assert_eq!(hire(7, &none), Some(Action::Hire(Card::Cooperative)));
        assert_eq!(hire(6, &none), Some(Action::Hire(Card::Cooperative)));
        let sold_out = |g: &mut Commons| {
            for c in [Card::Charter, Card::Cooperative, Card::Garden] {
                g.market[usize::from(c.id())] = 0;
            }
        };
        assert_eq!(hire(6, &sold_out), Some(Action::Hire(Card::CommonsFund)));
        assert_eq!(hire(5, &none), Some(Action::Hire(Card::Assembly)));
        assert_eq!(hire(4, &none), Some(Action::Hire(Card::Organiser)));
        assert_eq!(hire(3, &none), Some(Action::Hire(Card::Organiser)));
        assert_eq!(hire(2, &none), Some(Action::EndPhase));
        let engine = |g: &mut Commons| g.players[0].discard.push(Card::Organiser);
        assert_eq!(hire(5, &engine), Some(Action::Hire(Card::ToolLibrary)));
        assert_eq!(hire(4, &engine), Some(Action::Hire(Card::ToolLibrary)));
        assert_eq!(hire(3, &engine), Some(Action::EndPhase));
        assert_eq!(hire(2, &engine), Some(Action::EndPhase));
        // Labour is played before anything is bought; actions that give actions go first.
        let mut g = game(2);
        g.phase = Phase::Hire;
        give(&mut g, &[Card::Neighbour, Card::Volunteer]);
        assert_eq!(g.computer(), Some(Action::Play(0)));
        let mut g = game(2);
        give(&mut g, &[Card::Organiser, Card::Potluck]);
        let at = g.players[0].hand.iter().position(|&c| c == Card::Potluck);
        assert_eq!(g.computer(), at.map(Action::Play));
    }

    #[test]
    fn the_arena_runs_two_seat_commons() {
        use crate::arena::{Arena, Player};
        let report = Arena::new(vec![
            Player::<Commons>::engine("computer", 0, 0),
            Player::<Commons>::random("random"),
        ])
        .games(3)
        .seed(4)
        .max_moves(200_000)
        .key("commons/goodwill")
        .run(Commons::new(1, 2).expect("a game"));
        assert_eq!(report.games, 6);
        assert!(report.pairs.iter().all(|p| p.capped == 0));
    }

    /// The first balance data: `cargo test --release -p n3xu5-board commons_arena -- --ignored --nocapture`.
    #[test]
    #[ignore = "prints the balance numbers"]
    fn commons_arena_numbers() {
        use crate::arena::{Arena, Player};
        for rival in ["computer", "random"] {
            let (mut first, mut second, mut draws, mut capped, mut moves) = (0, 0, 0, 0, 0u64);
            let (mut computer_wins, mut rival_wins) = (0, 0);
            for seed in 1..=200u64 {
                let rival_player = if rival == "random" {
                    Player::<Commons>::random("rival")
                } else {
                    Player::<Commons>::engine("rival", 0, 0)
                };
                let report = Arena::new(vec![
                    Player::<Commons>::engine("computer", 0, 0),
                    rival_player,
                ])
                .games(1)
                .seed(seed)
                .max_moves(200_000)
                .key("commons/goodwill")
                .run(Commons::new(seed, 2).expect("a game"));
                for p in &report.pairs {
                    first += p.wins;
                    second += p.losses;
                    draws += p.draws;
                    capped += p.capped;
                    moves += p.moves;
                    let (computer, rival) = if p.first == "computer" {
                        (p.wins, p.losses)
                    } else {
                        (p.losses, p.wins)
                    };
                    computer_wins += computer;
                    rival_wins += rival;
                }
            }
            println!(
                "computer vs {rival}: 400 games (200 seeds, both seat orders): first seat won {first}, second won {second}, drawn {draws}, capped {capped}; computer won {computer_wins}, {rival} won {rival_wins}; {:.1} actions a game",
                moves as f64 / 400.0
            );
        }
    }

    #[test]
    fn the_builder_builds_for_its_first_turns_then_scores() {
        let mut g = game(2);
        g.phase = Phase::Hire;
        g.labour = 6;
        give(&mut g, &[]);
        let b = Computer::Builder(2);
        assert_eq!(g.computer_for(b), Some(Action::Hire(Card::Assembly)));
        g.labour = 1;
        assert_eq!(g.computer_for(b), Some(Action::EndPhase));
        g.labour = 6;
        g.players[0].turns = 2;
        assert_eq!(g.computer_for(b), Some(Action::Hire(Card::Cooperative)));
        assert_eq!(g.computer_for(Computer::Rule), g.computer());
    }

    /// Builder against §6 and itself: `cargo test --release -p n3xu5-board commons_builder -- --ignored --nocapture`.
    #[test]
    #[ignore = "prints the balance numbers"]
    fn commons_builder_arena_numbers() {
        fn play(seed: u64, who: [Computer; 2], hires: &mut [[u32; 13]; 2]) -> (u32, u32, u32) {
            let mut g = Commons::new(seed, 2).expect("a game");
            for _ in 0..200_000 {
                let Some(seat) = g.to_act() else { break };
                let c = who[usize::from(seat.0)];
                let Some(a) = g.computer_for(c) else { break };
                if let Action::Hire(card) = a {
                    hires[usize::from(seat.0)][usize::from(card.id())] += 1;
                }
                g.apply(&a).expect("legal");
            }
            (g.goodwill(Seat(0)), g.goodwill(Seat(1)), g.turns(Seat(0)))
        }
        let mut matches: Vec<(String, Computer, Computer)> = Vec::new();
        for n in [4, 6, 8] {
            matches.push((
                format!("builder{n} vs rule"),
                Computer::Builder(n),
                Computer::Rule,
            ));
            matches.push((
                format!("builder{n} vs builder{n}"),
                Computer::Builder(n),
                Computer::Builder(n),
            ));
        }
        matches.push(("rule vs rule".into(), Computer::Rule, Computer::Rule));
        for (name, a, b) in matches {
            let (mut w, mut l, mut d, mut gw, mut turns, mut games) = (0, 0, 0, 0u64, 0u64, 0u64);
            let mut ha = [[0u32; 13]; 2];
            for seed in 1..=200u64 {
                for flip in [false, true] {
                    let who = if flip { [b, a] } else { [a, b] };
                    let mut h = [[0u32; 13]; 2];
                    let (g0, g1, t) = play(seed, who, &mut h);
                    let (mine, theirs) = if flip { (g1, g0) } else { (g0, g1) };
                    match mine.cmp(&theirs) {
                        std::cmp::Ordering::Greater => w += 1,
                        std::cmp::Ordering::Less => l += 1,
                        std::cmp::Ordering::Equal => d += 1,
                    }
                    gw += u64::from(mine) + u64::from(theirs);
                    turns += u64::from(t);
                    games += 1;
                    for (i, row) in h.iter().enumerate() {
                        let side = if (i == 0) != flip { 0 } else { 1 };
                        for (k, v) in row.iter().enumerate() {
                            ha[side][k] += v;
                        }
                    }
                }
            }
            println!(
                "{name}: first-named W{w} L{l} D{d}; mean goodwill/seat {:.1}; mean turns/seat {:.1}",
                gw as f64 / (2 * games) as f64,
                turns as f64 / games as f64
            );
            for (side, label) in ["first-named", "second-named"].iter().enumerate() {
                let row: Vec<String> = ALL
                    .iter()
                    .filter(|c| c.hireable())
                    .map(|c| {
                        format!(
                            "{}={:.2}",
                            c.name(),
                            f64::from(ha[side][usize::from(c.id())]) / games as f64
                        )
                    })
                    .collect();
                println!("  {label} hires/game: {}", row.join(" "));
            }
        }
    }

    #[test]
    fn costs_follow_the_table_unless_a_study_changes_them() {
        let g = game(2);
        for (i, c) in ALL.iter().enumerate() {
            assert_eq!(usize::from(c.id()), i);
            assert_eq!(g.cost(*c), c.cost());
        }
        let mut g = game(2).with_costs(&[(Card::CommonsFund, 4)]);
        assert_eq!(g.cost(Card::CommonsFund), 4);
        g.phase = Phase::Hire;
        g.labour = 4;
        give(&mut g, &[]);
        assert!(g.legal().contains(&Action::Hire(Card::CommonsFund)));
        g.apply(&Action::Hire(Card::CommonsFund))
            .expect("affordable at 4");
        assert_eq!(g.labour, 0);
    }

    /// Every card a seat holds, wherever it is, sorted.
    fn holdings(g: &Commons, seat: usize) -> Vec<Card> {
        let mut all: Vec<Card> = g.players[seat].owned().copied().collect();
        all.sort();
        all
    }

    #[test]
    fn a_deal_changes_only_what_the_seat_cannot_see() {
        let mut g = computer_game_until(5, 3, 120);
        let seat = g.to_act().expect("still going");
        let me = usize::from(seat.0);
        let mut changed = false;
        for seed in 0..20 {
            let d = g.deal(seat, &mut Rng::new(seed));
            // What the seat sees is the same.
            assert_eq!(d.view(seat), g.view(seat));
            for p in 0..3 {
                assert_eq!(
                    holdings(&d, p),
                    holdings(&g, p),
                    "seat {p} holds the same cards"
                );
                assert_eq!(d.players[p].discard, g.players[p].discard);
            }
            let mut mine = d.players[me].draw.clone();
            let mut truth = g.players[me].draw.clone();
            mine.sort();
            truth.sort();
            assert_eq!(mine, truth, "its own draw pile is the same cards");
            changed |= (0..3).any(|p| p != me && d.players[p].hand != g.players[p].hand);
        }
        assert!(changed, "other hands are dealt again");
        // The deal is a function of its seed.
        let (a, b) = (
            g.deal(seat, &mut Rng::new(7)),
            g.deal(seat, &mut Rng::new(7)),
        );
        assert_eq!(a.players[0].hand, b.players[0].hand);
        assert_eq!(a.players[1].draw, b.players[1].draw);
        // Playing on from a deal is a legal game.
        let mut d = g.deal(seat, &mut Rng::new(3));
        g = d.clone();
        for _ in 0..50_000 {
            let Some(a) = d.computer() else { break };
            d.apply(&a).expect("legal in the deal");
        }
        assert!(d.placing().is_some());
        assert!(g.placing().is_none());
    }

    /// A game the §6 computer played for `moves` actions.
    fn computer_game_until(seed: u64, seats: u8, moves: u32) -> Commons {
        let mut g = Commons::new(seed, seats).expect("a game");
        for _ in 0..moves {
            let Some(a) = g.computer() else { break };
            g.apply(&a).expect("legal");
        }
        g
    }

    #[test]
    fn the_sampler_plays_labour_first_and_then_only_legal_actions() {
        let small = Budget {
            playouts: 2,
            max_moves: 20_000,
        };
        let mut g = game(2);
        g.phase = Phase::Hire;
        give(&mut g, &[Card::Neighbour, Card::Volunteer]);
        assert_eq!(
            g.sampler_action(small, &mut Rng::new(1)),
            Some(Action::Play(0))
        );
        let mut g = computer_game_until(9, 2, 60);
        let mut rng = Rng::new(2);
        for _ in 0..12 {
            let Some(a) = g.sampler_action(small, &mut rng) else {
                break;
            };
            assert!(g.legal().contains(&a), "{a:?}");
            g.apply(&a).expect("legal");
        }
        // Same game, same seed, same choice.
        let g = computer_game_until(9, 2, 61);
        assert_eq!(
            g.sampler_action(small, &mut Rng::new(5)),
            g.sampler_action(small, &mut Rng::new(5))
        );
    }

    #[test]
    fn the_sampler_ends_the_game_when_that_wins_and_waiting_loses() {
        // One Charter left and 8 labour: hiring it ends the game with seat 0 ahead, 10 goodwill to
        // 8. Anything else leaves it to seat 1, whose cards (it can't see which are in hand, but
        // all are Tool libraries) give it 10 labour to hire the Charter next turn and win.
        let mut g = game(2);
        g.market[usize::from(Card::Charter.id())] = 1;
        g.players[1].hand = vec![Card::ToolLibrary; 5];
        g.players[1].draw.clear();
        g.players[1].discard = vec![Card::Cooperative; 2];
        let hand = std::mem::take(&mut g.players[0].hand);
        g.players[0].discard.extend(hand);
        g.phase = Phase::Hire;
        g.labour = 8;
        assert!(g.legal().len() > 3);
        let budget = Budget {
            playouts: 4,
            max_moves: 20_000,
        };
        let pick = g.sampler_action(budget, &mut Rng::new(3));
        assert_eq!(pick, Some(Action::Hire(Card::Charter)));
    }

    /// Who plays a seat in the sampling study.
    #[derive(Clone, Copy)]
    enum Who {
        Rule,
        Sampler(u32),
    }

    /// One study game: the seats' goodwill, seat 0's turns and every hire, by seat and card.
    fn study_game(
        seed: u64,
        who: [Who; 2],
        costs: &[(Card, u8)],
        hires: &mut [[u32; 13]; 2],
    ) -> (u32, u32) {
        let mut g = Commons::new(seed, 2).expect("a game").with_costs(costs);
        let mut rng = Rng::new(seed ^ 0x5a5a);
        for _ in 0..200_000 {
            let Some(seat) = g.to_act() else { break };
            let a = match who[usize::from(seat.0)] {
                Who::Rule => g.computer(),
                Who::Sampler(n) => g.sampler_action(
                    Budget {
                        playouts: n,
                        max_moves: 20_000,
                    },
                    &mut rng,
                ),
            };
            let Some(a) = a else { break };
            if let Action::Hire(card) = a {
                hires[usize::from(seat.0)][usize::from(card.id())] += 1;
            }
            g.apply(&a).expect("legal");
        }
        (g.goodwill(Seat(0)), g.goodwill(Seat(1)))
    }

    /// The sampling player against §6, and the open cost proposals of DECKBUILDER.md §10 tested
    /// with it: `cargo test --release -p n3xu5-board commons_sampler -- --ignored --nocapture`.
    /// `COMMONS_SEEDS` (default 50) sets how many seeds; each is played in both seat orders.
    #[test]
    #[ignore = "prints the balance numbers"]
    fn commons_sampler_arena_numbers() {
        let seeds: u64 = std::env::var("COMMONS_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(50);
        let playouts: u32 = std::env::var("COMMONS_PLAYOUTS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(16);
        let s = Who::Sampler(playouts);
        type Table<'a> = (&'a str, &'a [(Card, u8)], Who);
        let tables: [Table; 6] = [
            ("costs as built", &[], Who::Rule),
            ("Workshop 4 to 3", &[(Card::Workshop, 3)], Who::Rule),
            ("Mutual aid 5 to 4", &[(Card::MutualAid, 4)], Who::Rule),
            ("Mentor 4 to 3", &[(Card::Mentor, 3)], Who::Rule),
            ("Commons fund 5 to 4", &[(Card::CommonsFund, 4)], Who::Rule),
            ("costs as built, sampler against itself", &[], s),
        ];
        for (label, costs, rival) in tables {
            let started = std::time::Instant::now();
            let (mut w, mut l, mut d, mut games) = (0, 0, 0, 0u64);
            let mut by = [[0u32; 13]; 2];
            for seed in 1..=seeds {
                for flip in [false, true] {
                    let who = if flip { [rival, s] } else { [s, rival] };
                    let mut h = [[0u32; 13]; 2];
                    let (g0, g1) = study_game(seed, who, costs, &mut h);
                    let (mine, theirs) = if flip { (g1, g0) } else { (g0, g1) };
                    match mine.cmp(&theirs) {
                        std::cmp::Ordering::Greater => w += 1,
                        std::cmp::Ordering::Less => l += 1,
                        std::cmp::Ordering::Equal => d += 1,
                    }
                    games += 1;
                    for (i, row) in h.iter().enumerate() {
                        let side = if (i == 0) != flip { 0 } else { 1 };
                        for (k, v) in row.iter().enumerate() {
                            by[side][k] += v;
                        }
                    }
                }
            }
            println!(
                "{label}: sampler({playouts}), first-named, {games} games: W{w} L{l} D{d} by goodwill ({:.0}s)",
                started.elapsed().as_secs_f64()
            );
            for (side, who) in ["sampler", "rival"].iter().enumerate() {
                let row: Vec<String> = ALL
                    .iter()
                    .filter(|c| c.hireable())
                    .map(|c| {
                        format!(
                            "{}={:.2}",
                            c.name(),
                            f64::from(by[side][usize::from(c.id())]) / games as f64
                        )
                    })
                    .collect();
                println!("  {who} hires/game: {}", row.join(" "));
            }
        }
    }
}
