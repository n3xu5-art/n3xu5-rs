# Placing games: four-in-a-row, reversi, and the rest of the family

*Written 2026-11-18 (Nova: "keep working on classic games"; PLAN-2026-11 row 0.6). Status:
designed; built by RS-116.*

## 1. Why one module

Checkers moves pieces. A second family of classic games only **places** them: four-in-a-row,
reversi, tic-tac-toe, five-in-a-row (gomoku), 3D tic-tac-toe. They differ in three switches, so
per 0.6 ("rules as data on one board engine") they share one module, `crates/board/src/place.rs`,
on the same `Shape` and `Side` as checkers. Any number of dimensions works, as with checkers:
four-in-a-row on a `[4, 4, 4]` cube is the same code.

## 2. Rules as data

```rust
pub struct PlaceRules {
    pub shape: Shape,
    /// A placed piece falls along axis 0 to the lowest empty cell (four-in-a-row).
    pub gravity: bool,
    /// This many in a line, in any direction through any axes, wins.
    pub line: Option<usize>,
    /// A placement must sandwich at least one straight run of the opponent's pieces between it
    /// and one of the mover's, and flips every such run (reversi).
    pub flips: bool,
    /// Pieces on the board at the start.
    pub start: Vec<(usize, Side)>,
}
```

- **`four()`**: shape `[6, 7]` (rows, columns), gravity, line 4, no flips, empty start.
- **`reversi()`**: shape `[8, 8]`, no gravity, no line, flips, the usual four centre pieces
  (d4 and e5 Second, d5 and e4 First; First moves first).
- Tests only: tic-tac-toe `[3, 3]` line 3; four-in-a-row on `[4, 4, 4]` with gravity, line 4.

**Directions** are every offset in {-1, 0, 1}^d except all zeros. Lines count each direction and its
opposite together.

**A move** is a cell (where the piece lands), or **pass**. Pass is legal only under `flips`, and
only when the mover has no placement and the game isn't over.

**The end.**
- `line`: the mover wins on completing a line. A full board with no line is a draw.
- `flips`: the game ends when neither side can place. More pieces wins; equal is a draw.

## 3. The computer

`best_move(depth, budget)`: the same negamax with alpha-beta and a node budget as checkers'
`best_move`, deterministic (moves tried in cell order; ties keep the first).

- Line games: a win is worth ±1 000 000 (sooner is better: subtract the depth used). Otherwise
  the evaluation sums, over every window of `line` cells in a row, `w(n)` for each window that
  holds `n` of one side's pieces and none of the other's: `8^(n-1)` (1, 8, 64 for `n` = 1, 2, 3
  when `line` is 4). Mine minus theirs.
- Flips games: piece difference, plus 25 per corner held (a corner is a cell whose every
  coordinate is 0 or the axis's last index), plus mobility (my legal moves minus theirs).
  At the end: ±1 000 000 by the result.

The web uses depth 6 and budget 40 000 for four-in-a-row, depth 4 and budget 40 000 for reversi,
as constants in the page module.

## 4. The link

Like checkers and Collection Deck: no JavaScript, nothing stored, the whole game in the link. The
link holds **the moves from the start**: `?m=` then two characters per move from `[0-9a-z]`
(the cell as base-36, `zz` for pass). Both games take at most about 64 moves, so under 140
characters; anything over 300 is refused with a 400 before decoding. Replay refuses the first
illegal move (400 page with a link to a new game).

`two=1`, as on checkers, is two people on one device: no computer move.

## 5. The page

`crates/web/src/apps/place.rs`, routes `/games/four` and `/games/reversi`, registered in
`games.rs`'s `routes()`, both listed on `/games`.

- The board is a grid of cells (a `<table>` with a caption naming the game and whose turn it is,
  or the same as the checkers board if that's simpler to share); each piece the same `disc` SVG
  as checkers (`DISC` profile, `ck-a` / `ck-b` classes), so the looks match.
- **Every legal move is a link.** Four-in-a-row: one link per column above the board ("drop in
  column 3"), not one per cell. Reversi: each legal cell holds a link named by its square
  ("place at d3", columns a–h left to right, rows 1–8 from the top), and a "pass" link when that's
  the only move.
- The computer's last move is said in words in a `<p role="status">` ("The computer dropped in
  column 5", "The computer placed at c4 and flipped 2"). The outcome is said there when the game ends.
- Links: new game, play the computer / two players on this device, all games.
- Every user-visible string from the link goes through `esc`.

## 6. Upstream

Per 0.6, "upstream first per game where a good free one exists". These two are a few hundred lines
each on an engine we already have, and a crate would be a second way of doing boards (SLIM), so
they're built here.
