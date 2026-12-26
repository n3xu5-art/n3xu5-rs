//! Collection Deck, n3xu5 edition: a two-player card game about which way of collecting
//! intelligence suits which question (`docs/design/COLLECTION-DECK.md`). The two seats have the same
//! rules, and either may be a person or the computer; seat 0 goes first.
//!
//! No dependencies and no I/O. The cards are data (the tables below) and the rules are [`Game`]'s
//! [`Play`]. In a link the game is a seed plus seat 0's moves, with the computer in seat 1
//! ([`replay`]), and replaying them gives the same game every time.

pub use crate::Rng;
use crate::play::Play;
use crate::seat::{Placing, Seat};

/// How many cards a hand is topped up to.
pub const HAND: usize = 5;
/// Problems face up at once.
pub const SLOTS: usize = 3;

// ---------------------------------------------------------------------------------------------
// Cards

pub const POLITICAL: u8 = 1;
pub const MILITARY: u8 = 2;
pub const ECONOMIC: u8 = 4;
pub const TECHNICAL: u8 = 8;
pub const ALL_ASPECTS: u8 = 15;

/// Aspect names, for a mask: `Military/Technical`.
pub fn aspect_names(mask: u8) -> String {
    let names: Vec<&str> = [
        (POLITICAL, "Political"),
        (MILITARY, "Military"),
        (ECONOMIC, "Economic"),
        (TECHNICAL, "Technical"),
    ]
    .iter()
    .filter(|(bit, _)| mask & bit != 0)
    .map(|(_, n)| *n)
    .collect();
    names.join("/")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discipline {
    Humint,
    Sigint,
    Geoint,
    Masint,
    Osint,
}

impl Discipline {
    pub fn label(self) -> &'static str {
        match self {
            Discipline::Humint => "HUMINT",
            Discipline::Sigint => "SIGINT",
            Discipline::Geoint => "GEOINT",
            Discipline::Masint => "MASINT",
            Discipline::Osint => "OSINT",
        }
    }
}

pub struct Problem {
    pub name: &'static str,
    pub text: &'static str,
    /// Aspects that must all be covered, as a mask.
    pub need: u8,
    /// Effort needed.
    pub target: u32,
    pub points: u32,
    pub favoured: Discipline,
}

pub struct Method {
    pub name: &'static str,
    pub text: &'static str,
    pub discipline: Discipline,
    pub aspects: u8,
    pub strength: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The opponent's strongest method on one problem is discarded.
    Denial,
    /// The opponent's effort on one problem counts 2 less until it is solved.
    Deception,
    /// The opponent discards one card from hand, picked by the seeded draw.
    Leak,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Denial => "Denial",
            Kind::Deception => "Deception",
            Kind::Leak => "Leak",
        }
    }
}

pub struct Obstacle {
    pub name: &'static str,
    pub text: &'static str,
    pub kind: Kind,
}

const P: u8 = POLITICAL;
const M: u8 = MILITARY;
const E: u8 = ECONOMIC;
const T: u8 = TECHNICAL;

macro_rules! problem {
    ($n:expr, $t:expr, $need:expr, $target:expr, $pts:expr, $fav:ident) => {
        Problem {
            name: $n,
            text: $t,
            need: $need,
            target: $target,
            points: $pts,
            favoured: Discipline::$fav,
        }
    };
}

macro_rules! method {
    ($n:expr, $t:expr, $d:ident, $a:expr, $s:expr) => {
        Method {
            name: $n,
            text: $t,
            discipline: Discipline::$d,
            aspects: $a,
            strength: $s,
        }
    };
}

macro_rules! obstacle {
    ($n:expr, $t:expr, $k:ident) => {
        Obstacle {
            name: $n,
            text: $t,
            kind: Kind::$k,
        }
    };
}

/// 12 problems.
pub const PROBLEMS: [Problem; 12] = [
    problem!(
        "Border troop build-up",
        "Are forces gathering near a frontier, and are they meant to cross it?",
        M,
        4,
        2,
        Geoint
    ),
    problem!(
        "Election interference plan",
        "Who is trying to shape another country's vote, and with what?",
        P | T,
        6,
        4,
        Sigint
    ),
    problem!(
        "Port expansion purpose",
        "Is a new harbour for trade, for a navy, or for both?",
        E | M,
        5,
        3,
        Geoint
    ),
    problem!(
        "Sanctions evasion network",
        "How is restricted trade being routed through third countries?",
        E | P,
        6,
        4,
        Osint
    ),
    problem!(
        "Missile test readiness",
        "How close is a launch site to a full test?",
        M | T,
        7,
        5,
        Masint
    ),
    problem!(
        "Leadership succession",
        "Who is likely to take over, and who backs them?",
        P,
        4,
        2,
        Humint
    ),
    problem!(
        "Grain harvest shortfall",
        "Will a poor harvest lead to imports or unrest?",
        E,
        3,
        1,
        Osint
    ),
    problem!(
        "Hidden enrichment site",
        "Is a concealed facility processing nuclear material?",
        T | M,
        8,
        5,
        Masint
    ),
    problem!(
        "Cyber intrusion origin",
        "Which group is behind attacks on a ministry's network?",
        T | P,
        6,
        3,
        Sigint
    ),
    problem!(
        "Arms shipment route",
        "Which way are weapons moving, and who pays for them?",
        M | E,
        5,
        3,
        Sigint
    ),
    problem!(
        "Coup rumours",
        "Are officers really planning to remove the government?",
        P | M,
        5,
        3,
        Humint
    ),
    problem!(
        "New power plant output",
        "How much electricity will a new plant supply, and to whom?",
        T | E,
        4,
        2,
        Masint
    ),
];

/// 36 methods: eight of HUMINT and seven of each other discipline, and every discipline can
/// speak to every aspect somewhere.
pub const METHODS: [Method; 36] = [
    // HUMINT
    method!(
        "Walk-in source",
        "Someone offers information without being asked.",
        Humint,
        P | M,
        2
    ),
    method!(
        "Recruited official",
        "A serving official reports on internal decisions.",
        Humint,
        P,
        3
    ),
    method!(
        "Trade attache report",
        "A diplomat who follows commerce writes up what they hear.",
        Humint,
        E,
        2
    ),
    method!(
        "Defector debriefing",
        "A person who has left a programme explains how it works.",
        Humint,
        M | T,
        3
    ),
    method!(
        "Allied service exchange",
        "A friendly agency shares what it knows.",
        Humint,
        P | M,
        2
    ),
    method!(
        "Plant engineer informant",
        "Someone inside a factory describes its output and equipment.",
        Humint,
        T | E,
        2
    ),
    method!(
        "Traveller interview",
        "Visitors back from the region are asked what they saw.",
        Humint,
        E | P,
        1
    ),
    method!(
        "Cultivated journalist",
        "A reporter with local contacts shares background.",
        Humint,
        P,
        1
    ),
    // SIGINT
    method!(
        "Intercepted call",
        "A recorded phone conversation between officials.",
        Sigint,
        M | P,
        3
    ),
    method!(
        "Radar emissions log",
        "A record of which radars are switched on, and when.",
        Sigint,
        M | T,
        2
    ),
    method!(
        "Encrypted traffic analysis",
        "Who talks to whom, and how often, without reading the content.",
        Sigint,
        P | M,
        2
    ),
    method!(
        "Telemetry intercept",
        "Data a test vehicle sends back to its own controllers.",
        Sigint,
        T,
        3
    ),
    method!(
        "Network traffic capture",
        "Records of data crossing a monitored link.",
        Sigint,
        T | E,
        2
    ),
    method!(
        "Payment-system messages",
        "Bank transfer instructions between institutions.",
        Sigint,
        E,
        2
    ),
    method!(
        "Radio direction finding",
        "Bearings that place a transmitter on the map.",
        Sigint,
        M,
        1
    ),
    // GEOINT
    method!(
        "Satellite pass",
        "Overhead imagery of a site on a given day.",
        Geoint,
        M | T,
        3
    ),
    method!(
        "Aerial survey",
        "Photographs taken from an aircraft along a route.",
        Geoint,
        E | M,
        2
    ),
    method!(
        "Port imagery",
        "Pictures of quays, cranes and ships over several weeks.",
        Geoint,
        E,
        2
    ),
    method!(
        "Border-crossing imagery",
        "Traffic at a frontier post, counted from above.",
        Geoint,
        P | M,
        2
    ),
    method!(
        "Terrain mapping",
        "Elevation and surface models of an area.",
        Geoint,
        M,
        1
    ),
    method!(
        "Night-lights imagery",
        "How bright a region is after dark, compared month by month.",
        Geoint,
        E | P,
        1
    ),
    method!(
        "Construction site photography",
        "Progress pictures of a building under way.",
        Geoint,
        T | E,
        2
    ),
    // MASINT
    method!(
        "Seismic reading",
        "Ground vibration records from a test or an explosion.",
        Masint,
        T | M,
        3
    ),
    method!(
        "Air sampling",
        "Particles and gases collected downwind of a site.",
        Masint,
        T,
        3
    ),
    method!(
        "Radar signature",
        "The measured shape a vehicle presents to radar.",
        Masint,
        M,
        2
    ),
    method!(
        "Acoustic signature",
        "Engine and propeller sounds picked up from a distance.",
        Masint,
        M | T,
        2
    ),
    method!(
        "Thermal signature",
        "Heat patterns from a plant that give away its use.",
        Masint,
        E | T,
        2
    ),
    method!(
        "Crowd movement sensors",
        "Counts of people passing a point, hour by hour.",
        Masint,
        P | M,
        1
    ),
    method!(
        "Electromagnetic profile",
        "The radio noise a machine gives off.",
        Masint,
        T,
        1
    ),
    // OSINT
    method!(
        "Press monitoring",
        "Daily reading of the national and local papers.",
        Osint,
        P,
        2
    ),
    method!(
        "Shipping manifests",
        "Published cargo lists for vessels in port.",
        Osint,
        E,
        2
    ),
    method!(
        "Academic papers",
        "Research published by a country's universities.",
        Osint,
        T,
        2
    ),
    method!(
        "Government gazette",
        "Official notices of laws, budgets and appointments.",
        Osint,
        P | E,
        1
    ),
    method!(
        "Social media posts",
        "What local people say and show online.",
        Osint,
        P | M,
        1
    ),
    method!(
        "Trade fair catalogues",
        "Brochures a firm hands out to buyers.",
        Osint,
        E | T,
        2
    ),
    method!(
        "Procurement notices",
        "Public tenders for equipment and supplies.",
        Osint,
        M | E,
        2
    ),
];

/// 9 obstacles, three of each kind.
pub const OBSTACLES: [Obstacle; 9] = [
    obstacle!(
        "Counter-surveillance sweep",
        "The other side finds and removes your best asset in one place.",
        Denial
    ),
    obstacle!(
        "Source exposed",
        "A contact is identified and goes silent.",
        Denial
    ),
    obstacle!(
        "Jamming campaign",
        "Signals are blocked just when they matter.",
        Denial
    ),
    obstacle!(
        "Planted false documents",
        "Convincing papers point the wrong way.",
        Deception
    ),
    obstacle!(
        "Decoy convoy",
        "Dummy vehicles draw attention from the real ones.",
        Deception
    ),
    obstacle!(
        "Disinformation campaign",
        "Stories are seeded to muddy what is known.",
        Deception
    ),
    obstacle!(
        "Press leak",
        "A briefing reaches the newspapers and some material is withdrawn.",
        Leak
    ),
    obstacle!(
        "Careless briefing",
        "Notes are left in a public place.",
        Leak
    ),
    obstacle!(
        "Stolen laptop",
        "A device goes missing and its files must be treated as lost.",
        Leak
    ),
];

/// A card in a hand or the draw pile: an index into [`METHODS`] or [`OBSTACLES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Card {
    Method(usize),
    Obstacle(usize),
}

impl Card {
    pub fn name(self) -> &'static str {
        match self {
            Card::Method(i) => METHODS[i].name,
            Card::Obstacle(i) => OBSTACLES[i].name,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Actions and their link form

/// One thing a player does on a turn. Hand positions count from 0 in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Put the method at `hand` on the problem in `slot`.
    Commit { hand: usize, slot: usize },
    /// Play the obstacle at `hand` against the opponent's commitment in `slot` (a Leak has no
    /// slot: it is always 0).
    Obstacle { hand: usize, slot: usize },
    /// Discard one or two cards and draw as many.
    Refresh { first: usize, second: Option<usize> },
    /// Do nothing, when there is no commit or refresh to make.
    Pass,
}

/// Why an action, or a game link, was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Illegal(pub &'static str);

impl std::fmt::Display for Illegal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Illegal {}

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn digit(c: u8) -> Option<usize> {
    DIGITS.iter().position(|d| *d == c)
}

impl Action {
    fn code(self) -> (usize, usize) {
        match self {
            Action::Commit { hand, slot } => (hand, slot),
            Action::Obstacle { hand, slot } => (5 + hand, slot),
            Action::Refresh { first, second } => (10 + first, second.unwrap_or(5)),
            Action::Pass => (15, 0),
        }
    }

    fn from_code(a: usize, b: usize) -> Result<Action, Illegal> {
        match a {
            0..=4 if b < SLOTS => Ok(Action::Commit { hand: a, slot: b }),
            5..=9 if b < SLOTS => Ok(Action::Obstacle {
                hand: a - 5,
                slot: b,
            }),
            10..=14 if b == 5 => Ok(Action::Refresh {
                first: a - 10,
                second: None,
            }),
            10..=14 if b < 5 && b > a - 10 => Ok(Action::Refresh {
                first: a - 10,
                second: Some(b),
            }),
            15 if b == 0 => Ok(Action::Pass),
            _ => Err(Illegal("not a move")),
        }
    }
}

/// An action as two characters.
pub fn encode_action(a: &Action) -> String {
    let (x, y) = a.code();
    [DIGITS[x] as char, DIGITS[y] as char].iter().collect()
}

/// Read actions from text made by [`encode_action`].
pub fn decode_actions(s: &str) -> Result<Vec<Action>, Illegal> {
    let bytes = s.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err(Illegal("half a move"));
    }
    let mut actions = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let a = digit(pair[0]).ok_or(Illegal("bad move"))?;
        let b = digit(pair[1]).ok_or(Illegal("bad move"))?;
        actions.push(Action::from_code(a, b)?);
    }
    Ok(actions)
}

/// `<seed as 16 lowercase hex>.<two characters per action>`.
pub fn encode(seed: u64, actions: &[Action]) -> String {
    let moves: String = actions.iter().map(encode_action).collect();
    format!("{seed:016x}.{moves}")
}

pub fn decode(s: &str) -> Result<(u64, Vec<Action>), Illegal> {
    let (seed, rest) = s.split_once('.').ok_or(Illegal("no seed"))?;
    if seed.len() != 16 || !seed.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Illegal("bad seed"));
    }
    let seed = u64::from_str_radix(seed, 16).map_err(|_| Illegal("bad seed"))?;
    Ok((seed, decode_actions(rest)?))
}

/// Decode `s`, then play every one of seat 0's moves, each followed by the computer's, refusing the
/// first illegal one.
pub fn replay(s: &str) -> Result<Game, Illegal> {
    let (seed, actions) = decode(s)?;
    let mut game = Game::new(seed);
    for a in &actions {
        game.play(a)?;
    }
    Ok(game)
}

// ---------------------------------------------------------------------------------------------
// The game

/// A problem face up, with what each seat has put on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub problem: usize,
    /// Method indices, in the order committed, per seat.
    pub committed: [Vec<usize>; 2],
    /// Deceptions in force against each seat here.
    pub deception: [u32; 2],
}

impl Slot {
    fn problem(&self) -> &'static Problem {
        &PROBLEMS[self.problem]
    }

    /// A seat's effort here, as if it had also committed `extra`.
    fn effort_with(&self, seat: usize, extra: Option<usize>) -> u32 {
        let methods = self.committed[seat].iter().chain(extra.iter());
        let total: u32 = methods
            .map(|&m| {
                let favoured = METHODS[m].discipline == self.problem().favoured;
                METHODS[m].strength + u32::from(favoured)
            })
            .sum();
        total.saturating_sub(2 * self.deception[seat])
    }

    pub fn effort(&self, seat: usize) -> u32 {
        self.effort_with(seat, None)
    }

    /// The aspects a seat's methods here speak to, as a mask, as if it had also committed `extra`.
    fn covered_with(&self, seat: usize, extra: Option<usize>) -> u8 {
        let methods = self.committed[seat].iter().chain(extra.iter());
        methods.fold(0, |acc, &m| acc | METHODS[m].aspects)
    }

    pub fn covered(&self, seat: usize) -> u8 {
        self.covered_with(seat, None)
    }

    fn solved_by(&self, seat: usize, extra: Option<usize>) -> bool {
        let p = self.problem();
        self.effort_with(seat, extra) >= p.target
            && self.covered_with(seat, extra) & p.need == p.need
    }

    fn takes(&self, method: usize) -> bool {
        METHODS[method].aspects & self.problem().need != 0
    }
}

/// A game in progress or finished. Its hands and piles are private: a page gets a seat's [`View`].
#[derive(Debug, Clone)]
pub struct Game {
    rng: Rng,
    /// Draw pile; the top is the end.
    draw: Vec<Card>,
    /// Problems not yet face up; the next is the end.
    problems: Vec<usize>,
    slots: [Option<Slot>; SLOTS],
    hands: [Vec<Card>; 2],
    discard: Vec<Card>,
    score: [u32; 2],
    solved: Vec<(usize, usize)>,
    /// Whose turn, 0 or 1.
    turn: usize,
    /// Passes in a row.
    idle: u32,
    over: bool,
    lost: Option<Card>,
}

/// The game as one seat may see it: its own hand, and of the rest only what lies face up and how many
/// cards are where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub seat: Seat,
    pub to_act: Option<Seat>,
    /// This seat's own hand.
    pub hand: Vec<Card>,
    /// How many cards each seat holds.
    pub held: [usize; 2],
    /// How many cards are left to draw.
    pub pile: usize,
    pub slots: [Option<Slot>; SLOTS],
    pub score: [u32; 2],
    /// Problems solved, in order, with the seat that solved each.
    pub solved: Vec<(usize, usize)>,
    /// The card the last action, a Denial or a Leak, took from the other seat, face up.
    pub lost: Option<Card>,
    pub placing: Option<Placing>,
}

pub fn slot_letter(slot: usize) -> char {
    (b'A' + slot as u8) as char
}

impl Game {
    pub fn new(seed: u64) -> Game {
        let mut rng = Rng::new(seed);
        let mut draw: Vec<Card> = (0..METHODS.len())
            .map(Card::Method)
            .chain((0..OBSTACLES.len()).map(Card::Obstacle))
            .collect();
        rng.shuffle(&mut draw);
        let mut problems: Vec<usize> = (0..PROBLEMS.len()).collect();
        rng.shuffle(&mut problems);
        let mut game = Game {
            rng,
            draw,
            problems,
            slots: [None, None, None],
            hands: [Vec::new(), Vec::new()],
            discard: Vec::new(),
            score: [0, 0],
            solved: Vec::new(),
            turn: 0,
            idle: 0,
            over: false,
            lost: None,
        };
        for slot in 0..SLOTS {
            game.deal(slot);
        }
        game.top_up(0);
        game.top_up(1);
        game
    }

    /// From here on every card drawn, problem dealt and Leak comes from `seed`, and from nothing
    /// earlier: both piles are put in order and shuffled again with it. A server that reseeds before
    /// each action never holds a draw decided before it's made. A link's replay doesn't use this.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
        self.draw.sort();
        self.rng.shuffle(&mut self.draw);
        self.problems.sort();
        self.rng.shuffle(&mut self.problems);
    }

    fn deal(&mut self, slot: usize) {
        self.slots[slot] = self.problems.pop().map(|problem| Slot {
            problem,
            committed: [Vec::new(), Vec::new()],
            deception: [0, 0],
        });
    }

    fn top_up(&mut self, side: usize) {
        while self.hands[side].len() < HAND {
            match self.draw.pop() {
                Some(card) => self.hands[side].push(card),
                None => break,
            }
        }
    }

    /// `seat` has solved `slot`: score it, discard what was committed, deal the next problem.
    fn solve(&mut self, seat: usize, slot: usize) {
        if let Some(s) = self.slots[slot].take() {
            self.score[seat] += s.problem().points;
            self.solved.push((s.problem, seat));
            let committed = s.committed.iter().flatten();
            self.discard.extend(committed.map(|m| Card::Method(*m)));
            self.deal(slot);
        }
    }

    /// The computer in a link. It looks at the hand it plays against, as it always has: old links
    /// replay through it, and there the other hand is in the link anyway.
    fn link_move(&self) -> Action {
        let theirs = self.hands[1 - self.turn].iter();
        let methods = theirs.filter_map(|c| match c {
            Card::Method(m) => Some(*m),
            Card::Obstacle(_) => None,
        });
        self.choose(&methods.collect::<Vec<_>>())
    }

    /// The computer's choice for the seat to act (§2): a commit that solves now, most points first;
    /// an obstacle where one small card of `theirs`, the methods the other seat might hold, would
    /// solve; the commit that leaves it nearest a solve; refreshing its two weakest cards; pass.
    /// Deterministic.
    fn choose(&self, theirs: &[usize]) -> Action {
        let legal = self.legal();
        let me = self.turn;
        let them = 1 - me;
        let points = |slot: usize| self.slots[slot].as_ref().map_or(0, |s| s.problem().points);
        let method_at = |hand: usize| match self.hands[me][hand] {
            Card::Method(m) => m,
            Card::Obstacle(_) => usize::MAX,
        };
        // 1. Solve now.
        let mut best: Option<(u32, Action)> = None;
        for a in &legal {
            if let Action::Commit { hand, slot } = *a
                && let Some(s) = &self.slots[slot]
                && s.solved_by(me, Some(method_at(hand)))
                && best.is_none_or(|(p, _)| points(slot) > p)
            {
                best = Some((points(slot), *a));
            }
        }
        if let Some((_, a)) = best {
            return a;
        }
        // 2. Stop the opponent being one small card from solving.
        let mut threat: Option<(u32, usize)> = None;
        for slot in 0..SLOTS {
            let Some(s) = &self.slots[slot] else {
                continue;
            };
            if s.committed[them].is_empty() {
                continue;
            }
            let near = theirs
                .iter()
                .any(|&m| METHODS[m].strength <= 2 && s.takes(m) && s.solved_by(them, Some(m)));
            if near && threat.is_none_or(|(p, _)| points(slot) > p) {
                threat = Some((points(slot), slot));
            }
        }
        if let Some((_, slot)) = threat {
            for kind in [Kind::Denial, Kind::Deception, Kind::Leak] {
                for a in &legal {
                    if let Action::Obstacle { hand, slot: at } = *a {
                        let Card::Obstacle(o) = self.hands[me][hand] else {
                            continue;
                        };
                        if OBSTACLES[o].kind == kind && (kind == Kind::Leak || at == slot) {
                            return *a;
                        }
                    }
                }
            }
        }
        // 3. Get as near a solve as possible (gap in effort plus aspects still missing; on a
        // tie, the problem worth more).
        let mut nearest: Option<((u32, std::cmp::Reverse<u32>), Action)> = None;
        for a in &legal {
            if let Action::Commit { hand, slot } = *a {
                let m = method_at(hand);
                let Some(s) = &self.slots[slot] else {
                    continue;
                };
                let p = s.problem();
                let gap = p.target.saturating_sub(s.effort_with(me, Some(m)));
                let missing = (p.need & !s.covered_with(me, Some(m))).count_ones();
                let key = (gap + missing, std::cmp::Reverse(p.points));
                if nearest.is_none_or(|(k, _)| key < k) {
                    nearest = Some((key, *a));
                }
            }
        }
        if let Some((_, a)) = nearest {
            return a;
        }
        // 4. Swap the two weakest cards. An obstacle counts as worth more than any method.
        if legal.iter().any(|a| matches!(a, Action::Refresh { .. })) {
            let mut order: Vec<(u32, usize)> = self.hands[me]
                .iter()
                .enumerate()
                .map(|(i, c)| match *c {
                    Card::Method(m) => (METHODS[m].strength, i),
                    Card::Obstacle(_) => (4, i),
                })
                .collect();
            order.sort_unstable();
            let mut pick: Vec<usize> = order.iter().take(2).map(|(_, i)| *i).collect();
            pick.sort_unstable();
            return Action::Refresh {
                first: pick[0],
                second: pick.get(1).copied(),
            };
        }
        // 5. Pass.
        Action::Pass
    }

    /// Seat 0's action in a link, then the computer's reply. Returns each action with the game it was
    /// taken in.
    pub fn play(&mut self, a: &Action) -> Result<Vec<(Game, Action)>, Illegal> {
        let mut done = vec![(self.clone(), *a)];
        self.apply(a)?;
        if self.to_act() == Some(Seat(1)) {
            let reply = self.link_move();
            done.push((self.clone(), reply));
            self.apply(&reply)?;
        }
        Ok(done)
    }
}

impl Play for Game {
    type Action = Action;
    type View = View;

    fn seats(&self) -> u8 {
        2
    }

    fn to_act(&self) -> Option<Seat> {
        (!self.over).then_some(Seat(self.turn as u8))
    }

    fn legal(&self) -> Vec<Action> {
        if self.over {
            return Vec::new();
        }
        let them = 1 - self.turn;
        let mut out = Vec::new();
        let hand = &self.hands[self.turn];
        for (i, card) in hand.iter().enumerate() {
            for (slot, s) in self.slots.iter().enumerate() {
                let Some(s) = s else { continue };
                match *card {
                    Card::Method(m) if s.takes(m) => out.push(Action::Commit { hand: i, slot }),
                    Card::Obstacle(o)
                        if OBSTACLES[o].kind != Kind::Leak && !s.committed[them].is_empty() =>
                    {
                        out.push(Action::Obstacle { hand: i, slot });
                    }
                    _ => {}
                }
            }
            if let Card::Obstacle(o) = *card
                && OBSTACLES[o].kind == Kind::Leak
                && !self.hands[them].is_empty()
            {
                out.push(Action::Obstacle { hand: i, slot: 0 });
            }
        }
        if !self.draw.is_empty() {
            for first in 0..hand.len() {
                let others = (first + 1..hand.len()).map(Some);
                for second in std::iter::once(None).chain(others) {
                    out.push(Action::Refresh { first, second });
                }
            }
        }
        let stuck = !out
            .iter()
            .any(|a| matches!(a, Action::Commit { .. } | Action::Refresh { .. }));
        if stuck {
            out.push(Action::Pass);
        }
        out
    }

    fn apply(&mut self, a: &Action) -> Result<(), Illegal> {
        if self.over {
            return Err(Illegal("the game is over"));
        }
        if !self.legal().contains(a) {
            return Err(Illegal("not a legal move"));
        }
        let me = self.turn;
        let them = 1 - me;
        self.lost = None;
        self.idle = match a {
            Action::Pass => self.idle + 1,
            _ => 0,
        };
        match *a {
            Action::Pass => {}
            Action::Commit { hand, slot } => {
                if let Card::Method(m) = self.hands[me].remove(hand)
                    && let Some(s) = self.slots[slot].as_mut()
                {
                    s.committed[me].push(m);
                    if s.solved_by(me, None) {
                        self.solve(me, slot);
                    }
                }
            }
            Action::Obstacle { hand, slot } => {
                let card = self.hands[me].remove(hand);
                self.discard.push(card);
                let kind = match card {
                    Card::Obstacle(o) => OBSTACLES[o].kind,
                    Card::Method(_) => return Err(Illegal("not an obstacle")),
                };
                match (kind, self.slots[slot].as_mut()) {
                    (Kind::Denial, Some(s)) => {
                        // The strongest, and the first of equals.
                        let theirs = &mut s.committed[them];
                        let best = (0..theirs.len())
                            .rev()
                            .max_by_key(|&i| METHODS[theirs[i]].strength);
                        self.lost = best.map(|i| Card::Method(theirs.remove(i)));
                    }
                    (Kind::Deception, Some(s)) => s.deception[them] += 1,
                    (Kind::Leak, _) => {
                        let n = self.hands[them].len() as u64;
                        let pick = self.rng.below(n) as usize;
                        self.lost = Some(self.hands[them].remove(pick));
                    }
                    (_, None) => {}
                }
                self.discard.extend(self.lost);
            }
            Action::Refresh { first, second } => {
                // Highest position first, so the lower one doesn't move.
                for pos in second.into_iter().chain([first]) {
                    let card = self.hands[me].remove(pos);
                    self.discard.push(card);
                }
            }
        }
        self.top_up(me);
        self.turn = them;
        self.over = self.slots.iter().all(Option::is_none) || self.idle >= 2;
        Ok(())
    }

    fn view(&self, seat: Seat) -> View {
        View {
            seat,
            to_act: self.to_act(),
            hand: self
                .hands
                .get(usize::from(seat.0))
                .cloned()
                .unwrap_or_default(),
            held: [self.hands[0].len(), self.hands[1].len()],
            pile: self.draw.len(),
            slots: self.slots.clone(),
            score: self.score,
            solved: self.solved.clone(),
            lost: self.lost,
            placing: self.placing(),
        }
    }

    /// Most points, then most problems solved, then a draw.
    fn placing(&self) -> Option<Placing> {
        if !self.over {
            return None;
        }
        let of = |seat| {
            let count = self.solved.iter().filter(|(_, s)| *s == seat).count();
            (self.score[seat], count)
        };
        Some(match of(0).cmp(&of(1)) {
            std::cmp::Ordering::Greater => Placing::win(Seat(0), Seat(1)),
            std::cmp::Ordering::Less => Placing::win(Seat(1), Seat(0)),
            std::cmp::Ordering::Equal => Placing::draw(Seat(0), Seat(1)),
        })
    }

    /// The computer from what its own seat sees: the other seat might hold any method that isn't in
    /// its hand or on the table. It doesn't search, so depth and budget are ignored.
    fn engine_action(&self, _depth: u32, _budget: u32) -> Option<Action> {
        self.to_act()?;
        let mine = &self.hands[self.turn];
        let out = |m: &usize| {
            mine.contains(&Card::Method(*m))
                || self
                    .slots
                    .iter()
                    .flatten()
                    .any(|s| s.committed.iter().flatten().any(|c| c == m))
        };
        let unseen: Vec<usize> = (0..METHODS.len()).filter(|m| !out(m)).collect();
        Some(self.choose(&unseen))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cvc(seed: u64) -> Game {
        let mut g = Game::new(seed);
        let mut steps = 0;
        while let Some(a) = g.engine_action(1, 1) {
            g.apply(&a).expect("the computer plays legal moves");
            steps += 1;
            assert!(steps < 2_000, "seed {seed} did not end");
        }
        g
    }

    /// Every position of some games played at random.
    fn positions(mut each: impl FnMut(&Game, &mut Rng)) {
        for seed in 0..60 {
            let mut rng = Rng::new(seed);
            let mut g = Game::new(seed);
            while g.placing().is_none() {
                each(&g, &mut rng);
                let mut legal = g.legal();
                if rng.below(8) > 0 && !matches!(legal[0], Action::Refresh { .. }) {
                    legal.retain(|a| !matches!(a, Action::Refresh { .. }));
                }
                g.reseed(rng.next_u64());
                g.apply(&legal[rng.below(legal.len() as u64) as usize])
                    .expect("legal");
            }
        }
    }

    /// The game with every card the seat can't see, or that its page doesn't show, dealt again.
    fn dealt(g: &Game, seat: usize, rng: &mut Rng) -> Game {
        let mut g = g.clone();
        rng.shuffle(&mut g.problems);
        let (held, pile) = (g.hands[1 - seat].len(), g.draw.len());
        let mut unseen = std::mem::take(&mut g.discard);
        unseen.append(&mut g.draw);
        unseen.append(&mut g.hands[1 - seat]);
        rng.shuffle(&mut unseen);
        g.hands[1 - seat] = unseen.split_off(unseen.len() - held);
        g.draw = unseen.split_off(unseen.len() - pile);
        g.discard = unseen;
        g
    }

    #[test]
    fn a_seat_and_its_computer_know_only_what_it_can_see() {
        let everything: Vec<Action> = (0..36)
            .flat_map(|a| (0..36).filter_map(move |b| Action::from_code(a, b).ok()))
            .collect();
        assert_eq!(everything.len(), 15 + 15 + 5 + 10 + 1);
        let (mut hidden, mut peeked) = (0, 0);
        positions(|g, rng| {
            for seat in 0..2 {
                let (other, me) = (dealt(g, seat, rng), Seat(seat as u8));
                assert_eq!(other.view(me), g.view(me));
                hidden += i32::from(other.view(Seat(1 - me.0)) != g.view(Seat(1 - me.0)));
                if g.to_act() != Some(me) {
                    continue;
                }
                assert_eq!(other.engine_action(1, 1), g.engine_action(1, 1));
                assert_eq!(other.legal(), g.legal());
                for a in &everything {
                    let no = |g: &Game| g.clone().apply(a).err();
                    assert_eq!(no(g), no(&other), "{a:?}");
                }
                peeked += i32::from(other.link_move() != g.link_move());
            }
        });
        assert!(hidden > 1500, "{hidden}");
        assert!(peeked > 0, "the computer in a link looks, as it always has");
    }

    #[test]
    fn after_a_reseed_nothing_earlier_decides_what_comes() {
        let mut varied = 0;
        positions(|g, _| {
            for a in g.legal() {
                let next = |history: u64, seed: u64| {
                    let mut g = g.clone();
                    g.reseed(history);
                    g.reseed(seed);
                    g.apply(&a).expect("legal");
                    [g.view(Seat(0)), g.view(Seat(1))]
                };
                assert_eq!(next(1, 9), next(2, 9));
                varied += i32::from((0..4).any(|s| next(1, s) != next(1, 9)));
            }
        });
        assert!(varied > 1000, "{varied}");
    }

    #[test]
    fn the_seats_play_by_the_same_rules() {
        // The same hands and table, with the other seat to move: the same things may be done, and
        // come to the same.
        positions(|g, _| {
            let mut swapped = g.clone();
            swapped.turn = 1 - g.turn;
            swapped.hands.reverse();
            swapped.score.reverse();
            for s in swapped.slots.iter_mut().flatten() {
                s.committed.reverse();
                s.deception.reverse();
            }
            for s in &mut swapped.solved {
                s.1 = 1 - s.1;
            }
            assert_eq!(swapped.legal(), g.legal());
            assert_eq!(swapped.engine_action(1, 1), g.engine_action(1, 1));
            for a in g.legal() {
                let (mut one, mut two) = (g.clone(), swapped.clone());
                one.apply(&a).expect("legal");
                two.apply(&a).expect("legal");
                let (one, mut two) = (one.view(Seat(0)), two.view(Seat(1)));
                two.score.reverse();
                assert_eq!(
                    (&one.hand, one.score, one.lost),
                    (&two.hand, two.score, two.lost)
                );
                let won = |v: &View| v.placing.as_ref().map(|p| p.groups()[0].clone());
                match (won(&one).as_deref(), won(&two).as_deref()) {
                    (Some([a]), Some([b])) => assert_eq!(a.0, 1 - b.0),
                    (a, b) => assert_eq!(a.map(<[_]>::len), b.map(<[_]>::len)),
                }
            }
        });
    }

    #[test]
    fn card_counts_and_shape() {
        assert_eq!(PROBLEMS.len(), 12);
        assert_eq!(METHODS.len(), 36);
        assert_eq!(OBSTACLES.len(), 9);
        for kind in [Kind::Denial, Kind::Deception, Kind::Leak] {
            assert_eq!(OBSTACLES.iter().filter(|o| o.kind == kind).count(), 3);
        }
        for p in &PROBLEMS {
            assert!((3..=8).contains(&p.target), "{}", p.name);
            assert!((1..=5).contains(&p.points), "{}", p.name);
            assert!(p.need != 0 && p.need.count_ones() <= 2, "{}", p.name);
        }
        for m in &METHODS {
            assert!((1..=3).contains(&m.strength), "{}", m.name);
            assert!(m.aspects != 0 && m.aspects.count_ones() <= 2, "{}", m.name);
        }
        for d in [
            Discipline::Humint,
            Discipline::Sigint,
            Discipline::Geoint,
            Discipline::Masint,
            Discipline::Osint,
        ] {
            let of: Vec<&Method> = METHODS.iter().filter(|m| m.discipline == d).collect();
            assert!((7..=8).contains(&of.len()), "{}", d.label());
            let reach = of.iter().fold(0, |a, m| a | m.aspects);
            assert_eq!(reach, ALL_ASPECTS, "{} reaches every aspect", d.label());
        }
    }

    #[test]
    fn every_problem_is_solvable_from_the_method_deck() {
        for p in &PROBLEMS {
            let fits: Vec<&Method> = METHODS.iter().filter(|m| m.aspects & p.need != 0).collect();
            let covered = fits.iter().fold(0, |a, m| a | m.aspects);
            let effort: u32 = fits.iter().map(|m| m.strength).sum();
            assert_eq!(covered & p.need, p.need, "{}", p.name);
            assert!(effort >= p.target, "{}", p.name);
        }
    }

    #[test]
    fn the_same_seed_deals_the_same_game() {
        let (a, b, c) = (Game::new(7), Game::new(7), Game::new(8));
        assert_eq!(a.hands, b.hands);
        assert_eq!(a.draw, b.draw);
        assert_eq!(a.problems, b.problems);
        assert_ne!(a.hands, c.hands);
        assert_eq!(a.hands[0].len(), HAND);
        assert_eq!(a.hands[1].len(), HAND);
        assert_eq!(a.slots.iter().flatten().count(), 3);
        assert_eq!(cvc(11).score, cvc(11).score);
    }

    #[test]
    fn links_round_trip() {
        let actions = [
            Action::Commit { hand: 4, slot: 2 },
            Action::Obstacle { hand: 1, slot: 0 },
            Action::Refresh {
                first: 0,
                second: None,
            },
            Action::Refresh {
                first: 1,
                second: Some(4),
            },
            Action::Pass,
        ];
        let s = encode(0xdead_beef_0123_4567, &actions);
        assert_eq!(s.len(), 17 + 10);
        assert!(s.starts_with("deadbeef01234567."));
        assert_eq!(decode(&s), Ok((0xdead_beef_0123_4567, actions.to_vec())));
        assert_eq!(decode(&encode(0, &[])), Ok((0, Vec::new())));
        assert!(decode("nonsense").is_err());
        assert!(decode("DEADBEEF01234567.").is_err());
        assert!(decode("deadbeef01234567.0").is_err());
        assert!(decode("deadbeef01234567.zz").is_err());
        assert!(
            decode("deadbeef01234567.03").is_err(),
            "slot 3 does not exist"
        );
    }

    #[test]
    fn illegal_actions_are_refused() {
        // Nothing is committed on turn one, so no Denial or Deception can be played.
        let mut g = Game::new(3);
        g.hands[0] = vec![Card::Obstacle(0), Card::Obstacle(3), Card::Method(0)];
        assert!(g.apply(&Action::Obstacle { hand: 0, slot: 0 }).is_err());
        assert!(g.apply(&Action::Obstacle { hand: 1, slot: 1 }).is_err());
        // A method that shares no aspect with the problem cannot be committed to it.
        g.slots[0].as_mut().unwrap().problem = 6; // Grain harvest shortfall: Economic
        g.hands[0][2] = Card::Method(1); // Recruited official: Political
        assert!(g.apply(&Action::Commit { hand: 2, slot: 0 }).is_err());
        // A refresh on an empty pile, a pass with moves open, a hand position that isn't there.
        let before = g.hands[0].clone();
        g.draw.clear();
        assert!(
            g.apply(&Action::Refresh {
                first: 0,
                second: None
            })
            .is_err()
        );
        assert!(g.apply(&Action::Pass).is_err() == !g.legal().contains(&Action::Pass));
        assert!(
            g.apply(&Action::Commit { hand: 0, slot: 0 }).is_err(),
            "an obstacle is not a method"
        );
        assert!(g.apply(&Action::Commit { hand: 9, slot: 0 }).is_err());
        assert_eq!(g.hands[0], before, "a refused move changes nothing");
        // And through a link.
        assert!(replay(&format!("{:016x}.zz", 3)).is_err());
        let first = Game::new(3).legal().into_iter().next().unwrap();
        assert!(replay(&encode(3, &[first])).is_ok());
    }

    #[test]
    fn a_pass_is_only_for_a_player_with_nothing_to_commit_or_refresh() {
        let mut g = Game::new(4);
        assert!(!g.legal().contains(&Action::Pass));
        g.draw.clear();
        g.hands[0] = vec![Card::Obstacle(0)];
        assert_eq!(g.legal(), vec![Action::Pass]);
        assert!(g.apply(&Action::Pass).is_ok());
    }

    #[test]
    fn a_leak_needs_a_card_and_removes_one() {
        let mut g = Game::new(5);
        g.hands[0] = vec![Card::Obstacle(6)];
        let theirs = g.hands[1].len();
        assert!(g.legal().contains(&Action::Obstacle { hand: 0, slot: 0 }));
        g.apply(&Action::Obstacle { hand: 0, slot: 0 }).unwrap();
        assert_eq!(g.hands[1].len(), theirs - 1);
        let mut h = Game::new(5);
        h.hands[0] = vec![Card::Obstacle(6)];
        h.hands[1].clear();
        assert!(!h.legal().contains(&Action::Obstacle { hand: 0, slot: 0 }));
    }

    #[test]
    fn denial_takes_the_strongest_and_deception_lowers_effort() {
        let effort = |g: &Game| g.slots[0].as_ref().unwrap().effort(1);
        let mut g = Game::new(9);
        g.slots[0] = Some(Slot {
            problem: 0, // Border troop build-up: Military, target 4, favoured GEOINT
            committed: [vec![], vec![19, 15, 24]], // Terrain mapping 1, Satellite pass 3, Radar signature 2
            deception: [0, 0],
        });
        g.hands[0] = vec![Card::Obstacle(0), Card::Obstacle(3)];
        // Terrain mapping and Satellite pass are GEOINT, so each gains 1.
        assert_eq!(effort(&g), 2 + 4 + 2);
        g.apply(&Action::Obstacle { hand: 0, slot: 0 }).unwrap();
        assert_eq!(g.slots[0].as_ref().unwrap().committed[1], vec![19, 24]);
        assert!(g.discard.contains(&Card::Method(15)));
        g.turn = 0;
        g.apply(&Action::Obstacle { hand: 0, slot: 0 }).unwrap();
        assert_eq!(effort(&g), 2 + 2 - 2);
    }

    #[test]
    fn a_solve_scores_and_clears_the_problem_for_both_sides() {
        let mut g = Game::new(21);
        g.slots[0] = Some(Slot {
            problem: 6, // Grain harvest shortfall: Economic, target 3, 1 point, favoured OSINT
            committed: [vec![], vec![2]], // the computer has Trade attache report there
            deception: [0, 1],
        });
        g.hands[0] = vec![Card::Method(30), Card::Method(2)];
        let next = g.problems.last().copied();
        // Shipping manifests: Economic 2, plus 1 for the favoured discipline: enough.
        g.apply(&Action::Commit { hand: 0, slot: 0 }).unwrap();
        assert_eq!(g.score, [1, 0]);
        assert!(g.discard.contains(&Card::Method(30)));
        assert!(
            g.discard.contains(&Card::Method(2)),
            "the other side's card goes too"
        );
        let slot = g.slots[0].as_ref().unwrap();
        assert!(slot.committed.iter().all(Vec::is_empty));
        assert_eq!(slot.deception, [0, 0]);
        assert_eq!(Some(slot.problem), next);
        assert_eq!(g.solved, vec![(6, 0)]);
    }

    #[test]
    fn two_hundred_computer_games_all_end_with_consistent_scores() {
        for seed in 0..200u64 {
            let g = cvc(seed.wrapping_mul(0x9E37_79B9) ^ 0xC0_FFEE);
            let points: u32 = g.solved.iter().map(|(p, _)| PROBLEMS[*p].points).sum();
            assert_eq!(g.score[0] + g.score[1], points, "seed {seed}");
            let cards = g.draw.len()
                + g.discard.len()
                + g.hands.iter().map(Vec::len).sum::<usize>()
                + g.slots
                    .iter()
                    .flatten()
                    .map(|s| s.committed.iter().map(Vec::len).sum::<usize>())
                    .sum::<usize>();
            assert_eq!(
                cards,
                METHODS.len() + OBSTACLES.len(),
                "no card is lost, seed {seed}"
            );
        }
    }

    #[test]
    fn a_game_against_the_computer_plays_to_the_end_through_links() {
        // Always take the first legal action; the computer replies each time.
        let mut g = Game::new(99);
        let mut moves = Vec::new();
        for _ in 0..1_000 {
            if g.placing().is_some() {
                break;
            }
            let a = g.legal()[0];
            g.play(&a).unwrap();
            moves.push(a);
        }
        assert!(g.placing().is_some());
        let again = replay(&encode(99, &moves)).unwrap();
        assert_eq!(again.score, g.score);
        assert!(g.play(&Action::Pass).is_err(), "no moves after the end");
    }
}
