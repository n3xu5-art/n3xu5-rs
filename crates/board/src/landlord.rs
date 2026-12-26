//! Lizzie J. Magie's landlord game, from US patent 748,626 of January 5, 1904, and nothing later
//! (`docs/design/LANDLORDS-GAME.md`: the text, the board, and every reading taken where the text
//! leaves room). Two to four seats go round forty spaces five times, buying lots and paying rent;
//! the most wealth at the end wins.
//!
//! The game is a pure function of its seed and the actions taken: the lot tickets and every throw
//! come from one [`Rng`], at the moment they are drawn or thrown. Nothing is hidden. Money only
//! ever moves, between the players and the four boxes in the middle of the board ([`Purse`]), so
//! the total never changes.

use crate::Rng;
use crate::deck::Illegal;
use crate::play::Play;
use crate::seat::{Placing, Seat};

pub const MIN_SEATS: u8 = 2;
/// The patent's game has four pairs of dice, four boxes to shake them in and four checkers.
pub const MAX_SEATS: u8 = 4;
/// The most times round a game may be set up for.
pub const MAX_LAPS: u8 = 9;
/// Our own stop, for a game somebody can't or won't finish.
pub const ROUND_LIMIT: u32 = 300;
/// The longest link text [`decode`] reads, in bytes.
pub const MAX_LINK: usize = 20_000;

pub const WAGES: i64 = 100;
pub const LEGACY: i64 = 100;
/// The fare, the tax on a necessity and a franchise's charge.
pub const FIVE: i64 = 5;
pub const FINE: i64 = 50;
pub const LUXURY: i64 = 50;
/// What a luxury counts at the end.
pub const LUXURY_COUNTS: i64 = 60;
/// One note at the Bank, what it costs each time wages are paid, and the lots it needs behind it.
pub const NOTE: i64 = 100;
pub const INTEREST: i64 = 5;
pub const SECURITY: i64 = 110;
/// Lot tickets drawn before the game begins.
pub const TICKETS: usize = 12;

/// How many spaces the board has.
pub const SPACES: u8 = 40;
/// The corner in front of the jail: where a prisoner's checker waits, and counts from.
pub const JAIL: u8 = 10;
/// The corner the poorhouse shares with the public park.
pub const POORHOUSE: u8 = 20;
/// The railroads are ten spaces apart, so a pass is ten spaces.
const PASS: u8 = 10;
/// What the computer likes to keep in hand.
const RESERVE: i64 = 50;

/// What a space is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    /// The beginning point.
    MotherEarth,
    /// Lots 1 to 22: the rent in dollars is the number, and the price ten times that.
    Lot(u8),
    Necessity(&'static str),
    NoTrespassing(&'static str),
    Railroad,
    Luxury,
    Franchise(&'static str),
    PublicPark,
    Legacy,
}

use Space::{
    Franchise, Legacy, Lot, Luxury, MotherEarth, Necessity, NoTrespassing, PublicPark, Railroad,
};

/// The patent's Fig. 1, from the beginning point on, the way the lot numbers run.
#[rustfmt::skip]
pub const BOARD: [Space; SPACES as usize] = [
    MotherEarth,
    Lot(1), Necessity("Bread"), Lot(2), NoTrespassing("No trespassing"), Railroad, Lot(3), Lot(4), Luxury, Lot(5),
    Necessity("Coal"),
    Lot(6), Lot(7), Franchise("Light franchise"), Lot(8), Railroad, Lot(9), Necessity("Shelter"), Lot(10), Lot(11),
    PublicPark,
    Lot(12), Luxury, Lot(13), Lot(14), Railroad, Lot(15), Franchise("Water franchise"), Lot(16), Lot(17),
    NoTrespassing("Lord Blueblood's land"),
    Lot(18), Necessity("Clothing"), Lot(19), Lot(20), Railroad, Lot(21), Legacy, Lot(22), Luxury,
];

/// The space at `at`, counting round the board as often as it takes.
pub fn space(at: u8) -> Space {
    BOARD[usize::from(at % SPACES)]
}

impl Space {
    /// What a lot sells for; 0 for anything else.
    pub fn price(self) -> i64 {
        self.rent() * 10
    }

    /// What a lot rents for; 0 for anything else.
    pub fn rent(self) -> i64 {
        match self {
            Lot(n) => i64::from(n),
            _ => 0,
        }
    }

    pub fn name(self) -> String {
        match self {
            MotherEarth => "Mother Earth".into(),
            Lot(n) => format!("Lot {n}"),
            Railroad => "Railroad".into(),
            Luxury => "Luxury".into(),
            PublicPark => "Public park".into(),
            Legacy => "Legacy".into(),
            Necessity(name) | NoTrespassing(name) | Franchise(name) => name.into(),
        }
    }
}

/// What the players agree on before they start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setup {
    /// Draw lot tickets and start with $500, or start with $100 and buy lots as you come to them.
    pub tickets: bool,
    /// Times around the board, 1 to [`MAX_LAPS`]. The patent plays five.
    pub laps: u8,
}

impl Setup {
    /// The patent's main game.
    pub const PATENT: Setup = Setup {
        tickets: true,
        laps: 5,
    };

    /// `tickets5`, `open3`: [`Setup::from_name`] reads it back.
    pub fn name(self) -> String {
        let how = if self.tickets { "tickets" } else { "open" };
        format!("{how}{}", self.laps)
    }

    pub fn from_name(name: &str) -> Option<Setup> {
        let tickets = name.starts_with("tickets");
        let laps = name.strip_prefix(if tickets { "tickets" } else { "open" })?;
        let [laps @ b'1'..=b'9'] = laps.as_bytes() else {
            return None;
        };
        Some(Setup {
            tickets,
            laps: laps - b'0',
        })
    }

    /// What each player starts with.
    pub fn cash(self) -> i64 {
        if self.tickets { 500 } else { 100 }
    }
}

/// Who holds money: a player, or one of the four boxes in the middle of the board. A box can go
/// below nothing, because the game never runs out of money.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purse {
    Player(Seat),
    Bank,
    Wages,
    Treasury,
    Railroad,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Player {
    pub cash: i64,
    /// The space the checker stands on.
    pub at: u8,
    /// Times around, up to the game's own number.
    pub laps: u8,
    /// Bank notes owed, [`NOTE`] dollars each.
    pub notes: i64,
    pub luxuries: i64,
    /// Legacy tickets: they count nothing at the end.
    pub legacies: i64,
    pub jailed: bool,
    pub poor: bool,
}

/// How a throw is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    /// Against the numbers, once you've been around enough times and owe nothing.
    pub back: bool,
    /// Use the pass a double gives, from the first railroad on the way to the next one.
    pub pass: bool,
}

/// Where a throw ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub to: u8,
    /// It reaches or passes the beginning point, for wages.
    pub around: bool,
    /// The lot the throw came to, when two checkers there make this one stop short of it.
    pub full: Option<u8>,
}

/// What the seat to act has to decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Before the game: buy the lot on the ticket drawn (a space), or put it back.
    Ticket(u8),
    /// Throw, or see the Bank first, or pay the fine.
    Throw,
    /// Both dice are down, and there is more than one way to move them.
    Move(u8, u8),
    /// Standing on a lot nobody owns: buy it, or pay the rent.
    Lot,
    /// The throw would end on a luxury: buy it, or lose the move and stay.
    Luxury(Step),
    Over,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Throw,
    PayFine,
    /// Take one note from the Bank.
    Borrow,
    /// Give one back.
    Repay,
    Move(Way),
    Buy,
    /// Put the ticket back, rent the lot, or leave the luxury.
    Decline,
}

/// Something the last action did, in order, for the page to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    Threw(u8, u8),
    /// Two checkers stand on this lot, so the next move stops short of it.
    Full(u8),
    /// The checker came to stand on this space.
    Moved(u8),
    Paid {
        from: Purse,
        to: Purse,
        amount: i64,
    },
    /// The lot at this space is theirs.
    Bought(u8),
    /// The franchise at this space is theirs.
    Charter(u8),
    /// The luxury wasn't bought, so the checker stays where it was.
    LostMove,
    ToJail,
    /// A double opened the jail.
    Released,
    ToPoorhouse,
    /// The throw didn't get them out of jail or the poorhouse.
    Stayed,
}

/// A game in progress or finished.
#[derive(Debug, Clone, PartialEq)]
pub struct Landlord {
    seed: u64,
    setup: Setup,
    rng: Rng,
    players: Vec<Player>,
    /// Who owns each space: only lots and franchises are ever owned.
    owner: [Option<Seat>; SPACES as usize],
    /// The Bank, the wages, the public treasury and the railroad, since the start.
    boxes: [i64; 4],
    /// Tickets still to decide on, the next one last: whose, and the space.
    tickets: Vec<(Seat, u8)>,
    turn: Seat,
    phase: Phase,
    /// Counted from 1.
    round: u32,
    /// What this turn's business at the Bank was. Borrowing and repaying in one turn is refused:
    /// it changes nothing and could go on forever.
    banked: Option<Action>,
    notes: Vec<Note>,
    placing: Option<Placing>,
}

impl Landlord {
    /// A new game: the seed draws the lot tickets. Refuses a seat count outside 2 to 4.
    pub fn new(seed: u64, setup: Setup, seats: u8) -> Result<Landlord, Illegal> {
        if !(MIN_SEATS..=MAX_SEATS).contains(&seats) {
            return Err(Illegal("two to four seats"));
        }
        if !(1..=MAX_LAPS).contains(&setup.laps) {
            return Err(Illegal("one to nine times around"));
        }
        let player = Player {
            cash: setup.cash(),
            ..Player::default()
        };
        let mut game = Landlord {
            seed,
            setup,
            rng: Rng::new(seed),
            players: vec![player; usize::from(seats)],
            owner: [None; SPACES as usize],
            boxes: [0; 4],
            tickets: Vec::new(),
            turn: Seat(0),
            phase: Phase::Throw,
            round: 1,
            banked: None,
            notes: Vec::new(),
            placing: None,
        };
        if setup.tickets {
            let mut lots: Vec<u8> = (0..SPACES).filter(|&s| space(s).rent() > 0).collect();
            game.rng.shuffle(&mut lots);
            let drawn = (0..seats).cycle().map(Seat).zip(lots).take(TICKETS);
            game.tickets = drawn.collect();
            // Each player decides on all of theirs in one go, so nobody waits for the others twice.
            game.tickets.sort_by_key(|&(seat, _)| seat);
            game.tickets.reverse();
            game.next_ticket();
        }
        Ok(game)
    }

    // ---- reading the state ------------------------------------------------------------

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn setup(&self) -> Setup {
        self.setup
    }

    pub fn round(&self) -> u32 {
        self.round
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The players, in seat order.
    pub fn players(&self) -> &[Player] {
        &self.players
    }

    /// Who owns the lot or franchise at `at`.
    pub fn owner(&self, at: u8) -> Option<Seat> {
        self.owner.get(usize::from(at)).copied().flatten()
    }

    /// The tickets a seat has still to decide on, as spaces, the next one first.
    pub fn tickets(&self, seat: Seat) -> Vec<u8> {
        let left = self.tickets.iter().rev();
        left.filter(|t| t.0 == seat).map(|t| t.1).collect()
    }

    /// What the last action did, in order.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// What's in a purse. A box holds what it took less what it gave, so it may be below nothing.
    pub fn purse(&self, purse: Purse) -> i64 {
        match purse {
            Purse::Player(s) => self.players.get(usize::from(s.0)).map_or(0, |p| p.cash),
            Purse::Bank => self.boxes[0],
            Purse::Wages => self.boxes[1],
            Purse::Treasury => self.boxes[2],
            Purse::Railroad => self.boxes[3],
        }
    }

    /// The value of a seat's lots, at the price on the board.
    pub fn lots(&self, seat: Seat) -> i64 {
        let owned = BOARD.iter().zip(&self.owner);
        owned
            .filter(|(_, o)| **o == Some(seat))
            .map(|(s, _)| s.price())
            .sum()
    }

    /// Everything a seat is worth, as the counting up has it: lots, cash and luxuries, less what
    /// it owes the Bank.
    pub fn worth(&self, seat: Seat) -> i64 {
        let Some(p) = self.players.get(usize::from(seat.0)) else {
            return 0;
        };
        self.lots(seat) + p.cash + p.luxuries * LUXURY_COUNTS - p.notes * NOTE
    }

    /// How many more notes the Bank would take from a seat, on the lots it owns.
    pub fn credit(&self, seat: Seat) -> i64 {
        let owed = self.players.get(usize::from(seat.0)).map_or(0, |p| p.notes);
        (self.lots(seat) / SECURITY - owed).max(0)
    }

    /// Nobody is ever out of this game: every seat plays to the end.
    pub fn alive(&self, seat: Seat) -> bool {
        usize::from(seat.0) < self.players.len()
    }

    /// Every throw from here on comes from `seed`, whatever was thrown before.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
    }

    /// Where moving the dice on the table `way` would end, for the seat to act.
    pub fn step(&self, way: Way) -> Option<Step> {
        match self.phase {
            Phase::Move(a, b) => Some(self.step_of(a + b, way)),
            _ => None,
        }
    }

    // ---- the seat to act --------------------------------------------------------------

    fn me(&self) -> &Player {
        &self.players[usize::from(self.turn.0)]
    }

    fn me_mut(&mut self) -> &mut Player {
        &mut self.players[usize::from(self.turn.0)]
    }

    /// Whether the seat has been around as often as the game goes.
    fn home(&self) -> bool {
        self.me().laps >= self.setup.laps
    }

    /// The first other checker on a lot, and whether there are two.
    fn sharing(&self, at: u8) -> (Option<Seat>, bool) {
        let mut there = (0..)
            .map(Seat)
            .zip(&self.players)
            .filter(|(s, p)| *s != self.turn && p.at == at)
            .map(|(s, _)| s);
        (there.next(), there.next().is_some())
    }

    fn step_of(&self, throw: u8, way: Way) -> Step {
        let at = self.me().at;
        let mut count = throw + if way.pass { PASS } else { 0 };
        let mut full = None;
        loop {
            let to = if way.back {
                (at + SPACES - count) % SPACES
            } else {
                (at + count) % SPACES
            };
            // A lot holds two: a third stops one space short.
            if count > 0 && space(to).rent() > 0 && self.sharing(to).1 {
                full.get_or_insert(to);
                count -= 1;
                continue;
            }
            let around = !way.back && at + count >= SPACES && !self.home();
            return Step { to, around, full };
        }
    }

    /// The ways to move a throw. In the poorhouse, only those the seat can pay for.
    fn ways(&self, a: u8, b: u8) -> Vec<Way> {
        let (at, throw) = (self.me().at, a + b);
        let backs: &[bool] = if self.home() && self.me().notes == 0 {
            &[false, true]
        } else {
            &[false]
        };
        let mut out = Vec::new();
        for &back in backs {
            let goes_by = |n: u8| {
                let by = if back { at + SPACES - n } else { at + n };
                space(by) == Railroad
            };
            out.push(Way { back, pass: false });
            if a == b && (1..throw).any(goes_by) {
                out.push(Way { back, pass: true });
            }
        }
        out.retain(|&way| !self.me().poor || self.can_afford(self.step_of(throw, way)));
        out
    }

    /// The seat's cash once it has been paid for this step's time around.
    pub fn cash_after(&self, step: Step) -> i64 {
        let me = self.me();
        let wages = if step.around {
            WAGES - me.notes * INTEREST
        } else {
            0
        };
        (me.cash + wages).max(0)
    }

    /// Whether this step takes the last player around for the last time, which ends the game.
    pub fn last(&self, step: Step) -> bool {
        let short: u32 = self
            .players
            .iter()
            .map(|p| u32::from(self.setup.laps - p.laps))
            .sum();
        step.around && short == 1
    }

    /// Whom stopping at `at` pays, and how much, for the seat to act.
    pub fn bill(&self, at: u8) -> (Purse, i64) {
        let owner = self.owner(at);
        if owner == Some(self.turn) {
            return (Purse::Bank, 0);
        }
        match space(at) {
            // The second on a lot pays the first half the rent, and the odd dollar with it.
            s @ Lot(_) => match (self.sharing(at).0, owner) {
                (Some(first), _) => (Purse::Player(first), (s.rent() + 1) / 2),
                (None, Some(owner)) => (Purse::Player(owner), s.rent()),
                (None, None) => (Purse::Treasury, s.rent()),
            },
            Necessity(_) => (Purse::Treasury, FIVE),
            Railroad => (Purse::Railroad, FIVE),
            Franchise(_) => owner.map_or((Purse::Bank, 0), |o| (Purse::Player(o), FIVE)),
            Luxury => (Purse::Treasury, LUXURY),
            _ => (Purse::Bank, 0),
        }
    }

    fn can_afford(&self, step: Step) -> bool {
        self.last(step)
            || self.bill(step.to).1 <= self.cash_after(step) + self.credit(self.turn) * NOTE
    }

    // ---- what actions do --------------------------------------------------------------

    fn pay(&mut self, from: Purse, to: Purse, amount: i64) {
        if amount == 0 {
            return;
        }
        for (purse, by) in [(from, -amount), (to, amount)] {
            let held = match purse {
                Purse::Player(s) => match self.players.get_mut(usize::from(s.0)) {
                    Some(p) => &mut p.cash,
                    None => continue,
                },
                Purse::Bank => &mut self.boxes[0],
                Purse::Wages => &mut self.boxes[1],
                Purse::Treasury => &mut self.boxes[2],
                Purse::Railroad => &mut self.boxes[3],
            };
            *held += by;
        }
        self.notes.push(Note::Paid { from, to, amount });
    }

    fn borrow(&mut self) {
        self.me_mut().notes += 1;
        self.pay(Purse::Bank, Purse::Player(self.turn), NOTE);
    }

    /// Pay a bill, borrowing for it if there's no other way; with no way at all, the poorhouse.
    fn charge(&mut self, (to, amount): (Purse, i64)) {
        while self.me().cash < amount && self.credit(self.turn) > 0 {
            self.borrow();
        }
        if self.me().cash < amount {
            let me = self.me_mut();
            me.at = POORHOUSE;
            me.poor = true;
            self.notes.push(Note::ToPoorhouse);
        } else {
            self.pay(Purse::Player(self.turn), to, amount);
        }
        self.end_turn();
    }

    fn buy(&mut self, at: u8) {
        self.pay(Purse::Player(self.turn), Purse::Treasury, space(at).price());
        self.owner[usize::from(at)] = Some(self.turn);
        self.notes.push(Note::Bought(at));
    }

    fn next_ticket(&mut self) {
        (self.turn, self.phase) = match self.tickets.last() {
            Some(&(seat, at)) => (seat, Phase::Ticket(at)),
            None => (Seat(0), Phase::Throw),
        };
    }

    fn end_turn(&mut self) {
        self.phase = Phase::Throw;
        self.banked = None;
        self.turn.0 += 1;
        if !self.alive(self.turn) {
            self.turn = Seat(0);
            self.round += 1;
            if self.round > ROUND_LIMIT {
                self.count_up();
            }
        }
    }

    fn count_up(&mut self) {
        self.phase = Phase::Over;
        let mut seats: Vec<Seat> = (0..self.seats()).map(Seat).collect();
        seats.sort_by_key(|&s| std::cmp::Reverse(self.worth(s)));
        let ranks = seats.chunk_by(|&a, &b| self.worth(a) == self.worth(b));
        self.placing = Some(Placing::ranked(ranks.map(<[Seat]>::to_vec).collect()));
    }

    fn thrown(&mut self, a: u8, b: u8) {
        self.notes.push(Note::Threw(a, b));
        if self.me().jailed && a == b {
            self.me_mut().jailed = false;
            self.notes.push(Note::Released);
        }
        if self.me().jailed {
            return self.stay(Note::Stayed);
        }
        match self.ways(a, b)[..] {
            [] => self.stay(Note::Stayed),
            [only] => self.go(self.step_of(a + b, only)),
            _ => self.phase = Phase::Move(a, b),
        }
    }

    fn stay(&mut self, why: Note) {
        self.notes.push(why);
        self.end_turn();
    }

    fn go(&mut self, step: Step) {
        // A luxury is decided on before the checker moves, so leaving it leaves nothing to undo.
        if space(step.to) != Luxury || self.last(step) {
            self.arrive(step);
        } else if self.can_afford(step) {
            self.phase = Phase::Luxury(step);
        } else {
            self.stay(Note::LostMove);
        }
    }

    fn arrive(&mut self, step: Step) {
        let ends = self.last(step);
        let me = self.me_mut();
        me.at = step.to;
        me.poor = false;
        self.notes.extend(step.full.map(Note::Full));
        self.notes.push(Note::Moved(step.to));
        if step.around {
            self.me_mut().laps += 1;
            self.pay(Purse::Wages, Purse::Player(self.turn), WAGES);
            let interest = (self.me().notes * INTEREST).min(self.me().cash);
            self.pay(Purse::Player(self.turn), Purse::Bank, interest);
        }
        if ends {
            return self.count_up();
        }
        match space(step.to) {
            Lot(_) if self.owner(step.to).is_none() => {
                let reach = self.me().cash + self.credit(self.turn) * NOTE;
                if reach >= space(step.to).price() {
                    self.phase = Phase::Lot;
                    return;
                }
            }
            Franchise(_) if self.owner(step.to).is_none() => {
                self.owner[usize::from(step.to)] = Some(self.turn);
                self.notes.push(Note::Charter(step.to));
            }
            NoTrespassing(_) => {
                let me = self.me_mut();
                me.at = JAIL;
                me.jailed = true;
                self.notes.push(Note::ToJail);
            }
            Legacy => {
                self.me_mut().legacies += 1;
                self.pay(Purse::Bank, Purse::Player(self.turn), LEGACY);
            }
            Luxury => self.me_mut().luxuries += 1,
            _ => {}
        }
        // The space itself, not where the checker stands now: jail charges nothing to enter.
        self.charge(self.bill(step.to));
    }

    // ---- the greedy computer ----------------------------------------------------------

    fn greedy(&self) -> Option<Action> {
        let legal = self.legal();
        let can = |a| legal.contains(&a);
        Some(match self.phase {
            Phase::Over => return None,
            // Lots keep their price and earn rent, so buy; but start the game with something.
            Phase::Ticket(at) if self.me().cash < space(at).price() + RESERVE => Action::Decline,
            // Everyone goes round as often as everyone else, so jail costs time and nothing more.
            Phase::Throw
                if can(Action::Repay) && (self.home() || self.me().cash >= NOTE + RESERVE) =>
            {
                Action::Repay
            }
            Phase::Throw => Action::Throw,
            Phase::Move(..) => {
                let worth = |a: &Action| {
                    let mut g = self.clone();
                    let _ = g.apply(a);
                    while g.turn == self.turn && matches!(g.phase, Phase::Lot | Phase::Luxury(_)) {
                        let Some(next) = g.greedy() else { break };
                        let _ = g.apply(&next);
                    }
                    g.worth(self.turn)
                };
                // The first of the best: forward before back, and on foot before a pass.
                *legal.iter().rev().max_by_key(|a| worth(a))?
            }
            _ if can(Action::Buy) => Action::Buy,
            _ => Action::Decline,
        })
    }
}

impl Play for Landlord {
    type Action = Action;
    type View = Landlord;

    fn seats(&self) -> u8 {
        u8::try_from(self.players.len()).unwrap_or(MAX_SEATS)
    }

    fn to_act(&self) -> Option<Seat> {
        (self.phase != Phase::Over).then_some(self.turn)
    }

    fn legal(&self) -> Vec<Action> {
        let me = self.me();
        let more = self.credit(self.turn) > 0 && self.banked != Some(Action::Repay);
        let mut out = Vec::new();
        let mut offer = |a, when| {
            if when {
                out.push(a);
            }
        };
        match self.phase {
            Phase::Over => {}
            Phase::Ticket(at) => {
                offer(Action::Buy, me.cash >= space(at).price());
                offer(Action::Decline, true);
            }
            Phase::Throw => {
                offer(Action::Throw, true);
                offer(Action::PayFine, me.jailed && me.cash >= FINE);
                offer(Action::Borrow, more);
                offer(
                    Action::Repay,
                    me.notes > 0 && me.cash >= NOTE && self.banked != Some(Action::Borrow),
                );
            }
            Phase::Move(a, b) => out.extend(self.ways(a, b).into_iter().map(Action::Move)),
            Phase::Lot | Phase::Luxury(_) => {
                let affords = match self.phase {
                    Phase::Luxury(step) => self.cash_after(step) >= LUXURY,
                    _ => me.cash >= space(me.at).price(),
                };
                offer(Action::Buy, affords);
                offer(Action::Decline, true);
                offer(Action::Borrow, !affords && more);
            }
        }
        out
    }

    fn apply(&mut self, a: &Action) -> Result<(), Illegal> {
        if !self.legal().contains(a) {
            return Err(Illegal(match self.phase {
                Phase::Over => "the game is over",
                Phase::Ticket(_) => "buy the lot on the ticket, or put it back",
                Phase::Throw => "throw the dice, or do what you can afford first",
                Phase::Move(..) => "you can't move that way",
                Phase::Lot => "buy the lot or rent it",
                Phase::Luxury(_) => "buy the luxury or leave it",
            }));
        }
        self.notes.clear();
        match (*a, self.phase) {
            (Action::Throw, _) => {
                // A die is 1 to 6.
                let (a, b) = (self.rng.die(6) as u8, self.rng.die(6) as u8);
                self.thrown(a, b);
            }
            (Action::PayFine, _) => {
                self.me_mut().jailed = false;
                self.pay(Purse::Player(self.turn), Purse::Treasury, FINE);
            }
            (Action::Borrow, _) => {
                self.borrow();
                self.banked = Some(Action::Borrow);
            }
            (Action::Repay, _) => {
                self.me_mut().notes -= 1;
                self.pay(Purse::Player(self.turn), Purse::Bank, NOTE);
                self.banked = Some(Action::Repay);
            }
            (Action::Move(way), Phase::Move(a, b)) => self.go(self.step_of(a + b, way)),
            (_, Phase::Ticket(at)) => {
                if *a == Action::Buy {
                    self.buy(at);
                }
                self.tickets.pop();
                self.next_ticket();
            }
            (Action::Buy, Phase::Luxury(step)) => self.arrive(step),
            (_, Phase::Luxury(_)) => self.stay(Note::LostMove),
            (Action::Buy, _) => {
                self.buy(self.me().at);
                self.end_turn();
            }
            _ => self.charge(self.bill(self.me().at)),
        }
        Ok(())
    }

    fn view(&self, _seat: Seat) -> Landlord {
        self.clone()
    }

    fn placing(&self) -> Option<Placing> {
        self.placing.clone()
    }

    /// The greedy computer; it doesn't search, so depth and budget are ignored.
    fn engine_action(&self, _depth: u32, _budget: u32) -> Option<Action> {
        self.greedy()
    }
}

// ---------------------------------------------------------------------------------------------
// Links

/// Every action there is, with its letter.
const LETTERS: [(u8, Action); 10] = {
    const fn way(back: bool, pass: bool) -> Action {
        Action::Move(Way { back, pass })
    }
    [
        (b't', Action::Throw),
        (b'f', Action::PayFine),
        (b'l', Action::Borrow),
        (b'r', Action::Repay),
        (b'b', Action::Buy),
        (b'n', Action::Decline),
        (b'w', way(false, false)),
        (b'W', way(false, true)),
        (b'v', way(true, false)),
        (b'V', way(true, true)),
    ]
};

/// An action as one letter: `t` throw, `f` pay the fine, `l` borrow, `r` repay, `b` buy, `n` leave it, or a
/// way to move: `w` forward and `v` back, as capitals with the railroad's pass.
pub fn encode_action(a: &Action) -> String {
    let found = LETTERS.iter().find(|(_, action)| action == a);
    found.map_or('-', |&(c, _)| char::from(c)).into()
}

/// Read actions from text made by [`encode_action`].
pub fn decode_actions(s: &str) -> Result<Vec<Action>, Illegal> {
    let read = |b| LETTERS.iter().find(|(c, _)| *c == b).map(|&(_, a)| a);
    s.bytes()
        .map(|b| read(b).ok_or(Illegal("not a move")))
        .collect()
}

/// `<seed as 16 lowercase hex>.<setup>.<seats>.<the human's actions>`.
pub fn encode(seed: u64, setup: Setup, seats: u8, actions: &[Action]) -> String {
    let actions: String = actions.iter().map(encode_action).collect();
    format!("{seed:016x}.{}.{seats}.{actions}", setup.name())
}

/// What a link holds.
pub type Link = (u64, Setup, u8, Vec<Action>);

pub fn decode(s: &str) -> Result<Link, Illegal> {
    if s.len() > MAX_LINK {
        return Err(Illegal("the link is too long"));
    }
    let parts: Vec<&str> = s.split('.').collect();
    let [seed, setup, seats, actions] = parts[..] else {
        return Err(Illegal("not a game link"));
    };
    if seed.len() != 16 || !seed.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Illegal("bad seed"));
    }
    let seed = u64::from_str_radix(seed, 16).map_err(|_| Illegal("bad seed"))?;
    let setup = Setup::from_name(setup).ok_or(Illegal("no such setup"))?;
    let [seats @ b'0'..=b'9'] = seats.as_bytes() else {
        return Err(Illegal("bad seat count"));
    };
    Ok((seed, setup, seats - b'0', decode_actions(actions)?))
}

/// Decode `s` and play it: seat 0 takes each action in turn, the computers answer, and the first
/// illegal action is refused. The game comes back with seat 0 to act, or over.
pub fn replay(s: &str) -> Result<Landlord, Illegal> {
    replay_each(s, |_, _, _| {})
}

/// [`replay`], showing every action to `each` as (before, action, after).
pub fn replay_each(
    s: &str,
    mut each: impl FnMut(&Landlord, &Action, &Landlord),
) -> Result<Landlord, Illegal> {
    let (seed, setup, seats, actions) = decode(s)?;
    let mut game = Landlord::new(seed, setup, seats)?;
    let mut mine = actions.iter().copied();
    loop {
        let next = match game.to_act() {
            Some(Seat(0)) => mine.next(),
            Some(_) => game.greedy(),
            None if mine.next().is_some() => return Err(Illegal("the game is over")),
            None => None,
        };
        let Some(a) = next else {
            return Ok(game);
        };
        let before = game.clone();
        game.apply(&a)?;
        each(&before, &a, &game);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P0: Purse = Purse::Player(Seat(0));
    const P1: Purse = Purse::Player(Seat(1));
    const ON: Action = Action::Move(Way {
        back: false,
        pass: false,
    });
    const RIDE: Action = Action::Move(Way {
        back: false,
        pass: true,
    });
    const BACK: Action = Action::Move(Way {
        back: true,
        pass: false,
    });
    const BACK_RIDE: Action = Action::Move(Way {
        back: true,
        pass: true,
    });
    const OPEN: Setup = Setup {
        tickets: false,
        laps: 5,
    };

    /// A game with no tickets, seat 0 to throw from `at` with `cash`; the others wait at the start.
    fn from(at: u8, cash: i64) -> Landlord {
        let mut g = Landlord::new(1, OPEN, 4).expect("a game");
        g.players[0].at = at;
        g.players[0].cash = cash;
        g
    }

    /// The space a lot is on.
    fn lot(n: u8) -> u8 {
        (0..SPACES)
            .find(|&s| space(s) == Lot(n))
            .expect("a lot of the board")
    }

    fn give(g: &mut Landlord, seat: u8, lots: &[u8]) {
        for &n in lots {
            g.owner[usize::from(lot(n))] = Some(Seat(seat));
        }
    }

    /// Seat 0 throws these dice; the notes say what came of it.
    fn throw(g: &mut Landlord, a: u8, b: u8) -> Vec<Note> {
        assert_eq!((g.turn, g.phase), (Seat(0), Phase::Throw));
        g.notes.clear();
        g.thrown(a, b);
        g.notes.clone()
    }

    fn act(g: &mut Landlord, a: Action) {
        g.apply(&a).expect("legal");
    }

    fn paid(from: Purse, to: Purse, amount: i64) -> Note {
        Note::Paid { from, to, amount }
    }

    /// All the money there is: it starts as the players' and only moves.
    fn money(g: &Landlord) -> i64 {
        g.players.iter().map(|p| p.cash).sum::<i64>() + g.boxes.iter().sum::<i64>()
    }

    // ---- the board ------------------------------------------------------------------------

    #[test]
    fn the_board_is_the_patents() {
        let lots: Vec<Space> = BOARD.into_iter().filter(|s| s.rent() > 0).collect();
        assert_eq!(lots, (1..=22).map(Lot).collect::<Vec<_>>(), "in order");
        assert_eq!((Lot(1).rent(), Lot(1).price()), (1, 10));
        assert_eq!((Lot(22).rent(), Lot(22).price()), (22, 220));
        let at = |want: Space| {
            (0..SPACES)
                .filter(|&s| space(s) == want)
                .collect::<Vec<_>>()
        };
        assert_eq!(at(MotherEarth), [0]);
        assert_eq!(at(Railroad), [5, 15, 25, 35]);
        assert_eq!(at(Luxury), [8, 22, 39]);
        assert_eq!(at(Legacy), [37]);
        assert_eq!(at(PublicPark), [POORHOUSE]);
        assert_eq!(space(JAIL), Necessity("Coal"));
        let count = |f: fn(&Space) -> bool| BOARD.iter().filter(|s| f(s)).count();
        assert_eq!(count(|s| matches!(s, Necessity(_))), 4);
        assert_eq!(count(|s| matches!(s, Franchise(_))), 2);
        assert_eq!(count(|s| matches!(s, NoTrespassing(_))), 2);
        for s in BOARD {
            assert!(!s.name().is_empty());
            assert_eq!(s.price(), s.rent() * 10);
        }
        assert_eq!(space(SPACES + 3), space(3), "it goes round");
    }

    // ---- before the game -------------------------------------------------------------------

    #[test]
    fn twelve_different_tickets_are_drawn_and_each_player_decides_on_their_own() {
        for seats in 2..=4u8 {
            let mut g = Landlord::new(7, Setup::PATENT, seats).expect("a game");
            assert!(g.players().iter().all(|p| p.cash == 500 && p.at == 0));
            let mut drawn: Vec<u8> = (0..seats).flat_map(|s| g.tickets(Seat(s))).collect();
            assert!(drawn.iter().all(|&at| space(at).rent() > 0));
            drawn.sort_unstable();
            drawn.dedup();
            assert_eq!(drawn.len(), TICKETS);
            for s in 0..seats {
                let mine = g.tickets(Seat(s));
                assert_eq!(mine.len(), TICKETS / usize::from(seats));
                for at in mine {
                    assert_eq!((g.to_act(), g.phase()), (Some(Seat(s)), Phase::Ticket(at)));
                    act(&mut g, Action::Decline);
                    assert_eq!(g.owner(at), None);
                }
            }
            assert_eq!((g.to_act(), g.phase()), (Some(Seat(0)), Phase::Throw));
            assert!(g.players().iter().all(|p| p.cash == 500), "no rent for it");
        }
    }

    #[test]
    fn a_ticket_buys_its_lot_at_the_price_on_the_board() {
        let mut g = Landlord::new(7, Setup::PATENT, 2).expect("a game");
        let at = g.tickets(Seat(0))[0];
        act(&mut g, Action::Buy);
        assert_eq!(g.owner(at), Some(Seat(0)));
        assert_eq!(g.purse(P0), 500 - space(at).price());
        assert_eq!(g.purse(Purse::Treasury), space(at).price());
        assert_eq!(
            g.notes(),
            [
                paid(P0, Purse::Treasury, space(at).price()),
                Note::Bought(at)
            ]
        );
        // One that costs more than what's left can only go back; the Bank isn't open yet.
        g.players[0].cash = 5;
        assert_eq!(g.legal(), [Action::Decline]);
    }

    #[test]
    fn without_tickets_each_player_starts_with_a_hundred_dollars() {
        let g = Landlord::new(7, OPEN, 3).expect("a game");
        assert_eq!((g.to_act(), g.phase()), (Some(Seat(0)), Phase::Throw));
        assert!(g.players().iter().all(|p| p.cash == 100));
        assert!((0..3).all(|s| g.tickets(Seat(s)).is_empty()));
    }

    #[test]
    fn two_to_four_play_one_to_nine_times_around() {
        for seats in [0, 1, 5, 6, 255] {
            assert!(Landlord::new(1, Setup::PATENT, seats).is_err(), "{seats}");
        }
        for laps in [0, 10, 255] {
            assert!(
                Landlord::new(
                    1,
                    Setup {
                        tickets: true,
                        laps
                    },
                    2
                )
                .is_err()
            );
        }
        for tickets in [true, false] {
            for laps in 1..=9 {
                let setup = Setup { tickets, laps };
                assert!(Landlord::new(1, setup, 2).is_ok());
                assert_eq!(Setup::from_name(&setup.name()), Some(setup));
            }
        }
        assert_eq!(Setup::PATENT.name(), "tickets5");
        for bad in [
            "", "tickets", "tickets0", "open10", "open05", "Open5", "5", "opené",
        ] {
            assert_eq!(Setup::from_name(bad), None, "{bad}");
        }
    }

    // ---- lots and rent --------------------------------------------------------------------

    #[test]
    fn a_lot_for_sale_is_bought_or_rented() {
        let mut g = from(0, 100);
        throw(&mut g, 2, 4);
        assert_eq!(g.phase(), Phase::Lot);
        assert_eq!(g.legal(), [Action::Buy, Action::Decline]);
        let mut rents = g.clone();
        act(&mut g, Action::Buy);
        assert_eq!((g.owner(lot(3)), g.purse(P0)), (Some(Seat(0)), 70));
        act(&mut rents, Action::Decline);
        assert_eq!((rents.owner(lot(3)), rents.purse(P0)), (None, 97));
        assert_eq!(rents.notes(), [paid(P0, Purse::Treasury, 3)]);
        for g in [g, rents] {
            assert_eq!(g.to_act(), Some(Seat(1)), "one throw a turn");
            assert_eq!(g.players()[0].at, lot(3));
        }
    }

    #[test]
    fn a_lot_out_of_reach_is_simply_rented() {
        let mut g = from(0, 29);
        throw(&mut g, 2, 4);
        assert_eq!((g.purse(P0), g.to_act()), (26, Some(Seat(1))));
    }

    #[test]
    fn rent_goes_to_the_owner_and_your_own_lot_is_free() {
        let mut g = from(20, 100);
        give(&mut g, 1, &[14]);
        let mut own = g.clone();
        give(&mut own, 0, &[14]);
        let notes = throw(&mut g, 1, 3);
        assert_eq!(
            notes,
            [Note::Threw(1, 3), Note::Moved(24), paid(P0, P1, 14)]
        );
        assert_eq!((g.purse(P0), g.purse(P1)), (86, 114));
        throw(&mut own, 1, 3);
        assert_eq!((own.purse(P0), own.to_act()), (100, Some(Seat(1))));
    }

    #[test]
    fn the_second_on_a_lot_pays_the_first_half_the_rent_and_the_odd_dollar() {
        // Lot, its owner, and what seat 0 pays seat 1, who is standing there.
        for (n, owner, half) in [(14, 2, 7), (13, 2, 7), (13, 1, 7), (1, 2, 1)] {
            let mut g = from((lot(n) + SPACES - 3) % SPACES, 100);
            give(&mut g, owner, &[n]);
            g.players[1].at = lot(n);
            throw(&mut g, 1, 2);
            assert_eq!(g.players()[0].at, lot(n));
            let wages = if n == 1 { WAGES } else { 0 };
            assert_eq!(g.purse(P0), 100 + wages - half, "lot {n}");
            assert_eq!(g.purse(P1), 100 + half, "lot {n}");
        }
        // On your own lot you pay nobody, whoever is there.
        let mut g = from(lot(13) - 3, 100);
        give(&mut g, 0, &[13]);
        g.players[1].at = lot(13);
        throw(&mut g, 1, 2);
        assert_eq!(g.purse(P0), 100);
        // One for sale can still be bought from under them.
        let mut g = from(lot(13) - 3, 200);
        g.players[1].at = lot(13);
        throw(&mut g, 1, 2);
        let mut rents = g.clone();
        act(&mut g, Action::Buy);
        assert_eq!((g.purse(P0), g.purse(P1)), (70, 100));
        act(&mut rents, Action::Decline);
        assert_eq!((rents.purse(P0), rents.purse(P1)), (193, 107));
        assert_eq!(rents.purse(Purse::Treasury), 0);
    }

    #[test]
    fn a_third_on_a_lot_stops_one_space_short() {
        let mut g = from(lot(19) - 5, 100);
        g.players[1].at = lot(19);
        g.players[2].at = lot(19);
        let notes = throw(&mut g, 2, 3);
        assert_eq!(notes[1], Note::Full(lot(19)));
        assert_eq!(notes[2], Note::Moved(lot(19) - 1));
        assert_eq!(notes[3], paid(P0, Purse::Treasury, FIVE), "clothing");
        // One short of lot 1 is the beginning point, which is still once around.
        let mut g = from(38, 100);
        g.players[1].at = 1;
        g.players[2].at = 1;
        throw(&mut g, 1, 2);
        assert_eq!((g.players()[0].at, g.players()[0].laps), (0, 1));
        // Going back, one short is the space after it.
        let mut g = from(lot(19) + 5, 100);
        g.players[0].laps = 5;
        g.players[1].at = lot(19);
        g.players[2].at = lot(19);
        throw(&mut g, 2, 3);
        act(&mut g, BACK);
        assert_eq!(g.players()[0].at, lot(19) + 1);
        // Only lots fill up.
        let mut g = from(0, 100);
        g.players[1].at = 5;
        g.players[2].at = 5;
        throw(&mut g, 2, 3);
        assert_eq!(g.players()[0].at, 5);
    }

    // ---- the other spaces -----------------------------------------------------------------

    #[test]
    fn a_necessity_is_taxed_and_the_railroad_takes_its_fare() {
        for (at, to) in [
            (2, Purse::Treasury),
            (10, Purse::Treasury),
            (17, Purse::Treasury),
            (32, Purse::Treasury),
            (5, Purse::Railroad),
            (15, Purse::Railroad),
            (25, Purse::Railroad),
            (35, Purse::Railroad),
        ] {
            let mut g = from((at + SPACES - 3) % SPACES, 100);
            g.players[0].laps = 5;
            throw(&mut g, 1, 2);
            act(&mut g, ON);
            assert_eq!(g.notes(), [Note::Moved(at), paid(P0, to, FIVE)]);
            assert_eq!((g.purse(P0), g.purse(to)), (95, 5), "{at}");
        }
    }

    #[test]
    fn the_park_and_the_beginning_point_ask_nothing() {
        let mut g = from(15, 100);
        assert_eq!(throw(&mut g, 2, 3), [Note::Threw(2, 3), Note::Moved(20)]);
        assert!(!g.players()[0].poor, "the park isn't the poorhouse");
        assert_eq!((g.purse(P0), g.to_act()), (100, Some(Seat(1))));
    }

    #[test]
    fn a_legacy_is_a_hundred_dollars_and_a_ticket_that_counts_nothing() {
        let mut g = from(30, 100);
        let notes = throw(&mut g, 3, 4);
        assert_eq!(notes[2], paid(Purse::Bank, P0, LEGACY));
        assert_eq!((g.purse(P0), g.players()[0].legacies), (200, 1));
        assert_eq!(g.worth(Seat(0)), 200);
    }

    #[test]
    fn the_first_on_a_franchise_has_its_charter_for_nothing_and_taxes_the_rest() {
        for at in [13, 27] {
            let mut g = from(at - 3, 100);
            assert!(throw(&mut g, 1, 2).contains(&Note::Charter(at)));
            assert_eq!((g.owner(at), g.purse(P0)), (Some(Seat(0)), 100));
            assert_eq!(g.worth(Seat(0)), 100, "it counts nothing");
            g.turn = Seat(0);
            g.players[0].at = at - 3;
            throw(&mut g, 1, 2);
            assert_eq!(g.purse(P0), 100, "free for the holder");
            g.turn = Seat(0);
            g.players[0].at = at - 3;
            g.owner[usize::from(at)] = Some(Seat(1));
            throw(&mut g, 1, 2);
            assert_eq!((g.purse(P0), g.purse(P1)), (95, 105));
        }
    }

    #[test]
    fn a_luxury_costs_fifty_and_counts_sixty() {
        let mut g = from(5, 100);
        throw(&mut g, 1, 2);
        let step = Step {
            to: 8,
            around: false,
            full: None,
        };
        assert_eq!(g.phase(), Phase::Luxury(step));
        assert_eq!(g.players()[0].at, 5, "not moved yet");
        act(&mut g, Action::Buy);
        assert_eq!((g.players()[0].at, g.purse(P0)), (8, 50));
        assert_eq!(g.purse(Purse::Treasury), 50);
        assert_eq!((g.players()[0].luxuries, g.worth(Seat(0))), (1, 110));
    }

    #[test]
    fn leaving_a_luxury_loses_the_move_with_everything_in_it() {
        // From the legacy to the first luxury, past the beginning point.
        let mut g = from(37, 10);
        throw(&mut g, 5, 6);
        assert_eq!(
            g.legal(),
            [Action::Buy, Action::Decline],
            "out of the wages"
        );
        let mut buys = g.clone();
        act(&mut g, Action::Decline);
        assert_eq!(g.notes(), [Note::LostMove]);
        let me = &g.players()[0];
        assert_eq!((me.at, me.cash, me.laps, me.luxuries), (37, 10, 0, 0));
        assert_eq!(g.to_act(), Some(Seat(1)));
        act(&mut buys, Action::Buy);
        let me = &buys.players()[0];
        assert_eq!((me.at, me.cash, me.laps, me.luxuries), (8, 60, 1, 1));
    }

    #[test]
    fn a_luxury_nobody_could_pay_for_loses_the_move_without_asking() {
        let mut g = from(5, 49);
        assert!(throw(&mut g, 1, 2).contains(&Note::LostMove));
        assert_eq!((g.players()[0].at, g.to_act()), (5, Some(Seat(1))));
    }

    // ---- wages and going round --------------------------------------------------------------

    #[test]
    fn reaching_or_passing_the_beginning_point_pays_wages_and_marks_the_tally() {
        for (at, to) in [(35, 0), (36, 1), (39, 4)] {
            let mut g = from(at, 0);
            let notes = throw(&mut g, 2, 3);
            assert_eq!(notes[2], paid(Purse::Wages, P0, WAGES));
            assert_eq!(g.players()[0].laps, 1);
            assert_eq!(notes[1], Note::Moved(to));
        }
        let mut g = from(33, 100);
        throw(&mut g, 2, 3);
        assert_eq!((g.players()[0].at, g.players()[0].laps), (38, 0));
    }

    #[test]
    fn after_the_last_time_around_there_are_no_more_wages() {
        let mut g = from(35, 50);
        g.players[0].laps = 5;
        throw(&mut g, 2, 3);
        act(&mut g, ON);
        assert_eq!((g.players()[0].at, g.players()[0].laps), (0, 5));
        assert_eq!(g.purse(P0), 50);
    }

    #[test]
    fn either_direction_is_only_for_those_done_going_round_and_clear_of_debt() {
        let ways = |laps, notes| {
            let mut g = from(17, 100);
            give(&mut g, 0, &[22]);
            g.players[0].laps = laps;
            g.players[0].notes = notes;
            throw(&mut g, 1, 2);
            g.legal()
        };
        assert_eq!(ways(5, 0), [ON, BACK]);
        assert!(!ways(4, 0).contains(&BACK));
        assert!(!ways(5, 1).contains(&BACK));
        // Going back past the beginning point is no time around.
        let mut g = from(3, 100);
        g.players[0].laps = 5;
        throw(&mut g, 2, 3);
        act(&mut g, BACK);
        assert_eq!((g.phase(), g.purse(P0)), (Phase::Throw, 100 - 22));
        assert_eq!((g.players()[0].at, g.players()[0].laps), (lot(22), 5));
    }

    // ---- the railroad's pass --------------------------------------------------------------

    #[test]
    fn a_double_that_goes_by_a_railroad_may_ride_to_the_next() {
        let mut g = from(3, 100);
        throw(&mut g, 2, 2);
        assert_eq!(g.legal(), [ON, RIDE]);
        let pass = Way {
            back: false,
            pass: true,
        };
        let step = Step {
            to: 17,
            around: false,
            full: None,
        };
        assert_eq!(g.step(pass), Some(step));
        let mut walks = g.clone();
        act(&mut g, RIDE);
        assert_eq!((g.players()[0].at, g.purse(P0)), (17, 95));
        act(&mut walks, ON);
        assert_eq!(walks.players()[0].at, 7);
        assert_eq!(walks.step(pass), None, "nothing on the table");
    }

    #[test]
    fn only_a_double_and_only_going_by_gets_a_pass() {
        for (at, a, b) in [
            (3, 1, 3), // no double
            (1, 2, 2), // stops on it
            (5, 2, 2), // starts on it
            (6, 2, 2), // never near it
        ] {
            let mut g = from(at, 100);
            throw(&mut g, a, b);
            assert!(!matches!(g.phase(), Phase::Move(..)), "{at} {a} {b}");
        }
        // Stopping on it costs the fare, pass or no pass.
        let mut g = from(1, 100);
        assert!(throw(&mut g, 2, 2).contains(&paid(P0, Purse::Railroad, 5)));
    }

    #[test]
    fn a_ride_past_the_beginning_point_is_once_around_and_works_backward_too() {
        let mut g = from(33, 0);
        throw(&mut g, 2, 2);
        act(&mut g, RIDE);
        assert_eq!((g.players()[0].at, g.players()[0].laps), (7, 1));
        let mut g = from(17, 100);
        g.players[0].laps = 5;
        throw(&mut g, 2, 2);
        assert_eq!(g.legal(), [ON, BACK, BACK_RIDE]);
        act(&mut g, BACK_RIDE);
        assert_eq!(g.players()[0].at, 3);
    }

    // ---- jail -------------------------------------------------------------------------------

    #[test]
    fn trespassing_goes_to_jail_and_the_turn_ends() {
        for at in [4, 30] {
            let mut g = from(at - 3, 100);
            let notes = throw(&mut g, 1, 2);
            assert_eq!(notes, [Note::Threw(1, 2), Note::Moved(at), Note::ToJail]);
            let me = &g.players()[0];
            assert_eq!((me.at, me.jailed, me.cash, me.laps), (JAIL, true, 100, 0));
            assert_eq!(g.to_act(), Some(Seat(1)));
        }
    }

    #[test]
    fn a_double_opens_the_jail_and_counts_from_the_space_in_front() {
        let mut g = from(JAIL, 100);
        g.players[0].jailed = true;
        let mut stays = g.clone();
        assert!(throw(&mut stays, 1, 2).contains(&Note::Stayed));
        assert!(stays.players()[0].jailed);
        assert_eq!((stays.players()[0].at, stays.purse(P0)), (JAIL, 100));
        let notes = throw(&mut g, 2, 2);
        assert_eq!(notes, [Note::Threw(2, 2), Note::Released, Note::Moved(14)]);
        assert!(!g.players()[0].jailed);
    }

    #[test]
    fn the_fine_opens_the_jail_before_the_throw() {
        let mut g = from(JAIL, 50);
        assert!(!g.legal().contains(&Action::PayFine), "only for prisoners");
        g.players[0].jailed = true;
        assert_eq!(g.legal(), [Action::Throw, Action::PayFine]);
        let mut short = g.clone();
        short.players[0].cash = 49;
        assert_eq!(short.legal(), [Action::Throw]);
        act(&mut g, Action::PayFine);
        assert_eq!(g.notes(), [paid(P0, Purse::Treasury, FINE)]);
        assert_eq!(
            (g.to_act(), g.legal()),
            (Some(Seat(0)), vec![Action::Throw])
        );
        g.players[0].cash = 100;
        throw(&mut g, 1, 2);
        assert_eq!(g.players()[0].at, 13);
    }

    // ---- the Bank -----------------------------------------------------------------------------

    #[test]
    fn the_bank_lends_a_hundred_for_every_hundred_and_ten_of_lots() {
        let mut g = from(0, 100);
        assert_eq!(g.credit(Seat(0)), 0);
        give(&mut g, 0, &[10]);
        assert_eq!(g.credit(Seat(0)), 0, "ten dollars short");
        give(&mut g, 0, &[1]);
        assert_eq!(g.credit(Seat(0)), 1);
        give(&mut g, 0, &[11]);
        assert_eq!(g.credit(Seat(0)), 2);
        act(&mut g, Action::Borrow);
        assert_eq!(g.notes(), [paid(Purse::Bank, P0, NOTE)]);
        assert_eq!((g.purse(P0), g.players()[0].notes), (200, 1));
        assert_eq!(g.worth(Seat(0)), 100 + 220, "a loan is no wealth");
        assert_eq!(g.legal(), [Action::Throw, Action::Borrow]);
        act(&mut g, Action::Borrow);
        assert_eq!(g.legal(), [Action::Throw], "no more, and not straight back");
        g.end_turn();
        g.turn = Seat(0);
        act(&mut g, Action::Repay);
        assert_eq!((g.purse(P0), g.players()[0].notes), (200, 1));
        assert_eq!(g.legal(), [Action::Throw, Action::Repay]);
    }

    #[test]
    fn interest_comes_out_of_the_wages_and_not_once_its_repaid() {
        let mut g = from(35, 100);
        give(&mut g, 0, &[22, 21]);
        act(&mut g, Action::Borrow);
        act(&mut g, Action::Borrow);
        let mut repaid = g.clone();
        let notes = throw(&mut g, 2, 3);
        assert_eq!(notes[2], paid(Purse::Wages, P0, WAGES));
        assert_eq!(notes[3], paid(P0, Purse::Bank, 10));
        assert_eq!(g.purse(P0), 390);
        repaid.end_turn();
        repaid.turn = Seat(0);
        act(&mut repaid, Action::Repay);
        act(&mut repaid, Action::Repay);
        throw(&mut repaid, 2, 3);
        assert_eq!(repaid.purse(P0), 200);
    }

    #[test]
    fn interest_never_takes_more_than_there_is() {
        let mut g = from(35, 0);
        g.players[0].notes = 23;
        throw(&mut g, 2, 3);
        assert_eq!(g.purse(P0), 0);
        assert!(!g.players()[0].poor);
    }

    #[test]
    fn a_purchase_can_be_borrowed_for() {
        let mut g = from(20, 40);
        give(&mut g, 0, &[11]);
        throw(&mut g, 1, 2);
        assert_eq!(g.legal(), [Action::Decline, Action::Borrow]);
        act(&mut g, Action::Borrow);
        assert_eq!(g.legal(), [Action::Buy, Action::Decline]);
        act(&mut g, Action::Buy);
        assert_eq!((g.purse(P0), g.owner(lot(13))), (10, Some(Seat(0))));
        // And so can a luxury.
        let mut g = from(5, 0);
        give(&mut g, 0, &[11]);
        throw(&mut g, 1, 2);
        assert_eq!(g.legal(), [Action::Decline, Action::Borrow]);
        act(&mut g, Action::Borrow);
        act(&mut g, Action::Buy);
        assert_eq!((g.purse(P0), g.players()[0].luxuries), (50, 1));
    }

    #[test]
    fn a_bill_is_borrowed_for_before_anyone_goes_to_the_poorhouse() {
        let mut g = from(20, 13);
        give(&mut g, 0, &[11]);
        give(&mut g, 1, &[14]);
        let notes = throw(&mut g, 1, 3);
        assert_eq!(notes[2], paid(Purse::Bank, P0, NOTE));
        assert_eq!(notes[3], paid(P0, P1, 14));
        assert_eq!((g.purse(P0), g.players()[0].poor), (99, false));
    }

    // ---- the poorhouse ------------------------------------------------------------------------

    #[test]
    fn with_nothing_to_pay_and_nothing_to_borrow_on_its_the_poorhouse() {
        let mut g = from(20, 13);
        give(&mut g, 0, &[10]);
        give(&mut g, 1, &[14]);
        let notes = throw(&mut g, 1, 3);
        assert_eq!(notes.last(), Some(&Note::ToPoorhouse));
        let me = &g.players()[0];
        assert_eq!((me.at, me.poor, me.cash), (POORHOUSE, true, 13));
        assert_eq!(g.purse(P1), 100, "nobody is paid");
        assert_eq!(g.owner(lot(10)), Some(Seat(0)), "and nothing is taken");
        assert_eq!(g.to_act(), Some(Seat(1)));
        assert!(g.alive(Seat(0)));
    }

    #[test]
    fn the_poor_stay_until_a_throw_they_can_pay_for() {
        let mut g = from(POORHOUSE, 13);
        g.players[0].poor = true;
        give(&mut g, 1, &[14]);
        let mut out = g.clone();
        assert_eq!(throw(&mut g, 1, 3), [Note::Threw(1, 3), Note::Stayed]);
        assert_eq!((g.players()[0].at, g.players()[0].poor), (POORHOUSE, true));
        throw(&mut out, 2, 3);
        assert_eq!((out.players()[0].at, out.players()[0].poor), (25, false));
        assert_eq!(out.purse(P0), 8);
        // Leaving a luxury in there means staying in there.
        let mut g = from(POORHOUSE, 60);
        g.players[0].poor = true;
        throw(&mut g, 1, 1);
        act(&mut g, Action::Decline);
        assert!(g.players()[0].poor);
        // Of a double's two ways, only the one that can be paid for: clothing is out of reach on
        // foot, but the ride goes round past the wages.
        let mut g = from(POORHOUSE, 0);
        g.players[0].poor = true;
        throw(&mut g, 6, 6);
        assert_eq!((g.players()[0].at, g.players()[0].laps), (2, 1));
    }

    // ---- the end --------------------------------------------------------------------------------

    /// Everyone but seat 0 is done; seat 0 is one step from the end of its last round.
    fn last_round() -> Landlord {
        let mut g = from(35, 100);
        for p in &mut g.players {
            p.laps = 5;
        }
        g.players[0].laps = 4;
        g
    }

    #[test]
    fn the_game_ends_when_the_last_player_is_around_for_the_last_time() {
        let mut g = last_round();
        g.players[1].laps = 4;
        throw(&mut g, 2, 3);
        assert_eq!(g.to_act(), Some(Seat(1)), "seat 1 is still going");
        let mut g = last_round();
        let notes = throw(&mut g, 3, 4);
        assert_eq!(
            notes,
            [
                Note::Threw(3, 4),
                Note::Moved(2),
                paid(Purse::Wages, P0, WAGES)
            ],
            "the last wages are paid, and the space it stops on isn't"
        );
        assert_eq!((g.to_act(), g.phase()), (None, Phase::Over));
        assert!(g.legal().is_empty() && g.engine_action(1, 1).is_none());
        for (_, a) in LETTERS {
            let before = g.clone();
            assert!(g.apply(&a).is_err());
            assert_eq!(g, before);
        }
    }

    #[test]
    fn a_luxury_isnt_asked_about_when_reaching_it_ends_the_game() {
        let mut g = last_round();
        g.players[0].at = 37;
        throw(&mut g, 5, 6);
        assert_eq!((g.to_act(), g.players()[0].luxuries), (None, 0));
    }

    #[test]
    fn the_counting_up_is_lots_cash_and_luxuries_less_what_the_bank_is_owed() {
        let mut g = last_round();
        give(&mut g, 1, &[22, 20]); // 420, and 100 in cash, less a note: 420
        g.players[1].notes = 1;
        g.players[2].luxuries = 4; // 240 and 100: 340
        g.players[2].legacies = 9;
        g.owner[13] = Some(Seat(3)); // a charter and 100
        g.players[0].cash = 240; // and the last wages: 340
        assert_eq!(g.worth(Seat(9)), 0);
        throw(&mut g, 2, 3);
        let placing = g.placing().expect("over");
        let groups = vec![vec![Seat(1)], vec![Seat(0), Seat(2)], vec![Seat(3)]];
        assert_eq!(placing, Placing::ranked(groups), "equals share a place");
    }

    #[test]
    fn a_game_nobody_finishes_is_counted_up_as_it_stands() {
        let mut g = from(0, 100);
        g.round = ROUND_LIMIT;
        g.turn = Seat(3);
        g.stay(Note::Stayed);
        assert_eq!(g.to_act(), None);
        assert_eq!(g.placing().map(|p| p.groups().len()), Some(1));
    }

    // ---- as a machine ----------------------------------------------------------------------------

    /// Play to the end, checking everything that must hold in every position.
    fn play_out(mut g: Landlord, mut pick: impl FnMut(&Landlord, &[Action]) -> Action) -> Landlord {
        let start = i64::from(g.seats()) * g.setup.cash();
        while let Some(Seat(turn)) = g.to_act() {
            let legal = g.legal();
            assert!(!legal.is_empty(), "{g:?}");
            for (_, a) in LETTERS {
                if !legal.contains(&a) {
                    let before = g.clone();
                    assert!(g.apply(&a).is_err(), "{a:?}");
                    assert_eq!(g, before);
                }
            }
            let a = pick(&g, &legal);
            act(&mut g, a);
            assert!(a != Action::Throw || !g.notes().is_empty());
            assert_eq!(money(&g), start);
            for p in g.players() {
                assert!(p.cash >= 0 && p.at < SPACES && p.laps <= g.setup.laps);
                assert!(!(p.jailed && p.at != JAIL) && !(p.poor && p.at != POORHOUSE));
            }
            for at in (0..SPACES).filter(|&s| space(s).rent() > 0) {
                assert!(g.players().iter().filter(|p| p.at == at).count() <= 2);
            }
            assert!(g.lots(Seat(turn)) >= g.players()[usize::from(turn)].notes * SECURITY);
        }
        let placing = g.placing().expect("over");
        let placed: usize = placing.groups().iter().map(Vec::len).sum();
        assert_eq!(placed, g.players().len());
        g
    }

    const SETUPS: [Setup; 4] = [
        Setup::PATENT,
        OPEN,
        Setup {
            tickets: true,
            laps: 1,
        },
        Setup {
            tickets: false,
            laps: 2,
        },
    ];

    #[test]
    fn thousands_of_random_games_keep_the_rules_and_end() {
        for seed in 0..2_000u64 {
            let setup = SETUPS[(seed % 4) as usize];
            let seats = 2 + (seed / 4 % 3) as u8;
            let mut rng = Rng::new(!seed);
            let g = Landlord::new(seed, setup, seats).expect("a game");
            play_out(g, |_, legal| legal[rng.below(legal.len() as u64) as usize]);
        }
    }

    #[test]
    fn thousands_of_greedy_games_reach_the_patents_own_end() {
        let mut stopped = 0;
        for seed in 0..2_000u64 {
            let setup = SETUPS[(seed % 4) as usize];
            let seats = 2 + (seed / 4 % 3) as u8;
            let g = Landlord::new(seed, setup, seats).expect("a game");
            let g = play_out(g, |g, _| g.engine_action(0, 0).expect("an action"));
            if g.players().iter().any(|p| p.laps < setup.laps) {
                assert!(
                    !setup.tickets,
                    "{seed}: only a hundred dollars can go this badly"
                );
                stopped += 1;
            }
        }
        assert!(stopped <= 2, "{stopped}");
    }

    /// How often each seat wins (a shared first place shared out), and the rounds: with
    /// `--nocapture`, the figures in the doc.
    #[test]
    fn going_first_is_no_great_advantage() {
        for setup in [Setup::PATENT, OPEN] {
            for seats in 2..=4u8 {
                let games = 3_000u32;
                let mut wins = vec![0.0; usize::from(seats)];
                let (mut rounds, mut longest) = (0, 0);
                for seed in 0..u64::from(games) {
                    let mut g = Landlord::new(seed, setup, seats).expect("a game");
                    while let Some(a) = g.greedy() {
                        g.apply(&a).expect("legal");
                    }
                    let placing = g.placing().expect("over");
                    let first = &placing.groups()[0];
                    for s in first {
                        wins[usize::from(s.0)] += 1.0 / first.len() as f64;
                    }
                    rounds += g.round();
                    longest = longest.max(g.round());
                }
                let share: Vec<f64> = wins.iter().map(|w| w / f64::from(games)).collect();
                let name = setup.name();
                println!(
                    "{name} {seats}: {share:.3?} rounds {} at most {longest}",
                    rounds / games
                );
                let fair = 1.0 / f64::from(seats);
                assert!(share.iter().all(|s| (s - fair).abs() < 0.08), "{share:?}");
            }
        }
    }

    #[test]
    fn the_greedy_computer_beats_a_random_player() {
        use crate::arena::{Arena, Player};
        let start = Landlord::new(1, Setup::PATENT, 2).expect("a game");
        let report = Arena::new(vec![
            Player::<Landlord>::engine("greedy", 0, 0),
            Player::<Landlord>::random("random"),
        ])
        .games(100)
        .seed(4)
        .max_moves(20_000)
        .key("landlord/patent")
        .run(start);
        assert!(report.pairs.iter().all(|p| p.capped == 0));
        let mut won = 0.0;
        for seed in 0..400 {
            let mut rng = Rng::new(seed);
            let g = Landlord::new(seed, Setup::PATENT, 2).expect("a game");
            let greedy = Seat((seed % 2) as u8);
            let g = play_out(g, |g, legal| match g.greedy() {
                Some(a) if g.to_act() == Some(greedy) => a,
                _ => legal[rng.below(legal.len() as u64) as usize],
            });
            won += match g.worth(greedy) - g.worth(Seat(1 - greedy.0)) {
                0 => 0.5,
                ahead => f64::from(u8::from(ahead > 0)),
            };
        }
        println!("greedy wins {won} of 400");
        assert!(won > 260.0, "{won}");
    }

    #[test]
    fn after_a_reseed_nothing_earlier_decides_the_throw() {
        let g = Landlord::new(5, OPEN, 2).expect("a game");
        let roll = |history: u64, seed: u64| {
            let mut g = g.clone();
            g.reseed(history);
            assert_eq!(g.greedy(), Some(Action::Throw), "it can't see the dice");
            g.reseed(seed);
            act(&mut g, Action::Throw);
            g.notes()[0]
        };
        assert_eq!(roll(1, 9), roll(2, 9));
        assert!((0..20).any(|s| roll(1, s) != roll(1, 9)));
    }

    // ---- links ------------------------------------------------------------------------------------

    #[test]
    fn every_action_round_trips_through_text() {
        for (c, a) in LETTERS {
            let text = encode_action(&a);
            assert_eq!(text, char::from(c).to_string());
            assert_eq!(decode_actions(&text), Ok(vec![a]));
        }
        assert_eq!(decode_actions(""), Ok(vec![]));
    }

    #[test]
    fn a_link_replays_the_same_game_against_the_computers() {
        for (seed, setup, seats) in [(3, Setup::PATENT, 2), (4, OPEN, 3), (5, Setup::PATENT, 4)] {
            let mut rng = Rng::new(seed);
            let mut actions = Vec::new();
            let mut g = replay(&encode(seed, setup, seats, &[])).expect("a game");
            while g.to_act().is_some() {
                assert_eq!(g.to_act(), Some(Seat(0)));
                let legal = g.legal();
                let a = legal[rng.below(legal.len() as u64) as usize];
                actions.push(a);
                act(&mut g, a);
                while g.to_act().is_some_and(|s| s != Seat(0)) {
                    let a = g.greedy().expect("a move");
                    act(&mut g, a);
                }
            }
            let link = encode(seed, setup, seats, &actions);
            assert_eq!(decode(&link), Ok((seed, setup, seats, actions)));
            assert_eq!(replay(&link).expect("replays"), g);
            assert_eq!((g.seed(), g.setup()), (seed, setup));
            assert!(link.len() < 2_000, "{}", link.len());
            assert!(replay(&(link + "t")).is_err(), "it's over");
        }
    }

    #[test]
    fn a_replay_shows_every_action_with_the_game_before_and_after() {
        let mut g = replay(&encode(7, Setup::PATENT, 3, &[])).expect("a game");
        let mut mine = String::new();
        for _ in 0..40 {
            let a = g.greedy().expect("a move");
            mine.push_str(&encode_action(&a));
            let link = encode(7, Setup::PATENT, 3, &[]) + &mine;
            let mut last = Landlord::new(7, Setup::PATENT, 3).expect("a game");
            let mut seats = Vec::new();
            g = replay_each(&link, |before, a, after| {
                assert_eq!(*before, last, "nothing happens in between");
                seats.push(before.turn);
                last.apply(a).expect("legal");
                assert_eq!(*after, last);
            })
            .expect("replays");
            assert_eq!(g, last);
            assert_eq!(seats.iter().filter(|s| s.0 == 0).count(), mine.len());
        }
    }

    #[test]
    fn hostile_links_are_refused_without_panicking() {
        let seed = "0000000000000001";
        for bad in [
            String::new(),
            "...".into(),
            "1.open5.2.".into(),
            format!("{seed}.open5.2"),
            format!("{seed}.open5.2.t.t"),
            format!("{seed}.open0.2."),
            format!("{seed}.isles.2."),
            format!("{seed}.open5.1."),
            format!("{seed}.open5.5."),
            format!("{seed}.open5.+2."),
            format!("{seed}.open5.22."),
            format!("{seed}.open5.2.q"),
            format!("{seed}.open5.2.é"),
            format!("{seed}.open5.2.T"),
            format!("{seed}.open5.2.f"),
            format!("{seed}.open5.2.l"),
            format!("{seed}.open5.2.w"),
            format!("{seed}.tickets5.2.t"),
            format!("{seed}.open5.2.{}", "t".repeat(MAX_LINK)),
            "000000000000000G.open5.2.".into(),
            "é00000000000000.open5.2.".into(),
        ] {
            assert!(replay(&bad).is_err(), "{bad:?}");
        }
        // Any text at all: an answer, never a panic.
        let mut rng = Rng::new(8);
        for _ in 0..2_000 {
            let noise: String = (0..rng.below(60))
                .map(|_| char::from(b"tflrbnwWvV.x"[rng.below(12) as usize]))
                .collect();
            let _ = replay(&format!("{:016x}.open5.3.{noise}", rng.next_u64()));
        }
    }
}
