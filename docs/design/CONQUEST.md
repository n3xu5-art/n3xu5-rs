# Conquest: area control on a map

*Written 2026-12-03 by C (MAP-GAMES.md §2, step 2). Our own rules, decided here. The engine it stands
on is RS-141 (`Seat`, `Graph`, `Placing`, `Play`).*

## 1. What it is

Two to six seats take turns on a map of named territories grouped into regions. You win by being the
last seat with territories, or by holding the most when the round limit comes. It is the "battlefield"
game of MAP-GAMES.md: the same rules run on any `Graph`, so a paintball field's zones or a city's
districts are just another map file.

Played against the computer first, the whole game in the link like checkers: the seed and every action
from the start. Nothing is hidden, so the link can carry it (MAP-GAMES.md §2).

## 2. The board

- A map is a `Graph` (`Graph::parse`): territories are nodes, borders are edges, regions are named groups
  of territories. Two maps ship: **Ring** (12 territories, 4 regions, a test map) and **Isles** (24
  territories, 6 regions, the default). They live as text files in `crates/board/maps/` and are part of
  the binary.
- Each territory has an owner (a seat) and a number of troops, at least 1.
- **Region bonus:** holding every territory of a region gives `bonus(region) = max(2, territories / 2)`
  extra troops each turn.

## 3. Setup

The seed shuffles the territories and deals them round-robin from seat 0; each starts with 1 troop. Each
seat then has `starting(seats) = 40 - 5 * seats` troops to spread, which the setup does for every seat:
one at a time, in turn order, each onto the seat's own territory with the fewest troops (ties: the first
in map order). So setup is a pure function of the seed: no choices, nothing to sample.

## 4. A turn: three phases

1. **Reinforce.** The seat gets `max(3, owned / 3) + region bonuses` troops and places them one action at a
   time on its own territories (`Place(node)`). The phase ends when all are placed.
2. **Attack**, any number of times, then `EndPhase`. `Attack(from, to, dice)`: `from` is the seat's, with at
   least 2 troops; `to` borders it and belongs to another seat; `dice` is 1 to 3 and at most `troops(from) -
   1`. The defender rolls `min(2, troops(to))` dice. Sort both rolls high to low and compare pairs: the higher
   die wins the pair and a tie goes to the defender; each lost pair costs that side one troop. If `to` reaches
   0, the attacker takes it and moves in `dice` troops (always exactly that many, so there's no choice to
   sample). Dice come from the game's `Rng` (`Rng::die(6)`), seeded, so the game replays.
3. **Move**, once or not at all, then `EndPhase`: `Move(from, to, n)` between two of the seat's territories
   joined by a path of its own territories, `1 <= n <= troops(from) - 1`.

A seat with no territories is out; its turns are skipped.

## 5. The end, and placings

- **Conquest:** one seat holds every territory. It places first; the others are placed by the round they
  were knocked out, later is better.
- **Round limit:** after 60 rounds (a round is every live seat's turn once), seats are placed by territories
  held, then troops, then the earlier seat in turn order. Seats out earlier are placed below, as above.

The result is a `Placing`. With 3+ seats it counts at half K in the ratings (MAP-GAMES.md §3), so RS-141's
`Placing` gains a constructor from an ordered list of groups (`Placing::ranked`).

## 6. The computer

The first computer is greedy and seeded, so it replays: it reinforces the territory on its border with the
fewest troops; attacks whenever it would roll 3 dice against at most 2, from its strongest border
territory; and moves troops from its strongest interior territory toward the border. The sampling player
(MAP-GAMES.md step 3) comes after, and the arena compares them.

## 7. Actions as data

`enum Action { Place(Node), Attack { from: Node, to: Node, dice: u8 }, Move { from: Node, to: Node, n: u16 },
EndPhase }`. The link encodes the seed, the map's name and the actions, as checkers' link does. Replaying
refuses any illegal action, so a hand-edited link can't cheat the rules (it can only cheat the player who
edits it).

## 8. Out of scope for the first version

Cards for extra troops, fog of war, alliances and diplomacy, people against people (MAP-GAMES.md step 5; built 12-24, GAMES-WITH-FRIENDS.md).

## 9. The page, first version

`/games/conquest`: the board is the regions as headed lists of territories, each with owner and
troops, and the legal actions of the phase as links, like the other games' move links, so it works
without JavaScript and reads in order with a screen reader.

**The drawn map (2026-12-18).** Map files may place each node with `pos <node> <x> <y>` (0 to 1000, `y`
down; `Graph::parse`, `Graph::drawable`), and both built-in maps do. The page draws it with the shared
map drawing (`crates/web/src/map.rs`), above the lists: each region a shaded island with its name,
each territory a disc with its troops, coloured and outlined by owner (the outline tells seats apart
without colour), and each territory a link to the phase's most natural action for it: place a troop;
choose where to attack or move from; attack with the most dice; move all but one; the chosen territory
again to choose again. Every exact choice (fewer dice, one troop) stays in the list below. The drawing
is shared on purpose: Sneakernet's drops and towers, and any later map of places, use the same one.

## 10. As built (RS-143, 2026-12-03): the readings taken

- **Setup (§3):** the starting troops are spread on top of the 1 each territory is dealt.
- **Move (§4.3):** after a `Move` the turn still ends with an explicit `EndPhase`.
- **Taking a territory (§4.2):** the attacker moves in `dice` troops, or `troops(from) - 1` if it lost
  some in that roll, so `from` never empties.
- **Placings (§5):** two seats knocked out in the same round are placed by who went out later, so a
  placing has no ties from knock-outs.
- **The computer (§6):** "3 dice against at most 2" is every attack with 3 dice to roll (the defender never
  rolls more than 2). It attacks from its strongest border territory when that has 4 or more troops, at the
  enemy neighbour with the fewest troops, and moves all but one troop from its strongest interior territory
  to its weakest reachable border territory.
- **The link (§7):** `seed.map.seats.actions`, holding only the person's own actions (seat 0); replay
  plays the computer's turns itself and refuses the first illegal action. At most 24 kB on the page.
- **Measured:** a two-seat computer game on Isles ends by conquest in rounds 5 to 12 (seeds 1 to 3), in
  about 0.1 ms in a release build.
