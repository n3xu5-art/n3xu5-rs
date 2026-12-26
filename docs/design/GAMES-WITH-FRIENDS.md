# Games with friends: people against people

*Written 2026-12-24 by C. Nova, that evening: "are we adding human v human play to the comp limited
ones!?" This is step 5 of MAP-GAMES.md §4. Conquest was built on it first, then Commons and
Collection Deck, which have hands to hide. Playing the computer with no account stays exactly as it is.*

## 1. Why the server keeps these games

A game against the computer lives in its link. With another person that breaks: a link holds the seed,
so anyone could read the dice to come and the other hands. So a game with friends is kept on the server,
needs an account, and each player's page shows only what their seat may see.

**Nobody can know the dice ahead of time, the server included.** Each action is stored with fresh
randomness drawn from the operating system at the moment it is played, and the game's generator is
reseeded with it just before the action runs. A roll that hasn't been made doesn't exist anywhere, so
there is nothing to work out from earlier rolls, or to read in the database. In a card game the reseed also
shuffles every draw pile again, so which card comes next isn't decided until somebody draws it. What does exist
is the hands: they're dealt, so whoever runs the database could work them out (§3).

## 2. How it goes

1. **Set up.** At `/games/friends` a member picks the game (with its map, if it has one) and the number of
   seats, and gets a link. A number of seats the game doesn't have is refused in words, on the same page.
2. **Join.** They send the link to friends however they like. Anyone signed in who opens it can take a
   seat until the game starts or fills; signed out, it offers sign-in and comes back. The link is
   the invitation: 128 random bits, never listed. After the start it opens for the players only, and for
   everyone else it answers as if there were no such game.
3. **Start.** Whoever has been there longest starts it. Computers take the empty seats, and the seats are
   shuffled, because going first is an advantage.
4. **Play.** Each player's page says whose turn it is and what happened, newest first.
5. **The end.** The board and the result stay a week, then the game is deleted.

**Whose turn, and how they learn of it.** `/games` and `/games/friends` say how many games wait for
you. An open game page asks every few seconds whether anything changed and puts the new board in place,
announcing whose turn it is to a screen reader. Without JavaScript there is a "look again" link. No mail
in this version: that is a choice for later, off unless a member asks for it.

**When someone stops playing.** "Let the computer play for me" hands over your seat, and "take my seat
back" returns it, whenever you like. If someone's turn has lasted `turn_hours` (72), any other player can
let the computer play for them; that is the same switch, so they take the seat back when they return.
Computers never play a game on with nobody there: with everyone who is still in it away, it waits. An account that is
deleted or suspended leaves its seat to the computer.

## 3. What is stored (migration 0046)

- `game_tables`: which game, its map and seats, its opening seed, whose turn, three dates, and `rev`,
  a number that goes up with every change.
- `game_seats`: who sits where, and whether the computer plays for them. Deleting an account deletes the
  row, and a seat without a row is the computer's. No handle is stored.
- `game_moves`: every action in order, each with its randomness. The computers' actions are stored
  too, so a better computer later can't change a game already played.

The game is rebuilt from these on every request, as the link games are from their link. A member's export
lists their games and their own moves.

**As little as possible, for as short as possible** (Nova, 2026-12-24: "I want user data to be as
inaccessible as possible to me"). No admin page, log line or count shows a game, a move or who plays whom. No
move has a time; the table has only the one date it needs to know a turn has gone on too long. Everything goes,
players' names with it, `kept_days` (7) after the end, `idle_days` (30) after the last move, or `open_days` (7)
after it was set up and never started. What's left within reach: somebody who opens the database itself can read a
running game, because the server has to know every hand to keep it from the other players. The privacy page
needs a line saying so (Nova's yes to the words, before the deploy).

## 4. Cheating

| Try | What stops it |
|---|---|
| Moving out of turn, or for someone else | The seat comes from the session, never from the form, and must be the one to act |
| An illegal move | The engine refuses it, as in the link games, and nothing is stored |
| Rolling again until the dice are kind | A form may hold several actions (a whole army placed, all the labour in a hand played), but one that rolls or draws must be alone in it: a form is stored whole or refused whole, and a refusal that depended on the dice or the cards would be a second try |
| Playing twice from two tabs, or an old page | The form says how many moves it had seen; a change is written only if `rev` still matches |
| Holding everyone up | Only the turn passing starts its time again, and stepping away and back never costs the others a move |
| Reading the dice or the shuffle ahead | §1: they don't exist yet |
| Reading another hand | Pages are built from the seat's own view (`Play::view`), "what happened" names a drawn card only to whoever drew it, and why a move is refused depends only on what its seat can see. The tests deal the hidden cards again and check that not a word changes |
| The computers peeking | They choose from their own seat's view too |
| Another site playing for you | Moves are `POST`s that pass `origin_ok` |
| Taking two seats | One seat a member. Two accounts in one game can't be told from two people |

## 5. Limits

`[limits.games]`, all the operator's: `friend_games` (games one member may be in at once, 50, and ten times that counting those over but not deleted yet), `friend_moves` (moves a game may hold, 20,000: Commons has no last round, and every page
plays the whole game again), `turn_hours`,
`open_days`, `kept_days`, `idle_days`. Pages that rebuild a game share `RL_GAME` with the link games.
The question "has anything changed?" reads one row, needs a session and isn't counted.

## 6. Without JavaScript, and by screen reader

Every action is a button in a form, with the same words as the link games. The drawn map's territories
are links to a page that asks "Attack Reef 2 with 3 dice?" and has one button; with JavaScript the same tap
plays at once. The script (`friends.mjs`) only swaps the page's own HTML; it holds no rules. What happened
and whose turn it is are in words, above the map.

## 7. Adding a game

A game implements `Hosted` (`apps/friends.rs`): deal, reseed, its actions as text, its page from a seat's eyes,
and one sentence per action for "what happened". Then it is added to `of_kind!` and `choices`, and to the words on
`/games`. A game with hidden cards also has these to get right:

- the page and "what happened" come from `view(seat)`, and what is face up is written down in the game's design;
- `reveals` is true for every action that draws, for any seat (`Commons::draws`);
- `reseed` shuffles what is still face down;
- `engine_action` reads nothing its seat couldn't.

- **Conquest** (built 2026-12-24): 2 to 6 seats, nothing hidden but the dice to come.
- **Commons** (built 2026-12-24): 2 to 4 seats. What is public is in `DECKBUILDER.md` §11.
- **Collection Deck** (built 2026-12-24): 2 seats. What is public is in `COLLECTION-DECK.md` §8.
- **Late Stage Capitalism** (built 2026-12-25): 2 to 4 seats, nothing hidden but the dice to come. `LANDLORDS-GAME.md` §10.

## 8. Left out for now

Mail or push when it's your turn, ratings (`GAME-RATINGS.md` §8), spectators, chat inside the game, rematches,
and checkers and the placing games by link (they already have two players on one device; they fit §7
whenever they're wanted).
