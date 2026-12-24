# Commons: a deck-builder about building a co-op

*Written 2026-12-03 by C (MAP-GAMES.md §2, step 4). Our own game, our own cards and names. It stands on
RS-141 (`Seat`, `Placing`, `Play`, `Rng`) and plays against the computer first, in the link.*

## 1. The idea

Two to four seats each build a small co-op from the same start. Every seat begins with the same ten
cards; each turn you draw five, play them for **labour** (to hire people from a shared market) and
**goodwill** (points, mostly), and what you hire joins your deck. A good deck is an engine: cards that
draw cards, make labour, and turn labour into goodwill. The theme is n3xu5's own: people and the
commons, not conquest or money.

## 2. Cards

Every card has a **cost** (labour to hire it), a **type**, and an **effect** that is data, not code:
a short list of steps from a fixed set (§3), so new cards are a table entry.

| Card | Cost | Type | Effect |
|---|---|---|---|
| **Volunteer** | 0 | labour | +1 labour (the starting deck has 7) |
| **Neighbour** | 0 | goodwill | +1 goodwill at the end (the starting deck has 3) |
| Organiser | 3 | action | +2 cards |
| Tool library | 4 | labour | +2 labour |
| Potluck | 2 | action | +1 action, +1 labour |
| Mentor | 4 | action | +1 card, +1 action, trash a card from your hand (optional) |
| Workshop | 4 | action | hire a card costing up to 4 for free |
| Mutual aid | 5 | action | +2 cards; every other seat draws 1 |
| Assembly | 5 | action | +1 card, +2 actions, +1 labour |
| Commons fund | 5 | labour | +3 labour |
| Garden | 4 | goodwill | +2 goodwill at the end |
| Cooperative | 6 | goodwill | +4 goodwill at the end |
| Charter | 8 | goodwill | +7 goodwill at the end |

The market holds 10 copies of each hireable card (8 of each goodwill card with 2 seats, 12 with 3 or 4).

## 3. Effect steps (the whole vocabulary)

`Cards(n)` draw n; `Actions(n)`; `Labour(n)`; `Goodwill(n)` (counted at the end, from the card wherever it
is in your deck); `Trash(up_to)` from hand, chosen; `Gain(max_cost)` from the market, chosen, to your discard;
`OthersDraw(n)`. A card's effect is a list of these, applied in order. Nothing else, so the computer and the
rules engine share one interpreter and a card can't do something the engine doesn't know.

## 4. A turn

1. **Act:** you start with 1 action. Play action cards from your hand, each spending 1 action and doing its
   steps. `EndPhase`.
2. **Hire:** play any labour cards (free), then hire cards from the market, each costing its labour,
   starting with 1 hire (no card gives more hires in the first version). `EndPhase`.
3. **Clean up** (automatic): hand and played cards to your discard; draw five, shuffling the discard into
   a new draw pile when the draw pile runs out, with the game's `Rng`.

## 5. The end, and placings

The game ends after the turn in which the market has **three piles empty** or the **Charter** pile is
empty. Seats are placed by goodwill, then by fewer turns taken, then tied (`Placing::ranked`).

## 6. Hidden hands and the computer

Each seat sees its own hand and everyone's played cards and discards (`Play::view`). Against the computer,
the seed is in the link, so peeking only cheats yourself (COLLECTION-DECK.md §3 reasons the same way).
The first computer is a fixed buying rule ("big money with one engine card"): hire the most expensive
goodwill card affordable at 6+ labour, else Commons fund at 6, else one Organiser or Assembly, else Tool
library; play actions that give actions first. The sampling player (MAP-GAMES step 3) comes later and the
arena compares them.

## 7. Actions as data, and the link

`enum Action { Play(card index in hand), Trash(Vec<index>), Gain(card id), Hire(card id), EndPhase }`.
The link is `seed.seats.actions` of the person's own actions; replay plays the computer itself and refuses
the first illegal action, as Conquest does (CONQUEST.md §10).

## 8. The page, first version

`/games/commons`: your hand as a list of cards with their effects in words, the market as a table (card,
cost, left), your deck's counts (draw, discard), each seat's goodwill so far, and the legal actions as links.
No drawing, no JavaScript, reads in order. Card text is plain words, not icons.

## 9. Out of scope for the first version

More than one hire a turn, attack cards (cards that hurt other seats), expansions, people against people
(MAP-GAMES step 5). Card balance is a first guess: the arena (two computers, many seeds) is how it gets
tuned, and the numbers here change by that, not by taste.

## 10. As built (RS-144, 2026-12-03): the readings taken, and the first balance data

- **Market (§2):** Volunteer and Neighbour are never in the market; the three goodwill cards have 8 copies
  with 2 seats and 12 with 3 or 4; 11 piles.
- **Setup:** each seat in turn order shuffles its ten and draws five; a hand is kept sorted by card.
- **Phases (§4):** each ends only with an explicit `EndPhase`; action cards play in the act phase, labour
  cards in the hire phase.
- **Steps (§3):** `Trash` may take none; `Gain` is mandatory while a pile fits and costs no hire; trashed
  cards leave the game; Mutual aid's draws for others go into hands already drawn (they hold six).
- **The end (§5):** checked after each turn; later seats have then had one turn fewer, which the tie-break
  uses.
- **The link:** `seed.seats.actions`, the person's own actions only, as Conquest's (CONQUEST.md §10).
- **Balance, 200 seeds and both seat orders (400 games each):** the §6 computer against itself, first seat
  182 wins, second 194, 24 draws; against `random`, 400 to 0. **Finding:** §6's rule never hires a Commons
  fund, because at 6 or more labour a goodwill card is always affordable first. Next: a buying rule that
  builds before it scores (or a sampling player) and an arena comparison, then tune the costs by the data.
  Reproduce: `cargo test --release -p n3xu5-board commons_arena_numbers -- --ignored --nocapture`.

### Balance, round 2 (queue row 67, 2026-12-03)

A second computer, `Builder(N)` (`commons::Computer`), hires only engine and labour cards for its first N
turns, by the fixed priority Assembly, Organiser, Commons fund, Tool library, Workshop, Mutual aid, Potluck,
Mentor (the best it can afford; no card was dropped as useless), then follows §6. It uses the same
interpreter and actions as data. Reproduce:
`cargo test --release -p n3xu5-board commons_builder -- --ignored --nocapture`. Two seats, 200 seeds, both
seat orders (400 games each). W/L/D are for the first-named computer.

| Match | W | L | D | Mean goodwill per seat | Mean turns per seat |
|---|---|---|---|---|---|
| §6 vs §6 | 183 | 183 | 34 | 35.1 | 37.5 |
| Builder(4) vs §6 | 82 | 304 | 14 | 35.8 | 38.0 |
| Builder(6) vs §6 | 42 | 355 | 3 | 36.8 | 39.8 |
| Builder(8) vs §6 | 43 | 355 | 2 | 38.7 | 42.9 |
| Builder(4) vs Builder(4) | 191 | 191 | 18 | 37.8 | 38.4 |
| Builder(6) vs Builder(6) | 175 | 175 | 50 | 34.0 | 30.6 |
| Builder(8) vs Builder(8) | 176 | 176 | 48 | 32.6 | 25.5 |

Hires per game per seat, averaged over both orders (Garden, Cooperative, Charter, then the engine cards):

| Computer | Garden | Coop. | Charter | Organiser | Tool lib. | Assembly | Potluck | Commons fund | Workshop, Mentor, Mutual aid |
|---|---|---|---|---|---|---|---|---|---|
| §6 | 4.0 | 4.0 | 1.2 | 0.85 | 5.0 | 0.15 | 0 | 0 | 0 |
| Builder(4) | 3.9 | 4.0 | 1.6 | 3.2 | 5.0 | 0.5 | 0.3 | 0 | 0 |
| Builder(6) | 2.0 | 4.0 | 1.6 | 4.3 | 5.0 | 1.0 | 0.5 | 0 | 0 |
| Builder(8) | 0.8 | 4.0 | 1.7 | 4.7 | 5.0 | 1.7 | 0.7 | 0 | 0 |

- **Strongest N:** 4, and it still loses to §6 (82 wins to 304). Longer building is worse: 6 and 8 win about
  10%. Building does not pay back inside a game of about 38 turns a seat; the game ends on the market
  running out, not on deck quality. Builder against itself is level, as it must be.
- **Never bought, by either computer:** Commons fund, Mentor, Workshop, Mutual aid. Even Builder, which
  ranks the fund third, never reaches 6 labour while it is still building, and its Tool library (cost 3)
  and Organiser (cost 3) are always affordable first. Workshop and Mutual aid rank below the Tool library,
  so they are only reachable once its pile is gone. These three are untested by this rule, not shown
  to be bad.
- **Always bought:** the Tool library (5.0 a seat, so its pile of 10 is gone every game), then Garden and
  Cooperative (4.0 each, their piles of 8 gone every game). Those three piles are the end of the game.
- **Proposed cost changes (not applied; they are a design change, Nova's or the strongest model's call):**
  1. **Tool library 3 to 4.** Evidence: bought out in every game by every computer; +2 labour at 3 is the
     only labour card anyone buys. This makes it compete with Organiser and Potluck.
  2. **Commons fund 6 to 5.** Evidence: hired 0 times in 2,800 games; at 6 it competes with Cooperative
     (+4 goodwill) and loses, and +3 labour for 6 is a weak return next to the Tool library.
  3. **Workshop 4 to 3 and Mutual aid 5 to 4.** Evidence: 0 hires in every match, but only because the
     rule ranks them behind cards always affordable first, so this is a weak case: re-run with a rule that
     ranks them higher before applying. Mentor (4) is the same, with the added doubt that a hand-trash
     card helps a rule that never trashes.
  4. **Garden pile and Cooperative pile at 8 stay, but the Charter (8) is bought only 1.2 to 1.7 times:**
     no change proposed; it is the end condition and reads as intended.
  The next study needs a computer that ranks cards by value rather than a fixed list (the sampling player of
  §6), since fixed rules can only report which cards they ignore.

### Round 3, after the two cost changes (2026-12-03)

Applied from round 2: **Tool library 3 to 4** and **Commons fund 6 to 5** (§2 table and the card table). The
other two proposals (Workshop, Mutual aid, Mentor) stay proposals. Same arena, same 200 seeds, both orders
(400 games each); W/L/D are for the first-named computer. §6 against itself, by seat: first seat 208, second
184, 8 drawn (was 182, 194, 24); §6 against `random`, 400 to 0.

| Match | W | L | D | Goodwill per seat | Turns per seat |
|---|---|---|---|---|---|
| §6 vs §6 | 191 | 191 | 18 | 35.0 | 38.3 |
| Builder(4) vs §6 | 98 | 285 | 17 | 36.0 | 39.9 |
| Builder(6) vs §6 | 66 | 328 | 6 | 36.6 | 41.6 |
| Builder(8) vs §6 | 65 | 325 | 10 | 38.6 | 44.4 |
| Builder(4) vs Builder(4) | 183 | 183 | 34 | 36.9 | 40.1 |
| Builder(6) vs Builder(6) | 183 | 183 | 34 | 32.7 | 32.1 |
| Builder(8) vs Builder(8) | 178 | 178 | 44 | 32.3 | 27.8 |

Hires per game per seat, averaged over both orders:

| Computer | Garden | Coop. | Charter | Organiser | Tool lib. | Assembly | Potluck | Commons fund | Workshop, Mentor, Mutual aid |
|---|---|---|---|---|---|---|---|---|---|
| §6 | 4.0 | 4.0 | 1.15 | 0.85 | 5.0 | 0.15 | 0 | 0 | 0 |
| Builder(4) | 4.0 | 4.0 | 1.4 | 3.2 | 5.0 | 0.5 | 0.3 | 0 | 0 |
| Builder(6) | 2.1 | 4.0 | 1.4 | 4.3 | 5.0 | 1.0 | 0.6 | 0 | 0 |
| Builder(8) | 0.9 | 4.0 | 1.7 | 4.7 | 5.0 | 1.6 | 1.2 | 0 | 0 |

- **What moved:** Builder lost less to §6 (Builder(4) 98 wins, up from 82; Builder(6) 66, up from 42; Builder(8)
  65, up from 43), but §6 is still clearly stronger, so the page keeps §6. Goodwill and game length barely
  changed. The Tool library is still bought out every game by every computer (5.0 a seat, its pile of 10);
  Garden and Cooperative still sell out (4.0 a seat).
- **Still never hired, by either computer:** Commons fund (0 in 2,800 games again), Mentor, Workshop and
  Mutual aid. The fund at 5 still sits behind Assembly (also 5) in Builder's list and behind goodwill cards
  in §6, so a fixed rule cannot show whether it is now worth hiring; only a value-ranking player can.
- **Next:** the sampling player of §6, then re-judge the fund, Workshop, Mutual aid and Mentor with it.

### Round 4, the sampling player (queue row 67, 2026-12-14)

The sampling player of §6 (MAP-GAMES.md step 3) is built: `n3xu5_board::sample` is the game-free part
(a `Sample` trait and `choose`), and `Commons::sampler_action` uses it. For each legal action it deals the
unseen cards from its own seat's view, plays the future out with §6's rule for every seat, and takes the
action with the best mean result. Readings taken:

- **What a seat knows.** It remembers the starting deck and every hire, gain and trash (all face up), so it
  knows which cards each other seat holds between hand and draw pile, not which are where; of its own it
  knows its hand and which cards are in its draw pile, not their order. A deal shuffles each other seat's
  hand and draw pile together and deals them again at their sizes, shuffles its own draw pile, and reseeds
  the game's future shuffles. Discards, played cards and the market stay.
- **Labour first.** Labour cards are played before any choice, since playing one only adds labour.
- **The rule's choice among equals.** The rule's own action is kept unless another scores strictly better,
  so a decided game is played as the rule would. Without this the sampler lost 4 of 4 trial games: in a
  decided game every action scores the same and it took the first in card order (Organiser).
- **Score.** A future scores 1 for placing above the other seat, 0.5 for a tie and 0 below; every action
  sees the same futures (common random numbers).

Reproduce: `COMMONS_SEEDS=200 COMMONS_PLAYOUTS=32 cargo test --release -p n3xu5-board commons_sampler --
--ignored --nocapture` (about 5 minutes on 4 cores). Two seats, 200 seeds, both seat orders (400 games a
row), 32 futures per action; W/L/D are the sampler's, by goodwill. Cost rows change one card only.

| Match | W | L | D |
|---|---|---|---|
| Sampler vs §6, costs as built | 389 | 8 | 3 |
| Sampler vs §6, Workshop 4 to 3 | 392 | 6 | 2 |
| Sampler vs §6, Mutual aid 5 to 4 | 390 | 7 | 3 |
| Sampler vs §6, Mentor 4 to 3 | 387 | 11 | 2 |
| Sampler vs §6, Commons fund 5 to 4 | 386 | 11 | 3 |
| Sampler vs sampler, costs as built | 195 | 195 | 10 |

The sampler's hires per game (against §6 unless named):

| Costs | Organiser | Tool lib. | Potluck | Mentor | Workshop | Mutual aid | Assembly | Commons fund | Garden | Coop. | Charter |
|---|---|---|---|---|---|---|---|---|---|---|---|
| As built | 1.90 | 4.18 | 1.70 | 0.74 | 0.38 | 0.12 | 0.88 | 3.51 | 3.40 | 2.68 | 4.89 |
| Workshop 3 | 1.78 | 4.07 | 1.65 | 0.74 | **0.65** | 0.12 | 0.88 | 3.54 | 3.09 | 2.71 | 4.75 |
| Mutual aid 4 | 1.90 | 4.17 | 1.73 | 0.70 | 0.39 | **0.18** | 0.84 | 3.55 | 3.37 | 2.68 | 4.91 |
| Mentor 3 | 1.74 | 4.12 | 1.66 | **1.08** | 0.42 | 0.12 | 0.88 | 3.54 | 3.38 | 2.71 | 4.83 |
| Fund 4 | 1.51 | 3.38 | 1.24 | 0.50 | 0.33 | 0.10 | 0.71 | **4.08** | 2.97 | 2.92 | 5.00 |
| As built, vs sampler | 1.98 | 3.54 | 0.90 | 0.25 | 0.22 | 0.08 | 0.69 | 4.42 | 1.08 | 2.85 | 3.89 |

- **The sampler is far stronger than §6:** 389 wins to 8. It wins mostly by the Charter (4.9 a game to
  §6's 1.2) and by the Commons fund, which no fixed rule ever hired. Against itself it is level, 195 to 195,
  as it must be.
- **Commons fund at 5 is worth hiring:** 3.5 a game against §6 and 4.4 against itself, now a core card. At 4
  it would take over from the Tool library (3.4 Tool libraries a game instead of 4.2) for no gain in wins.
  No change proposed; keep it at 5.
- **Workshop and Mentor are hired, rarely:** Workshop 0.38 a game, Mentor 0.74; at a cost of 3 each, about
  twice as often (0.65 and 1.08), with no change in wins. They are playable at their costs; a drop to 3 is
  a matter of taste, not of balance. No change proposed.
- **Mutual aid is barely hired at any cost:** 0.12 a game at 5, 0.18 at 4, 0.08 against itself. Its other
  seats' draw helps the rivals, so a cost cut doesn't fix it. **Proposed (not applied; a design change,
  Nova's call):** change its effect rather than its cost, for example drop the others' draw or give it
  +1 action.
- **Caveat:** the playouts use §6's rule, so the sampler judges a card by how §6 would use it afterwards;
  a card that needs careful play (Mentor's trash, which §6 never uses) is undervalued. Win counts against
  §6 are too high to show small cost effects; the hire counts are the signal.

## 11. With friends (2026-12-24): what everyone sees

Two to four people, or people and computers, play Commons at `/games/friends` (GAMES-WITH-FRIENDS.md) with the same
engine and the same page as against the computer. What's public follows §6 ("its own hand and everyone's played
cards and discards"):

| Everyone sees | Only its own seat sees |
|---|---|
| Cards played, hired and taken for free, and what they give: actions, labour, hires, a choice still owed | Its hand |
| Cards trashed, by name: they were face up on their way out | Which cards it drew |
| Every discard, so also what a seat held unplayed when its turn ended | |
| How many cards are in each hand and draw pile, turns taken, goodwill so far | |

**Nobody sees** the order of a draw pile, their own included. Goodwill is public because every card that makes it was
hired or taken in the open. Somebody who counts cards can sometimes work out a hand (once a draw pile is empty,
what a seat owns less what lies open is what it holds); that is skill in every game of this kind, and the page doesn't do it
for them.

"What happened" says "You played Organiser and drew Garden and Potluck" to whoever played it, and "@bob played
Organiser and drew 2 cards" to the others. With Mutual aid each seat is told what it drew itself. A turn that hired
nobody says so.

Playing a card that draws, and ending the turn (which draws the next hand), are each a form of their own. Labour
draws nothing, so with friends one button plays all of it, and one goes on to hiring and plays it all: a turn with
no action cards is three presses.
