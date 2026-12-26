# Late Stage Capitalism: the landlord game of 1904

*Why that title: the name the game was patented under is somebody's trademark for board games today (§8).
Nova named ours on 2026-12-26 ("Late Stage Capitalism"); it was "Five Times Around" for a day. The old name stands on the page once, in a sentence of fact.*

*Written 2026-12-24 by C. Lizzie J. Magie's game, for friends to play on n3xu5's tables
(GAMES-WITH-FRIENDS.md). The engine is `crates/board/src/landlord.rs`, the page `crates/web/src/apps/landlord.rs` (§10).*

**Only the public-domain originals are used here:** what was printed before 1929. Nothing comes from the
1932 or 1939 editions, or from the commercial game that followed: no names, prices, cards, tokens, colour
groups or art. Where this file says "the patent", it means the 1904 one.

## 1. The sources

| Source | What it is | Where it was read, 2026-12-24 | How well |
|---|---|---|---|
| **US patent 748,626**, "Game-board", filed March 23, 1903, granted January 5, 1904, to Lizzie J. Magie | The whole game: board drawing (Fig. 1), pieces (Fig. 2), rules | Wikisource, `Page:The Landlord's Game patent (US748626).pdf/1` to `/5`, each page a scan with a transcription beside it; Google Patents, `patents.google.com/patent/US748626`, through a tool that sums up | **Directly.** The text word for word, the figures on the board off the scan. The transcription isn't proofread yet; the rules from "Luxuries" on were checked against the scan |
| **The rules of the Economic Game Company's edition**, New York, dated 1906 by the site that has them | A richer game: named streets, title cards, houses, monopolies, chance cards, a single-tax version | `landlordsgame.info/games/lg-1906/lg-1906_egc-rules.html` | **Second hand.** Read through a tool that sums a page up and quotes it in part. The page is a hobby site's own transcription with reading errors in it, and carries no printing date but the patent's. The board is only a photograph there, which wasn't read |
| **US patent 1,509,312**, "Game board", filed April 28, 1923, granted September 23, 1924, to Elizabeth Magie Phillips | Another game again: auctions, idle land, a chance cube, first to $3,000 | Google Patents, `patents.google.com/patent/US1509312`, and its PDF, through the same tool | **Second hand and in part.** The rules came through; the land rents and the order of the spaces are only on the drawing, which wasn't read |

## 2. Which one, and why: 1904

- It is the only one read whole: every rule in the author's words, and every figure on the board.
- It plays from the patent alone. The other two need a board that is only a picture.
- It is the furthest from the commercial game: no named streets, no houses, no sets to collect, no cards.
- It already has an end (five times around), one kind of decision a turn, and nothing hidden, which suits
  friends who play a move at a time.

The 1906 text helps in three places where the patent is unclear and the same author said it more fully two
years later (§6). Nothing else is taken from it.

## 3. The board

Forty spaces, from the beginning point the way the lot numbers run. A lot's rent is its number in dollars
and its price is ten times that. All as drawn in Fig. 1.

| | | | | | | | | | |
|---|---|---|---|---|---|---|---|---|---|
| **0** Mother Earth | **1** Lot 1 | **2** Bread, $5 | **3** Lot 2 | **4** No trespassing | **5** Railroad, $5 | **6** Lot 3 | **7** Lot 4 | **8** Luxury, $50 | **9** Lot 5 |
| **10** Coal, $5, with the jail | **11** Lot 6 | **12** Lot 7 | **13** Light franchise, $5 | **14** Lot 8 | **15** Railroad, $5 | **16** Lot 9 | **17** Shelter, $5 | **18** Lot 10 | **19** Lot 11 |
| **20** Public park, with the poorhouse | **21** Lot 12 | **22** Luxury, $50 | **23** Lot 13 | **24** Lot 14 | **25** Railroad, $5 | **26** Lot 15 | **27** Water franchise, $5 | **28** Lot 16 | **29** Lot 17 |
| **30** Lord Blueblood's land: no trespassing | **31** Lot 18 | **32** Clothing, $5 | **33** Lot 19 | **34** Lot 20 | **35** Railroad, $5 | **36** Lot 21 | **37** Legacy, $100 | **38** Lot 22 | **39** Luxury, $50 |

The corner at 30 reads "Owner Lord Blueblood, London, England. No trespassing. Go to jail." Round Mother
Earth it says "Labor upon Mother Earth produces wages." In the middle are four boxes: Bank, Wages, Public
treasury and Railroad. The patent suggests green for lots, blue for necessities, purple for luxuries and
yellow for franchises, and says "of course other means of making them distinctive may be employed".

## 4. The rules, as the patent gives them

- **The aim:** the most wealth after an agreed number of times around the board.
- **Before the game:** $500 each. The 22 lot tickets go face down and are drawn one each until twelve are
  taken. You may buy the lot on your ticket or put the ticket back, with no rent to pay for it.
- **Without tickets:** $100 each, "purchasing lots as they come to them in the ordinary moving".
- **A lot for sale:** buy it, or pay its rent, to the public treasury either way.
- **A lot somebody owns:** pay the owner the rent. Your own costs nothing.
- **Two on one lot:** "the second must pay to the first one-half of the rent", and the first gets the odd
  half dollar. "In case of lot 1 the player gets the whole rent." A third "must remain upon the space next
  to it, counting his throw one less".
- **Necessities:** $5 to the treasury ("This represents indirect taxation").
- **No trespassing:** go to jail until you throw a double or pay a $50 fine to the treasury. Coming out, count
  "from the space immediately in front of the jail".
- **Railroad:** $5 to the railroad. A double "gets a pass": jump once from one railroad to another, "provided
  he would in his ordinary moving pass" one. Stopping on it still costs $5.
- **Luxury:** $50 to the treasury for a ticket that counts $60 at the end. You may leave it, "but if he does
  not purchase it he loses his move".
- **Franchise:** the first to stop there puts a charter on it, free, and every other player who stops there
  pays them $5 from then on. It counts nothing at the end.
- **Public park:** free. **Legacy:** $100 and a legacy ticket.
- **Mother Earth:** $100 wages each time around, and a mark on the tally sheet.
- **Poorhouse:** with no money for a bill and no property to borrow on, you go there "until he makes such
  throws as will enable him to finish the round".
- **The Bank** lends $100 at a time against lots worth at least $10 more, for $5 a note each time you
  receive wages. Repay before passing the beginning point and you save that interest.
- **After five times around** you get no more wages, and may move either way if you owe nothing, until the
  last player has passed the beginning point for the fifth time. That ends the game.
- **Counting up:** lots at their price, cash, and luxuries at $60.
- "The number of times around the board may also be regulated by the will of the players."

## 5. As built

`Landlord::new(seed, setup, seats)`. A setup is `tickets5` (the patent's main game, and the one to offer
first), `open5` (no tickets, $100), or either with 1 to 9 times around. Two to four play: the patent lists
"four pairs of dice, four shaking-boxes, four checkers", and no other number.

A turn is one throw: `Throw`, then one decision if the throw leaves one.

| Phase | What the seat may do |
|---|---|
| `Ticket(space)` | `Buy` or `Decline`, for each ticket; each seat does all of its own in a row |
| `Throw` | `Throw`; first, if it applies, `PayFine`, `Borrow`, `Repay` |
| `Move(a, b)` | Only when there is a choice: `Move { back, pass }` |
| `Lot` | Standing on one for sale: `Buy`, `Decline` (rent it), or `Borrow` and then buy |
| `Luxury(step)` | `Buy`, `Decline` (lose the move), or `Borrow` and then buy |

Everything with no choice in it happens by itself: wages, bills, jail. `notes()` lists what the last action
did, money included, for the page's "what happened". Only `Throw` rolls dice, and nothing is hidden.

**Money only moves**, between the players and the four boxes, so the total is the same from the first ticket
to the last wages; a box may go below zero. A test holds this over every step of thousands of games.

**The link** for a game against computers: `seed.setup.seats.actions`, one letter an action. A whole
game is well under 2 kB.

**The computer** is greedy: it buys any lot or luxury it has the cash for, never borrows by choice, repays
when it has $50 over, picks the move that leaves it worth the most, and waits in jail for a double, since
everyone goes round equally often and time costs nothing. It beats a random player in about 85 games of 100.

## 6. Where the text leaves room: the readings taken

1. **One throw a turn.** The patent never says a double throws again, so it doesn't.
2. **Two dice.** "Four pairs of dice" for four players, and doubles matter.
3. **Tickets are open and seat by seat.** The patent has each player look at their own. Refused tickets go back
   to being lots for sale on the board. The Bank isn't open until "the game begins".
4. **Reaching Mother Earth counts as passing it.** The patent says "after passing"; the 1906 rules say "reaches or
   passes".
5. **Two on a lot: the half rent is instead of the owner's,** and goes to whoever stood there first, owner or
   not. That is the sentence as written: two tenants share one rent. Your own lot is still free, and a lot
   for sale can still be bought by the second.
6. **A third steps one space short** in the direction they were going, and that space's rule applies.
7. **A lost move is a move that didn't happen.** Leave a luxury and your checker stays where it was, with no wages if the
   throw had passed the beginning point. So the luxury is decided before the checker moves. The 1906 rules
   have the player move backward instead; the patent doesn't. Someone who couldn't pay even with a loan isn't asked.
8. **The pass** takes you from the first railroad on your way to the next one, ten spaces on, and you finish your count from there,
   so it is ten spaces more. Moving backward, ten more backward. It can be left unused, and going past the beginning point on
   it is a time around. A double that opens the jail gives one too.
9. **Jail's front is the coal corner,** where the drawing puts the jail. A prisoner's checker waits there and counts from
   there, and pays no coal tax for it. Going to jail is never a time around. The fine is paid before the throw. There is
   no limit on the stay: the three turns in the 1906 rules aren't in the patent.
10. **The Bank looks at all your lots together:** one note for each full $110 of their price. A mortgaged lot still earns rent; nothing
    says otherwise. Borrowing and repaying in the same turn is refused, since it changes nothing.
11. **A bill you can't pay is borrowed for by itself,** because the poorhouse is only for those with "no property upon
    which he can borrow".
12. **The poorhouse:** the bill isn't paid and nothing is taken. Each turn you throw, and move if you can pay what that move asks.
    The patent's "such throws as will enable him to finish the round" could also mean adding throws up until they
    reach the beginning point; the 1906 rules settle it (moving out only if one "can afford to make the move").
13. **After the last time around you still throw every turn,** and choose the way after seeing the dice.
14. **The end is the moment** the last player reaches or passes the beginning point: those wages are paid, and the space they stop on isn't settled.
15. **Debts come off** at the counting up. The patent doesn't mention them there, but without this a loan would be a gift.
    A legacy ticket counts nothing: only lots, cash and luxuries are named.
16. **Equal totals share a place.** The patent has no tie-break.
17. **The first player is seat 0.** The patent doesn't say; on n3xu5 the seats are shuffled at the start.
18. **A stop at 300 rounds,** ours, so a game always ends. It is then counted up as it stands. No computer game with tickets
    has come near it.

## 7. Left out, and why

- **Loans between players.** The patent allows them: "making the best bargain he can as to interest, terms of payment, &c." It
  gives no terms and says nothing of what happens when one isn't repaid, and the Bank already lends to
  anyone with a lot to show. Without JavaScript they would go: on your turn, a form with a player, an
  amount and what comes back; the turn passes to them for one page with "lend" and "don't"; then back to
  you; and it is repaid by itself out of your next wages. That is two new actions and one new phase.
- **Selling or trading lots between players, and auctions.** Not in the patent. (1906 and 1924 have them.)
- **"Emergencies"**: jail for a player who "absolutely refuses to obey the rules". The engine refuses instead.
- **The single-tax rules.** The 1906 rules do give them: after a vote of two players, land rent goes to the
  treasury, which buys the lighting, the trolley and the railroads for everyone at $50 each, then builds
  two free colleges on the no-trespassing land, then raises wages; title deeds become worth nothing. They aren't an option here because they
  are written for that edition's board. There players own the railroads and put up houses, and houses are what is left to earn from
  once land pays nothing. On the 1904 board nothing would be left to decide. They belong with a 1906 version, which needs that
  board read from a scan first.
- **Houses, monopolies, chance cards, speculation, title cards, named streets** (1906) and **idle land,
  improvements, the chance cube, the hotel, the telephone company** (1924): other editions of the game.
- **Everything whose only source is later than 1928**, unread and unused.

## 8. Rights

- **The patents** expired long ago, and their text and drawings are public domain (published before 1931, no
  copyright notice in them). The rules here are in our own words. The transcriptions' sites
  claim their own layout and comments; none of that is used. No image is copied: the board is a table in the code.
- **The name is not free.** THE LANDLORD'S GAME is a live US trademark for board games (class 28), registration 4,384,181, registered
  2013 to an Oregon company and renewed in 2023 (USPTO status page, read 2026-12-24). Its owner's site also claims
  the EU, Canada and Australia. So don't title the game with it. Give it a title of our own and one plain
  sentence of fact. The
  sentence is "The rules of US patent 748,626 (1904), The Landlord's Game, by Lizzie J. Magie." A test holds
  every game page to that one mention, and to none of the commercial game's words.
- **"Late Stage Capitalism"** (Nova's pick). Looked up on 2026-12-26, on the web and in USPTO's status pages; the office's own search
  wasn't run. A common phrase, and no trademark for it turned up. Two small video games on itch.io have the name (one from a 2026 jam, one
  text game); neither is a board or property game or claims a mark. The bare word "Capitalism" was passed over: both US filings for it in games are dead
  (registration 1,710,920, cancelled 1999; serial 74725456, abandoned 1997), but Enlight Software still sells business simulations
  under it. The page says there is no tie. Have counsel look before it is ever sold or registered.
- **Looks.** The square of forty spaces, the four railroads, the jail and the park are in the 1904 drawing. The commercial game's
  look is not: no coloured bands in sets, no street names, no corner pictures, no top-hatted man, none of its wording for its spaces.
- This is a reading of public records, not a lawyer's opinion.

## 9. Measured

3,000 greedy games each, ties shared. "Rounds" is a turn for everyone.

| Setup | Seats | Wins by seat, first to last | Rounds, average | Longest |
|---|---|---|---|---|
| `tickets5` | 2 | 51.8%, 48.2% | 41 | 135 |
| `tickets5` | 3 | 33.2%, 34.2%, 32.7% | 44 | 110 |
| `tickets5` | 4 | 25.8%, 24.7%, 25.3%, 24.2% | 46 | 112 |
| `open5` | 2 | 50.4%, 49.6% | 54 | 220 |
| `open5` | 3 | 33.8%, 33.1%, 33.2% | 60 | 245 |
| `open5` | 4 | 26.0%, 25.9%, 24.0%, 24.0% | 64 | 300 (stopped) |

Going first is worth about two points in a hundred with two players, and nothing that shows above chance with more. (One
standard error is about 0.9 points.) About a quarter of throws are made in jail, and that is most of what makes a game
long. With $100 to start, the poorhouse takes nearly one throw in ten; with tickets the computer never saw it.

Friends playing a move at a time may want fewer times around: `tickets3` takes about 26 rounds, `tickets2` about 17 and `tickets1` about 8
(medians, three seats).

## 10. The page

`/games/late-stage-capitalism`: against 1 to 3 computers with no account and the game in the link (`?g=`), or with friends
(GAMES-WITH-FRIENDS.md), stored under the kind `late-stage-capitalism`. Both offer the same eight setups: with tickets or $100 and no tickets,
5, 3, 2 or 1 times around. A link made by hand may have up to nine.

- **From the top:** whose turn it is and what it's about; what happened, newest first; the decision; where everyone stands; the
  board; and, folded, a table of every lot and how to play. In a wide window the decision and the players stand inside the board.
- **The decision** is one button for each legal action, and says what it costs and leads to: "Move 7 to Lot 9, for sale at $90",
  "Buy Lot 9 for $90, leaving you $250". It says so when a space would mean borrowing, the poorhouse, jail or the end.
- **What happened** comes from the engine's `notes()`, from each reader's side: "@bob threw 3 and 4, moved to Lot 9 and paid you
  $9 rent". A third checker's short step has a note of its own (`Full`), or 7 thrown and 6 moved would look like a mistake.
- **The board** is one ordered list of the forty spaces, laid out by the stylesheet: a square from 900 px, two columns below that. It runs clockwise
  from the top left, so it reads in the order it's walked. Each cell has its name and its price or charge in words. A square
  letter is the owner, a round one a checker, each with a name for a screen reader; the colours only help. Lots have a solid
  edge and everything else a dashed one. Nothing on it can be pressed.
- **Not like the commercial game:** its own title, no bands of colour, pictures or pieces, and the patent's own names for the spaces.
- `reveals` is true for a throw only, so in a game with friends a form never carries a throw with anything after it.
