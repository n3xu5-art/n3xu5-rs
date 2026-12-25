# Map, many-player and deck-building games

*Written 2026-11-18. Nova asked how we'd do "risk/dominion type games", then said "really just keep
developing game types". These are **our own games in those genres**: game mechanics (area control
with dice, deck-building) are free to use; names, maps, card sets and art belong to their owners,
and we copy none of them (as with Collection Deck, §1 of its design). Status: designed. The
engine work is for C; the games are briefed after it. Status (2026-12-23): the engine (RS-141),
Conquest (RS-143) and Commons (RS-144) are live since the 2026-12-16 deploy; Conquest's drawn
maps (#83) since 2026-12-23.*

## 1. What the engine needs that it doesn't have

`crates/board` today is two sides on a grid, everything visible, one action a turn. These genres
need four things more. Each is general, so every later game gets it:

| Need | Today | Change |
|---|---|---|
| **Maps** | `Shape`: a grid of any number of dimensions | `Graph`: named nodes, edges between them, nodes grouped into regions. A grid becomes the special case `Graph::grid(shape)`, so the placing games and checkers keep working. A real place (a paintball field's zones, a city's districts) is a `Graph` read from a file. |
| **Many players** | `Side`: `First`, `Second` | `Seat(u8)`, 2 to 6, turn order a list. Two-player games keep `Side` as names for seats 0 and 1. |
| **Phases** | One action a turn | A turn is a list of small actions ending with `EndPhase`. Conquest: reinforce, attack, move. Deck-building: play, buy, clean up. `deck::Action` already works this way. |
| **Hidden and random** | Everything visible; the computer looks ahead | Dice and shuffles from `Rng` (seeded, so a game replays). Each seat sees a **view**: the public state plus its own hand. The computer plays from its view by **sampling**: it deals the unseen cards many ways, plays each future out quickly, and picks the move that wins most often (Monte Carlo search). |

**The result** becomes a **placing**: an order of seats, ties allowed. Win, lose and draw are the
two-seat case. The arena and the ratings read placings (`GAME-RATINGS.md` §3: a placing is scored
as pairwise results against every other seat).

## 2. The games, in order

1. **Conquest** (working name), area control on a map, 2–6 seats, dice. Our own rules, written
   in its design when it's briefed. It's the "battlefield" game: the same engine runs a
   paintball field or a city if its map is one.
2. **A deck-builder** (working name), 2–4 seats: everyone starts with the same small deck and
   buys cards from a shared market to build an engine, then converts it to points. Our own cards.

Both are played against the computer first, with the game in the link like checkers. Only the
seat that clicked can see its hand. Peeking at the seed only cheats yourself (`COLLECTION-DECK.md`
§3 reasons the same way).

**People against people, with hidden cards**, can't live in the link: anyone could read the
others' hands. Those games are kept on the server and need sign-in, so they wait for the
serious-updates deploy, like ratings (`GAME-RATINGS.md` §8).

## 3. Ratings

Two new objective types in `GAME-RATINGS.md` §1:

- **`control`**: hold territory, take regions (conquest).
- **`engine`**: build an economy and convert it to points (deck-builders).

**Alliances and king-making.** In games with three or more seats, players can gang up on whoever
is leading, so a placing says less about skill. Proposed: placings in 3+ seat games count at half
K until the arena shows that ratings from them still predict results (the arena can measure that
with computer seats).

## 4. Work, in order

| Step | Who | What |
|---|---|---|
| 1 | C | `Graph`, `Seat`, phases and views in `crates/board`, with every existing game moved onto them and its tests unchanged |
| 2 | O, reviewed by C | Conquest against the computer, from a brief |
| 3 | C | The sampling player, proven in the arena against the depth-search players where both apply. **Done:** built 12-14 with Commons (DECKBUILDER.md §10, round 4); against search 12-17 (ARENA.md §8) |
| 4 | O, reviewed by C | The deck-builder against the computer |
| 5 | C, after the serious updates | People against people, with hidden hands, kept on the server. **Conquest built 12-24** (GAMES-WITH-FRIENDS.md); Commons and Collection Deck next |

## 5. The audit-log bridge

Nova, 11-18: she saw a medical-record system called Epic and thought a games company would have
"the software for auditable fast stuff". (It's Epic Systems, not Epic Games, but the idea holds.)
Every game here is already an **event log with deterministic replay**: the link is every move
from the start, and the server rebuilds the state from it, the same way every time. That's the
shape of an auditable record: append-only events, a state anyone can recompute, and a check that
refuses an impossible event. The engine rules in §1 keep that true: seeded randomness, actions as
data, no hidden state outside the log. So the game engine can be lifted out later as a general
**event-log engine** for things that need an audit trail (a ledger, a co-op's votes, a chain of
custody), with the arena as its load test.
