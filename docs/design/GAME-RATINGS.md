# Game ratings: per game and objective, per objective type, and general Elo

*Written 2026-11-18. Nova asked for "first standards for per-game and universal ELO" to go out
with the games this week, then (11-18, same evening): *"a huge goal is to have both per-game
per-objective-type ELO and a general all-games ELO."* **Decided (Nova, 11-18):** three levels of
Elo: per game and objective, per objective type across games, and one general rating across
all games. Everything else here is the proposed standard: read it and change any line before the
code is briefed. Status: standard only, nothing built. The code needs a migration, so it waits
for the "serious updates" deploy (§8). Status (2026-12-23): the formula and ladder are built in
`crates/board/src/elo.rs` (RS-117, 11-27) for the arena; members' stored ratings and their
migration are still not built.*

## 1. What gets a rating: three levels

**Objective types** are the kinds of goal a game can set. One game can set more than one, as
separate modes. The first list, which grows as games arrive:

| Type | You win by | Games now | Later |
|---|---|---|---|
| `line` | making a line of your pieces | four-in-a-row, tic-tac-toe, 3D four | gomoku |
| `capture` | taking or blocking all the other side's pieces | checkers | chess (checkmate counts as capture: the king is taken) |
| `majority` | holding more of the board at the end | reversi | go (territory) |
| `race` | reaching the most points first, with luck in the deal | Collection Deck | backgammon |

1. **Per game and objective** (the base rating): one per member per `(game, objective)`, keyed
   like `"four/line"`, `"checkers/capture"`, `"reversi/majority"`, `"collection/race"`. A variant
   with different rules is a different game (`"checkers-3d/capture"`). A game with two modes
   (say, capture-the-flag and last-one-standing on the same field) has two base ratings. Only
   base ratings are moved by games (§3).
2. **Per objective type**: one per member per type, worked out from their base ratings of that
   type across games (§4). It answers "how good is this player at making lines?", whatever game
   the lines were made in.
3. **General**: one per member across all games (§4).

Each game's module names its keys and their types, as constants, so a new game says where it
fits. **Guests are never rated.** A game played without signing in stays as it is today: the whole
game lives in the link, and nothing is stored.

## 2. Which games count

A game is **rated** when all of these are true:

1. Every human in it is a signed-in member, and it was started as a rated game. The choice is
   made at the start and can't be changed later.
2. It reached an outcome under the game's rules: a win, a loss or a draw. A resignation is a
   loss. A game abandoned for longer than the game's time limit is a loss for whoever left it.
   Until a game has a time limit, abandoned games aren't rated.
3. Each side made at least two moves. A resignation before that isn't rated, so a quick
   resignation can't be used to hand out points.
4. **Two people on one device are never rated.** The server can't tell who played.
5. **The same two members:** only their first 3 rated games in any 24 hours change either
   rating. Later games that day still count as played, but they don't move a rating. This limits
   rating farming between friends.

**Against the computer.** Each computer level (depth and budget) has a **fixed rating** (§5).
Games against it count for the member's rating. The computer's rating never moves from games.

**Games with luck** (Collection Deck deals cards) are rated the same way. Next to the rating,
their page says "this game has luck in it; ratings settle more slowly".

## 3. The base formula (per game and objective)

Standard Elo, so anyone can check the numbers by hand.

- **Start:** 1200.
- **Expected score** of A against B: `E = 1 / (1 + 10^((R_B − R_A) / 400))`.
- **Result** `S`: 1 for a win, ½ for a draw, 0 for a loss.
- **Update:** `R_A' = R_A + K × (S − E)`, rounded to the nearest whole number. Both sides update
  from the same game, except a computer, which never updates.
- **K:** 40 while the member has played fewer than 30 rated games of that game (the rating is
  **provisional** and shown with a `?`). 20 after that.
- **Floor:** 100. A rating never goes below it.
- **Games with more than two sides** (none yet): the game is scored as a pairwise result against
  each opponent, and the member's change is the average of those changes.

## 4. The objective-type and general ratings

Neither is a separate Elo. Each is an average that anyone can recompute from the base ratings:

- **Per objective type:** the member's **established** (not provisional) base ratings of that
  type, each weighted by its number of rated games, **capped at 30**. Shown once the member is
  established in **two games of that type**, labelled with what it covers: "line 1410, from
  four-in-a-row and tic-tac-toe". Until a type has two games, it equals the one base rating and
  says so.
- **General:** the same weighted average over **every** established base rating, shown once the
  member is established in two games: "general 1340, from 3 games".
- Both are recomputed whenever a base rating changes. Nothing extra is stored.

Why averages and not one Elo per level: a single Elo would mix scales. A strong checkers player
who tries reversi for the first time would drop in the general rating, as if they'd lost to their
equals. An average of settled ratings avoids that. The cap stops one game played a thousand times
from drowning the rest.

**What it's for** (Nova: games are the avenue for the game-theory and maths backend). The three
levels are a model of skill that transfers: a player strong at `line` in one game is predicted
to be strong at `line` in a new one. The arena (`docs/design/ARENA.md`) can test that
prediction with computer players before any member is rated.

## 5. The computer's ratings

Each computer level gets a fixed rating, measured and never tuned by hand:

- The weakest level of each game is anchored at **800**.
- Every other level is measured by self-play: 400 games against the level below it, alternating
  sides, with the opening varied by the first move as in the engine tests. The level's rating is
  the level below's rating plus the Elo difference implied by the score, capped at +400 per
  step.
- The measurement is a test tool (`cargo run -p n3xu5-board --example rate-levels`), run when an
  engine changes. Its numbers go into the game's module as constants, in the same commit.

## 6. Privacy (the Signal-level bar)

- **Private by default.** A member sees their own ratings. Nobody else sees them unless the
  member turns on "show my ratings" for each base rating, each objective type and the general rating separately.
- **Leaderboards** list only members who turned that on, by display name.
- **Stored per member per game:** the rating, the number of rated games, and the date of the last
  rated game. **No game history is kept** beyond what a game's own "saved games" feature already
  stores. The 24-hour pair cap (§2.5) needs one counter per pair, deleted after 24 hours.
- Deleting an account deletes its ratings. Turning a rating's visibility off removes it from
  leaderboards at once.
- A member can **reset** a game's rating to 1200 and provisional, once every 90 days.

## 7. What a page shows

- Next to each rated result: the change, as in "+14 → 1226" or "−9 → 1203 ?".
- On `/games`, for a signed-in member: their rating in each game and objective they've played, each objective type, and general
  if shown.
- Every rating page links to this standard's public version, which explains §3–§5 in plain words.

## 8. Building it (later)

This needs a migration (one table of ratings, one table of pair counters), sign-in on the game
pages, and rated games that save their state server-side, because the link can't be trusted for
a rated game. That's a "serious update", so it waits until Nova releases those, a week or two
after 11-18. The brief is written then, by C. Migrations are under WORKFLOW §3.

Until then, nothing in the deploy changes because of this document.
