# The arena: many games at once, and what they tell us

*Written 2026-11-18. Nova: "The games are intentionally our avenue for UX and game-theory/math
based backend. 10k chess games at once is the same as 1 real battlefield… The real value of
n3xu5 is bridges and harnesses." This is the first harness. Status: designed; built by RS-117,
after RS-116.*

## 1. What it is

A harness that plays **any game n3xu5 has**, between **any players**, **many times at once**, and
turns the results into numbers: who won, how fast, and the Elo ratings that follow. It's the
bridge between three things that exist separately today:

- the engines (`crates/board`: checkers, the placing games, Collection Deck), each pure, with no
  I/O;
- the rating standard (`GAME-RATINGS.md` §3–§5), which is maths with nothing to run it yet;
- concurrency: the server already runs many requests at once, but nothing measures many games.

The first question it answers is Nova's: **what does 10,000 games at once cost**, on this laptop
and on `n3xu5-box`? A battlefield, a paintball match or a ten-thousand-player tournament has the
same shape: many independent contests advancing in parallel, results folding into a shared state.

## 2. One trait over every game

```rust
pub trait Contest: Clone + Send {
    type Move: Clone + Send;
    fn to_move(&self) -> Side;           // whose turn
    fn legal(&self) -> Vec<Self::Move>;
    fn play(&mut self, m: &Self::Move);  // only ever called with a move from `legal`
    fn outcome(&self) -> Option<Outcome>;
}
```

Implemented for checkers' `Game`, `place::PlaceGame` and `deck::Game`. Collection Deck isn't strictly
two-sided turn by turn (the computer's reply is folded into `play`). Its impl exposes each side's
action as a move, which `deck.rs` already has as `Action`; if it doesn't fit, say so (§6).

**A player** is `Box<dyn Fn(&G, &mut Rng) -> G::Move + Send + Sync>`, with a name. The arena ships
three: `first` (the first legal move), `random` (seeded) and `engine(depth, budget)` (the game's own
`best_move`, where it has one). A human, a remote bot or a Matrix room is a later player of the same
type. That's where the bridges plug in.

## 3. Running

`Arena::new(players).games(n).threads(t).seed(s).max_moves(m).run::<G>(start: G) -> Report`

- Pairings: every ordered pair of players (so each side plays first equally), `n` games per pair.
- Threads: `std::thread::scope`, games dealt round-robin to `t` workers. No crates.
- Randomness is `deck::Rng` (SplitMix64), the one generator `crates/board` already has; move it
  to the crate root and re-export it from `deck` so nothing breaks. Each game gets its own `Rng` from `(seed, game index)`, so a run is exactly repeatable whatever
  `t` is.
- A game over `max_moves` is a draw, counted as **capped** in the report.

## 4. The report

- Per pair: wins, draws, losses, capped, mean moves per game.
- Elo per player at all three levels of `GAME-RATINGS.md` §1: the base rating for this run's
  `(game, objective)`, and, when a `Ladder` is carried across runs of several games, the
  per-objective-type and general averages of §4. Base ratings are computed by `elo.rs` exactly as `GAME-RATINGS.md` §3: start 1200, K 40 then 20,
  with games folded in the order of their index, so the ratings repeat. A player named as an
  **anchor** keeps a fixed rating (§5 of the standard: the weakest computer level at 800).
- Throughput: games per second and moves per second, wall-clock, plus the thread count.
- `Display` prints it as a plain table. `--json` prints it as JSON, written by hand (no serde in
  `crates/board`).

## 5. The command

`cargo run --release -p n3xu5-board --example arena -- <game> <n> [--threads t] [--seed s] [--players a,b,c] [--json]`

Games: `checkers`, `four`, `reversi`, `ttt` (tic-tac-toe `[3,3]` line 3), `four3d` (`[4,4,4]`).
It's also the "rate-levels" tool from GAME-RATINGS §5: `--players engine1,engine2,engine4` with
`engine1` anchored at 800.

**The 10k experiment**, recorded in this file's §7 once run:

```bash
cargo run --release -p n3xu5-board --example arena -- checkers 10000 --players random,engine2
```

## 6. Stop and report

If a game's engine can't be wrapped by `Contest` without changing its rules, name which game and
what's in the way. Don't change a game's behaviour to make it fit.

## 7. Results

**First run, 2026-11-27** (C, RS-117 at `f95a4cd`): the laptop (AMD Ryzen 7 7445HS, 12 threads),
release build, `checkers 10000 --players random,engine2 --threads 12`, default seed.

- 20,000 games in 5.3 s: **3,741 games/s, 220,684 moves/s**.
- `random` first against `engine2`: 31 wins, 115 draws, 9,854 losses, mean 57.3 moves.
- `engine2` first against `random`: 9,068 wins, 902 draws, 30 losses, mean 60.7 moves.
- No game hit `max_moves`.
- Ratings after 20,000 games each, base = type = general, since there's one game: `engine2` **1419**,
  `random` **981**.

A 438-point gap predicts about 93% for `engine2`; it scored about 95%. With K fixed at 20 after 30
games, the ratings keep wandering around their level rather than settling, which is what Elo does.
So the arena is fast enough that a full rate-levels run (GAME-RATINGS §5) takes seconds, not hours.
The 10k idea is cheap.

Also `ttt 1000` on default players: `engine2` against `random` 978-22-0 moving first and 886-114-0
moving second; 7,040 games/s on 1 thread.
