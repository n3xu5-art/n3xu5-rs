# Collection Deck, n3xu5 edition

*Written 2026-11-12 (Nova asked for "our own version of the CIA's Collection Deck"). Status:
designed; built by RS-113. PLAN-2026-11 row 0.6 (games) covers it.*

## 1. What it is, and where it comes from

Collection Deck is a card game the CIA made to teach analysts what each way of collecting
intelligence is good for. Players hold cards for collection methods (a human source, an
intercept, a satellite pass) and race to answer intelligence problems; rivals play obstacles
against them. Ours is a two-player game against the computer at `/games/collection`, free, with
no account, like checkers.

**Its lineage, which every page of the game credits (§6):**

| Work | Who | Licence | What we take |
|---|---|---|---|
| *Collection Deck* (original) | Designed by David Clopper, CIA Senior Collection Analyst; released through FOIA requests by Mitchell Kolter (MuckRock) and Douglas Palmer, 2017 | Public domain: a work of the US government (17 U.S.C. § 105) | The idea: collection methods against intelligence problems, with obstacles |
| *Collection Deck* | Aretskin-Hariton Games (Tessellation Games LLC), 2018: filled in what the released files had redacted | CC BY (per its Game Crafter listing, "Edition: CC-BY") | Card text, once read (§7) |
| *CIA: Collect It All* | Techdirt (Copia Gaming), Diegetic Games, Randy Lubin, 2018 | CC0 for their own content, with some text marked CC BY (borrowed from Aretskin-Hariton) | Card text, once read (§7) |

Sources, as read on 2026-11-12: [the Game Crafter listing](https://www.thegamecrafter.com/games/collection-deck1)
(credits and licence), [Copia's itch.io page](https://copia.itch.io/cia) (authors, the
crisis/tactic/reality-check structure), [Techdirt's announcement](https://www.techdirt.com/articles/20180422/00263739686/cia-made-card-game-were-releasing-it.shtml),
[Game Developer's report](https://gamedeveloper.com/design/cia-releases-rules-and-materials-for-its-training-board-games)
of the FOIA release. **Not yet read:** the rules and card PDFs themselves (Techdirt's file host
has a broken certificate; a download from the Wayback Machine was refused by the permission
check, 11-12). So **the rules and every card below are written new for n3xu5**; nothing is
copied from either prior yet. Game rules as such aren't copyrightable; card text is, and that's
what §7 imports, with credit.

## 2. Rules (n3xu5 edition)

**Cards.** Three kinds, all as data in `crates/board/src/deck.rs`:

- **Problems** (12): an intelligence question. Each has **aspects** it needs covered (one or
  two of *Political*, *Military*, *Economic*, *Technical*), a **target** (effort needed, 3 to 8),
  **points** (1 to 5), and a **favoured discipline**.
- **Methods** (36): a way of collecting. Each has a **discipline** (HUMINT human sources,
  SIGINT signals, GEOINT imagery and maps, MASINT measurement, OSINT open sources), one or two
  **aspects** it can speak to, and a **strength** (1 to 3).
- **Obstacles** (9), three of each: **Denial** (the opponent's strongest method on one problem is
  discarded), **Deception** (the opponent's effort on one problem counts 2 less until it's
  solved), **Leak** (the opponent discards one card from hand, the computer picks which: the
  seeded draw, not a choice).

**Setup.** Methods and obstacles are shuffled into one draw pile; problems into another. Three
problems are dealt face up (slots A, B, C). Each player draws 5. Seat 0 goes first: the person, against the
computer; whoever the shuffle put there, with friends. The two seats have the same deck, rules and goal.

**A turn is one action:**

1. **Commit** a method from your hand to a problem, if the method shares at least one aspect with
   it. Your **effort** on a problem is the sum of your committed strengths, plus 1 for each
   committed method of the problem's favoured discipline, minus 2 per Deception on you there
   (never below 0).
2. **Play an obstacle** at the opponent's commitment on a problem (Denial and Deception need the
   opponent to have something committed there; Leak needs the opponent to hold a card).
3. **Refresh:** discard one or two cards from hand and draw that many. Allowed only while the
   draw pile has cards.

Then draw back up to 5 if the pile has cards.

**Solving.** After your action, any problem where your effort is at least its target **and**
your committed methods between them cover every aspect it needs is solved by you: you score its
points, everything both players committed there (and any Deception) goes to the discard pile,
and the next problem is dealt into the slot (if any are left). Committing is a race: the loser's
cards on that problem are wasted.

**End.** The game ends when all three slots are empty, or when neither player has a legal action
on two turns in a row (the pile is empty and nothing in hand can be played). Most points wins;
on a tie, more problems solved; then a draw.

**The computer** (deterministic, so a link always replays the same game): in order,
(1) a commit that solves a problem now, the most points first; (2) if the other player could solve a
problem with one more card of strength 2 or less, an obstacle there (Denial first; §8 says which cards it
thinks of); (3) the
commit that leaves it nearest a solve; (4) refresh its two weakest cards; (5) pass.

## 3. How it's played on the web (the checkers pattern)

- **No JavaScript, nothing stored.** The link holds the whole game: `?g=<seed>.<moves>`, a
  random 64-bit seed (hex) and the human's moves, two characters each. The server replays from
  the seed (the computer's moves follow from the rules), validates every move, and renders the
  position. A move that isn't legal gets a 400 page with a link back.
- **Hidden cards are in the link.** Anyone who decodes the seed can see the deck order, and
  anyone who edits the moves can try impossible ones (refused). Nothing is at stake and nothing
  is saved, so peeking only cheats yourself. Sealing the state (the server's `SealKey`) was
  considered and not done: it would put a game under WORKFLOW §3's review for no member's gain.
- **Every legal action is a link** in a plain list, grouped by card: "Satellite pass (GEOINT,
  Military/Technical, 2): commit to A · commit to C". Problems show target, aspects covered so
  far and both players' effort. The last computer move is said in words at the top ("The
  computer committed Intercepted call to B").
- **Randomness** is a small seeded generator in `deck.rs` (SplitMix64), no crate. A new game
  (`/games/collection` with no `g`) takes its seed from `getrandom`, which the server already uses.
- Listed on `/games` beside checkers, with the credit line.

## 4. What stays the same as checkers

Route registration in `crates/web/src/apps/games.rs`, the page shell (`super::doc`), `esc` for
every card name in markup, the query reader (`crate::util::query_pairs`). The engine has no I/O
and no dependencies, so the native client and a future WebAssembly build get it free.

## 5. Bounds

`g` longer than 600 characters is refused before decoding (a full game is about 60 human moves,
under 200 characters). Replay is linear in moves. Nothing is written anywhere.

## 6. Credit line (exact text, on the game page and `/games`)

> Based on *Collection Deck*, designed by David Clopper for the CIA and released through FOIA
> requests by Mitchell Kolter and Douglas Palmer (public domain, 17 U.S.C. § 105). With thanks to
> the 2018 editions by Aretskin-Hariton Games (CC BY) and by Techdirt, Diegetic Games and Randy
> Lubin (*CIA: Collect It All*, CC0). n3xu5 edition: the rules are CC0, the cards and the code are MIT OR Apache-2.0.

When §7 imports card text, the line gains which cards came from which edition and the CC BY
licence link, and those cards keep their licence (CC BY text can sit in an MIT program; the
notice says which is which).

## 7. Next: the priors' own cards (needs the files)

Nova downloads, once, by hand:

1. `CIA-Rules.pdf`, `CIA-Cards.pdf` from <https://copia.itch.io/cia> ("name your own price", 0 is fine)
2. the Aretskin-Hariton files from <https://www.thegamecrafter.com/games/collection-deck1>, if
   offered
3. the original FOIA release from MuckRock (linked from the Game Crafter page)

into `~/Documents/Games/collection-deck/`. **11-18: items 1 and 3 are there** (Copia's
`CIA-Rules.pdf`, `CIA-Cards.pdf`, `CIA-Blanks.pdf`; MuckRock's `11-9-17_MR35175_RES_IDF-2017-01128.pdf`,
a 104-page scan, OCR'd to `foia-ocr.txt`). Item 2 had no free copy; it isn't needed, because
Copia's rules say their deck already carries some AH Games card text under CC BY, so that text
arrives through item 1 with its mark. Then a Haiku task reads each card's licence mark and
text into a table, and a brief swaps our invented cards for theirs where the licence allows,
keeping per-card credit. The rules in §2 stay ours unless Nova prefers theirs once she's read them.

## 8. With friends (2026-12-24)

Two people play it at `/games/friends` (GAMES-WITH-FRIENDS.md), on the same page seen from either seat. The engine used
to call its seats "human" and "computer" and write its own sentences; now it has two seats and no words, a page gets a
seat's `View`, and the hands and piles are private to the engine. Links replay to the same games.

**What each seat sees:**

| Both see | Only its own seat sees |
|---|---|
| Problems, what each side committed to them, effort, Deceptions, the score | Its hand |
| Obstacles played, and the card a Denial or a Leak takes, by name | Which cards it drew |
| How many cards the other holds, and how many are left to draw | Which cards it swapped away: they go face down |

Nobody sees the order of either pile. Both piles are shuffled again before every action, so the next card, the next problem
and the card a Leak takes aren't decided until they come. An action is a whole turn and nearly always draws, so a form holds
exactly one.

**The computer** in step (2) of §2 used to look at the hand it plays against. In a link it still does: old links replay
through it, and there both hands are in the link anyway. Everywhere else (a seat with friends, the arena) it thinks of every
method that isn't in its own hand or on the table. It plays a little worse for it: over
2,000 deals from both seats the one that looks won 2,206 games to 1,673, with 121 drawn.
