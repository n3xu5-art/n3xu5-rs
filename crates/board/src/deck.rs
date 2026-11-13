//! Collection Deck, n3xu5 edition: a two-player card game about which way of collecting
//! intelligence suits which question (`docs/design/COLLECTION-DECK.md`). You, against the
//! computer, with no hidden state: a game is a seed plus the human's moves, and replaying them
//! gives the same game every time.
//!
//! No dependencies and no I/O. The cards are data (the tables below), the rules are
//! [`Game::apply`] and [`Game::legal`], and the computer's choices come from [`Game::computer_move`].

/// The side to move first, and the side the web page plays.
pub const HUMAN: usize = 0;
/// The side [`Game::computer_move`] plays on its turn.
pub const COMPUTER: usize = 1;
/// How many cards a hand is topped up to.
pub const HAND: usize = 5;
/// Problems face up at once.
pub const SLOTS: usize = 3;

// ---------------------------------------------------------------------------------------------
// Random numbers

/// SplitMix64: small, fast and the same on every machine. Not for secrets; a game's seed is in
/// its link.
#[derive(Debug, Clone)]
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

    /// Fisher–Yates.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
    }
}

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// `<seed as 16 lowercase hex>.<two characters per action>`.
pub fn encode(seed: u64, actions: &[Action]) -> String {
    let mut out = format!("{seed:016x}.");
    for a in actions {
        let (x, y) = a.code();
        out.push(DIGITS[x] as char);
        out.push(DIGITS[y] as char);
    }
    out
}

pub fn decode(s: &str) -> Result<(u64, Vec<Action>), Illegal> {
    let (seed, rest) = s.split_once('.').ok_or(Illegal("no seed"))?;
    if seed.len() != 16 || !seed.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Illegal("bad seed"));
    }
    let seed = u64::from_str_radix(seed, 16).map_err(|_| Illegal("bad seed"))?;
    let bytes = rest.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(Illegal("half a move"));
    }
    let mut actions = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let a = digit(pair[0]).ok_or(Illegal("bad move"))?;
        let b = digit(pair[1]).ok_or(Illegal("bad move"))?;
        actions.push(Action::from_code(a, b)?);
    }
    Ok((seed, actions))
}

/// Decode `s`, then play every human move (each followed by the computer's), refusing the first
/// illegal one.
pub fn replay(s: &str) -> Result<Game, Illegal> {
    let (seed, actions) = decode(s)?;
    let mut game = Game::new(seed);
    for a in actions {
        game.play(a)?;
    }
    Ok(game)
}

// ---------------------------------------------------------------------------------------------
// The game

/// A problem face up, with what each side has put on it.
#[derive(Debug, Clone)]
pub struct Slot {
    pub problem: usize,
    /// Method indices, in the order committed, per side.
    pub committed: [Vec<usize>; 2],
    /// Deceptions in force against each side here.
    pub deception: [u32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Human,
    Computer,
    Draw,
}

#[derive(Debug, Clone)]
pub struct Game {
    pub seed: u64,
    rng: Rng,
    /// Draw pile; the top is the end.
    pub draw: Vec<Card>,
    /// Problems not yet face up; the next is the end.
    pub problems: Vec<usize>,
    pub slots: [Option<Slot>; SLOTS],
    pub hands: [Vec<Card>; 2],
    pub discard: Vec<Card>,
    pub score: [u32; 2],
    /// Problems solved, in order, with the side that solved each.
    pub solved: Vec<(usize, usize)>,
    /// Whose turn: [`HUMAN`] or [`COMPUTER`].
    pub turn: usize,
    /// Passes in a row.
    idle: u32,
    over: bool,
    /// What the computer did in the last [`Game::play`], in words.
    pub computer_note: Option<String>,
    /// What the human's last move did, in words ("You solved …" included).
    pub human_note: Option<String>,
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
            seed,
            rng,
            draw,
            problems,
            slots: [None, None, None],
            hands: [Vec::new(), Vec::new()],
            discard: Vec::new(),
            score: [0, 0],
            solved: Vec::new(),
            turn: HUMAN,
            idle: 0,
            over: false,
            computer_note: None,
            human_note: None,
        };
        for slot in 0..SLOTS {
            game.deal(slot);
        }
        game.top_up(HUMAN);
        game.top_up(COMPUTER);
        game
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

    /// `side`'s effort on `slot`, as if it had also committed `extra`.
    pub fn effort_with(&self, side: usize, slot: usize, extra: Option<usize>) -> u32 {
        let Some(s) = &self.slots[slot] else {
            return 0;
        };
        let favoured = PROBLEMS[s.problem].favoured;
        let mut total: i64 = 0;
        for &m in s.committed[side].iter().chain(extra.iter()) {
            total += METHODS[m].strength as i64;
            if METHODS[m].discipline == favoured {
                total += 1;
            }
        }
        total -= 2 * s.deception[side] as i64;
        total.max(0) as u32
    }

    pub fn effort(&self, side: usize, slot: usize) -> u32 {
        self.effort_with(side, slot, None)
    }

    /// The aspects `side`'s methods on `slot` speak to, as a mask, as if it had also committed `extra`.
    pub fn covered_with(&self, side: usize, slot: usize, extra: Option<usize>) -> u8 {
        let Some(s) = &self.slots[slot] else {
            return 0;
        };
        s.committed[side]
            .iter()
            .chain(extra.iter())
            .fold(0, |acc, &m| acc | METHODS[m].aspects)
    }

    pub fn covered(&self, side: usize, slot: usize) -> u8 {
        self.covered_with(side, slot, None)
    }

    fn would_solve(&self, side: usize, slot: usize, extra: Option<usize>) -> bool {
        let Some(s) = &self.slots[slot] else {
            return false;
        };
        let p = &PROBLEMS[s.problem];
        self.effort_with(side, slot, extra) >= p.target
            && self.covered_with(side, slot, extra) & p.need == p.need
    }

    fn can_commit(&self, method: usize, slot: usize) -> bool {
        self.slots[slot]
            .as_ref()
            .is_some_and(|s| METHODS[method].aspects & PROBLEMS[s.problem].need != 0)
    }

    pub fn outcome(&self) -> Option<Outcome> {
        if !self.over {
            return None;
        }
        let [h, c] = self.score;
        let count = |side| self.solved.iter().filter(|(_, s)| *s == side).count();
        Some(match h.cmp(&c).then(count(HUMAN).cmp(&count(COMPUTER))) {
            std::cmp::Ordering::Greater => Outcome::Human,
            std::cmp::Ordering::Less => Outcome::Computer,
            std::cmp::Ordering::Equal => Outcome::Draw,
        })
    }

    /// Every action the side to move may take.
    pub fn legal(&self) -> Vec<Action> {
        if self.over {
            return Vec::new();
        }
        let me = self.turn;
        let them = 1 - me;
        let mut out = Vec::new();
        let hand = &self.hands[me];
        for (i, card) in hand.iter().enumerate() {
            match *card {
                Card::Method(m) => {
                    for slot in 0..SLOTS {
                        if self.can_commit(m, slot) {
                            out.push(Action::Commit { hand: i, slot });
                        }
                    }
                }
                Card::Obstacle(o) => match OBSTACLES[o].kind {
                    Kind::Denial | Kind::Deception => {
                        for slot in 0..SLOTS {
                            if self.slots[slot]
                                .as_ref()
                                .is_some_and(|s| !s.committed[them].is_empty())
                            {
                                out.push(Action::Obstacle { hand: i, slot });
                            }
                        }
                    }
                    Kind::Leak => {
                        if !self.hands[them].is_empty() {
                            out.push(Action::Obstacle { hand: i, slot: 0 });
                        }
                    }
                },
            }
        }
        if !self.draw.is_empty() {
            for i in 0..hand.len() {
                out.push(Action::Refresh {
                    first: i,
                    second: None,
                });
                for j in i + 1..hand.len() {
                    out.push(Action::Refresh {
                        first: i,
                        second: Some(j),
                    });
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

    /// Take one action for the side to move. Returns what happened, in words.
    pub fn apply(&mut self, action: Action) -> Result<String, Illegal> {
        if self.over {
            return Err(Illegal("the game is over"));
        }
        if !self.legal().contains(&action) {
            return Err(Illegal("not a legal move"));
        }
        let me = self.turn;
        let them = 1 - me;
        let who = if me == HUMAN { "You" } else { "The computer" };
        let theirs = if me == HUMAN {
            "the computer's"
        } else {
            "your"
        };
        let note = match action {
            Action::Pass => {
                self.idle += 1;
                format!("{who} passed.")
            }
            Action::Commit { hand, slot } => {
                self.idle = 0;
                let Card::Method(m) = self.hands[me].remove(hand) else {
                    return Err(Illegal("not a method"));
                };
                if let Some(s) = self.slots[slot].as_mut() {
                    s.committed[me].push(m);
                }
                let mut text = format!(
                    "{who} committed {} to {}.",
                    METHODS[m].name,
                    slot_letter(slot)
                );
                if self.would_solve(me, slot, None) {
                    text.push(' ');
                    text.push_str(&self.solve(me, slot));
                }
                text
            }
            Action::Obstacle { hand, slot } => {
                self.idle = 0;
                let Card::Obstacle(o) = self.hands[me].remove(hand) else {
                    return Err(Illegal("not an obstacle"));
                };
                self.discard.push(Card::Obstacle(o));
                let ob = &OBSTACLES[o];
                let at = slot_letter(slot);
                match ob.kind {
                    Kind::Denial => {
                        let mut lost = None;
                        if let Some(s) = self.slots[slot].as_mut() {
                            let mut best: Option<usize> = None;
                            for (pos, &m) in s.committed[them].iter().enumerate() {
                                let stronger = best.is_none_or(|b| {
                                    METHODS[m].strength > METHODS[s.committed[them][b]].strength
                                });
                                if stronger {
                                    best = Some(pos);
                                }
                            }
                            if let Some(pos) = best {
                                lost = Some(s.committed[them].remove(pos));
                            }
                        }
                        match lost {
                            Some(m) => {
                                self.discard.push(Card::Method(m));
                                format!(
                                    "{who} played {} against {theirs} commitment on {at}: {} was discarded.",
                                    ob.name, METHODS[m].name
                                )
                            }
                            None => format!("{who} played {}.", ob.name),
                        }
                    }
                    Kind::Deception => {
                        if let Some(s) = self.slots[slot].as_mut() {
                            s.deception[them] += 1;
                        }
                        format!(
                            "{who} played {} against {theirs} effort on {at}: it counts 2 less until solved.",
                            ob.name
                        )
                    }
                    Kind::Leak => {
                        let n = self.hands[them].len() as u64;
                        if n > 0 {
                            let pick = self.rng.below(n) as usize;
                            let lost = self.hands[them].remove(pick);
                            self.discard.push(lost);
                            format!(
                                "{who} played {}: {} discarded {}.",
                                ob.name,
                                if me == HUMAN { "the computer" } else { "you" },
                                lost.name()
                            )
                        } else {
                            format!("{who} played {}.", ob.name)
                        }
                    }
                }
            }
            Action::Refresh { first, second } => {
                self.idle = 0;
                let mut gone = vec![first];
                gone.extend(second);
                // Highest position first, so the lower one doesn't move.
                gone.sort_unstable_by(|a, b| b.cmp(a));
                for pos in &gone {
                    let card = self.hands[me].remove(*pos);
                    self.discard.push(card);
                }
                format!(
                    "{who} swapped {} card{} from hand.",
                    gone.len(),
                    if gone.len() == 1 { "" } else { "s" }
                )
            }
        };
        self.top_up(me);
        self.turn = them;
        if self.slots.iter().all(Option::is_none) || self.idle >= 2 {
            self.over = true;
        }
        Ok(note)
    }

    /// `side` has solved `slot`: score it, discard what was committed, deal the next problem.
    fn solve(&mut self, side: usize, slot: usize) -> String {
        let Some(s) = self.slots[slot].take() else {
            return String::new();
        };
        let p = &PROBLEMS[s.problem];
        self.score[side] += p.points;
        self.solved.push((s.problem, side));
        for list in &s.committed {
            self.discard.extend(list.iter().map(|m| Card::Method(*m)));
        }
        self.deal(slot);
        format!(
            "{} solved {} for {} point{}.",
            if side == HUMAN { "You" } else { "The computer" },
            p.name,
            p.points,
            if p.points == 1 { "" } else { "s" }
        )
    }

    /// The computer's choice for the side to move (§2): a commit that solves now, most points
    /// first; an obstacle where the opponent is one small card from solving; the commit that
    /// leaves it nearest a solve; refreshing its two weakest cards; pass. Deterministic.
    pub fn computer_move(&self) -> Action {
        let legal = self.legal();
        let me = self.turn;
        let them = 1 - me;
        let points = |slot: usize| {
            self.slots[slot]
                .as_ref()
                .map_or(0, |s| PROBLEMS[s.problem].points)
        };
        let method_at = |hand: usize| match self.hands[me][hand] {
            Card::Method(m) => m,
            Card::Obstacle(_) => usize::MAX,
        };
        // 1. Solve now.
        let mut best: Option<(u32, Action)> = None;
        for a in &legal {
            if let Action::Commit { hand, slot } = *a
                && self.would_solve(me, slot, Some(method_at(hand)))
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
            let near = self.hands[them].iter().any(|c| match *c {
                Card::Method(m) => {
                    METHODS[m].strength <= 2
                        && self.can_commit(m, slot)
                        && self.would_solve(them, slot, Some(m))
                }
                Card::Obstacle(_) => false,
            });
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
                let p = &PROBLEMS[s.problem];
                let gap = p.target.saturating_sub(self.effort_with(me, slot, Some(m)));
                let missing = (p.need & !self.covered_with(me, slot, Some(m))).count_ones();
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

    /// The human's action, then the computer's reply (and so on while it is the computer's turn
    /// and the game goes on).
    pub fn play(&mut self, human: Action) -> Result<(), Illegal> {
        if self.turn != HUMAN {
            return Err(Illegal("not your turn"));
        }
        self.computer_note = None;
        self.human_note = Some(self.apply(human)?);
        while !self.over && self.turn == COMPUTER {
            let action = self.computer_move();
            let note = self.apply(action)?;
            self.computer_note = Some(note);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cvc(seed: u64) -> Game {
        let mut g = Game::new(seed);
        let mut steps = 0;
        while g.outcome().is_none() {
            let a = g.computer_move();
            g.apply(a).expect("the computer plays legal moves");
            steps += 1;
            assert!(steps < 2_000, "seed {seed} did not end");
        }
        g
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
        g.hands[HUMAN] = vec![Card::Obstacle(0), Card::Obstacle(3), Card::Method(0)];
        assert!(g.apply(Action::Obstacle { hand: 0, slot: 0 }).is_err());
        assert!(g.apply(Action::Obstacle { hand: 1, slot: 1 }).is_err());
        // A method that shares no aspect with the problem cannot be committed to it.
        g.slots[0].as_mut().unwrap().problem = 6; // Grain harvest shortfall: Economic
        g.hands[HUMAN][2] = Card::Method(1); // Recruited official: Political
        assert!(g.apply(Action::Commit { hand: 2, slot: 0 }).is_err());
        // A refresh on an empty pile, a pass with moves open, a hand position that isn't there.
        let before = g.hands[HUMAN].clone();
        g.draw.clear();
        assert!(
            g.apply(Action::Refresh {
                first: 0,
                second: None
            })
            .is_err()
        );
        assert!(g.apply(Action::Pass).is_err() == !g.legal().contains(&Action::Pass));
        assert!(
            g.apply(Action::Commit { hand: 0, slot: 0 }).is_err(),
            "an obstacle is not a method"
        );
        assert!(g.apply(Action::Commit { hand: 9, slot: 0 }).is_err());
        assert_eq!(g.hands[HUMAN], before, "a refused move changes nothing");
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
        g.hands[HUMAN] = vec![Card::Obstacle(0)];
        assert_eq!(g.legal(), vec![Action::Pass]);
        assert!(g.apply(Action::Pass).is_ok());
    }

    #[test]
    fn a_leak_needs_a_card_and_removes_one() {
        let mut g = Game::new(5);
        g.hands[HUMAN] = vec![Card::Obstacle(6)];
        let theirs = g.hands[COMPUTER].len();
        assert!(g.legal().contains(&Action::Obstacle { hand: 0, slot: 0 }));
        g.apply(Action::Obstacle { hand: 0, slot: 0 }).unwrap();
        assert_eq!(g.hands[COMPUTER].len(), theirs - 1);
        let mut h = Game::new(5);
        h.hands[HUMAN] = vec![Card::Obstacle(6)];
        h.hands[COMPUTER].clear();
        assert!(!h.legal().contains(&Action::Obstacle { hand: 0, slot: 0 }));
    }

    #[test]
    fn denial_takes_the_strongest_and_deception_lowers_effort() {
        let mut g = Game::new(9);
        g.slots[0] = Some(Slot {
            problem: 0, // Border troop build-up: Military, target 4, favoured GEOINT
            committed: [vec![], vec![19, 15, 24]], // Terrain mapping 1, Satellite pass 3, Radar signature 2
            deception: [0, 0],
        });
        g.hands[HUMAN] = vec![Card::Obstacle(0), Card::Obstacle(3)];
        // Terrain mapping and Satellite pass are GEOINT, so each gains 1.
        assert_eq!(g.effort(COMPUTER, 0), 2 + 4 + 2);
        g.apply(Action::Obstacle { hand: 0, slot: 0 }).unwrap();
        assert_eq!(
            g.slots[0].as_ref().unwrap().committed[COMPUTER],
            vec![19, 24]
        );
        assert!(g.discard.contains(&Card::Method(15)));
        g.turn = HUMAN;
        g.apply(Action::Obstacle { hand: 0, slot: 0 }).unwrap();
        assert_eq!(g.effort(COMPUTER, 0), 2 + 2 - 2);
    }

    #[test]
    fn a_solve_scores_and_clears_the_problem_for_both_sides() {
        let mut g = Game::new(21);
        g.slots[0] = Some(Slot {
            problem: 6, // Grain harvest shortfall: Economic, target 3, 1 point, favoured OSINT
            committed: [vec![], vec![2]], // the computer has Trade attache report there
            deception: [0, 1],
        });
        g.hands[HUMAN] = vec![Card::Method(30), Card::Method(2)];
        let next = g.problems.last().copied();
        // Shipping manifests: Economic 2, plus 1 for the favoured discipline: enough.
        let note = g.apply(Action::Commit { hand: 0, slot: 0 }).unwrap();
        assert!(note.contains("solved Grain harvest shortfall"), "{note}");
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
        assert_eq!(g.solved, vec![(6, HUMAN)]);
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
    fn the_human_game_plays_to_the_end_through_links() {
        // Always take the first legal action; the computer replies each time.
        let mut g = Game::new(99);
        let mut moves = Vec::new();
        for _ in 0..1_000 {
            if g.outcome().is_some() {
                break;
            }
            let a = g.legal()[0];
            g.play(a).unwrap();
            moves.push(a);
        }
        assert!(g.outcome().is_some());
        let again = replay(&encode(99, &moves)).unwrap();
        assert_eq!(again.score, g.score);
        assert!(g.play(Action::Pass).is_err(), "no moves after the end");
    }
}
