//! Games between people at `/games/friends` (docs/design/GAMES-WITH-FRIENDS.md): joining by link, playing
//! from one's own seat, the computer standing in, and every way somebody might cheat.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_board::conquest::{Action, Conquest, MapId, Phase, decode_actions, encode_action};
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;
use n3xu5_web::limits::GameLimits;
use n3xu5_web::state::AppState;
use sqlx::SqlitePool;

/// `handle` signed in, whether or not the seed gave them a session.
async fn player(state: &AppState, handle: &str) -> Client {
    sqlx::query(
        "INSERT OR IGNORE INTO sessions (token_hash, user_id, stage, expires_at)
         SELECT ?, id, 'full', unixepoch() + 3600 FROM users WHERE handle = ?",
    )
    .bind(n3xu5_web::session::sha256_hex(handle))
    .bind(handle)
    .execute(&state.db().await)
    .await
    .unwrap();
    member(state, handle)
}

/// Set a game up as `c`; its path.
async fn set_up(c: &mut Client, game: &str, seats: &str) -> String {
    let r = c
        .post("/games/friends", &[("game", game), ("seats", seats)])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r.location.unwrap()
}

fn rev(body: &str) -> String {
    cap(body, r#"data-rev="(\d+)""#)
}

/// The moves the page's form says it has seen.
fn seen(body: &str) -> String {
    cap(body, r#"name="n" value="(\d+)""#)
}

/// Press a button on the page as it stands, and get the page after it.
async fn press(c: &mut Client, path: &str, key: &str, value: &str) -> Res {
    let page = c.get(path).await;
    let stamp = if page.body.contains("name=\"n\"") {
        ("n", seen(&page.body))
    } else {
        ("rev", rev(&page.body))
    };
    let r = c.post(path, &[(stamp.0, &stamp.1), (key, value)]).await;
    match r.location {
        Some(to) => c.get(&to).await,
        None => r,
    }
}

/// alice and bob at a started Ring table with `seats` seats: (alice, bob, path).
async fn started(state: &AppState, seats: &str) -> (Client, Client, String) {
    let (mut alice, mut bob) = (member(state, "alice"), member(state, "bob"));
    let path = set_up(&mut alice, "conquest.ring", seats).await;
    let r = bob.post(&path, &[("do", "join")]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let r = press(&mut alice, &path, "do", "start").await;
    assert!(r.body.contains("Round 1 of 60"), "{}", r.body);
    (alice, bob, path)
}

fn my_turn(body: &str) -> bool {
    body.contains("Your turn: ")
}

/// The values of the page's move buttons.
fn moves(body: &str) -> Vec<String> {
    body.split("name=\"p\" value=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(str::to_string)
        .collect()
}

/// (whose turn it is, the other), by the pages they get.
async fn by_turn<'a>(
    a: &'a mut Client,
    b: &'a mut Client,
    path: &str,
) -> (&'a mut Client, &'a mut Client) {
    let (pa, pb) = (a.get(path).await, b.get(path).await);
    assert!(
        my_turn(&pa.body) != my_turn(&pb.body),
        "it is exactly one player's turn:\n{}\n{}",
        pa.body,
        pb.body
    );
    if my_turn(&pa.body) { (a, b) } else { (b, a) }
}

async fn one<T>(db: &SqlitePool, sql: &str) -> T
where
    T: Send + Unpin + sqlx::Type<sqlx::Sqlite> + for<'r> sqlx::Decode<'r, sqlx::Sqlite>,
{
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
        .fetch_one(db)
        .await
        .unwrap()
}

async fn run(db: &SqlitePool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
        .execute(db)
        .await
        .unwrap();
}

/// The game as its rows replay it, the way the server must.
async fn replayed(db: &SqlitePool) -> Conquest {
    let (seed, seats): (i64, u8) = sqlx::query_as("SELECT seed, seats FROM game_tables")
        .fetch_one(db)
        .await
        .unwrap();
    let mut game = Conquest::new(seed.cast_unsigned(), MapId::Ring, seats).unwrap();
    let moves: Vec<(u8, String, i64)> =
        sqlx::query_as("SELECT seat, action, roll FROM game_moves ORDER BY n")
            .fetch_all(db)
            .await
            .unwrap();
    for (seat, action, roll) in moves {
        assert_eq!(game.to_act(), Some(Seat(seat)));
        game.reseed(roll.cast_unsigned());
        let actions = decode_actions(&action).unwrap();
        assert_eq!(actions.len(), 1);
        game.apply(&actions[0]).unwrap();
    }
    game
}

#[tokio::test]
async fn two_people_set_up_join_and_play_to_the_end() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob) = (member(&state, "alice"), member(&state, "bob"));
    let path = set_up(&mut alice, "conquest.ring", "2").await;

    let lobby = alice.get(&path).await;
    assert!(
        lobby
            .body
            .contains(&format!("value=\"https://n3xu5.art{path}\"")),
        "the link to send: {}",
        lobby.body
    );
    assert!(lobby.body.contains("1 of 2 seats taken"), "{}", lobby.body);
    // Opening the link takes nothing; the button does.
    let door = bob.get(&path).await;
    assert!(door.body.contains("Take a seat"), "{}", door.body);
    assert!(door.body.contains("@alice"), "{}", door.body);
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_seats").await, 1);
    bob.post(&path, &[("do", "join")]).await;
    let bobs = bob.get(&path).await;
    assert!(
        bobs.body.contains("@alice starts the game"),
        "{}",
        bobs.body
    );
    assert!(!bobs.body.contains("value=\"start\""), "{}", bobs.body);
    let refused = press(&mut bob, &path, "do", "start").await;
    assert!(refused.body.contains("isn't yours"), "{}", refused.body);
    press(&mut alice, &path, "do", "start").await;

    // Whoever is to act presses the page's own buttons: attack when offered one, else go on.
    let mut turns = 0;
    let end = loop {
        let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
        let waiting = other.get(&path).await;
        assert!(moves(&waiting.body).is_empty(), "{}", waiting.body);
        assert!(waiting.body.contains("'s turn: "), "{}", waiting.body);
        let page = mover.get(&path).await;
        // Sources to attack from are links; follow the first to see its attacks.
        let from = page
            .body
            .split(&format!("{path}?from="))
            .nth(1)
            .and_then(|s| s.split('"').next());
        let page = match from {
            Some(n) if page.body.contains("attack, as often") => {
                mover.get(&format!("{path}?from={n}")).await
            }
            _ => page,
        };
        let all = moves(&page.body);
        let best = all
            .iter()
            .filter(|m| m.starts_with('a'))
            .max_by_key(|m| m.as_bytes()[3])
            .filter(|m| m.ends_with('3'))
            .or_else(|| {
                all.iter()
                    .filter(|m| m.starts_with('p'))
                    .max_by_key(|m| m.len())
            })
            .or_else(|| all.last())
            .expect("a move")
            .clone();
        let after = press(mover, &path, "p", &best).await;
        assert_eq!(after.status, StatusCode::OK);
        assert!(!after.body.contains("class=\"err\""), "{}", after.body);
        turns += 1;
        assert!(turns < 5000, "the game ends");
        if after.body.contains("The game is over") {
            break after;
        }
    };
    assert!(end.body.contains("What happened"), "{}", end.body);
    assert!(moves(&end.body).is_empty(), "nothing left to play");
    let (a, b) = (alice.get(&path).await, bob.get(&path).await);
    let won = |r: &Res| r.body.contains("The game is over: you win.");
    assert!(won(&a) != won(&b), "one winner");
    let loser = if won(&a) { &b } else { &a };
    let winner = if won(&a) { "@alice" } else { "@bob" };
    assert!(
        loser
            .body
            .contains(&format!("The game is over: {winner} wins.")),
        "{}",
        loser.body
    );
    assert!(replayed(&db).await.placing().is_some());
    assert_eq!(
        one::<i64>(
            &db,
            "SELECT COUNT(*) FROM game_tables WHERE ended_at IS NOT NULL AND to_act IS NULL"
        )
        .await,
        1
    );
    let late = press(&mut alice, &path, "p", "e").await;
    assert!(late.body.contains("isn't yours"), "{}", late.body);
}

#[tokio::test]
async fn nobody_moves_out_of_turn_or_for_somebody_else() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let mut carol = player(&state, "carol").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let page = mover.get(&path).await;
    let good = moves(&page.body)[0].clone();
    let n = seen(&page.body);
    let kept = one::<i64>(&db, "SELECT COUNT(*) FROM game_moves");

    // The very move the other player could make, with everything a form can carry.
    for extra in [("x", ""), ("seat", "0"), ("seat", "1"), ("user_id", "1")] {
        let r = other.post(&path, &[("n", &n), ("p", &good), extra]).await;
        assert_eq!(r.status, StatusCode::OK);
        assert!(r.body.contains("it isn't your turn"), "{}", r.body);
    }
    // Somebody who isn't playing can't, and can't tell there's a game.
    for r in [
        carol.get(&path).await,
        carol.post(&path, &[("n", &n), ("p", &good)]).await,
        carol.post(&path, &[("n", &n), ("do", "join")]).await,
        carol.post(&path, &[("n", &n), ("do", "back")]).await,
        carol.get("/games/friends/AAAAAAAAAAAAAAAAAAAAAA").await,
    ] {
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert!(r.body.contains("no game at this link"), "{}", r.body);
        assert!(!r.body.contains("alice"), "{}", r.body);
    }
    assert_eq!(
        carol.get(&format!("{path}/rev")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(kept.await, 0, "nothing was played");

    // An end-of-turn smuggled in behind one's own last action doesn't play the next seat's.
    let game = replayed(&db).await;
    let Phase::Reinforce(troops) = game.phase() else {
        panic!("a turn starts with troops to place")
    };
    let whole_turn = format!(
        "{}ee",
        good.chars()
            .take(2)
            .collect::<String>()
            .repeat(troops as usize)
    );
    let r = mover
        .post(&path, &[("n", &n), ("p", &format!("{whole_turn}{good}"))])
        .await;
    assert!(r.body.contains("it isn't your turn"), "{}", r.body);
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, 0);
    let r = mover.post(&path, &[("n", &n), ("p", &whole_turn)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert!(my_turn(&other.get(&path).await.body));
}

#[tokio::test]
async fn an_illegal_move_is_refused_whole() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
    let page = mover.get(&path).await;
    let good = moves(&page.body)[0].clone();
    let n = seen(&page.body);
    let long = good.repeat(50_000);
    for bad in [
        "",
        "zz",
        "p",
        "pz",
        "e",
        "a123",
        "\u{1F525}",
        &format!("{good}e"),
        &long,
    ] {
        let r = mover.post(&path, &[("n", &n), ("p", bad)]).await;
        assert_eq!(r.status, StatusCode::OK, "{bad:.20}");
        assert!(r.body.contains("class=\"err\""), "{bad:.20}: {}", r.body);
    }
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, 0);
}

#[tokio::test]
async fn an_old_page_or_a_second_tab_plays_nothing_twice() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
    let page = mover.get(&path).await;
    let good = moves(&page.body)[0].clone();
    let old = seen(&page.body);
    let form = [("n", old.as_str()), ("p", good.as_str())];
    assert_eq!(mover.post(&path, &form).await.status, StatusCode::SEE_OTHER);
    for stale in [&old, "", "-1", "999999"] {
        let again = mover.post(&path, &[("n", stale), ("p", &good)]).await;
        assert!(again.body.contains("already moved on"), "{}", again.body);
    }
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, 1);
}

#[tokio::test]
async fn two_tabs_at_the_same_moment_play_once() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
    let page = mover.get(&path).await;
    let good = moves(&page.body)[0].clone();
    let n = seen(&page.body);
    let cookie = mover.jar["n3xu5_session"].clone();
    let tabs = (0..8).map(|_| {
        let (mut tab, path) = (member(&state, &cookie), path.clone());
        let (n, good) = (n.clone(), good.clone());
        tokio::spawn(async move { tab.post(&path, &[("n", &n), ("p", &good)]).await.status })
    });
    let mut played = 0;
    for tab in tabs.collect::<Vec<_>>() {
        let status = tab.await.unwrap();
        assert!(
            status == StatusCode::SEE_OTHER || status == StatusCode::OK,
            "{status}"
        );
        played += i32::from(status == StatusCode::SEE_OTHER);
    }
    assert_eq!(played, 1);
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, 1);
}

#[tokio::test]
async fn the_dice_to_come_are_nowhere_to_be_read() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let game = replayed(&db).await;
    let Phase::Reinforce(n) = game.phase() else {
        panic!("a turn starts with troops to place")
    };
    // Everything on one territory that borders an enemy, then attack from it.
    let me = game.to_act().unwrap();
    let from = game
        .territories(me)
        .into_iter()
        .find(|t| game.on_border(*t))
        .unwrap();
    let to = *game
        .graph()
        .neighbours(from)
        .iter()
        .find(|t| game.owner(**t) != Some(me))
        .unwrap();
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let place = format!("p{:x}", from.0).repeat(n as usize);
    let page = press(mover, &path, "p", &place).await;

    // No page holds the seed or a roll, in any form it's stored or could be written in.
    let seed: i64 = one(&db, "SELECT seed FROM game_tables").await;
    let mut secrets = vec![seed];
    secrets.extend(
        sqlx::query_scalar::<_, i64>("SELECT roll FROM game_moves")
            .fetch_all(&db)
            .await
            .unwrap(),
    );
    let theirs = other.get(&path).await;
    for s in &secrets {
        for text in [
            s.to_string(),
            format!("{s:x}"),
            format!("{s:016x}"),
            s.cast_unsigned().to_string(),
        ] {
            assert!(
                !page.body.contains(&text) && !theirs.body.contains(&text),
                "{text}"
            );
        }
    }

    // The same attack from the very same stored game, taken back and made again: the dice differ,
    // so nothing stored beforehand decided them.
    let attack = format!("a{:x}{:x}3", from.0, to.0);
    let before: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..12 {
        let r = press(mover, &path, "p", &attack).await;
        assert!(r.body.contains("You attacked"), "{}", r.body);
        seen.insert(cap(&r.body, r"rolling ([\d ]+ against [^<]+)"));
        run(&db, &format!("DELETE FROM game_moves WHERE n >= {before}")).await;
        run(
            &db,
            &format!("UPDATE game_tables SET ended_at = NULL, to_act = {}", me.0),
        )
        .await;
    }
    assert!(seen.len() > 3, "{seen:?}");
}

#[tokio::test]
async fn a_bad_roll_cannot_be_taken_back() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
    let all = moves(&mover.get(&path).await.body);
    let all = all.iter().max_by_key(|m| m.len()).unwrap();
    press(mover, &path, "p", all).await;
    let game = replayed(&db).await;
    let attack = game
        .legal()
        .into_iter()
        .find(|a| matches!(a, Action::Attack { dice: 3, .. }));
    let attack = encode_action(&attack.unwrap());
    let kept: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
    // Rolls with anything after them, whose refusal would say how the dice fell: refused for being
    // together, before anything is rolled.
    for after in [attack.as_str(), "e", "ee", "a001"] {
        let r = press(mover, &path, "p", &format!("{attack}{after}")).await;
        assert!(r.body.contains("one roll at a time"), "{}", r.body);
    }
    let r = press(mover, &path, "p", &format!("e{attack}")).await;
    assert!(r.body.contains("one roll at a time"), "{}", r.body);
    assert_eq!(
        one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await,
        kept
    );
    // Alone, it counts whatever it rolls.
    press(mover, &path, "p", &attack).await;
    assert_eq!(
        one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await,
        kept + 1
    );
}

#[tokio::test]
async fn nobody_can_hold_the_game_up_by_pressing_buttons() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;

    // Coming back without having left doesn't start the turn's time again, nor change anything.
    run(&db, "UPDATE game_tables SET moved_at = 1000").await;
    let before = one::<i64>(&db, "SELECT rev FROM game_tables").await;
    press(mover, &path, "do", "back").await;
    assert_eq!(
        one::<i64>(&db, "SELECT moved_at FROM game_tables").await,
        1000
    );
    assert_eq!(one::<i64>(&db, "SELECT rev FROM game_tables").await, before);
    // Nor does each move of a long turn: the time is the turn's.
    let page = mover.get(&path).await;
    let one_move = moves(&page.body)[0].clone();
    press(mover, &path, "p", &one_move).await;
    assert_eq!(
        one::<i64>(&db, "SELECT moved_at FROM game_tables").await,
        1000
    );

    // Stepping away and back over and over doesn't spoil a page the other player has open.
    let page = mover.get(&path).await;
    for go in ["away", "back", "away", "back"] {
        press(other, &path, "do", go).await;
    }
    let r = mover
        .post(
            &path,
            &[("n", &seen(&page.body)), ("p", &moves(&page.body)[0])],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

#[tokio::test]
async fn a_player_who_is_out_does_not_play_on_for_those_who_stepped_away() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    // Play until one of the two people is out and the other isn't, with a computer still in it.
    for _ in 0..40 {
        run(&db, "DELETE FROM game_tables").await;
        let (mut alice, mut bob, path) = started(&state, "3").await;
        press(&mut alice, &path, "do", "away").await;
        for _ in 0..200 {
            let game = replayed(&db).await;
            let seats: Vec<u8> = sqlx::query_scalar("SELECT seat FROM game_seats")
                .fetch_all(&db)
                .await
                .unwrap();
            if game.placing().is_some() || seats.iter().any(|s| !game.alive(Seat(*s))) {
                break;
            }
            // bob ends every phase as soon as he may.
            let page = bob.get(&path).await;
            let all = moves(&page.body);
            let next = all
                .iter()
                .find(|m| *m == "e")
                .or(all.iter().max_by_key(|m| m.len()));
            press(&mut bob, &path, "p", next.expect("bob's turn")).await;
        }
        let game = replayed(&db).await;
        let bobs: u8 = one(&db, "SELECT seat FROM game_seats WHERE away = 0").await;
        if game.placing().is_some() || !game.alive(Seat(bobs)) {
            continue;
        }
        // alice, out of the game, is back to watch; then bob steps away.
        press(&mut alice, &path, "do", "back").await;
        let kept: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
        press(&mut bob, &path, "do", "away").await;
        assert_eq!(
            one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await,
            kept
        );
        let back = press(&mut bob, &path, "do", "back").await;
        assert!(my_turn(&back.body), "{}", back.body);
        return;
    }
    panic!("no game of 40 knocked out just the one player");
}

#[tokio::test]
async fn both_players_are_told_the_same_story_from_their_own_side() {
    let (_, state) = Client::new().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let page = mover.get(&path).await;
    let all = moves(&page.body)
        .into_iter()
        .max_by_key(String::len)
        .unwrap();
    let n = all.len() / 2;
    let mine = press(mover, &path, "p", &all).await;
    assert!(mine.body.contains("You placed a troop on"), "{}", mine.body);
    assert!(
        mine.body.contains(&format!(", {n} times.")),
        "{}",
        mine.body
    );
    let theirs = other.get(&path).await;
    let name = format!("@{}", mover.jar["n3xu5_session"]);
    assert!(
        theirs.body.contains(&format!("{name} placed a troop on")),
        "{}",
        theirs.body
    );
    assert!(
        theirs.body.contains(&format!("{name}'s turn: attack")),
        "{}",
        theirs.body
    );
}

#[tokio::test]
async fn a_territory_on_the_map_asks_first_without_javascript() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let page = mover.get(&path).await;
    let good = moves(&page.body)[0].clone();
    let link = format!("{path}?p={good}");
    assert!(
        page.body.contains(&format!("href=\"{link}\"")),
        "{}",
        page.body
    );
    let asked = mover.get(&link).await;
    assert!(asked.body.contains("Place a troop on"), "{}", asked.body);
    assert!(asked.body.contains(">Do it</button>"), "{}", asked.body);
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, 0);
    // Not for the other player, nor for what isn't legal.
    assert!(!other.get(&link).await.body.contains("Do it"));
    for bad in ["e", "zz", "%00", "p%22%3E%3Cscript%3E"] {
        let r = mover.get(&format!("{path}?p={bad}")).await;
        assert_eq!(r.status, StatusCode::OK);
        assert!(!r.body.contains("Do it"), "{bad}");
        assert!(!r.body.contains("\"><script>"), "{bad}");
    }
}

#[tokio::test]
async fn computers_take_the_empty_seats_and_play_at_once() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "5").await;
    let page = alice.get(&path).await;
    for name in ["computer 1", "computer 2", "computer 3", "@bob"] {
        assert!(page.body.contains(name), "{name}: {}", page.body);
    }
    assert!(!page.body.contains("computer 4"), "{}", page.body);
    // By now it is one of the two people's turn, wherever the shuffle put them.
    by_turn(&mut alice, &mut bob, &path).await;
    replayed(&db).await;
}

#[tokio::test]
async fn seats_are_shuffled_at_the_start() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let mut first = std::collections::BTreeSet::new();
    for _ in 0..24 {
        started(&state, "2").await;
        first.insert(
            one::<String>(
                &db,
                "SELECT u.handle FROM game_seats s JOIN users u ON u.id = s.user_id
                  WHERE s.seat = 0 ORDER BY s.rowid DESC LIMIT 1",
            )
            .await,
        );
    }
    assert_eq!(first.len(), 2, "either may go first: {first:?}");
}

#[tokio::test]
async fn stepping_away_and_coming_back() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let r = press(mover, &path, "do", "away").await;
    assert!(
        r.body.contains("The computer is playing for you"),
        "{}",
        r.body
    );
    assert!(moves(&r.body).is_empty());
    let page = other.get(&path).await;
    assert!(my_turn(&page.body), "the computer played on: {}", page.body);
    assert!(page.body.contains("playing for them"), "{}", page.body);

    // Away, they can't move even if it would be their turn; back, they can.
    let refused = press(mover, &path, "p", "e").await;
    assert!(refused.body.contains("isn't yours"), "{}", refused.body);
    let back = press(mover, &path, "do", "back").await;
    assert!(
        !back.body.contains("The computer is playing for you"),
        "{}",
        back.body
    );

    // With both away nobody plays on, and the first one back finds the game waiting.
    press(mover, &path, "do", "away").await;
    let n: i64 = one(&db, "SELECT COUNT(*) FROM game_moves").await;
    press(other, &path, "do", "away").await;
    for c in [&mut *mover, &mut *other] {
        assert_eq!(c.get(&path).await.status, StatusCode::OK);
    }
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, n);
    let back = press(other, &path, "do", "back").await;
    assert!(my_turn(&back.body), "{}", back.body);
}

#[tokio::test]
async fn others_may_move_on_only_after_a_long_wait() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let early = other.get(&path).await;
    assert!(!early.body.contains("standin"), "{}", early.body);
    let refused = press(other, &path, "do", "standin").await;
    assert!(refused.body.contains("isn't yours"), "{}", refused.body);

    let hour = 3600;
    run(
        &db,
        &format!("UPDATE game_tables SET moved_at = unixepoch() - 71 * {hour}"),
    )
    .await;
    assert!(!other.get(&path).await.body.contains("standin"));
    run(
        &db,
        &format!("UPDATE game_tables SET moved_at = unixepoch() - 73 * {hour}"),
    )
    .await;
    assert!(
        !mover.get(&path).await.body.contains("standin"),
        "not on oneself"
    );
    let r = press(other, &path, "do", "standin").await;
    assert!(my_turn(&r.body), "{}", r.body);

    // They come back to their seat, and to a whole new turn's time.
    run(
        &db,
        &format!("UPDATE game_tables SET moved_at = unixepoch() - 73 * {hour}"),
    )
    .await;
    press(mover, &path, "do", "back").await;
    let page = other.get(&path).await;
    let turn: Vec<String> = moves(&page.body);
    assert!(!turn.is_empty());
    assert!(!page.body.contains("standin"), "{}", page.body);
}

#[tokio::test]
async fn an_account_that_goes_leaves_its_seat_to_the_computer() {
    for gone in ["DELETE FROM users", "UPDATE users SET disabled = 1"] {
        let (_, state) = Client::new().await;
        let db = state.db().await;
        // Two accounts with nothing else to their name.
        run(
            &db,
            "INSERT INTO users (handle, pass_hash) VALUES ('ada', 'x'), ('eve', 'x')",
        )
        .await;
        let (mut a, mut b) = (player(&state, "ada").await, player(&state, "eve").await);
        let path = set_up(&mut a, "conquest.ring", "2").await;
        b.post(&path, &[("do", "join")]).await;
        press(&mut a, &path, "do", "start").await;
        let (mover, other) = by_turn(&mut a, &mut b, &path).await;
        let handle = mover.jar["n3xu5_session"].clone();
        run(&db, &format!("{gone} WHERE handle = '{handle}'")).await;
        let page = other.get(&path).await;
        assert!(my_turn(&page.body), "{gone}: {}", page.body);
        assert!(!page.body.contains(&format!("@{handle}")), "{}", page.body);
        assert!(page.body.contains("computer 1"), "{}", page.body);
    }
}

#[tokio::test]
async fn signed_out_the_link_offers_sign_in_and_says_nothing() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let path = set_up(&mut alice, "conquest.isles", "3").await;
    let mut guest = Client::on(&state);
    guest.host = COOP.into();
    let real = guest.get(&path).await;
    let none = guest.get("/games/friends/AAAAAAAAAAAAAAAAAAAAAA").await;
    assert_eq!(real.status, StatusCode::OK);
    assert_eq!(
        real.body.replace(&path, "X"),
        none.body
            .replace("/games/friends/AAAAAAAAAAAAAAAAAAAAAA", "X"),
        "a stranger can't tell a game from none"
    );
    let login = format!("/games/login?return={path}");
    assert!(real.body.contains(&login), "{}", real.body);
    // Sign-in remembers the game's page.
    assert!(guest.get(&login).await.status.is_redirection());
    let back: String = one(&state.db().await, "SELECT return_to FROM rp_logins").await;
    assert_eq!(back, path);
    // Nor can they do anything.
    let r = guest.post(&path, &[("do", "join")]).await;
    assert!(r.body.contains("sign in"), "{}", r.body);
    assert_eq!(
        guest.get(&format!("{path}/rev")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        one::<i64>(&state.db().await, "SELECT COUNT(*) FROM game_seats").await,
        1
    );
}

#[tokio::test]
async fn a_form_from_another_site_does_nothing() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
    let page = mover.get(&path).await;
    let body = format!("n={}&p={}", seen(&page.body), moves(&page.body)[0]);
    for (to, body) in [
        (path.as_str(), body.as_str()),
        (path.as_str(), "do=away"),
        ("/games/friends", "game=conquest.ring&seats=2"),
    ] {
        let req = Request::post(to)
            .header("origin", "https://evil.example")
            .header("content-type", "application/x-www-form-urlencoded");
        let r = mover.send(req, Body::from(body.to_string())).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, 0);
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_tables").await, 1);
    assert_eq!(one::<i64>(&db, "SELECT SUM(away) FROM game_seats").await, 0);
}

#[tokio::test]
async fn the_lobby_fills_empties_and_goes() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let mut all = Vec::new();
    for h in ["alice", "bob", "carol", "dana"] {
        all.push(player(&state, h).await);
    }
    let path = set_up(&mut all[0], "conquest.ring", "3").await;
    for i in [1, 2, 1] {
        let r = all[i].post(&path, &[("do", "join")]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "twice is once: {}", r.body);
    }
    let full = all[3].get(&path).await;
    assert!(full.body.contains("Every seat is taken"), "{}", full.body);
    let r = all[3].post(&path, &[("do", "join")]).await;
    assert!(r.body.contains("Every seat is taken"), "{}", r.body);
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_seats").await, 3);

    // The first leaves: the next to have come starts the game now, and the seat is free again.
    press(&mut all[0], &path, "do", "leave").await;
    assert!(all[1].get(&path).await.body.contains("value=\"start\""));
    all[3].post(&path, &[("do", "join")]).await;
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_seats").await, 3);
    for i in [1, 2, 3] {
        press(&mut all[i], &path, "do", "leave").await;
    }
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_tables").await, 0);
    assert_eq!(all[0].get(&path).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_account_suspended_or_deleted_in_the_lobby_frees_its_seat() {
    for gone in ["UPDATE users SET disabled = 1", "DELETE FROM users"] {
        for who in ["ada", "eve"] {
            let (_, state) = Client::new().await;
            let db = state.db().await;
            run(&db, "INSERT INTO users (handle, pass_hash) VALUES ('ada', 'x'), ('eve', 'x'), ('zed', 'x'), ('ivy', 'x')").await;
            let (mut ada, mut eve) = (player(&state, "ada").await, player(&state, "eve").await);
            let (mut zed, mut ivy) = (player(&state, "zed").await, player(&state, "ivy").await);
            let path = set_up(&mut ada, "conquest.ring", "3").await;
            eve.post(&path, &[("do", "join")]).await;
            zed.post(&path, &[("do", "join")]).await;
            run(&db, &format!("{gone} WHERE handle = '{who}'")).await;
            let door = ivy.get(&path).await;
            assert!(door.body.contains("Take a seat"), "{}", door.body);
            let r = ivy.post(&path, &[("do", "join")]).await;
            assert_eq!(r.status, StatusCode::SEE_OTHER, "{gone} {who}: {}", r.body);
            let page = zed.get(&path).await;
            assert!(
                !page.body.contains(&format!("@{who}")) && page.body.contains("3 of 3"),
                "{}",
                page.body
            );
            // Whoever has now been there longest can leave, and the next can start.
            let (first, next) = if who == "ada" {
                (&mut eve, &mut zed)
            } else {
                (&mut ada, &mut zed)
            };
            let r = press(first, &path, "do", "leave").await;
            assert_eq!(r.status, StatusCode::OK, "{gone} {who}: {}", r.body);
            let r = press(next, &path, "do", "start").await;
            assert!(r.body.contains("Round 1"), "{gone} {who}: {}", r.body);
        }
    }
}

#[tokio::test]
async fn many_looking_at_once_while_a_seat_empties_all_get_the_page() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    run(
        &db,
        "INSERT INTO users (handle, pass_hash) VALUES ('ada', 'x'), ('eve', 'x')",
    )
    .await;
    let (mut a, mut b) = (player(&state, "ada").await, player(&state, "eve").await);
    let path = set_up(&mut a, "conquest.ring", "2").await;
    b.post(&path, &[("do", "join")]).await;
    press(&mut a, &path, "do", "start").await;
    let (mover, other) = by_turn(&mut a, &mut b, &path).await;
    let gone = mover.jar["n3xu5_session"].clone();
    run(
        &db,
        &format!("UPDATE users SET disabled = 1 WHERE handle = '{gone}'"),
    )
    .await;
    let page = other.get(&path).await;
    assert!(my_turn(&page.body));
    run(&db, "DELETE FROM game_moves").await;
    run(&db, "UPDATE game_tables SET to_act = 0").await;
    run(&db, "UPDATE game_seats SET seat = 5 WHERE away = 0 AND seat = 0 AND user_id IN (SELECT id FROM users WHERE disabled = 0)").await;
    let asked = other.get(&format!("{path}/rev")).await.body;
    let looks = (0..12).map(|_| {
        let (mut tab, path) = (member(&state, &other.jar["n3xu5_session"]), path.clone());
        tokio::spawn(async move { tab.get(&path).await.status })
    });
    for look in looks.collect::<Vec<_>>() {
        assert_eq!(look.await.unwrap(), StatusCode::OK);
    }
    // The script is told to look when the turn belongs to nobody.
    assert!(asked.ends_with('+'), "{asked}");
}

#[tokio::test]
async fn only_games_that_exist_can_be_set_up() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    for (game, seats) in [
        ("conquest.mars", "2"),
        ("chess.ring", "2"),
        ("conquest", "2"),
        ("", ""),
        ("conquest.ring", "1"),
        ("conquest.ring", "7"),
        ("conquest.ring", "-2"),
        ("conquest.ring", "x"),
    ] {
        let r = alice
            .post("/games/friends", &[("game", game), ("seats", seats)])
            .await;
        assert!(r.status.is_client_error(), "{game} {seats}: {}", r.status);
    }
    assert_eq!(
        one::<i64>(&state.db().await, "SELECT COUNT(*) FROM game_tables").await,
        0
    );
}

#[tokio::test]
async fn a_member_is_in_only_so_many_games_at_once() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (mut alice, mut bob) = (member(&state, "alice"), member(&state, "bob"));
    let theirs = set_up(&mut bob, "conquest.ring", "2").await;
    let most = GameLimits::default().friend_games;
    for _ in 0..most {
        set_up(&mut alice, "conquest.ring", "2").await;
    }
    let r = alice
        .post(
            "/games/friends",
            &[("game", "conquest.ring"), ("seats", "2")],
        )
        .await;
    assert!(r.body.contains("as many games as"), "{}", r.body);
    let r = alice.post(&theirs, &[("do", "join")]).await;
    assert!(r.body.contains("as many games as"), "{}", r.body);
    // One that's over doesn't count.
    run(&db, "UPDATE game_tables SET ended_at = 1 WHERE id = (SELECT table_id FROM game_seats WHERE user_id = (SELECT id FROM users WHERE handle = 'alice') LIMIT 1)").await;
    let r = alice.post(&theirs, &[("do", "join")]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    // Those over still take up room until they're deleted: ten times as many, and no more.
    for _ in 0..most * 9 - 1 {
        run(
            &db,
            "UPDATE game_tables SET ended_at = 1 WHERE ended_at IS NULL",
        )
        .await;
        set_up(&mut alice, "conquest.ring", "2").await;
    }
    run(&db, "UPDATE game_tables SET ended_at = 1").await;
    let r = alice
        .post(
            "/games/friends",
            &[("game", "conquest.ring"), ("seats", "2")],
        )
        .await;
    assert!(r.body.contains("as many games as"), "{}", r.body);
}

#[tokio::test]
async fn the_lists_say_whose_turn_it_is() {
    let (_, state) = Client::new().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let mine = mover.get("/games/friends").await;
    assert!(mine.body.contains(&path), "{}", mine.body);
    assert!(
        mine.body.contains("<strong>your turn</strong>"),
        "{}",
        mine.body
    );
    let theirs = other.get("/games/friends").await;
    assert!(
        theirs.body.contains("waiting for somebody else"),
        "{}",
        theirs.body
    );
    assert!(
        mover
            .get("/games")
            .await
            .body
            .contains("One game is waiting for you")
    );
    assert!(
        other
            .get("/games")
            .await
            .body
            .contains("No game is waiting")
    );
    let mut carol = player(&state, "carol").await;
    assert!(!carol.get("/games/friends").await.body.contains(&path));
    press(mover, &path, "do", "away").await;
    let mine = mover.get("/games/friends").await;
    assert!(
        mine.body.contains("computer is playing for you"),
        "{}",
        mine.body
    );
}

#[tokio::test]
async fn the_script_learns_that_something_changed() {
    let (_, state) = Client::new().await;
    let (mut alice, mut bob, path) = started(&state, "2").await;
    let (mover, other) = by_turn(&mut alice, &mut bob, &path).await;
    let asked = format!("{path}/rev");
    let before = other.get(&asked).await;
    assert_eq!(before.headers["cache-control"], "no-store");
    let page = other.get(&path).await;
    assert_eq!(before.body, rev(&page.body));
    assert_eq!(
        other.get(&asked).await.body,
        before.body,
        "looking changes nothing"
    );
    let p = moves(&mover.get(&path).await.body)[0].clone();
    press(mover, &path, "p", &p).await;
    assert_ne!(other.get(&asked).await.body, before.body);
    assert!(
        page.body.contains("src=\"/games/friends.mjs\""),
        "{}",
        page.body
    );
    let js = other.get("/games/friends.mjs").await;
    assert_eq!(js.headers["content-type"], "text/javascript; charset=utf-8");
}

#[tokio::test]
async fn games_go_when_their_time_is_up() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let l = GameLimits::default();
    let day = 86_400;
    let sweep = || n3xu5_web::apps::friends::sweep(&db, &l);
    let mut alice = member(&state, "alice");
    for (sets, days) in [
        ("ended_at = unixepoch() - {t}, started_at = 1", l.kept_days),
        ("moved_at = unixepoch() - {t}, started_at = 1", l.idle_days),
        ("moved_at = unixepoch() - {t}", l.open_days),
    ] {
        set_up(&mut alice, "conquest.ring", "2").await;
        let at = |t: i64| {
            format!(
                "UPDATE game_tables SET {}",
                sets.replace("{t}", &t.to_string())
            )
        };
        run(&db, &at(days * day - 60)).await;
        assert_eq!(sweep().await.unwrap(), 0, "{sets}: a minute early");
        run(&db, &at(days * day + 60)).await;
        assert_eq!(sweep().await.unwrap(), 1, "{sets}");
    }
    // One whose players' accounts have all gone, whatever its age; seats and moves go along.
    let (.., path) = started(&state, "2").await;
    run(&db, "DELETE FROM game_seats").await;
    run(
        &db,
        "INSERT INTO game_moves SELECT id, 0, 0, 'e', 0 FROM game_tables",
    )
    .await;
    assert_eq!(sweep().await.unwrap(), 1, "{path}");
    assert_eq!(one::<i64>(&db, "SELECT COUNT(*) FROM game_moves").await, 0);
}

#[tokio::test]
async fn an_unfinished_account_cannot_play() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let path = set_up(&mut alice, "conquest.ring", "2").await;
    run(
        &state.db().await,
        "UPDATE users SET unfinished = 1 WHERE handle = 'bob'",
    )
    .await;
    let mut bob = member(&state, "bob");
    bob.post(&path, &[("do", "join")]).await;
    assert_eq!(
        one::<i64>(&state.db().await, "SELECT COUNT(*) FROM game_seats").await,
        1
    );
}
