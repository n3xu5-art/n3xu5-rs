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
| Tool library | 3 | labour | +2 labour |
| Potluck | 2 | action | +1 action, +1 labour |
| Mentor | 4 | action | +1 card, +1 action, trash a card from your hand (optional) |
| Workshop | 4 | action | hire a card costing up to 4 for free |
| Mutual aid | 5 | action | +2 cards; every other seat draws 1 |
| Assembly | 5 | action | +1 card, +2 actions, +1 labour |
| Commons fund | 6 | labour | +3 labour |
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
