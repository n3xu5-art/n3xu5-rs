//! Conquest (`docs/design/CONQUEST.md`): area control on a map. Two to six seats take turns
//! reinforcing, attacking and moving troops over a [`Graph`]; the last seat with territories wins,
//! or whoever holds the most when the round limit comes.
//!
//! The game is a pure function of its seed and the actions taken: setup and every die come from
//! one [`Rng`], so a link holding the seed, the map's name and the human's actions replays the
//! whole game ([`replay`]), and an illegal action in a link is refused, never played.
//!
//! Rule readings where CONQUEST.md leaves room (each keeps the game deterministic from the seed):
//! - The starting troops of §3 are in addition to the one troop each territory is dealt.
//! - After a `Move`, the turn still ends with an explicit `EndPhase`, as §4 says.
//! - Seats knocked out in the same round are placed by who went out later (an elimination
//!   counter refines "the round they were knocked out"), so such a placing has no ties.
//! - The computer attacks whenever its strongest border territory has 3 dice to roll (4 or more
//!   troops); the defender never rolls more than 2, so that is every such attack, at the weakest
//!   neighbour.
//! - Page links hold only the human's actions (seat 0); the computers' turns are played by the
//!   replay, as in Collection Deck.

use std::sync::Arc;

use crate::Rng;
use crate::deck::Illegal;
use crate::graph::{Graph, Node};
use crate::play::Play;
use crate::seat::{MAX_SEATS, Placing, Seat};

/// Rounds before the game ends on territories held (§5).
pub const ROUND_LIMIT: u32 = 60;
/// The fewest seats a game has.
pub const MIN_SEATS: u8 = 2;
/// The most dice one attack rolls.
pub const MAX_DICE: u8 = 3;
/// The longest link text [`decode`] reads, in bytes.
pub const MAX_LINK: usize = 100_000;
/// A safety stop for the computers' actions between two human ones: far above any real turn.
const MAX_COMPUTER_STEPS: u32 = 1_000_000;

const RING: &str = include_str!("../maps/ring.txt");
const ISLES: &str = include_str!("../maps/isles.txt");

/// The maps that ship (§2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapId {
    /// 12 territories, 4 regions: a test map.
    Ring,
    /// 24 territories, 6 regions: the default.
    Isles,
}

impl MapId {
    pub fn name(self) -> &'static str {
        match self {
            MapId::Ring => "ring",
            MapId::Isles => "isles",
        }
    }

    pub fn from_name(name: &str) -> Option<MapId> {
        match name {
            "ring" => Some(MapId::Ring),
            "isles" => Some(MapId::Isles),
            _ => None,
        }
    }

    fn text(self) -> &'static str {
        match self {
            MapId::Ring => RING,
            MapId::Isles => ISLES,
        }
    }
}

/// A map with its regions worked out.
#[derive(Debug, PartialEq, Eq)]
struct Map {
    id: MapId,
    graph: Graph,
    /// Regions in file order, with their territories.
    regions: Vec<(String, Vec<Node>)>,
}

impl Map {
    fn load(id: MapId) -> Result<Map, Illegal> {
        let graph = Graph::parse(id.text()).map_err(|_| Illegal("the map is broken"))?;
        let mut regions: Vec<(String, Vec<Node>)> = Vec::new();
        for node in graph.nodes() {
            let Some(name) = graph.region_of(node) else {
                continue;
            };
            if regions.iter().any(|(n, _)| n == name) {
                continue;
            }
            let members = graph.region(name).unwrap_or(&[]).to_vec();
            regions.push((name.to_string(), members));
        }
        Ok(Map { id, graph, regions })
    }
}

/// Where a turn is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// This many troops are still to place.
    Reinforce(u32),
    Attack,
    /// `true` once the seat has moved.
    Move(bool),
}

/// What a seat may do (§7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Place(Node),
    Attack { from: Node, to: Node, dice: u8 },
    Move { from: Node, to: Node, n: u16 },
    EndPhase,
}

/// A game in progress or finished.
#[derive(Debug, Clone)]
pub struct Conquest {
    map: Arc<Map>,
    seed: u64,
    seats: u8,
    owner: Vec<u8>,
    troops: Vec<u32>,
    rng: Rng,
    turn: u8,
    phase: Phase,
    /// Counted from 1.
    round: u32,
    /// Seats knocked out, in the order they went.
    knocked: Vec<u8>,
    placing: Option<Placing>,
    /// The dice of the last action, if it was an attack.
    rolled: Option<Rolled>,
}

/// One attack's dice, highest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rolled {
    pub attack: Vec<u32>,
    pub defence: Vec<u32>,
}

/// The troops each seat spreads at setup (§3).
pub fn starting(seats: u8) -> u32 {
    40u32.saturating_sub(5 * u32::from(seats))
}

/// The bonus for holding a whole region of `size` territories (§2).
pub fn bonus(size: usize) -> u32 {
    u32::try_from(size / 2).unwrap_or(u32::MAX).max(2)
}

/// Both sides' losses for one set of rolls (§4): `(attacker, defender)`. Highest dice pair off;
/// the higher die wins the pair and a tie goes to the defender.
pub fn compare(attack: &[u32], defence: &[u32]) -> (u32, u32) {
    let mut a = attack.to_vec();
    let mut d = defence.to_vec();
    a.sort_unstable_by(|x, y| y.cmp(x));
    d.sort_unstable_by(|x, y| y.cmp(x));
    let (mut lost_a, mut lost_d) = (0, 0);
    for (x, y) in a.iter().zip(d.iter()) {
        if x > y {
            lost_d += 1;
        } else {
            lost_a += 1;
        }
    }
    (lost_a, lost_d)
}

impl Conquest {
    /// A new game: the seed shuffles and deals the territories, and the setup spreads each seat's
    /// starting troops (§3). Refuses a seat count outside 2 to 6.
    pub fn new(seed: u64, map: MapId, seats: u8) -> Result<Conquest, Illegal> {
        if !(MIN_SEATS..=MAX_SEATS).contains(&seats) {
            return Err(Illegal("two to six seats"));
        }
        let map = Arc::new(Map::load(map)?);
        let n = map.graph.len();
        if n < usize::from(seats) {
            return Err(Illegal("too few territories for the seats"));
        }
        let mut rng = Rng::new(seed);
        let mut order: Vec<usize> = (0..n).collect();
        rng.shuffle(&mut order);
        let mut owner = vec![0u8; n];
        for (i, &t) in order.iter().enumerate() {
            let seat = u8::try_from(i % usize::from(seats)).unwrap_or(0);
            if let Some(o) = owner.get_mut(t) {
                *o = seat;
            }
        }
        let mut game = Conquest {
            map,
            seed,
            seats,
            owner,
            troops: vec![1; n],
            rng,
            turn: 0,
            phase: Phase::Attack,
            round: 1,
            knocked: Vec::new(),
            placing: None,
            rolled: None,
        };
        let mut left = vec![starting(seats); usize::from(seats)];
        loop {
            let mut placed = false;
            for s in 0..seats {
                let Some(l) = left.get_mut(usize::from(s)) else {
                    continue;
                };
                if *l == 0 {
                    continue;
                }
                let Some(node) = game.weakest(s, |_| true) else {
                    continue;
                };
                *l -= 1;
                game.add(node, 1);
                placed = true;
            }
            if !placed {
                break;
            }
        }
        game.phase = Phase::Reinforce(game.reinforcements(0));
        Ok(game)
    }

    // ---- reading the state ------------------------------------------------------------

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn map_id(&self) -> MapId {
        self.map.id
    }

    pub fn graph(&self) -> &Graph {
        &self.map.graph
    }

    /// The regions, in file order, with their territories.
    pub fn regions(&self) -> &[(String, Vec<Node>)] {
        &self.map.regions
    }

    pub fn round(&self) -> u32 {
        self.round
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The dice of the last action, if it was an attack.
    pub fn rolled(&self) -> Option<&Rolled> {
        self.rolled.as_ref()
    }

    /// Every die from here on comes from `seed`, whatever was rolled before.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
    }

    pub fn owner(&self, node: Node) -> Option<Seat> {
        self.owner.get(node.0 as usize).map(|&s| Seat(s))
    }

    pub fn troops(&self, node: Node) -> u32 {
        self.troops.get(node.0 as usize).copied().unwrap_or(0)
    }

    /// The territories a seat holds, in map order.
    pub fn territories(&self, seat: Seat) -> Vec<Node> {
        self.map
            .graph
            .nodes()
            .filter(|&n| self.owner(n) == Some(seat))
            .collect()
    }

    /// Troops over all of a seat's territories.
    pub fn army(&self, seat: Seat) -> u32 {
        self.territories(seat).iter().map(|&n| self.troops(n)).sum()
    }

    /// Whether the seat still holds a territory.
    pub fn alive(&self, seat: Seat) -> bool {
        self.owner.contains(&seat.0)
    }

    /// The troops `seat` gets to place at the start of its turn (§4): `max(3, owned / 3)` plus the
    /// bonus of each region it holds whole.
    pub fn reinforcements(&self, seat: u8) -> u32 {
        let owned = self.owner.iter().filter(|&&o| o == seat).count();
        let base = u32::try_from(owned / 3).unwrap_or(u32::MAX).max(3);
        let held: u32 = self
            .map
            .regions
            .iter()
            .filter(|(_, nodes)| {
                !nodes.is_empty() && nodes.iter().all(|&n| self.owner(n) == Some(Seat(seat)))
            })
            .map(|(_, nodes)| bonus(nodes.len()))
            .sum();
        base.saturating_add(held)
    }

    /// Whether `node` touches a territory of another seat.
    pub fn on_border(&self, node: Node) -> bool {
        let Some(me) = self.owner(node) else {
            return false;
        };
        self.map
            .graph
            .neighbours(node)
            .iter()
            .any(|&m| self.owner(m) != Some(me))
    }

    /// The seat's own territories joined to `from` by a path of its own (including `from`).
    fn reachable(&self, seat: u8, from: Node) -> Vec<Node> {
        let mut seen = vec![false; self.owner.len()];
        let mut out = Vec::new();
        let mut stack = vec![from];
        while let Some(node) = stack.pop() {
            let i = node.0 as usize;
            if self.owner.get(i) != Some(&seat) || seen.get(i) != Some(&false) {
                continue;
            }
            if let Some(s) = seen.get_mut(i) {
                *s = true;
            }
            out.push(node);
            stack.extend(self.map.graph.neighbours(node).iter().copied());
        }
        out.sort();
        out
    }

    /// The seat's territory (passing `keep`) with the fewest troops, the first in map order.
    fn weakest(&self, seat: u8, keep: impl Fn(Node) -> bool) -> Option<Node> {
        self.map
            .graph
            .nodes()
            .filter(|&n| self.owner(n) == Some(Seat(seat)) && keep(n))
            .min_by_key(|&n| self.troops(n))
    }

    /// The seat's territory (passing `keep`) with the most troops, the first in map order.
    fn strongest(&self, seat: u8, keep: impl Fn(Node) -> bool) -> Option<Node> {
        let mut best: Option<Node> = None;
        for n in self.map.graph.nodes() {
            if self.owner(n) != Some(Seat(seat)) || !keep(n) {
                continue;
            }
            if best.is_none_or(|b| self.troops(n) > self.troops(b)) {
                best = Some(n);
            }
        }
        best
    }

    fn add(&mut self, node: Node, by: u32) {
        if let Some(t) = self.troops.get_mut(node.0 as usize) {
            *t = t.saturating_add(by);
        }
    }

    fn set_troops(&mut self, node: Node, to: u32) {
        if let Some(t) = self.troops.get_mut(node.0 as usize) {
            *t = to;
        }
    }

    // ---- taking actions ---------------------------------------------------------------

    fn mine(&self, node: Node) -> bool {
        self.owner(node) == Some(Seat(self.turn))
    }

    fn do_attack(&mut self, from: Node, to: Node, dice: u8) -> Result<(), Illegal> {
        let me = self.turn;
        if !self.mine(from) {
            return Err(Illegal("that territory isn't yours"));
        }
        let Some(defender) = self.owner(to).filter(|d| d.0 != me) else {
            return Err(Illegal("that isn't an enemy territory"));
        };
        if !self.map.graph.neighbours(from).contains(&to) {
            return Err(Illegal("those territories don't border"));
        }
        let have = self.troops(from);
        if have < 2 {
            return Err(Illegal("attack from at least 2 troops"));
        }
        if dice == 0 || dice > MAX_DICE || u32::from(dice) > have - 1 {
            return Err(Illegal("not that many dice"));
        }
        let mut attack: Vec<u32> = (0..dice).map(|_| self.rng.die(6)).collect();
        let defending = self.troops(to).min(2);
        let mut defence: Vec<u32> = (0..defending).map(|_| self.rng.die(6)).collect();
        let (lost_a, lost_d) = compare(&attack, &defence);
        attack.sort_unstable_by(|x, y| y.cmp(x));
        defence.sort_unstable_by(|x, y| y.cmp(x));
        self.rolled = Some(Rolled { attack, defence });
        self.set_troops(from, have.saturating_sub(lost_a).max(1));
        let left = self.troops(to).saturating_sub(lost_d);
        self.set_troops(to, left);
        if left > 0 {
            return Ok(());
        }
        // Taken: exactly `dice` troops move in. Whatever the dice, the attacker kept at least
        // `dice + 1` troops (it loses none when it wins every pair), but never empty `from`.
        let moved = u32::from(dice)
            .min(self.troops(from).saturating_sub(1))
            .max(1);
        self.set_troops(from, self.troops(from).saturating_sub(moved).max(1));
        self.set_troops(to, moved);
        if let Some(o) = self.owner.get_mut(to.0 as usize) {
            *o = me;
        }
        if !self.alive(defender) {
            self.knocked.push(defender.0);
            let holders: Vec<u8> = (0..self.seats).filter(|&s| self.alive(Seat(s))).collect();
            if let [only] = holders[..] {
                self.finish_by_conquest(only);
            }
        }
        Ok(())
    }

    fn do_move(&mut self, from: Node, to: Node, n: u16) -> Result<(), Illegal> {
        if from == to || !self.mine(from) || !self.mine(to) {
            return Err(Illegal("move between two of your territories"));
        }
        if !self.reachable(self.turn, from).contains(&to) {
            return Err(Illegal("no path of your own territories"));
        }
        let have = self.troops(from);
        if n == 0 || u32::from(n) > have.saturating_sub(1) {
            return Err(Illegal("leave at least 1 troop behind"));
        }
        self.set_troops(from, have - u32::from(n));
        self.add(to, u32::from(n));
        Ok(())
    }

    /// Pass the turn to the next seat with territories, counting rounds; ends the game at the
    /// round limit.
    fn end_turn(&mut self) {
        for step in 1..=self.seats {
            let next = (u16::from(self.turn) + u16::from(step)) % u16::from(self.seats);
            let next = u8::try_from(next).unwrap_or(0);
            if !self.alive(Seat(next)) {
                continue;
            }
            if next <= self.turn {
                self.round += 1;
                if self.round > ROUND_LIMIT {
                    self.finish_by_limit();
                    return;
                }
            }
            self.turn = next;
            self.phase = Phase::Reinforce(self.reinforcements(next));
            return;
        }
        // Nobody holds anything: cannot happen, but end rather than loop.
        self.finish_by_limit();
    }

    /// The knocked-out seats as groups, the latest to go first.
    fn knocked_groups(&self) -> Vec<Vec<Seat>> {
        self.knocked.iter().rev().map(|&s| vec![Seat(s)]).collect()
    }

    fn finish_by_conquest(&mut self, winner: u8) {
        let mut groups = vec![vec![Seat(winner)]];
        groups.extend(self.knocked_groups());
        self.placing = Some(Placing::ranked(groups));
    }

    fn finish_by_limit(&mut self) {
        let mut live: Vec<Seat> = (0..self.seats)
            .map(Seat)
            .filter(|&s| self.alive(s))
            .collect();
        live.sort_by_key(|&s| {
            (
                std::cmp::Reverse(self.territories(s).len()),
                std::cmp::Reverse(self.army(s)),
                s,
            )
        });
        let mut groups: Vec<Vec<Seat>> = live.into_iter().map(|s| vec![s]).collect();
        groups.extend(self.knocked_groups());
        self.placing = Some(Placing::ranked(groups));
    }

    // ---- the greedy computer (§6) -----------------------------------------------------

    fn greedy(&self) -> Option<Action> {
        let me = self.turn;
        match self.phase {
            Phase::Reinforce(_) => self
                .weakest(me, |n| self.on_border(n))
                .or_else(|| self.weakest(me, |_| true))
                .map(Action::Place),
            Phase::Attack => {
                let from = self.strongest(me, |n| self.on_border(n));
                let Some(from) = from.filter(|&f| self.troops(f) > u32::from(MAX_DICE)) else {
                    return Some(Action::EndPhase);
                };
                let mut target: Option<Node> = None;
                for &n in self.map.graph.neighbours(from) {
                    if self.owner(n) == Some(Seat(me)) {
                        continue;
                    }
                    if target.is_none_or(|t| self.troops(n) < self.troops(t)) {
                        target = Some(n);
                    }
                }
                Some(match target {
                    Some(to) => Action::Attack {
                        from,
                        to,
                        dice: MAX_DICE,
                    },
                    None => Action::EndPhase,
                })
            }
            Phase::Move(true) => Some(Action::EndPhase),
            Phase::Move(false) => {
                let interior = self.strongest(me, |n| !self.on_border(n));
                let Some(from) = interior.filter(|&f| self.troops(f) >= 2) else {
                    return Some(Action::EndPhase);
                };
                let mut best: Option<Node> = None;
                for n in self.reachable(me, from) {
                    if !self.on_border(n) {
                        continue;
                    }
                    if best.is_none_or(|b| self.troops(n) < self.troops(b)) {
                        best = Some(n);
                    }
                }
                let n = u16::try_from(self.troops(from) - 1).unwrap_or(u16::MAX);
                Some(match best {
                    Some(to) => Action::Move { from, to, n },
                    None => Action::EndPhase,
                })
            }
        }
    }

    /// Play every turn that isn't seat 0's, with the greedy computer, until seat 0 is to act or
    /// the game is over.
    pub fn play_computers(&mut self) -> Result<(), Illegal> {
        for _ in 0..MAX_COMPUTER_STEPS {
            match self.to_act() {
                None | Some(Seat(0)) => return Ok(()),
                Some(_) => {
                    let Some(action) = self.greedy() else {
                        return Err(Illegal("the computer has no action"));
                    };
                    self.apply(&action)?;
                }
            }
        }
        Err(Illegal("the computers play too long"))
    }
}

impl Play for Conquest {
    type Action = Action;
    type View = Conquest;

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
        let me = self.turn;
        let mut out = Vec::new();
        match self.phase {
            Phase::Reinforce(_) => {
                for n in self.map.graph.nodes() {
                    if self.owner(n) == Some(Seat(me)) {
                        out.push(Action::Place(n));
                    }
                }
            }
            Phase::Attack => {
                for from in self.map.graph.nodes() {
                    if self.owner(from) != Some(Seat(me)) || self.troops(from) < 2 {
                        continue;
                    }
                    let most = u8::try_from(self.troops(from) - 1)
                        .unwrap_or(u8::MAX)
                        .min(MAX_DICE);
                    for &to in self.map.graph.neighbours(from) {
                        if self.owner(to).is_some_and(|o| o.0 != me) {
                            for dice in 1..=most {
                                out.push(Action::Attack { from, to, dice });
                            }
                        }
                    }
                }
                out.push(Action::EndPhase);
            }
            Phase::Move(moved) => {
                if !moved {
                    for from in self.map.graph.nodes() {
                        if self.owner(from) != Some(Seat(me)) || self.troops(from) < 2 {
                            continue;
                        }
                        let most = u16::try_from(self.troops(from) - 1).unwrap_or(u16::MAX);
                        for to in self.reachable(me, from) {
                            if to == from {
                                continue;
                            }
                            for n in 1..=most {
                                out.push(Action::Move { from, to, n });
                            }
                        }
                    }
                }
                out.push(Action::EndPhase);
            }
        }
        out
    }

    fn apply(&mut self, a: &Action) -> Result<(), Illegal> {
        if self.placing.is_some() {
            return Err(Illegal("the game is over"));
        }
        self.rolled = None;
        match (self.phase, *a) {
            (Phase::Reinforce(left), Action::Place(node)) => {
                if !self.mine(node) {
                    return Err(Illegal("that territory isn't yours"));
                }
                self.add(node, 1);
                self.phase = if left <= 1 {
                    Phase::Attack
                } else {
                    Phase::Reinforce(left - 1)
                };
                Ok(())
            }
            (Phase::Attack, Action::Attack { from, to, dice }) => self.do_attack(from, to, dice),
            (Phase::Attack, Action::EndPhase) => {
                self.phase = Phase::Move(false);
                Ok(())
            }
            (Phase::Move(false), Action::Move { from, to, n }) => {
                self.do_move(from, to, n)?;
                self.phase = Phase::Move(true);
                Ok(())
            }
            (Phase::Move(_), Action::EndPhase) => {
                self.end_turn();
                Ok(())
            }
            (Phase::Reinforce(_), _) => Err(Illegal("place your troops first")),
            (Phase::Attack, _) => Err(Illegal("attack or end the phase")),
            (Phase::Move(_), _) => Err(Illegal("move once, or end the turn")),
        }
    }

    fn view(&self, _seat: Seat) -> Conquest {
        self.clone()
    }

    fn placing(&self) -> Option<Placing> {
        self.placing.clone()
    }

    /// The greedy computer of §6; it doesn't search, so depth and budget are ignored.
    fn engine_action(&self, _depth: u32, _budget: u32) -> Option<Action> {
        if self.placing.is_some() {
            return None;
        }
        self.greedy()
    }
}

// ---------------------------------------------------------------------------------------------
// Links

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn digit(c: u8) -> Option<u32> {
    DIGITS.iter().position(|d| *d == c).map(|p| p as u32)
}

fn push_digit(out: &mut String, v: u32) {
    out.push(DIGITS.get(v as usize).map_or('-', |&b| b as char));
}

/// An action as text: `p<node>`, `a<from><to><dice>`, `m<from><to><n, two digits>` or `e`, with
/// nodes and numbers in base 36. A node or count too big for that encodes to a `-`, which no
/// link decodes.
pub fn encode_action(a: &Action) -> String {
    let mut out = String::new();
    match *a {
        Action::Place(n) => {
            out.push('p');
            push_digit(&mut out, n.0);
        }
        Action::Attack { from, to, dice } => {
            out.push('a');
            push_digit(&mut out, from.0);
            push_digit(&mut out, to.0);
            push_digit(&mut out, u32::from(dice));
        }
        Action::Move { from, to, n } => {
            out.push('m');
            push_digit(&mut out, from.0);
            push_digit(&mut out, to.0);
            if u32::from(n) >= 36 * 36 {
                out.push_str("--");
            } else {
                push_digit(&mut out, u32::from(n) / 36);
                push_digit(&mut out, u32::from(n) % 36);
            }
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
    let take = |at: &mut usize| -> Result<u32, Illegal> {
        let v = bytes
            .get(*at)
            .and_then(|&c| digit(c))
            .ok_or(Illegal("bad move"))?;
        *at += 1;
        Ok(v)
    };
    while let Some(&tag) = bytes.get(at) {
        at += 1;
        let action = match tag {
            b'p' => Action::Place(Node(take(&mut at)?)),
            b'a' => {
                let (from, to) = (take(&mut at)?, take(&mut at)?);
                let dice = u8::try_from(take(&mut at)?).map_err(|_| Illegal("bad move"))?;
                Action::Attack {
                    from: Node(from),
                    to: Node(to),
                    dice,
                }
            }
            b'm' => {
                let (from, to) = (take(&mut at)?, take(&mut at)?);
                let hi = take(&mut at)?;
                let lo = take(&mut at)?;
                let n = u16::try_from(hi * 36 + lo).map_err(|_| Illegal("bad move"))?;
                Action::Move {
                    from: Node(from),
                    to: Node(to),
                    n,
                }
            }
            b'e' => Action::EndPhase,
            _ => return Err(Illegal("not a move")),
        };
        out.push(action);
    }
    Ok(out)
}

/// `<seed as 16 lowercase hex>.<map>.<seats>.<the human's actions>`.
pub fn encode(seed: u64, map: MapId, seats: u8, actions: &[Action]) -> String {
    let mut out = format!("{seed:016x}.{}.{seats}.", map.name());
    for a in actions {
        out.push_str(&encode_action(a));
    }
    out
}

/// What a link holds.
pub type Link = (u64, MapId, u8, Vec<Action>);

pub fn decode(s: &str) -> Result<Link, Illegal> {
    if s.len() > MAX_LINK {
        return Err(Illegal("the link is too long"));
    }
    let mut parts = s.splitn(4, '.');
    let (Some(seed), Some(map), Some(seats), Some(rest)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Illegal("not a game link"));
    };
    if seed.len() != 16 || !seed.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Illegal("bad seed"));
    }
    let seed = u64::from_str_radix(seed, 16).map_err(|_| Illegal("bad seed"))?;
    let map = MapId::from_name(map).ok_or(Illegal("no such map"))?;
    let seats: u8 = seats.parse().map_err(|_| Illegal("bad seat count"))?;
    Ok((seed, map, seats, decode_actions(rest)?))
}

/// Decode `s` and play it: seat 0 takes each action in turn, the computers answer, and the first
/// illegal action is refused. The game comes back with seat 0 to act, or over.
pub fn replay(s: &str) -> Result<Conquest, Illegal> {
    let (seed, map, seats, actions) = decode(s)?;
    let mut game = Conquest::new(seed, map, seats)?;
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

    fn node(game: &Conquest, name: &str) -> Node {
        game.graph().node(name).expect("a node of the map")
    }

    /// Give `seat` exactly the listed territories (every other goes to `rest`), 3 troops each.
    fn deal(game: &mut Conquest, seat: u8, rest: u8, mine: &[&str]) {
        let mine: Vec<Node> = mine.iter().map(|n| node(game, n)).collect();
        for n in game.graph().nodes().collect::<Vec<_>>() {
            game.owner[n.0 as usize] = if mine.contains(&n) { seat } else { rest };
            game.troops[n.0 as usize] = 3;
        }
    }

    #[test]
    fn both_maps_have_their_counts_and_fit_a_link() {
        for (id, nodes, regions) in [(MapId::Ring, 12, 4), (MapId::Isles, 24, 6)] {
            let game = Conquest::new(1, id, 2).expect("a game");
            assert_eq!(game.graph().len(), nodes);
            assert_eq!(game.regions().len(), regions);
            assert!(nodes <= 36, "one base-36 digit names a node");
            for n in game.graph().nodes() {
                assert!(!game.graph().neighbours(n).is_empty());
            }
            // Connected: every territory reaches every other through any seat's eyes.
            let mut all = game.clone();
            all.owner.fill(0);
            assert_eq!(all.reachable(0, Node(0)).len(), nodes);
        }
    }

    #[test]
    fn after_a_reseed_nothing_earlier_decides_the_dice() {
        let mut game = Conquest::new(5, MapId::Ring, 2).expect("a game");
        while let Phase::Reinforce(_) = game.phase() {
            let a = game.legal()[0];
            game.apply(&a).expect("legal");
        }
        let attack = game
            .legal()
            .into_iter()
            .find(|a| matches!(a, Action::Attack { dice: 3, .. }));
        let attack = attack.expect("an attack");
        let roll = |history: u64, seed: u64| {
            let mut g = game.clone();
            g.reseed(history);
            g.reseed(seed);
            g.apply(&attack).expect("legal");
            let rolled = g.rolled().expect("dice were rolled").clone();
            assert!(rolled.attack.is_sorted_by(|a, b| a >= b), "highest first");
            g.apply(&Action::EndPhase).expect("legal");
            assert_eq!(g.rolled(), None, "only the last action's dice");
            rolled
        };
        assert_eq!(roll(1, 9), roll(2, 9));
        assert!((0..20).any(|s| roll(1, s) != roll(1, 9)));
    }

    #[test]
    fn setup_is_a_pure_function_of_the_seed() {
        for seats in 2..=6 {
            let a = Conquest::new(77, MapId::Isles, seats).expect("a game");
            let b = Conquest::new(77, MapId::Isles, seats).expect("a game");
            assert_eq!(a.owner, b.owner);
            assert_eq!(a.troops, b.troops);
            let total: u32 = a.troops.iter().sum();
            assert_eq!(total, 24 + u32::from(seats) * starting(seats));
            // Dealt round-robin: the seats' territory counts differ by at most 1.
            let counts: Vec<usize> = (0..seats).map(|s| a.territories(Seat(s)).len()).collect();
            let (lo, hi) = (counts.iter().min(), counts.iter().max());
            assert!(hi.copied().unwrap_or(0) - lo.copied().unwrap_or(0) <= 1);
            assert!(a.troops.iter().all(|&t| t >= 1));
            assert_eq!(a.to_act(), Some(Seat(0)));
        }
        let a = Conquest::new(1, MapId::Isles, 2).expect("a game");
        let b = Conquest::new(2, MapId::Isles, 2).expect("a game");
        assert_ne!(a.owner, b.owner);
        assert!(Conquest::new(1, MapId::Ring, 1).is_err());
        assert!(Conquest::new(1, MapId::Ring, 7).is_err());
    }

    #[test]
    fn setup_puts_each_troop_on_the_seats_weakest_territory() {
        let g = Conquest::new(5, MapId::Ring, 6).expect("a game");
        // 6 seats on 12 territories: 2 each, 10 troops to spread, so 5 more on each: 6 and 6.
        for s in 0..6 {
            let troops: Vec<u32> = g
                .territories(Seat(s))
                .iter()
                .map(|&n| g.troops(n))
                .collect();
            assert_eq!(troops, vec![6, 6]);
        }
    }

    #[test]
    fn reinforcements_count_owned_thirds_and_region_bonuses() {
        let mut g = Conquest::new(3, MapId::Ring, 2).expect("a game");
        // 2 of 12: the floor of 3, no region.
        deal(&mut g, 0, 1, &["north-1", "east-1"]);
        assert_eq!(g.reinforcements(0), 3);
        // 6 of 12: 6 / 3 = 2, still the floor of 3.
        deal(
            &mut g,
            0,
            1,
            &[
                "north-1", "north-2", "east-1", "east-2", "south-1", "west-1",
            ],
        );
        assert_eq!(g.reinforcements(0), 3);
        // The whole north region (3 territories: bonus max(2, 1) = 2) and 3 more: 6 owned.
        deal(
            &mut g,
            0,
            1,
            &[
                "north-1", "north-2", "north-3", "east-1", "east-2", "south-1",
            ],
        );
        assert_eq!(g.reinforcements(0), 3 + 2);
        // 9 of 12 is 3 (owned / 3), plus two whole regions at 2 each.
        let nine = [
            "north-1", "north-2", "north-3", "east-1", "east-2", "east-3", "south-1", "south-2",
            "west-1",
        ];
        deal(&mut g, 0, 1, &nine);
        assert_eq!(g.reinforcements(0), 3 + 2 + 2);
        assert_eq!(g.reinforcements(1), 3);
        // Isles: 24 territories all one seat's: 24 / 3 = 8, plus 6 regions of 2.
        let mut isles = Conquest::new(3, MapId::Isles, 2).expect("a game");
        isles.owner.fill(0);
        assert_eq!(isles.reinforcements(0), 8 + 6 * 2);
        assert_eq!(bonus(3), 2);
        assert_eq!(bonus(5), 2);
        assert_eq!(bonus(8), 4);
    }

    #[test]
    fn one_attacks_dice_compare_high_to_high_and_ties_go_to_the_defender() {
        // 3 dice against 2: the two best attackers meet the two defenders.
        assert_eq!(compare(&[6, 5, 1], &[4, 3]), (0, 2));
        assert_eq!(compare(&[1, 2, 3], &[4, 4]), (2, 0));
        assert_eq!(compare(&[5, 1, 4], &[4, 3]), (0, 2));
        assert_eq!(compare(&[6, 1, 1], &[4, 3]), (1, 1));
        assert_eq!(compare(&[3, 6, 2], &[4, 3]), (1, 1));
        // Ties go to the defender.
        assert_eq!(compare(&[4, 3, 2], &[4, 3]), (2, 0));
        assert_eq!(compare(&[5, 3], &[4, 3]), (1, 1));
        // 1 against 1.
        assert_eq!(compare(&[6], &[5]), (0, 1));
        assert_eq!(compare(&[5], &[5]), (1, 0));
        assert_eq!(compare(&[1], &[2]), (1, 0));
        // 1 against 2: one pair only.
        assert_eq!(compare(&[6], &[5, 6]), (1, 0));
        assert_eq!(compare(&[6], &[5, 2]), (0, 1));
        // 2 against 1, 3 against 1.
        assert_eq!(compare(&[3, 2], &[1]), (0, 1));
        assert_eq!(compare(&[1, 1, 1], &[1]), (1, 0));
    }

    /// A game in the attack phase, seat 0 at `north-1` (`mine` troops) against seat 1 at
    /// `north-2` (`theirs` troops); every other territory is seat 1's with 3 troops.
    fn duel(mine: u32, theirs: u32) -> Conquest {
        let mut g = Conquest::new(3, MapId::Ring, 2).expect("a game");
        deal(&mut g, 0, 1, &["north-1", "south-1"]);
        let (a, b) = (node(&g, "north-1"), node(&g, "north-2"));
        g.troops[a.0 as usize] = mine;
        g.troops[b.0 as usize] = theirs;
        g.turn = 0;
        g.phase = Phase::Attack;
        g
    }

    #[test]
    fn taking_a_territory_moves_in_exactly_the_dice_rolled() {
        let mut taken = 0;
        for seed in 0..200 {
            for dice in 1..=3u8 {
                let mut g = duel(6, 1);
                g.rng = Rng::new(seed);
                let (a, b) = (node(&g, "north-1"), node(&g, "north-2"));
                g.apply(&Action::Attack {
                    from: a,
                    to: b,
                    dice,
                })
                .expect("legal");
                if g.owner(b) == Some(Seat(0)) {
                    taken += 1;
                    assert_eq!(g.troops(b), u32::from(dice));
                    // The attacker lost nothing when it won, and `dice` moved out.
                    assert_eq!(g.troops(a), 6 - u32::from(dice));
                } else {
                    assert_eq!(g.owner(b), Some(Seat(1)));
                    assert_eq!(g.troops(b), 1);
                    assert_eq!(g.troops(a), 5, "lost the pair");
                }
            }
        }
        assert!(taken > 50, "{taken}");
    }

    #[test]
    fn an_attack_must_follow_the_rules() {
        let g = duel(4, 2);
        let (a, b) = (node(&g, "north-1"), node(&g, "north-2"));
        let far = node(&g, "south-2");
        let own = node(&g, "south-1");
        let try_it = |action: Action| g.clone().apply(&action);
        assert!(
            try_it(Action::Attack {
                from: a,
                to: b,
                dice: 3
            })
            .is_ok()
        );
        assert!(
            try_it(Action::Attack {
                from: a,
                to: b,
                dice: 0
            })
            .is_err()
        );
        assert!(
            try_it(Action::Attack {
                from: a,
                to: b,
                dice: 4
            })
            .is_err()
        );
        assert!(
            try_it(Action::Attack {
                from: a,
                to: far,
                dice: 1
            })
            .is_err(),
            "not bordering"
        );
        assert!(
            try_it(Action::Attack {
                from: a,
                to: own,
                dice: 1
            })
            .is_err(),
            "own territory"
        );
        assert!(
            try_it(Action::Attack {
                from: b,
                to: a,
                dice: 1
            })
            .is_err(),
            "not yours"
        );
        let mut two = duel(2, 2);
        assert!(
            two.apply(&Action::Attack {
                from: a,
                to: b,
                dice: 2
            })
            .is_err()
        );
        assert!(
            two.apply(&Action::Attack {
                from: a,
                to: b,
                dice: 1
            })
            .is_ok()
        );
        let mut one = duel(1, 2);
        assert!(
            one.apply(&Action::Attack {
                from: a,
                to: b,
                dice: 1
            })
            .is_err()
        );
        // Nothing in the reinforce phase but placing.
        let mut r = duel(4, 2);
        r.phase = Phase::Reinforce(2);
        assert!(
            r.apply(&Action::Attack {
                from: a,
                to: b,
                dice: 1
            })
            .is_err()
        );
        assert!(r.apply(&Action::EndPhase).is_err());
        assert!(r.apply(&Action::Place(b)).is_err(), "not yours");
        assert!(r.apply(&Action::Place(a)).is_ok());
        assert_eq!(r.phase(), Phase::Reinforce(1));
        assert!(r.apply(&Action::Place(a)).is_ok());
        assert_eq!(r.phase(), Phase::Attack);
        assert_eq!(r.troops(a), 6);
    }

    #[test]
    fn a_move_needs_a_connected_path_of_your_own() {
        let mut g = Conquest::new(3, MapId::Ring, 2).expect("a game");
        // north-1, north-2, north-3 are a chain; south-3 is cut off from them by seat 1.
        deal(&mut g, 0, 1, &["north-1", "north-2", "north-3", "south-3"]);
        g.turn = 0;
        g.phase = Phase::Move(false);
        let (a, c) = (node(&g, "north-1"), node(&g, "north-3"));
        let apart = node(&g, "south-3");
        let mut bad = g.clone();
        assert!(
            bad.apply(&Action::Move {
                from: a,
                to: apart,
                n: 1
            })
            .is_err()
        );
        let mut far = g.clone();
        assert!(
            far.apply(&Action::Move {
                from: a,
                to: c,
                n: 3
            })
            .is_err(),
            "must leave 1"
        );
        assert!(
            far.apply(&Action::Move {
                from: a,
                to: c,
                n: 0
            })
            .is_err()
        );
        assert!(
            far.apply(&Action::Move {
                from: a,
                to: a,
                n: 1
            })
            .is_err()
        );
        assert!(
            far.apply(&Action::Move {
                from: a,
                to: c,
                n: 2
            })
            .is_ok()
        );
        assert_eq!((far.troops(a), far.troops(c)), (1, 5));
        // Once only.
        assert_eq!(far.phase(), Phase::Move(true));
        assert!(
            far.apply(&Action::Move {
                from: c,
                to: a,
                n: 1
            })
            .is_err()
        );
        assert_eq!(far.legal(), vec![Action::EndPhase]);
        // Then the turn passes to seat 1, who reinforces.
        far.apply(&Action::EndPhase).expect("ends");
        assert_eq!(far.to_act(), Some(Seat(1)));
        assert!(matches!(far.phase(), Phase::Reinforce(_)));
        // Chains of your own territories do connect (north-1 to north-3 is two steps).
        assert!(g.reachable(0, a).contains(&c));
        assert!(!g.reachable(0, a).contains(&apart));
    }

    #[test]
    fn conquest_places_the_winner_first_and_the_knocked_out_by_how_late() {
        for seed in 0..500u64 {
            let mut g = Conquest::new(3, MapId::Ring, 3).expect("a game");
            // Seat 0 holds all but two territories; seat 2 is already out; seat 1 has the last.
            deal(&mut g, 0, 0, &[]);
            let (a, b) = (node(&g, "north-1"), node(&g, "north-2"));
            g.owner[b.0 as usize] = 1;
            g.troops[b.0 as usize] = 1;
            g.knocked.push(2);
            g.troops[a.0 as usize] = 5;
            g.turn = 0;
            g.phase = Phase::Attack;
            g.rng = Rng::new(seed);
            g.apply(&Action::Attack {
                from: a,
                to: b,
                dice: 3,
            })
            .expect("legal");
            if g.owner(b) == Some(Seat(0)) {
                assert_eq!(g.to_act(), None);
                assert_eq!(
                    g.placing(),
                    Some(Placing::ranked(vec![
                        vec![Seat(0)],
                        vec![Seat(1)],
                        vec![Seat(2)]
                    ]))
                );
                assert!(g.legal().is_empty());
                assert!(g.apply(&Action::EndPhase).is_err());
                return;
            }
            assert_eq!(g.to_act(), Some(Seat(0)));
        }
        panic!("no seed won the attack");
    }

    #[test]
    fn the_round_limit_places_by_territories_then_troops_then_seat() {
        let mut g = Conquest::new(3, MapId::Ring, 4).expect("a game");
        // Seat 0: 3 territories, 9 troops. Seat 1: 4, 8. Seat 2: 4, 8 (ties seat 1). Seat 3: 1.
        let names = [
            ("north-1", 0, 3),
            ("north-2", 0, 3),
            ("north-3", 0, 3),
            ("east-1", 1, 2),
            ("east-2", 1, 2),
            ("east-3", 1, 2),
            ("south-1", 1, 2),
            ("south-2", 2, 2),
            ("south-3", 2, 2),
            ("west-1", 2, 2),
            ("west-2", 2, 2),
            ("west-3", 3, 1),
        ];
        for (name, seat, troops) in names {
            let n = node(&g, name);
            g.owner[n.0 as usize] = seat;
            g.troops[n.0 as usize] = troops;
        }
        g.round = ROUND_LIMIT;
        g.turn = 3;
        g.phase = Phase::Move(true);
        g.apply(&Action::EndPhase).expect("ends the last round");
        assert_eq!(g.to_act(), None);
        // Seats 1 and 2 hold 4 each; troops 8 and 8 tie; the earlier seat (1) places higher.
        assert_eq!(
            g.placing(),
            Some(Placing::ranked(vec![
                vec![Seat(1)],
                vec![Seat(2)],
                vec![Seat(0)],
                vec![Seat(3)],
            ]))
        );
        // One more troop on seat 2 beats seat 1.
        let mut h = g.clone();
        h.placing = None;
        h.round = ROUND_LIMIT;
        h.turn = 3;
        h.phase = Phase::Move(true);
        let w = node(&h, "west-1");
        h.troops[w.0 as usize] += 1;
        h.apply(&Action::EndPhase).expect("ends");
        assert_eq!(
            h.placing().map(|p| p.groups()[0].clone()),
            Some(vec![Seat(2)])
        );
    }

    #[test]
    fn knocked_out_seats_place_below_the_live_ones_at_the_limit() {
        let mut g = Conquest::new(3, MapId::Ring, 3).expect("a game");
        deal(&mut g, 0, 1, &["north-1"]);
        g.knocked = vec![2];
        g.round = ROUND_LIMIT;
        g.turn = 1;
        g.phase = Phase::Move(true);
        g.apply(&Action::EndPhase).expect("ends");
        assert_eq!(
            g.placing(),
            Some(Placing::ranked(vec![
                vec![Seat(1)],
                vec![Seat(0)],
                vec![Seat(2)]
            ]))
        );
    }

    #[test]
    fn a_seat_with_no_territories_is_skipped() {
        let mut g = Conquest::new(3, MapId::Ring, 3).expect("a game");
        deal(&mut g, 0, 2, &["north-1"]);
        g.turn = 0;
        g.phase = Phase::Move(true);
        g.apply(&Action::EndPhase).expect("ends");
        assert_eq!(g.to_act(), Some(Seat(2)), "seat 1 holds nothing");
        assert_eq!(g.round(), 1);
        g.phase = Phase::Move(true);
        g.apply(&Action::EndPhase).expect("ends");
        assert_eq!(g.to_act(), Some(Seat(0)));
        assert_eq!(g.round(), 2);
    }

    /// A human who takes the first legal action each time, through the link.
    fn play_by_link(map: MapId, seed: u64, turns: usize) -> (String, Conquest) {
        let mut actions: Vec<Action> = Vec::new();
        let mut game = replay(&encode(seed, map, 2, &actions)).expect("a game");
        for _ in 0..turns {
            let Some(&first) = game.legal().first() else {
                break;
            };
            actions.push(first);
            game = replay(&encode(seed, map, 2, &actions)).expect("legal");
        }
        (encode(seed, map, 2, &actions), game)
    }

    #[test]
    fn replaying_a_link_gives_the_same_state() {
        for map in [MapId::Ring, MapId::Isles] {
            let (link, game) = play_by_link(map, 0xC0FFEE, 120);
            assert!(game.round() > 1 || game.placing().is_some());
            let again = replay(&link).expect("replays");
            assert_eq!(again.owner, game.owner);
            assert_eq!(again.troops, game.troops);
            assert_eq!(again.turn, game.turn);
            assert_eq!(again.phase, game.phase);
            assert_eq!(again.round, game.round);
            let (seed, m, seats, actions) = decode(&link).expect("decodes");
            assert_eq!((seed, m, seats), (0xC0FFEE, map, 2));
            assert_eq!(encode(seed, m, seats, &actions), link);
        }
    }

    #[test]
    fn an_illegal_action_in_a_link_is_refused() {
        let start = replay(&encode(9, MapId::Isles, 2, &[])).expect("a game");
        let theirs = start
            .graph()
            .nodes()
            .find(|&n| start.owner(n) == Some(Seat(1)))
            .expect("seat 1 holds something");
        let mine = start
            .graph()
            .nodes()
            .find(|&n| start.owner(n) == Some(Seat(0)))
            .expect("seat 0 holds something");
        assert!(replay(&encode(9, MapId::Isles, 2, &[Action::Place(theirs)])).is_err());
        assert!(replay(&encode(9, MapId::Isles, 2, &[Action::Place(mine)])).is_ok());
        assert!(
            replay(&encode(9, MapId::Isles, 2, &[Action::EndPhase])).is_err(),
            "must place"
        );
        let attack = Action::Attack {
            from: mine,
            to: theirs,
            dice: 1,
        };
        assert!(replay(&encode(9, MapId::Isles, 2, &[attack])).is_err());
        // Too many placements: after the troops are placed a Place is refused.
        let left = match start.phase() {
            Phase::Reinforce(n) => n,
            _ => 0,
        };
        let many = vec![Action::Place(mine); left as usize + 1];
        assert!(replay(&encode(9, MapId::Isles, 2, &many)).is_err());
    }

    #[test]
    fn hostile_links_are_refused_without_panicking() {
        for bad in [
            "",
            ".",
            "...",
            "zz.isles.2.",
            "0000000000000001.isles.2",
            "0000000000000001.nowhere.2.",
            "0000000000000001.isles.9.",
            "0000000000000001.isles.1.",
            "0000000000000001.isles.x.",
            "0000000000000001.isles.2.p",
            "0000000000000001.isles.2.pz",
            "0000000000000001.isles.2.p-",
            "0000000000000001.isles.2.a1",
            "0000000000000001.isles.2.m1234",
            "0000000000000001.isles.2.q",
            "0000000000000001.isles.2.zzzzzzzz",
            "0000000000000001.isles.2.é",
            "0000000000000001.isles.2.pzzzz",
            "0000000000000001.isles.2.a000",
            "0000000000000001.isles.2.m00zz",
            "0000000000000001.ring.2.p9",
            "0000000000000001.ring.2.p0.e",
        ] {
            assert!(replay(bad).is_err(), "{bad:?}");
        }
        assert!(replay(&"e".repeat(MAX_LINK + 1)).is_err());
        assert!(replay(&format!("0000000000000001.isles.2.{}", "e".repeat(5_000))).is_err());
        // An action after the game ended is refused too.
        assert!(decode_actions("p").is_err());
        assert!(decode_actions("a00").is_err());
        assert_eq!(decode_actions("e").ok(), Some(vec![Action::EndPhase]));
    }

    #[test]
    fn actions_round_trip_through_text() {
        let all = [
            Action::Place(Node(0)),
            Action::Place(Node(23)),
            Action::Attack {
                from: Node(3),
                to: Node(20),
                dice: 3,
            },
            Action::Move {
                from: Node(1),
                to: Node(2),
                n: 1,
            },
            Action::Move {
                from: Node(35),
                to: Node(0),
                n: 1295,
            },
            Action::EndPhase,
        ];
        for a in all {
            let text = encode_action(&a);
            assert_eq!(decode_actions(&text).ok(), Some(vec![a]), "{text}");
        }
        assert!(decode_actions(&encode_action(&Action::Place(Node(99)))).is_err());
        assert!(
            decode_actions(&encode_action(&Action::Move {
                from: Node(0),
                to: Node(1),
                n: 1296
            }))
            .is_err()
        );
    }

    #[test]
    fn a_computer_against_computer_game_ends_within_the_limit_on_both_maps() {
        for (map, seats) in [
            (MapId::Ring, 2),
            (MapId::Isles, 2),
            (MapId::Isles, 3),
            (MapId::Isles, 6),
        ] {
            for seed in 1..=3u64 {
                let mut g = Conquest::new(seed, map, seats).expect("a game");
                let mut steps = 0u32;
                while let Some(seat) = g.to_act() {
                    assert!(g.round() <= ROUND_LIMIT, "{map:?} {seed}");
                    let action = g
                        .engine_action(0, 0)
                        .expect("the computer always has an action");
                    assert!(g.legal().contains(&action), "{action:?} for {seat:?}");
                    g.apply(&action).expect("the computer plays legally");
                    steps += 1;
                    assert!(steps < 100_000, "{map:?} {seed} {seats}");
                }
                let placing = g.placing().expect("finished");
                let seated: usize = placing.groups().iter().map(Vec::len).sum();
                assert_eq!(seated, usize::from(seats), "every seat is placed");
                assert!(g.round() <= ROUND_LIMIT + 1);
            }
        }
    }

    #[test]
    fn the_same_seed_plays_the_same_game() {
        let play = |seed| {
            let mut g = Conquest::new(seed, MapId::Isles, 2).expect("a game");
            while let Some(a) = g.engine_action(0, 0) {
                g.apply(&a).expect("legal");
            }
            (g.placing(), g.round(), g.owner.clone(), g.troops.clone())
        };
        assert_eq!(play(11), play(11));
    }

    #[test]
    fn the_arena_runs_two_seat_conquest() {
        use crate::arena::{Arena, Player};
        let start = Conquest::new(1, MapId::Ring, 2).expect("a game");
        let report = Arena::new(vec![
            Player::<Conquest>::engine("greedy", 0, 0),
            Player::<Conquest>::random("random"),
        ])
        .games(2)
        .seed(4)
        .max_moves(200_000)
        .key("conquest/area")
        .run(start);
        assert_eq!(report.games, 4);
        assert!(report.pairs.iter().all(|p| p.capped == 0));
    }

    #[test]
    fn every_built_in_map_can_be_drawn() {
        for map in [MapId::Ring, MapId::Isles] {
            let g = Graph::parse(map.text()).expect("parses");
            assert!(g.drawable(), "{}", map.name());
        }
    }
}
