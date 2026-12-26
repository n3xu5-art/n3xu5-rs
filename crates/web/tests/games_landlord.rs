//! Late Stage Capitalism at `/games/late-stage-capitalism` and with friends (docs/design/LANDLORDS-GAME.md):
//! whole games through the pages, alone and between people, and what the pages may never say.

mod common;

use std::collections::BTreeMap;

use axum::http::StatusCode;
use common::friends::*;
use common::*;
use n3xu5_board::Rng;
use n3xu5_board::landlord::{
    Landlord, Phase, SPACES, Setup, decode_actions, encode, encode_action, replay, space,
};
use n3xu5_board::play::Play;
use n3xu5_board::seat::Seat;
use n3xu5_web::state::AppState;

const PATH: &str = "/games/late-stage-capitalism";
const SETUPS: [&str; 8] = [
    "tickets5", "tickets3", "tickets2", "tickets1", "open5", "open3", "open2", "open1",
];

fn unescaped(s: &str) -> String {
    let s = s.replace("&#39;", "'").replace("&#x27;", "'");
    s.replace("&quot;", "\"").replace("&amp;", "&")
}

/// What the page says in its main part, without the tags.
fn text(page: &str) -> String {
    let main = page.split_once("<main").expect("a main part").1;
    let main = main.split_once("</main>").expect("its end").0;
    let parts = main.split('<').filter_map(|s| s.split_once('>'));
    let words: Vec<&str> = parts
        .flat_map(|(_, words)| words.split_whitespace())
        .collect();
    unescaped(&words.join(" "))
}

/// The page's moves against the computer, as (link, words).
fn links(page: &str) -> Vec<(String, String)> {
    let moves = page.split("<ul class=\"moves\">").nth(1).unwrap_or("");
    let moves = moves.split("</ul>").next().unwrap();
    let each = moves.split("<a href=\"").skip(1);
    each.map(|a| {
        let (href, rest) = a.split_once("\">").unwrap();
        (unescaped(href), unescaped(rest.split('<').next().unwrap()))
    })
    .collect()
}

/// The name of the patent's game is a trademark today: it stands once, in a sentence of fact, and
/// nothing of the commercial game that followed is on the page.
fn names_are_kept(page: &str) {
    let said = "The rules of US patent 748,626 (1904), The Landlord's Game, by Lizzie J. Magie.";
    let main = text(page);
    assert_eq!(main.matches(said).count(), 1, "{main}");
    assert_eq!(page.to_lowercase().matches("landlord").count(), 1, "{page}");
    assert_eq!(page.matches("Magie").count(), 1);
    none_of_theirs(&main);
}

fn none_of_theirs(main: &str) {
    let main = main.to_lowercase().replace('\'', "");
    let words = main.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let line = format!(" {} ", words.join(" "));
    for theirs in [
        "monopoly",
        "monopolies",
        "boardwalk",
        "park place",
        "mayfair",
        "park lane",
        "avenue",
        "marvin gardens",
        "chance",
        "community chest",
        "free parking",
        "go to jail",
        "pass go",
        "advance to",
        "collect 200",
        "200 dollars",
        "just visiting",
        "get out of jail",
        "hotel",
        "hotels",
        "house",
        "houses",
        "title deed",
        "deed",
        "token",
        "tokens",
        "top hat",
        "electric company",
        "water works",
        "waterworks",
        "luxury tax",
        "income tax",
        "utility",
        "utilities",
        "property",
        "properties",
        "mortgage",
        "mortgaged",
        "bankrupt",
        "banker",
        "reading railroad",
        "short line",
        "hasbro",
        "parker",
    ] {
        assert!(!line.contains(&format!(" {theirs} ")), "{theirs}: {line}");
    }
}

async fn new_game(c: &mut Client, setup: &str, seats: u8) -> String {
    let r = c.get(&format!("{PATH}?setup={setup}&seats={seats}")).await;
    assert!(r.status.is_redirection(), "{setup} {seats}: {}", r.status);
    r.location.expect("a redirect")
}

fn game_of(link: &str) -> Landlord {
    let g = link.strip_prefix(&format!("{PATH}?g=")).expect(link);
    replay(g).expect("a game")
}

/// Everything a player needs is on the page, in words, whatever the moment.
fn shows(page: &str, game: &Landlord, names: &[String]) {
    let main = text(page);
    let board = page.split("<ol start=\"0\"").nth(1).expect("the board");
    let board = board.split("</ol>").next().unwrap();
    let cells: Vec<&str> = board.split("<li").skip(1).collect();
    assert_eq!(cells.len(), usize::from(SPACES));
    for (at, cell) in (0..SPACES).zip(cells) {
        let cell = unescaped(cell);
        assert!(
            cell.contains(&format!("<b>{}</b>", space(at).name())),
            "{at}: {cell}"
        );
        let owner = game
            .owner(at)
            .map(|s| format!("aria-label=\"owned by {}\"", names[usize::from(s.0)]));
        assert_eq!(cell.contains("owned by"), owner.is_some(), "{at}: {cell}");
        assert!(owner.is_none_or(|o| cell.contains(&o)), "{at}: {cell}");
        for (p, name) in game.players().iter().zip(names) {
            let here = if name == "you" {
                "you are here".into()
            } else {
                format!("{name} is here")
            };
            assert_eq!(
                cell.contains(&format!("aria-label=\"{here}\"")),
                p.at == at,
                "{at}: {cell}"
            );
        }
        let s = space(at);
        if s.rent() > 0 {
            let owner = game
                .owner(at)
                .map_or("nobody", |s| &names[usize::from(s.0)]);
            let row = format!("{} ${} ${} {owner}", s.name(), s.price(), s.rent());
            assert!(main.contains(&row), "{row}: {main}");
        }
    }
    for ((seat, p), name) in (0..).map(Seat).zip(game.players()).zip(names) {
        let name = capital(name);
        let at = main.find(&format!(" {name}")).expect("their row");
        let row = &main[at..];
        let money = format!(
            "${} {} of {} ${} ${}",
            p.cash,
            p.laps,
            game.setup().laps,
            p.notes * 100,
            game.worth(seat)
        );
        assert!(row.contains(&money), "{name} {money}: {row}");
    }
}

fn computers(seats: u8) -> Vec<String> {
    let rest = (1..seats).map(|n| format!("computer {n}"));
    std::iter::once("you".to_string()).chain(rest).collect()
}

/// A short name for the moment a player is in.
fn moment(game: &Landlord) -> &'static str {
    let me = &game.players()[0];
    match game.phase() {
        Phase::Ticket(_) => "ticket",
        Phase::Throw if me.jailed => "jail",
        Phase::Throw if me.poor => "poorhouse",
        Phase::Throw if me.notes > 0 => "owing",
        Phase::Throw => "throw",
        Phase::Move(..) => "move",
        Phase::Lot => "lot",
        Phase::Luxury(_) => "luxury",
        Phase::Over => "over",
    }
}

#[tokio::test]
async fn whole_games_alone_are_played_by_their_links_and_every_button_works() {
    let mut c = coop_guest().await;
    let mut rng = Rng::new(9);
    let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
    for (setup, seats) in [
        ("tickets1", 4),
        ("tickets2", 2),
        ("tickets3", 3),
        ("open1", 2),
        ("open2", 3),
        ("open1", 4),
        ("open3", 2),
    ] {
        // The same dice every time, so a failure here can be looked at again.
        let made = new_game(&mut c, setup, seats).await;
        let mut at = format!(
            "{PATH}?g={}",
            encode(rng.next_u64(), game_of(&made).setup(), seats, &[])
        );
        loop {
            let page = c.get(&at).await;
            assert_eq!(page.status, StatusCode::OK, "{at}: {}", page.body);
            names_are_kept(&page.body);
            let game = game_of(&at);
            shows(&page.body, &game, &computers(seats));
            let moves = links(&page.body);
            assert_eq!(
                moves.len(),
                game.legal().len(),
                "one button for each choice: {moves:?}"
            );
            let mut words: Vec<&str> = moves.iter().map(|(_, w)| w.as_str()).collect();
            words.dedup();
            assert_eq!(
                words.len(),
                moves.len(),
                "each says something else: {moves:?}"
            );
            let times = seen.entry(moment(&game)).or_default();
            *times += 1;
            if game.phase() == Phase::Over {
                assert!(
                    moves.is_empty() && page.body.contains("The game is over: "),
                    "{}",
                    page.body
                );
                assert!(page.body.contains("<h2>Result</h2>"));
                break;
            }
            assert!(my_turn(&page.body), "{}", text(&page.body));
            // Every button, the first few times a moment comes up; then one of them.
            if *times <= 4 {
                for (href, words) in &moves {
                    let to = c.get(href).await;
                    assert!(to.status.is_redirection(), "{words}: {}", to.body);
                    let next = c.get(&to.location.unwrap()).await;
                    assert_eq!(next.status, StatusCode::OK, "{words}");
                }
            }
            // Mostly the first, which gets on with it.
            let pick = if rng.below(3) == 0 {
                rng.below(moves.len() as u64)
            } else {
                0
            };
            at = c
                .get(&moves[pick as usize].0)
                .await
                .location
                .expect("a redirect");
        }
    }
    let all = [
        "jail",
        "lot",
        "luxury",
        "move",
        "over",
        "owing",
        "poorhouse",
        "throw",
        "ticket",
    ];
    let moments: Vec<&str> = seen.keys().copied().collect();
    assert_eq!(moments, all, "{seen:?}");
}

#[tokio::test]
async fn a_new_game_is_any_of_the_choices_and_nothing_else() {
    let mut c = coop_guest().await;
    let to = c.get(PATH).await.location.expect("a redirect");
    let game = game_of(&to);
    assert_eq!(
        (game.setup().name().as_str(), game.seats()),
        ("tickets5", 3)
    );
    for setup in SETUPS {
        for seats in 2..=4 {
            let to = new_game(&mut c, setup, seats).await;
            let game = game_of(&to);
            assert_eq!((game.setup().name().as_str(), game.seats()), (setup, seats));
            let page = c.get(&to).await.body;
            for (value, times) in [(setup.to_string(), 1), (seats.to_string(), 1)] {
                let on = format!("<option value=\"{value}\" selected>");
                assert_eq!(page.matches(&on).count(), times, "{on}: {page}");
            }
            assert_eq!(page.matches(" selected>").count(), 2);
        }
    }
    for (bad, why) in [
        ("setup=tickets4", "there is no such game"),
        ("setup=tickets9", "there is no such game"),
        ("setup=single-tax", "there is no such game"),
        ("setup=", "there is no such game"),
        ("seats=1", "two to four seats"),
        ("seats=5", "two to four seats"),
        ("seats=300", "two to four seats"),
        ("seats=-2", "two to four seats"),
        ("seats=", "two to four seats"),
    ] {
        let r = c.get(&format!("{PATH}?{bad}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
        assert!(r.body.contains(why), "{bad}: {}", r.body);
        assert_eq!(r.body.to_lowercase().matches("landlord").count(), 0);
    }
}

#[tokio::test]
async fn hostile_links_are_refused_not_panicked_on() {
    let mut c = coop_guest().await;
    let g = "0000000000000001.open1.2.";
    let long = "t".repeat(30_000);
    for bad in [
        "g=".to_string(),
        "g=!!".into(),
        "g=...".into(),
        "g=1.open1.2.".into(),
        "g=000000000000000G.open1.2.".into(),
        "g=0000000000000001.open0.2.".into(),
        "g=0000000000000001.open10.2.".into(),
        "g=0000000000000001.rent5.2.".into(),
        "g=0000000000000001.open1.1.".into(),
        "g=0000000000000001.open1.9.".into(),
        "g=0000000000000001.open1.22.".into(),
        "g=0000000000000001.open1.2.t.t".into(),
        format!("g={g}x"),
        format!("g={g}-"),
        format!("g={g}%F0%9F%8E%B2"),
        format!("g={g}%00"),
        format!("g={g}b"),
        format!("g={g}f"),
        format!("g={g}r"),
        format!("g={g}V"),
        format!("g={g}{long}"),
        format!("g={g}{}", "t".repeat(15_000)),
        format!("g={g}&p="),
        format!("g={g}&p=tt"),
        format!("g={g}&p=b"),
        format!("g={g}&p=%3Cb%3E"),
    ] {
        let page = c.get(&format!("{PATH}?{bad}")).await;
        assert_eq!(
            page.status,
            StatusCode::BAD_REQUEST,
            "{bad:.80}: {}",
            page.status
        );
        assert!(page.body.contains("That game can't be played on"));
        assert!(page.body.contains(&format!("href=\"{PATH}\"")), "a way on");
        assert_eq!(page.body.to_lowercase().matches("landlord").count(), 0);
        assert!(!page.body.contains("<b>"), "{}", page.body);
    }
}

#[tokio::test]
async fn the_lists_offer_it_by_its_own_name() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let games = alice.get("/games").await.body;
    assert!(
        games.contains(&format!(
            "<a href=\"{PATH}\"><strong>Late Stage Capitalism</strong>"
        )),
        "{games}"
    );
    let friends = alice.get("/games/friends").await.body;
    for setup in SETUPS {
        let option =
            format!("<option value=\"late-stage-capitalism.{setup}\">Late Stage Capitalism: ");
        assert!(friends.contains(&option), "{option}: {friends}");
    }
    let path = set_up(&mut alice, "late-stage-capitalism.tickets2", "3").await;
    let lobby = alice.get(&path).await.body;
    assert!(
        lobby.contains("Late Stage Capitalism: twice around"),
        "{lobby}"
    );
    for page in [games, friends, lobby] {
        assert_eq!(page.to_lowercase().matches("landlord").count(), 0, "{page}");
    }
}

/// The game as its rows replay it.
async fn stored(state: &AppState) -> Landlord {
    let db = state.db().await;
    let (seed, setup, seats): (i64, String, u8) =
        sqlx::query_as("SELECT seed, setup, seats FROM game_tables")
            .fetch_one(&db)
            .await
            .unwrap();
    let setup = Setup::from_name(&setup).unwrap();
    let mut game = Landlord::new(seed.cast_unsigned(), setup, seats).unwrap();
    let moves: Vec<(u8, String, i64)> =
        sqlx::query_as("SELECT seat, action, roll FROM game_moves ORDER BY n")
            .fetch_all(&db)
            .await
            .unwrap();
    for (seat, action, roll) in moves {
        assert_eq!(game.to_act(), Some(Seat(seat)));
        game.reseed(roll.cast_unsigned());
        let [a] = decode_actions(&action).unwrap()[..] else {
            panic!("{action}")
        };
        game.apply(&a).unwrap();
    }
    game
}

/// The newest line of what happened, as a page has it.
fn newest(page: &str) -> String {
    let news = page
        .split("<h2>What happened, newest first</h2>")
        .nth(1)
        .expect("news");
    unescaped(
        news.split("<li>")
            .nth(1)
            .unwrap()
            .split("</li>")
            .next()
            .unwrap(),
    )
}

/// A line of news with every name as its seat.
fn by_seats(line: &str, names: &[String]) -> String {
    let mut line = format!(" {line}");
    for (s, name) in names.iter().enumerate() {
        for name in [name.clone(), capital(name)] {
            line = line.replace(&format!(" {name} "), &format!(" seat {s} "));
        }
    }
    line
}

fn capital(name: &str) -> String {
    let mut name = name.to_string();
    name[..1].make_ascii_uppercase();
    name
}

/// Play a game between `people` to its end at random, and look at every page on the way.
async fn between(handles: &[&str], setup: &str, seats: u8) {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let mut all: Vec<Client> = Vec::new();
    for h in handles {
        all.push(player(&state, h).await);
    }
    let path = set_up(
        &mut all[0],
        &format!("late-stage-capitalism.{setup}"),
        &seats.to_string(),
    )
    .await;
    for c in &mut all[1..] {
        assert_eq!(
            c.post(&path, &[("do", "join")]).await.status,
            StatusCode::SEE_OTHER
        );
    }
    press(&mut all[0], &path, "do", "start").await;
    let sat: Vec<(u8, String)> = sqlx::query_as(
        "SELECT s.seat, u.handle FROM game_seats s JOIN users u ON u.id = s.user_id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let seat_of = |h: &str| sat.iter().find(|(_, who)| who == h).unwrap().0;
    let names_for = |h: &str| -> Vec<String> {
        let mut computers = 0;
        (0..seats)
            .map(|s| match sat.iter().find(|(seat, _)| *seat == s) {
                Some((_, who)) if who == h => "you".to_string(),
                Some((_, who)) => format!("@{who}"),
                None => {
                    computers += 1;
                    format!("computer {computers}")
                }
            })
            .collect()
    };
    let mut rng = Rng::new(4);
    for step in 0..5_000 {
        let game = stored(&state).await;
        let mut lines = Vec::new();
        let mut mover = None;
        for (i, h) in handles.iter().enumerate() {
            let page = all[i].get(&path).await;
            assert_eq!(page.status, StatusCode::OK, "{}", page.body);
            names_are_kept(&page.body);
            shows(&page.body, &game, &names_for(h));
            let turn = game.to_act() == Some(Seat(seat_of(h)));
            assert_eq!(my_turn(&page.body), turn, "{h}: {}", page.body);
            let buttons = moves(&page.body);
            if turn {
                let legal = game.legal().iter().map(encode_action).collect::<Vec<_>>();
                assert_eq!(buttons, legal, "{h}");
                mover = Some(i);
            } else {
                assert_eq!(buttons, [""; 0], "no move is offered out of turn");
            }
            if step > 0 {
                lines.push((names_for(h), newest(&page.body)));
            }
        }
        // Everyone reads the same news, with themselves as "you".
        for (names, line) in &lines {
            assert_eq!(by_seats(line, names), by_seats(&lines[0].1, &lines[0].0));
        }
        let Some(mover) = mover else {
            assert!(game.placing().is_some());
            for c in &mut all {
                assert!(c.get(&path).await.body.contains("The game is over: "));
            }
            assert!(step > 5, "{step}");
            return;
        };
        // Somebody whose turn it isn't gets nowhere with the mover's own button.
        let buttons = moves(&all[mover].get(&path).await.body);
        if step % 5 == 0 {
            let other = (mover + 1) % all.len();
            let r = press(&mut all[other], &path, "p", &buttons[0]).await;
            assert!(
                r.body.contains("it isn&#39;t your turn") || r.body.contains("it isn't your turn"),
                "{}",
                r.body
            );
            assert_eq!(stored(&state).await, game);
        }
        let pick = if rng.below(3) == 0 {
            rng.below(buttons.len() as u64)
        } else {
            0
        };
        let r = press(&mut all[mover], &path, "p", &buttons[pick as usize]).await;
        assert!(!r.body.contains("class=\"err\""), "{}", r.body);
    }
    panic!("the game never ended");
}

#[tokio::test]
async fn two_people_play_to_the_end() {
    between(&["alice", "bob"], "tickets2", 2).await;
}

#[tokio::test]
async fn two_people_and_a_computer_play_to_the_end() {
    between(&["alice", "bob"], "open1", 3).await;
}

#[tokio::test]
async fn three_people_and_a_computer_play_to_the_end() {
    between(&["alice", "bob", "carol"], "tickets1", 4).await;
}

#[tokio::test]
async fn hostile_forms_play_nothing() {
    let (_, state) = Client::new().await;
    let (mut alice, mut bob, path) = started_at(&state, "late-stage-capitalism.open1", "2").await;
    let before = stored(&state).await;
    let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
    for p in [
        "",
        "tt",
        "tb",
        "b",
        "n",
        "f",
        "l",
        "r",
        "w",
        "W",
        "v",
        "V",
        "x",
        "-",
        "t ",
        "<b>",
        "\0",
        &"t".repeat(5_000),
    ] {
        let r = press(mover, &path, "p", p).await;
        assert!(r.body.contains("class=\"err\""), "{p:.20}: {}", r.body);
        assert_eq!(stored(&state).await, before, "{p:.20}");
    }
    // Asked for by a link, a move is a question first, and nothing happens until it's answered.
    let asked = mover.get(&format!("{path}?p=t")).await.body;
    assert!(
        asked.contains("Throw the dice? ") && asked.contains(">Do it</button>"),
        "{asked}"
    );
    assert_eq!(stored(&state).await, before);
    for (game, seats, why) in [
        (
            "late-stage-capitalism.tickets9",
            "2",
            "there is no such game",
        ),
        ("late-stage-capitalism.", "2", "there is no such game"),
        ("late-stage-capitalism.isles", "2", "there is no such game"),
        ("late-stage-capitalism.tickets5", "1", "two to four seats"),
        ("late-stage-capitalism.tickets5", "5", "two to four seats"),
        ("late-stage-capitalism.tickets5", "", "two to four seats"),
    ] {
        let r = mover
            .post("/games/friends", &[("game", game), ("seats", seats)])
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{game} {seats}");
        assert!(r.body.contains(why), "{game} {seats}: {}", r.body);
    }
    let r = mover
        .post(
            "/games/friends",
            &[("game", "landlord.tickets5"), ("seats", "2")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

/// A throw is only made when it's played: nothing kept beforehand says what it will be, and a bad one
/// can't be tried again together with what follows it.
#[tokio::test]
async fn a_throw_cannot_be_looked_at_and_taken_back() {
    let (_, state) = Client::new().await;
    let (mut alice, mut bob, path) = started_at(&state, "late-stage-capitalism.open5", "2").await;
    let mut played = 0;
    while played < 12 {
        let before = stored(&state).await;
        let (mover, _) = by_turn(&mut alice, &mut bob, &path).await;
        // A throw and something after it in one form is refused whole, whether or not it fits.
        for after in ["tt", "tb", "tn", "tw"] {
            let r = press(mover, &path, "p", after).await;
            assert!(r.body.contains("class=\"err\""), "{after}: {}", r.body);
            assert_eq!(stored(&state).await, before, "{after}");
        }
        let first = moves(&mover.get(&path).await.body)[0].clone();
        press(mover, &path, "p", &first).await;
        played += 1;
    }
}
