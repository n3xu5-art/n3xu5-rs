//! Card games between people at `/games/friends` (docs/design/GAMES-WITH-FRIENDS.md): whole games
//! through the pages, and that no page or refusal ever says what a seat may not see.

mod common;

use std::collections::BTreeSet;

use axum::http::StatusCode;
use common::friends::*;
use common::*;
use n3xu5_board::Rng;
use n3xu5_board::commons::{self, Card, Commons, Kind};
use n3xu5_board::deck::{self, Game};
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;
use n3xu5_web::state::AppState;
use sqlx::SqlitePool;

/// A game with hidden hands, as these tests know it: through its engine, not its pages.
trait Hands: Play<Action: PartialEq + std::fmt::Debug> {
    const GAME: &'static str;
    fn deal(seed: u64, seats: u8) -> Self;
    fn reseeded(&mut self, seed: u64);
    fn read(text: &str) -> Vec<Self::Action>;
    fn write(a: &Self::Action) -> String;
    /// The names of the cards in a seat's hand, in the order its player sees them.
    fn hand(&self, seat: Seat) -> Vec<&'static str>;
    /// Check that `me`'s page tells of `other`, called `name`, only what everyone may know.
    fn tells_only(&self, page: &str, other: Seat, name: &str);
}

impl Hands for Commons {
    const GAME: &'static str = "commons.standard";
    fn deal(seed: u64, seats: u8) -> Commons {
        Commons::new(seed, seats).unwrap()
    }
    fn reseeded(&mut self, seed: u64) {
        self.reseed(seed);
    }
    fn read(text: &str) -> Vec<commons::Action> {
        commons::decode_actions(text).unwrap()
    }
    fn write(a: &commons::Action) -> String {
        commons::encode_action(a)
    }
    fn hand(&self, seat: Seat) -> Vec<&'static str> {
        self.view(seat).hand.iter().map(|c| c.name()).collect()
    }
    /// The seat's line has counts and what's face up; what happened gives drawn cards as a number.
    fn tells_only(&self, page: &str, other: Seat, name: &str) {
        let view = self.view(other);
        let s = &view.seats[usize::from(other.0)];
        let turn = if self.to_act() == Some(other) {
            ", to act"
        } else {
            ""
        };
        let line = format!(
            "<li>{name}: {} goodwill so far, {} turn{} taken{turn}; {} in hand (not shown), {} in the draw pile; discard: ",
            s.goodwill,
            s.turns,
            if s.turns == 1 { "" } else { "s" },
            s.hand,
            s.draw
        );
        assert!(page.contains(&line), "{line}\n{page}");
        for told in page.split("<li>").filter(|l| l.starts_with(name)) {
            if let Some((_, drew)) = told.split_once(" and drew ") {
                assert!(drew.starts_with(|c: char| c.is_ascii_digit()), "{told}");
            }
        }
    }
}

impl Hands for Game {
    const GAME: &'static str = "collection.standard";
    fn deal(seed: u64, _seats: u8) -> Game {
        Game::new(seed)
    }
    fn reseeded(&mut self, seed: u64) {
        self.reseed(seed);
    }
    fn read(text: &str) -> Vec<deck::Action> {
        deck::decode_actions(text).unwrap()
    }
    fn write(a: &deck::Action) -> String {
        deck::encode_action(a)
    }
    fn hand(&self, seat: Seat) -> Vec<&'static str> {
        self.view(seat).hand.iter().map(|c| c.name()).collect()
    }
    /// There is one of each card, so a card in a hand must not be named anywhere.
    fn tells_only(&self, page: &str, other: Seat, name: &str) {
        for card in self.hand(other) {
            assert!(!page.contains(card), "{name} holds {card}: {page}");
        }
        let v = self.view(other);
        let line = format!(
            ">{name} holds {} cards; {} cards are left to draw.<",
            v.hand.len(),
            v.pile
        );
        assert!(page.contains(&line), "{line}\n{page}");
    }
}

/// The cards the page shows as its reader's hand.
fn shown(page: &str) -> Vec<String> {
    let parts = [">Your hand</h2>", ">Your cards</h2>"];
    let from = parts.iter().find_map(|h| page.split_once(h));
    let hand = from.map_or("", |(_, rest)| rest).split("<h2").next();
    let hand = hand.unwrap_or_default();
    let cards = hand.split("<li><strong>").skip(1);
    cards
        .map(|c| c.split('<').next().unwrap().to_string())
        .filter(|c| c != "Nothing to commit or swap")
        .collect()
}

/// The game as its rows replay it.
async fn stored<G: Hands>(db: &SqlitePool) -> G {
    let (seed, seats): (i64, u8) = sqlx::query_as("SELECT seed, seats FROM game_tables")
        .fetch_one(db)
        .await
        .unwrap();
    let mut game = G::deal(seed.cast_unsigned(), seats);
    let moves: Vec<(u8, String, i64)> =
        sqlx::query_as("SELECT seat, action, roll FROM game_moves ORDER BY n")
            .fetch_all(db)
            .await
            .unwrap();
    for (seat, action, roll) in moves {
        assert_eq!(game.to_act(), Some(Seat(seat)));
        game.reseeded(roll.cast_unsigned());
        let [a] = &G::read(&action)[..] else {
            panic!("one action a row: {action}")
        };
        game.apply(a).unwrap();
    }
    game
}

/// What each seat is called on somebody else's page.
async fn names(db: &SqlitePool) -> Vec<String> {
    let seats: u8 = one(db, "SELECT seats FROM game_tables").await;
    let mut out = Vec::new();
    let mut computers = 0;
    for s in 0..seats {
        let handle: Option<String> = sqlx::query_scalar(
            "SELECT u.handle FROM game_seats s JOIN users u ON u.id = s.user_id WHERE s.seat = ?",
        )
        .bind(s)
        .fetch_optional(db)
        .await
        .unwrap();
        out.push(handle.map_or_else(
            || {
                computers += 1;
                format!("Computer {computers}")
            },
            |h| format!("@{h}"),
        ));
    }
    out
}

/// Get everybody's page and hold it against the game as it truly is. Returns the game and the pages.
async fn looked<G: Hands>(
    db: &SqlitePool,
    people: &mut [&mut Client],
    path: &str,
) -> (G, Vec<String>) {
    let game: G = stored(db).await;
    let names = names(db).await;
    let mut pages = Vec::new();
    for c in people {
        let handle = format!("@{}", c.jar["n3xu5_session"]);
        let me = names.iter().position(|n| *n == handle).unwrap();
        let page = c.get(path).await;
        assert_eq!(page.status, StatusCode::OK);
        // Collection Deck puts the hands away once it's over.
        if game.placing().is_none() || G::GAME == Commons::GAME {
            let mine = game.hand(Seat(u8::try_from(me).unwrap()));
            assert_eq!(shown(&page.body), mine, "{}", page.body);
        }
        for (s, name) in names.iter().enumerate().filter(|(s, _)| *s != me) {
            game.tells_only(&page.body, Seat(u8::try_from(s).unwrap()), name);
        }
        pages.push(page.body);
    }
    (game, pages)
}

/// Play a whole game between alice and bob by the buttons on their pages, `pick`ing each, and
/// checking both pages against the true game at every step.
async fn whole_game<G: Hands>(seats: &str, pick: impl Fn(&[String], &mut Rng) -> String) {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, G::GAME, seats).await;
    let mut rng = Rng::new(3);
    for step in 0.. {
        assert!(step < 3000, "the game ends");
        let (game, pages) = looked::<G>(&db, &mut [&mut alice, &mut bob], &path).await;
        if game.placing().is_some() {
            break;
        }
        assert!(my_turn(&pages[0]) != my_turn(&pages[1]), "one's turn");
        let (mover, page, other) = if my_turn(&pages[0]) {
            (&mut alice, &pages[0], &pages[1])
        } else {
            (&mut bob, &pages[1], &pages[0])
        };
        assert!(moves(other).is_empty());
        let all = moves(page);
        for a in game.legal() {
            let a = G::write(&a);
            assert!(all.contains(&a), "a button for each action: {a} {all:?}");
        }
        let form = [("n", &*seen(page)), ("p", &*pick(&all, &mut rng))];
        let r = mover.post(&path, &form).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    }
    let mut over = 0;
    for c in [&mut alice, &mut bob] {
        let page = c.get(&path).await;
        assert!(page.body.contains("The game is over: "), "{}", page.body);
        assert!(moves(&page.body).is_empty(), "{}", page.body);
        assert!(!page.body.contains("Take my seat back"), "{}", page.body);
        over += i32::from(page.body.contains("you win."));
    }
    assert!(over <= 1, "one winner at most");
    let ended = "SELECT COUNT(*) FROM game_tables WHERE ended_at IS NOT NULL AND to_act IS NULL";
    assert_eq!(one::<i64>(&db, ended).await, 1);
}

/// One of these at random.
fn any<'a, T>(of: &'a [T], rng: &mut Rng) -> &'a T {
    &of[usize::try_from(rng.below(of.len() as u64)).unwrap()]
}

/// All the labour at once, then the dearest card or any other, and the end of the phase when there's
/// nothing else to do.
fn commons_pick(all: &[String], rng: &mut Rng) -> String {
    if let Some(labour) = all.iter().find(|m| m.starts_with('p') && m.len() > 2) {
        return labour.clone();
    }
    let open: Vec<&String> = all.iter().filter(|m| !m.starts_with('e')).collect();
    match open.last() {
        None => "e".to_string(),
        Some(dearest) if rng.below(2) == 0 => (*dearest).clone(),
        Some(_) => (*any(&open, rng)).clone(),
    }
}

#[tokio::test]
async fn commons_is_played_to_the_end_by_two_people_with_no_hand_shown() {
    for _ in 0..2 {
        whole_game::<Commons>("2", commons_pick).await;
    }
}

#[tokio::test]
async fn commons_with_four_seats_has_computers_in_the_empty_ones() {
    whole_game::<Commons>("4", commons_pick).await;
}

/// Now and then a swap, else any commitment or obstacle.
fn deck_pick(all: &[String], rng: &mut Rng) -> String {
    let swap = |m: &&String| ('a'..='e').any(|c| m.starts_with(c));
    let play: Vec<&String> = all.iter().filter(|m| !swap(m)).collect();
    if play.is_empty() || rng.below(5) == 0 {
        return any(all, rng).clone();
    }
    (*any(&play, rng)).clone()
}

#[tokio::test]
async fn collection_deck_is_played_to_the_end_by_two_people_with_no_hand_shown() {
    for _ in 0..6 {
        whole_game::<Game>("2", deck_pick).await;
    }
}

/// A game to put in the table's place: its opening seed, its rows (seat, action, roll), and where
/// they lead.
struct Kept<G> {
    seed: u64,
    rows: Vec<(u8, String, i64)>,
    game: G,
}

/// The first game, by seed, that gets to where `stop` says, played by its own computers with some
/// other choices in between for variety.
fn found<G: Hands>(stop: impl Fn(&G) -> bool) -> Kept<G> {
    for seed in 1..500 {
        let mut rng = Rng::new(seed);
        let mut game = G::deal(seed, 2);
        let mut rows = Vec::new();
        while let Some(seat) = game.to_act() {
            if stop(&game) {
                return Kept { seed, rows, game };
            }
            let a = match rng.below(3) {
                0 => any(&game.legal(), &mut rng).clone(),
                _ => game.engine_action(1, 1).unwrap(),
            };
            let roll = rng.next_u64();
            game.reseeded(roll);
            game.apply(&a).unwrap();
            rows.push((seat.0, G::write(&a), roll.cast_signed()));
        }
    }
    panic!("no game got there")
}

/// Put a game in the one table's place.
async fn put<G: Hands>(db: &SqlitePool, kept: &Kept<G>) {
    let mut tx = db.begin().await.unwrap();
    sqlx::query("DELETE FROM game_moves")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE game_tables SET seed = ?, to_act = ?, ended_at = NULL")
        .bind(kept.seed.cast_signed())
        .bind(kept.game.to_act().map(|s| s.0))
        .execute(&mut *tx)
        .await
        .unwrap();
    for (n, (seat, action, roll)) in kept.rows.iter().enumerate() {
        sqlx::query("INSERT INTO game_moves SELECT id, ?, ?, ?, ? FROM game_tables")
            .bind(i64::try_from(n).unwrap())
            .bind(seat)
            .bind(action)
            .bind(roll)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
}

/// Send the mover's form with each of these sets of actions: each is refused in the same words, stores
/// nothing, and gives back the very page there was before.
async fn all_refused(state: &AppState, c: &mut Client, path: &str, sets: &[String]) {
    let db = state.db().await;
    let before = c.get(path).await.body;
    let kept: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
    let mut said = BTreeSet::new();
    for set in sets {
        let r = c.post(path, &[("n", &seen(&before)), ("p", set)]).await;
        assert_eq!(r.status, StatusCode::OK, "{set} was played");
        let err = cap(&r.body, "(<p class=\"err\"[^>]*>[^<]*</p>\n)");
        assert_eq!(r.body.replacen(&err, "", 1), before, "{set}");
        said.insert(err);
    }
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said.first().unwrap().contains("go one at a time"));
    let now: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
    assert_eq!(now, kept);
}

/// Whether the seat to act holds this card and may play it now.
fn can_play(g: &Commons, card: Card) -> Option<String> {
    let v = g.view(g.to_act()?);
    let at = v.hand.iter().position(|c| *c == card)?;
    let a = commons::Action::Play(at);
    g.legal().contains(&a).then(|| commons::encode_action(&a))
}

#[tokio::test]
async fn in_commons_a_draw_cannot_be_looked_at_and_taken_back() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Commons::GAME, "2").await;
    for card in [
        Card::Organiser,
        Card::Mentor,
        Card::MutualAid,
        Card::Assembly,
    ] {
        // Someone about to draw, from a pile with more than one card to come.
        let at = found::<Commons>(|g| {
            let draw = g.to_act().map(|s| g.view(s).seats[usize::from(s.0)].draw);
            can_play(g, card).is_some() && draw > Some(3)
        });
        put(&db, &at).await;
        let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
        // A draw and then what only some draws allow; or something harmless, then a draw.
        let draw = can_play(&at.game, card).unwrap();
        let mut sets: Vec<String> = (0..7).map(|i| format!("{draw}p{i}")).collect();
        for after in ["e", "ee", "eh2", "ep0h2", "t0", "t16", "g2", "h2"] {
            sets.push(format!("{draw}{after}"));
        }
        sets.extend(["ee", "eee", "eep0"].map(String::from));
        all_refused(&state, mover, &path, &sets).await;

        // On its own it's drawn, and it's for good.
        let r = press(mover, &path, "p", &draw).await;
        let line = format!("<li>You played {} and drew ", card.name());
        assert!(r.body.contains(&line), "{}", r.body);
        looked::<Commons>(&db, &mut [&mut alice, &mut bob], &path).await;
    }
}

/// Take the same action from the same stored game again and again: the hands it leaves whoever took it.
async fn redealt<G: Hands>(
    db: &SqlitePool,
    people: (&mut Client, &mut Client),
    path: &str,
    kept: &Kept<G>,
    action: &str,
) -> BTreeSet<Vec<String>> {
    let (alice, bob) = people;
    let mut hands = BTreeSet::new();
    for _ in 0..12 {
        put(db, kept).await;
        let (mover, _) = by_turn(alice, bob, path).await;
        let r = press(mover, path, "p", action).await;
        assert!(!r.body.contains("class=\"err\""), "{}", r.body);
        hands.insert(shown(&r.body));
        // No page holds a roll, in any form it's stored or could be written in.
        let secrets: Vec<i64> = sqlx::query_scalar("SELECT roll FROM game_moves")
            .fetch_all(db)
            .await
            .unwrap();
        let pages = alice.get(path).await.body + &bob.get(path).await.body;
        for s in secrets {
            let text = [
                s.to_string(),
                s.cast_unsigned().to_string(),
                format!("{s:x}"),
            ];
            assert!(text.iter().all(|t| !pages.contains(t.as_str())), "{s}");
        }
    }
    hands
}

#[tokio::test]
async fn in_commons_the_next_hand_is_not_decided_by_anything_stored() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Commons::GAME, "2").await;
    // About to end a turn, once with a pile to draw from and once with the discard to shuffle.
    for low in [false, true] {
        let at = found::<Commons>(|g| {
            let Some(me) = g.to_act() else { return false };
            let v = g.view(me);
            let s = &v.seats[usize::from(me.0)];
            let kinds: BTreeSet<_> = s.discard.iter().collect();
            v.phase == commons::Phase::Hire
                && v.hires == 0
                && kinds.len() > 3
                && if low { s.draw == 0 } else { s.draw > 8 }
        });
        let hands = redealt(&db, (&mut alice, &mut bob), &path, &at, "e").await;
        // Two are enough to show it: a deck of mostly Volunteers has few different hands to give.
        assert!(hands.len() > 1, "{hands:?}");
    }
}

#[tokio::test]
async fn in_collection_deck_a_draw_cannot_be_looked_at_and_taken_back() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Game::GAME, "2").await;
    for kind in [deck::Kind::Leak, deck::Kind::Denial, deck::Kind::Deception] {
        let at = found::<Game>(|g| can_use(g, kind).is_some() && g.view(Seat(0)).pile > 5);
        put(&db, &at).await;
        let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
        // Every action there is, each with something after it.
        let after = ["00", "42", "50", "a5", "d4", "f0"];
        let sets: Vec<String> = at
            .game
            .legal()
            .iter()
            .flat_map(|a| after.map(|b| format!("{}{b}", deck::encode_action(a))))
            .collect();
        all_refused(&state, mover, &path, &sets).await;
        looked::<Game>(&db, &mut [&mut alice, &mut bob], &path).await;
    }
}

#[tokio::test]
async fn in_collection_deck_the_next_card_is_not_decided_by_anything_stored() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Game::GAME, "2").await;
    // The very first draw, which the opening deal must not decide either, and a later one.
    for pile in [35, 20] {
        let at = found::<Game>(|g| g.view(Seat(0)).pile <= pile);
        let hands = redealt(&db, (&mut alice, &mut bob), &path, &at, "a1").await;
        assert!(hands.len() > 3, "{hands:?}");
    }
    // Nor which card a Leak takes.
    let at = found::<Game>(|g| can_use(g, deck::Kind::Leak).is_some());
    let leak = can_use(&at.game, deck::Kind::Leak).unwrap();
    let victim = Seat(1 - at.game.to_act().unwrap().0);
    let mut lost = BTreeSet::new();
    for _ in 0..16 {
        put(&db, &at).await;
        let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
        let page = press(mover, &path, "p", &leak).await;
        lost.insert(cap(&newest(&page.body), r"discarded ([^.]*)\."));
    }
    let held: BTreeSet<_> = at.game.hand(victim).iter().map(|c| c.to_string()).collect();
    assert!(lost.len() > 1 && lost.is_subset(&held), "{lost:?} {held:?}");
}

/// How the seat to act could play an obstacle of this kind now.
fn can_use(g: &Game, kind: deck::Kind) -> Option<String> {
    let hand = g.view(g.to_act()?).hand;
    let legal = g.legal();
    let found = legal.iter().find(|a| match a {
        deck::Action::Obstacle { hand: at, .. } => {
            matches!(hand[*at], deck::Card::Obstacle(o) if deck::OBSTACLES[o].kind == kind)
        }
        _ => false,
    });
    found.map(deck::encode_action)
}

#[tokio::test]
async fn collection_deck_tells_each_side_what_happened() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Game::GAME, "2").await;
    let solves = |g: &Game| {
        g.legal().into_iter().find(|a| {
            let mut after = g.clone();
            after.apply(a).unwrap();
            after.view(Seat(0)).solved.len() > g.view(Seat(0)).solved.len()
        })
    };
    let first = |g: &Game| g.legal().first().map(deck::encode_action);
    type Pick<'a> = Box<dyn Fn(&Game) -> Option<String> + 'a>;
    let cases: [(Pick, &str); 7] = [
        (
            Box::new(|g| first(g).filter(|a| a < &"5".to_string())),
            r"^WHO committed [A-Z][\w -]+ to [ABC]\.",
        ),
        (
            Box::new(|g| solves(g).as_ref().map(deck::encode_action)),
            r"^WHO committed [A-Z][\w -]+ to [ABC]\. WHO solved [A-Z][\w -]+ for \d points?\.$",
        ),
        (
            Box::new(|g| can_use(g, deck::Kind::Denial)),
            r"^WHO played [A-Z][\w -]+ against WHOSE commitment on [ABC]: [A-Z][\w -]+ was discarded\.$",
        ),
        (
            Box::new(|g| can_use(g, deck::Kind::Deception)),
            r"^WHO played [A-Z][\w -]+ against WHOSE effort on [ABC]: it counts 2 less until solved\.$",
        ),
        (
            Box::new(|g| can_use(g, deck::Kind::Leak)),
            r"^WHO played [A-Z][\w -]+: THEM discarded [A-Z][\w -]+\.$",
        ),
        (
            Box::new(|g| (g.view(Seat(0)).pile == 20).then(|| "a1".to_string())),
            r"^WHO swapped 2 cards from hand\.$",
        ),
        (
            Box::new(|g| (g.view(Seat(0)).pile == 20).then(|| "a5".to_string())),
            r"^WHO swapped 1 card from hand\.$",
        ),
    ];
    for (pick, told) in &cases {
        let at = found::<Game>(|g| pick(g).is_some());
        put(&db, &at).await;
        let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
        let names = [&*mover, &*other].map(|c| format!("@{}", c.jar["n3xu5_session"]));
        let actor = at.game.to_act().unwrap();
        let had = at.game.hand(actor);
        let action = pick(&at.game).unwrap();
        let ours = press(mover, &path, "p", &action).await.body;
        let theirs = other.get(&path).await.body;
        let told = |who: &str, whose: &str, them: &str| {
            let r = told.replace("WHOSE", whose).replace("WHO", who);
            format!("({})", r.replace("THEM", them))
        };
        cap(
            &newest(&ours),
            &told("You", &format!("{}'s", names[1]), &names[1]),
        );
        cap(&newest(&theirs), &told(&names[0], "your", "you"));
        // The other is told how many cards were swapped, never which.
        if let Some(n) = [("a1", 2), ("a5", 1)].iter().find(|x| x.0 == action) {
            assert!(had[..n.1].iter().all(|c| !theirs.contains(c)), "{theirs}");
        }
        assert!(theirs.contains("Your turn: commit a method"), "{theirs}");
        let waiting = format!("{}'s turn: one action. Score: you ", names[1]);
        assert!(ours.contains(&waiting), "{ours}");
        assert!(
            ours.contains("David Clopper"),
            "the credit is on every page"
        );
    }
}

/// Commons has no last round, so two people who never hire could go on for good. The operator's
/// limit ends that, however the moves are made, and the page says so.
#[tokio::test]
async fn a_game_holds_only_so_many_moves() {
    let (_, state) = Client::with_tables("[limits.games]\nfriend_moves = 7").await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Commons::GAME, "2").await;
    let count = "SELECT COUNT(*) FROM game_moves";
    for n in 0..7 {
        assert_eq!(one::<i64>(&db, count).await, n);
        let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
        let r = press(mover, &path, "p", "e").await;
        assert_eq!(
            r.body.contains("so nobody can play on"),
            n == 6,
            "{}",
            r.body
        );
    }
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let r = press(mover, &path, "p", "e").await;
    assert!(r.body.contains("so nobody can play on"), "{}", r.body);
    // Handing the seat to the computer, and taking it back, plays nothing more either.
    for what in ["away", "back", "away"] {
        press(mover, &path, "do", what).await;
        other.get(&path).await;
        assert_eq!(one::<i64>(&db, count).await, 7, "{what}");
    }
}

/// The computers stop at the limit too, in the middle of a round of theirs.
#[tokio::test]
async fn the_computers_moves_count() {
    let (_, state) = Client::with_tables("[limits.games]\nfriend_moves = 40").await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Commons::GAME, "4").await;
    press(&mut bob, &path, "do", "away").await;
    for _ in 0..40 {
        press(&mut alice, &path, "p", "e").await;
    }
    let count = "SELECT COUNT(*) FROM game_moves";
    assert_eq!(one::<i64>(&db, count).await, 40);
    let page = alice.get(&path).await;
    assert!(page.body.contains("so nobody can play on"), "{}", page.body);
}

#[tokio::test]
async fn in_commons_the_computer_takes_over_and_gives_back() {
    stands_in::<Commons>("2").await;
    stands_in::<Commons>("3").await;
}

#[tokio::test]
async fn in_collection_deck_the_computer_takes_over_and_gives_back() {
    stands_in::<Game>("2").await;
}

/// Step away and back, twice, looking at both pages each time.
async fn stands_in<G: Hands>(seats: &str) {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, G::GAME, seats).await;
    for _ in 0..2 {
        let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
        let r = press(mover, &path, "do", "away").await;
        assert!(r.body.contains("computer is playing for you"), "{}", r.body);
        assert!(moves(&r.body).is_empty(), "{}", r.body);
        let theirs = other.get(&path).await;
        assert!(my_turn(&theirs.body), "it played on: {}", theirs.body);
        looked::<G>(&db, &mut [&mut *mover, &mut *other], &path).await;

        // With both away the game waits, and neither is offered moves that would be refused.
        let r = press(other, &path, "do", "away").await;
        assert!(moves(&r.body).is_empty(), "{}", r.body);
        let kept: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
        looked::<G>(&db, &mut [&mut *mover, &mut *other], &path).await;
        let now: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
        assert_eq!(now, kept);

        press(other, &path, "do", "back").await;
        press(mover, &path, "do", "back").await;
        let page = other.get(&path).await;
        assert!(!moves(&page.body).is_empty(), "{}", page.body);
        looked::<G>(&db, &mut [&mut *mover, &mut *other], &path).await;
    }
}

/// The newest thing a page says happened.
fn newest(page: &str) -> String {
    cap(page, r#"<ol class="hint"><li>([^<]*)</li>"#)
}

#[tokio::test]
async fn commons_tells_each_side_what_happened() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Commons::GAME, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let name = format!("@{}", mover.jar["n3xu5_session"]);

    let page = mover.get(&path).await;
    assert!(page.body.contains("Your turn: act phase, 1 action left."));
    assert!(page.body.contains("<h1>Commons with friends</h1>"));
    let theirs = other.get(&path).await;
    let line = format!("{name}'s turn: act phase, 1 action left.");
    assert!(theirs.body.contains(&line), "{}", theirs.body);

    // One press goes on to hiring and plays every labour card.
    let all = moves(&page.body);
    let labour = all.iter().find(|m| m.starts_with("ep")).unwrap();
    let n = labour.len() / 2;
    assert!(
        page.body
            .contains(&format!("Go on to hiring and play all {n} labour cards"))
    );
    let page = press(mover, &path, "p", labour).await;
    assert!(
        page.body
            .contains(&format!("hire phase, {n} labour to spend"))
    );
    assert_eq!(
        newest(&page.body),
        format!("You played Volunteer, {n} times.")
    );
    let theirs = other.get(&path).await;
    assert_eq!(
        newest(&theirs.body),
        format!("{name} played Volunteer, {n} times.")
    );

    let page = press(mover, &path, "p", "h4").await;
    assert_eq!(newest(&page.body), "You hired a Potluck.");
    let theirs = other.get(&path).await;
    assert_eq!(newest(&theirs.body), format!("{name} hired a Potluck."));
    press(mover, &path, "p", "e").await;
    press(other, &path, "p", "e").await;
    press(other, &path, "p", "e").await;
    assert_eq!(
        newest(&other.get(&path).await.body),
        "You hired nobody.",
        "a turn that went by is told"
    );

    // Each effect, from both sides.
    for (card, ours, theirs) in [
        (
            Card::Organiser,
            r"^You played Organiser and drew [A-Z][\w ,]+\.$",
            r"^@\w+ played Organiser and drew 2 cards\.$",
        ),
        (
            Card::Mentor,
            r"^You played Mentor and drew [A-Z][\w ]+\.$",
            r"^@\w+ played Mentor and drew 1 card\.$",
        ),
        (
            Card::Workshop,
            r"^You played Workshop\.$",
            r"^@\w+ played Workshop\.$",
        ),
        (
            Card::MutualAid,
            r"^You played Mutual aid and drew [A-Z][\w ,]+\.$",
            r"^@\w+ played Mutual aid and drew 2 cards\. You drew [A-Z][\w ]+ from it\.$",
        ),
    ] {
        let at = found::<Commons>(|g| {
            let deep = (0..2).all(|s| g.view(Seat(s)).seats[usize::from(s)].draw > 2);
            can_play(g, card).is_some() && deep
        });
        put(&db, &at).await;
        let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
        let play = can_play(&at.game, card).unwrap();
        let page = press(mover, &path, "p", &play).await;
        assert!(!cap(&newest(&page.body), &format!("({ours})")).is_empty());
        let page = other.get(&path).await;
        assert!(!cap(&newest(&page.body), &format!("({theirs})")).is_empty());
        let choice = match card {
            Card::Mentor => "t10",
            Card::Workshop => "g4",
            _ => continue,
        };
        let waiting = "'s turn: choosing a card, to finish the one they played.";
        assert!(page.body.contains(waiting), "{}", page.body);
        // What's trashed and taken is face up, so both are told its name.
        let trashed = stored::<Commons>(&db).await.hand(at.game.to_act().unwrap())[0];
        let ours = newest(&press(mover, &path, "p", choice).await.body);
        let theirs = newest(&other.get(&path).await.body);
        let did = match card {
            Card::Mentor => format!("trashed {trashed}."),
            _ => "took a Potluck for free.".to_string(),
        };
        assert_eq!(ours, format!("You {did}"));
        assert!(
            theirs.starts_with('@') && theirs.ends_with(&did),
            "{theirs}"
        );
    }
}

#[tokio::test]
async fn every_card_costs_a_press_or_less_and_a_link_asks_first() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started_at(&state, Commons::GAME, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    press(mover, &path, "p", "e").await;
    let page = mover.get(&path).await;
    let labour = stored::<Commons>(&db).await;
    let hand = labour.view(labour.to_act().unwrap()).hand;
    let n = hand.iter().filter(|c| c.kind() == Kind::Labour).count();
    assert!(page.body.contains(&format!("Play all {n} labour cards")));
    let asked = mover.get(&format!("{path}?p=p0")).await;
    assert!(
        asked.body.contains("Play Volunteer: +1 labour?"),
        "{}",
        asked.body
    );
    assert!(asked.body.contains(">Do it</button>"));
    assert!(
        !other
            .get(&format!("{path}?p=p0"))
            .await
            .body
            .contains("Do it")
    );
}

#[tokio::test]
async fn a_game_is_set_up_only_with_the_seats_it_has() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    for (game, seats, why) in [
        ("commons.standard", "5", "two to four seats"),
        ("commons.standard", "6", "two to four seats"),
        ("commons.standard", "1", "two to four seats"),
        ("commons.isles", "2", "there is no such game"),
        ("collection.standard", "1", "two seats"),
        ("collection.standard", "3", "two seats"),
        ("collection.ring", "2", "there is no such game"),
    ] {
        let form = [("game", game), ("seats", seats)];
        let r = alice.post("/games/friends", &form).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{game} {seats}");
        assert!(r.body.contains(why), "{game} {seats}: {}", r.body);
        assert!(r.body.contains("Set it up"), "the form again: {}", r.body);
    }
    let tables = "SELECT COUNT(*) FROM game_tables";
    assert_eq!(one::<i64>(&state.db().await, tables).await, 0);
    let list = alice.get("/games/friends").await;
    assert!(
        list.body
            .contains("<option value=\"commons.standard\">Commons: 2 to 4 players</option>"),
        "{}",
        list.body
    );
    let games = alice.get("/games").await;
    let line = ">Play Conquest, Commons, Collection Deck or Late Stage Capitalism with friends</a>";
    assert!(games.body.contains(line), "{}", games.body);
}
