//! `/games/friends`: people against people (`docs/design/GAMES-WITH-FRIENDS.md`). The game is kept here
//! as its opening seed and every action since, each with randomness drawn as it was played, and is
//! rebuilt from those for every page. A player's page is made from their own seat, and what they
//! may do is decided by their session: a form never says who is moving.
//!
//! Nothing here is logged or shown to an admin. Every page works without JavaScript; `friends.mjs` only
//! puts the server's next page in place of this one.

use axum::body::Bytes;
use axum::extract::{OriginalUri, Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use n3xu5_board::Rng;
use n3xu5_board::commons::Commons;
use n3xu5_board::conquest::Conquest;
use n3xu5_board::deck::{self, Illegal};
use n3xu5_board::landlord::Landlord;
use n3xu5_board::play::Play;
use n3xu5_board::seat::{MAX_SEATS, Seat};
use sqlx::SqlitePool;

use super::games::{Computed, Eyes, query};
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::limits::GameLimits;
use crate::session::Session;
use crate::state::AppState;
use crate::util::{b64u, form_pairs, is_form, now_secs};

const PATH: &str = "/games/friends";

/// A game that can be played between people.
pub(super) trait Hosted: Play<Action: PartialEq> + 'static {
    /// Its name in the database. Never change one: stored games are found by it.
    const KIND: &'static str;
    const TITLE: &'static str;
    /// The same game against the computer.
    const PATH: &'static str;
    /// What it can be set up as (a map, say), and each in words.
    const SETUPS: &'static [(&'static str, &'static str)];

    fn deal(seed: u64, setup: &str, seats: u8) -> Result<Self, Illegal>;
    /// Every die and shuffle from here on comes from `seed`.
    fn reseed(&mut self, seed: u64);
    fn write(a: &Self::Action) -> String;
    fn read(s: &str) -> Result<Vec<Self::Action>, Illegal>;
    /// Whether taking it rolls a die, draws a card, or shows anything else the player couldn't
    /// know before.
    fn reveals(&self, a: &Self::Action) -> bool;
    /// Whether the seat can still play.
    fn alive(&self, seat: Seat) -> bool;
    /// Whose turn it is and what they do now, or who won.
    fn status(&self, eyes: &Eyes) -> String;
    /// The game as `eyes.me` may see it, with their actions if it's their turn.
    fn board(&self, eyes: &Eyes, uri: &Uri) -> String;
    fn rules() -> String;
    /// An action in words, before it's taken.
    fn words(&self, eyes: &Eyes, a: &Self::Action) -> String;
    /// What `a` did, as `eyes.me` may know it: `self` is the game before it. `None` says nothing.
    fn happened(&self, eyes: &Eyes, a: &Self::Action, after: &Self) -> Option<String>;
}

/// Run `$f::<G>($args)` for the game of this kind.
macro_rules! of_kind {
    ($kind:expr, $f:ident ( $($arg:expr),* )) => {
        match $kind {
            Conquest::KIND => $f::<Conquest>($($arg),*),
            Commons::KIND => $f::<Commons>($($arg),*),
            deck::Game::KIND => $f::<deck::Game>($($arg),*),
            Landlord::KIND => $f::<Landlord>($($arg),*),
            _ => Err(AppError::not_found()),
        }
    };
}

// ── what's stored ────────────────────────────────────────────────────────────────────────

#[derive(Clone, sqlx::FromRow)]
struct Table {
    id: String,
    kind: String,
    setup: String,
    seats: u8,
    seed: i64,
    rev: i64,
    to_act: Option<u8>,
    started_at: Option<i64>,
    moved_at: i64,
    ended_at: Option<i64>,
}

/// Somebody at a table, in the order they came until it starts. A seat nobody has, or whose account is suspended, is the computer's.
#[derive(Clone, sqlx::FromRow)]
struct Player {
    seat: u8,
    user_id: i64,
    handle: String,
    away: bool,
}

#[derive(Clone, sqlx::FromRow)]
struct Move {
    seat: u8,
    action: String,
    roll: i64,
}

/// Seats people have, each with whether they're here to play it. The rest are computers.
type People = Vec<(u8, bool)>;

struct Room {
    table: Table,
    players: Vec<Player>,
    moves: Vec<Move>,
    /// How many moves the operator lets a game hold.
    most: usize,
}

impl Room {
    async fn load(db: &SqlitePool, id: &str, l: &GameLimits) -> Result<Option<Room>, AppError> {
        // One transaction, so a move landing halfway can't be seen in one part and not another.
        let mut tx = db.begin().await?;
        let table: Option<Table> = sqlx::query_as("SELECT * FROM game_tables WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        let Some(table) = table else {
            return Ok(None);
        };
        let players = sqlx::query_as(
            "SELECT s.seat, s.user_id, u.handle, s.away FROM game_seats s
               JOIN users u ON u.id = s.user_id AND u.disabled = 0
              WHERE s.table_id = ? ORDER BY s.rowid",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let moves = sqlx::query_as(
            "SELECT seat, action, roll FROM game_moves WHERE table_id = ? ORDER BY n",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        Ok(Some(Room {
            table,
            players,
            moves,
            most: l.friend_moves,
        }))
    }

    /// Whether it holds as many moves as it may, so nobody can play on.
    fn full(&self) -> bool {
        self.moves.len() >= self.most
    }

    fn of(&self, user: i64) -> Option<&Player> {
        self.players.iter().find(|p| p.user_id == user)
    }

    fn running(&self) -> bool {
        self.table.started_at.is_some() && self.table.ended_at.is_none()
    }

    /// The seats people have, and whether each is here to play it.
    fn people(&self) -> People {
        self.players.iter().map(|p| (p.seat, !p.away)).collect()
    }

    /// The player the game waits for.
    fn waits_for(&self) -> Option<&Player> {
        let seat = self.table.to_act.filter(|_| self.running())?;
        self.players.iter().find(|p| p.seat == seat && !p.away)
    }

    /// Whether the player it waits for has had long enough that the others may move on.
    fn overdue(&self, l: &GameLimits) -> bool {
        self.waits_for().is_some() && now() - self.table.moved_at >= l.turn_hours * 3600
    }

    fn eyes(&self, me: &Player) -> Eyes {
        let mut computers = 0;
        let names = (0..self.table.seats).map(|seat| {
            if seat == me.seat {
                return "you".to_string();
            }
            match self.players.iter().find(|p| p.seat == seat) {
                Some(p) => format!("@{}", p.handle),
                None => {
                    computers += 1;
                    format!("computer {computers}")
                }
            }
        });
        Eyes {
            me: Seat(me.seat),
            names: names.collect(),
            base: format!("{PATH}/{}?", self.table.id),
            form: true,
            away: me.away,
        }
    }

    fn path(&self) -> String {
        format!("{PATH}/{}", self.table.id)
    }
}

fn now() -> i64 {
    i64::try_from(now_secs()).unwrap_or(i64::MAX)
}

/// Randomness for one deal or one action. The clock is no stand-in here: a guess at it would
/// show the dice.
fn roll() -> Result<u64, AppError> {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).map_err(|e| AppError::Internal(format!("OS RNG: {e}")))?;
    Ok(u64::from_le_bytes(b))
}

// ── the game itself ──────────────────────────────────────────────────────────────────────

/// Play the stored moves from the start, showing each to `each` as (before, action, after).
fn rebuild<G: Hosted>(
    table: &Table,
    moves: &[Move],
    mut each: impl FnMut(&G, &G::Action, &G),
) -> Result<G, AppError> {
    let broken = |why: &str| AppError::Internal(format!("a stored game can't be replayed: {why}"));
    let mut game =
        G::deal(table.seed.cast_unsigned(), &table.setup, table.seats).map_err(|e| broken(e.0))?;
    for m in moves {
        let [a] = &G::read(&m.action).map_err(|e| broken(e.0))?[..] else {
            return Err(broken("not one action"));
        };
        if game.to_act() != Some(Seat(m.seat)) {
            return Err(broken("out of turn"));
        }
        let before = game.clone();
        game.reseed(m.roll.cast_unsigned());
        game.apply(a).map_err(|e| broken(e.0))?;
        each(&before, a, &game);
    }
    Ok(game)
}

/// What a change adds to a stored game.
struct Step {
    new: Vec<Move>,
    to_act: Option<u8>,
}

/// Why a change wasn't made.
enum No {
    /// Somebody else's change got in first. Look again and try again.
    Raced,
    /// What to tell them.
    Because(&'static str),
}

/// A change made, or why not; the outer error is the server's own.
type Done<T = ()> = Result<Result<T, No>, AppError>;

/// Play `mine` (a seat and its actions as text), then every computer's turn until somebody who is
/// here is to act, or the game holds `most` moves.
fn step<G: Hosted>(
    table: &Table,
    moves: &[Move],
    most: usize,
    people: &People,
    mine: Option<(u8, &str)>,
) -> Done<Step> {
    let no = |why| Ok(Err(No::Because(why)));
    let mut game: G = rebuild(table, moves, |_, _, _| {})?;
    let mut new = Vec::new();
    let mut left = most.saturating_sub(moves.len());
    let mut play = |game: &mut G, seat: Seat, a: &G::Action| {
        let roll = roll()?;
        game.reseed(roll);
        Ok::<_, AppError>(game.apply(a).map_err(|e| e.0).map(|()| {
            new.push(Move {
                seat: seat.0,
                action: G::write(a),
                roll: roll.cast_signed(),
            });
        }))
    };
    if let Some((seat, text)) = mine {
        let actions = match G::read(text) {
            Ok(a) if !a.is_empty() => a,
            _ => return no("that isn't a move"),
        };
        if actions.len() > left {
            return no(FULL);
        }
        left -= actions.len();
        for a in &actions {
            if game.to_act() != Some(Seat(seat)) {
                return no("it isn't your turn");
            }
            // A form is stored whole or not at all. One that rolled dice and then asked for what only
            // a good roll allows could be sent again until it was: a roll must stand alone. So must
            // a draw: a refusal would say what was drawn.
            if actions.len() > 1 && game.reveals(a) {
                return no("rolls and draws go one at a time");
            }
            if let Err(why) = play(&mut game, Seat(seat), a)? {
                return no(why);
            }
        }
    }
    while let Some(seat) = game.to_act() {
        let mut living = people
            .iter()
            .filter(|(s, _)| game.alive(Seat(*s)))
            .peekable();
        // With everybody who's still in the game away, it waits for them.
        if left == 0
            || people.contains(&(seat.0, true))
            || (living.peek().is_some() && living.all(|(_, here)| !here))
        {
            break;
        }
        let stuck = || AppError::Internal("the computer has no move".into());
        let a = game.engine_action(1, 1).ok_or_else(stuck)?;
        play(&mut game, seat, &a)?.map_err(|_| stuck())?;
        left -= 1;
    }
    Ok(Ok(Step {
        new,
        to_act: game.to_act().map(|s| s.0),
    }))
}

/// [`step`] for the stored game, off the async workers.
async fn stepped(room: &Room, people: People, mine: Option<(u8, String)>) -> Done<Step> {
    let (table, moves, most) = (room.table.clone(), room.moves.clone(), room.most);
    blocking(move || {
        let mine = mine.as_ref().map(|(s, t)| (*s, t.as_str()));
        of_kind!(
            table.kind.as_str(),
            step(&table, &moves, most, &people, mine)
        )
    })
    .await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| AppError::Internal(format!("a game: {e}")))?
}

// ── changing it ──────────────────────────────────────────────────────────────────────────

/// Take the table from the `rev` it was read at to the next. `false`: somebody changed it first, and
/// the transaction must be dropped.
async fn bump(tx: &mut sqlx::SqliteConnection, table: &Table) -> Result<bool, AppError> {
    let done = sqlx::query("UPDATE game_tables SET rev = rev + 1 WHERE id = ? AND rev = ?")
        .bind(&table.id)
        .bind(table.rev)
        .execute(tx)
        .await?;
    Ok(done.rows_affected() == 1)
}

async fn save(tx: &mut sqlx::SqliteConnection, room: &Room, step: &Step) -> Result<(), AppError> {
    let first = room.moves.len();
    for (i, m) in step.new.iter().enumerate() {
        sqlx::query(
            "INSERT INTO game_moves (table_id, n, seat, action, roll) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&room.table.id)
        .bind(i64::try_from(first + i).unwrap_or(i64::MAX))
        .bind(m.seat)
        .bind(&m.action)
        .bind(m.roll)
        .execute(&mut *tx)
        .await?;
    }
    // The turn passed: to somebody else, or round the computers and back.
    let passed = step.to_act != room.table.to_act
        || step.new.windows(2).any(|pair| pair[0].seat != pair[1].seat);
    sqlx::query(
        "UPDATE game_tables SET to_act = ?1, ended_at = CASE WHEN ?1 IS NULL THEN ?2 END,
                moved_at = CASE WHEN ?3 THEN ?2 ELSE moved_at END WHERE id = ?4",
    )
    .bind(step.to_act)
    .bind(now())
    .bind(passed)
    .bind(&room.table.id)
    .execute(tx)
    .await?;
    Ok(())
}

/// Give a player's seat to the computer (`away`) or back to them, and play on.
async fn switch(db: &SqlitePool, room: &Room, player: &Player, away: bool) -> Done {
    if player.away == away {
        return Ok(Ok(()));
    }
    let mut people = room.people();
    for p in people.iter_mut().filter(|p| p.0 == player.seat) {
        p.1 = !away;
    }
    let step = match stepped(room, people, None).await? {
        Ok(s) => s,
        Err(no) => return Ok(Err(no)),
    };
    let mut tx = db.begin().await?;
    if !bump(&mut tx, &room.table).await? {
        return Ok(Err(No::Raced));
    }
    sqlx::query("UPDATE game_seats SET away = ? WHERE table_id = ? AND seat = ?")
        .bind(away)
        .bind(&room.table.id)
        .bind(player.seat)
        .execute(&mut *tx)
        .await?;
    save(&mut tx, room, &step).await?;
    if !away && step.to_act == Some(player.seat) {
        // Their turn starts when they're back, not when they left.
        sqlx::query("UPDATE game_tables SET moved_at = ? WHERE id = ?")
            .bind(now())
            .bind(&room.table.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Ok(()))
}

const FULL: &str =
    "This game holds as many moves as this site keeps for one, so nobody can play on.";
const LATE: &str = "The game had already moved on. Here it is as it stands now.";
const NOT_YOURS: &str = "That isn't yours to do here.";

/// Start the game: shuffle who sits where, deal, and let any computers ahead of the first person
/// play.
async fn start(db: &SqlitePool, room: &Room) -> Done {
    let mut seats: Vec<u8> = (0..room.table.seats).collect();
    Rng::new(roll()?).shuffle(&mut seats);
    let mut players = room.players.clone();
    for (p, seat) in players.iter_mut().zip(seats) {
        p.seat = seat;
    }
    let mut table = room.table.clone();
    table.seed = roll()?.cast_signed();
    let dealt = Room {
        table,
        players,
        moves: Vec::new(),
        most: room.most,
    };
    let step = match stepped(&dealt, dealt.people(), None).await? {
        Ok(s) => s,
        Err(no) => return Ok(Err(no)),
    };
    let mut tx = db.begin().await?;
    if !bump(&mut tx, &room.table).await? {
        return Ok(Err(No::Raced));
    }
    sqlx::query("DELETE FROM game_seats WHERE table_id = ?")
        .bind(&dealt.table.id)
        .execute(&mut *tx)
        .await?;
    for p in &dealt.players {
        sqlx::query("INSERT INTO game_seats (table_id, seat, user_id) VALUES (?, ?, ?)")
            .bind(&dealt.table.id)
            .bind(p.seat)
            .bind(p.user_id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE game_tables SET seed = ?1, started_at = ?2, moved_at = ?2 WHERE id = ?3")
        .bind(dealt.table.seed)
        .bind(now())
        .bind(&dealt.table.id)
        .execute(&mut *tx)
        .await?;
    save(&mut tx, &dealt, &step).await?;
    tx.commit().await?;
    Ok(Ok(()))
}

async fn play(db: &SqlitePool, room: &Room, me: &Player, actions: &str) -> Done {
    let mine = Some((me.seat, actions.to_string()));
    let step = match stepped(room, room.people(), mine).await? {
        Ok(s) => s,
        Err(no) => return Ok(Err(no)),
    };
    let mut tx = db.begin().await?;
    if !bump(&mut tx, &room.table).await? {
        return Ok(Err(No::Raced));
    }
    save(&mut tx, room, &step).await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// Whether this member is within the operator's limit: on games going on, and ten times that on
/// games still kept. Asked inside the transaction that adds one, so two at once can't both pass.
async fn within(
    tx: &mut sqlx::SqliteConnection,
    user: i64,
    l: &GameLimits,
) -> Result<bool, AppError> {
    let (going, kept): (i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(t.ended_at IS NULL), 0), COUNT(*)
           FROM game_seats s JOIN game_tables t ON t.id = s.table_id WHERE s.user_id = ?",
    )
    .bind(user)
    .fetch_one(tx)
    .await?;
    Ok(going <= l.friend_games && kept <= l.friend_games.saturating_mul(10))
}

const ENOUGH: &str = "You're in as many games as this site allows at once. Wait for one to end.";

async fn join(db: &SqlitePool, room: &Room, user: i64, l: &GameLimits) -> Done {
    let mut tx = db.begin().await?;
    if !bump(&mut tx, &room.table).await? {
        return Ok(Err(No::Raced));
    }
    // An account suspended while it waited here has no use for its seat.
    sqlx::query(
        "DELETE FROM game_seats WHERE table_id = ?
            AND user_id IN (SELECT id FROM users WHERE disabled = 1)",
    )
    .bind(&room.table.id)
    .execute(&mut *tx)
    .await?;
    let seated = sqlx::query(
        "INSERT INTO game_seats (table_id, seat, user_id)
         SELECT ?1, MIN(n), ?2 FROM (SELECT 0 AS n UNION SELECT seat + 1 FROM game_seats WHERE table_id = ?1)
          WHERE n < ?3 AND n NOT IN (SELECT seat FROM game_seats WHERE table_id = ?1)
         HAVING MIN(n) IS NOT NULL",
    )
    .bind(&room.table.id)
    .bind(user)
    .bind(room.table.seats)
    .execute(&mut *tx)
    .await?;
    if seated.rows_affected() == 0 {
        return Ok(Err(No::Because("Every seat is taken.")));
    }
    if !within(&mut tx, user, l).await? {
        return Ok(Err(No::Because(ENOUGH)));
    }
    tx.commit().await?;
    Ok(Ok(()))
}

/// Leave a game that hasn't started. The last one out takes it with them.
async fn leave(db: &SqlitePool, room: &Room, me: &Player) -> Done {
    let mut tx = db.begin().await?;
    if !bump(&mut tx, &room.table).await? {
        return Ok(Err(No::Raced));
    }
    sqlx::query("DELETE FROM game_seats WHERE table_id = ? AND user_id = ?")
        .bind(&room.table.id)
        .bind(me.user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_tables WHERE id = ?1
            AND NOT EXISTS (SELECT 1 FROM game_seats WHERE table_id = ?1)",
    )
    .bind(&room.table.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// Play on for a seat that lost its player since the last change: an account deleted or suspended.
async fn settle(db: &SqlitePool, room: &Room) -> Result<(), AppError> {
    if room.running()
        && room.waits_for().is_none()
        && let Ok(step) = stepped(room, room.people(), None).await?
        && !step.new.is_empty()
    {
        let mut tx = db.begin().await?;
        if bump(&mut tx, &room.table).await? {
            save(&mut tx, room, &step).await?;
            tx.commit().await?;
        }
    }
    Ok(())
}

/// Delete every game that has had its time (`limits.games`), and those with nobody left in them.
pub async fn sweep(db: &SqlitePool, l: &GameLimits) -> Result<u64, sqlx::Error> {
    let gone = sqlx::query(
        "DELETE FROM game_tables
          WHERE ended_at < ?1 - ?2 * 86400
             OR (ended_at IS NULL AND moved_at < ?1 - ?3 * 86400)
             OR (started_at IS NULL AND moved_at < ?1 - ?4 * 86400)
             OR NOT EXISTS (SELECT 1 FROM game_seats s WHERE s.table_id = game_tables.id)",
    )
    .bind(now())
    .bind(l.kept_days)
    .bind(l.idle_days)
    .bind(l.open_days)
    .execute(db)
    .await?;
    Ok(gone.rows_affected())
}

/// How many games wait for this member's move.
pub(super) async fn waiting(db: &SqlitePool, user: i64) -> Result<i64, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM game_seats s
           JOIN game_tables t ON t.id = s.table_id AND t.to_act = s.seat
          WHERE s.user_id = ? AND s.away = 0",
    )
    .bind(user)
    .fetch_one(db)
    .await?)
}

// ── the pages ────────────────────────────────────────────────────────────────────────────

fn html(body: &str, status: StatusCode, sess: Option<&Session>) -> Response {
    super::doc("games with friends", body, status, sess, "")
}

/// The same answer whether there's no such game or it isn't theirs.
fn no_such(sess: &Session) -> Response {
    html(
        "<h1>No game here</h1>\n<p>There's no game at this link that you can join. It may have started without you, or be over.</p>\n<p><a href=\"/games/friends\">Your games with friends</a></p>",
        StatusCode::NOT_FOUND,
        Some(sess),
    )
}

/// What anyone signed out gets, whether or not there's a game.
fn invited(path: &str, idp: &str) -> Response {
    let body = format!(
        "<h1>Play with friends</h1>
<p>Games with friends need a n3xu5 account, so everyone keeps their own seat.</p>
<p><a class=\"cta\" href=\"/games/login?return={path}\">sign in →</a></p>
<p class=\"hint\">New here? <a href=\"https://{idp}/join\">Join</a>, then open this link again. Or <a href=\"/games\">play the computer</a> with no account.</p>",
        path = esc(path),
        idp = esc(idp),
    );
    html(&body, StatusCode::OK, None)
}

/// Each game and setup, as the new-game form offers it.
fn choices() -> Vec<(String, String)> {
    fn of<G: Hosted>() -> Vec<(String, String)> {
        let each = G::SETUPS.iter();
        each.map(|(v, words)| (format!("{}.{v}", G::KIND), format!("{}: {words}", G::TITLE)))
            .collect()
    }
    [
        of::<Conquest>(),
        of::<Commons>(),
        of::<deck::Game>(),
        of::<Landlord>(),
    ]
    .concat()
}

pub async fn list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = &app.session else {
        return Ok(invited(PATH, app.site.idp_domain()));
    };
    list_page(&state, sess, "").await
}

async fn list_page(state: &AppState, sess: &Session, note: &str) -> Result<Response, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: String,
        kind: String,
        setup: String,
        others: Option<String>,
        mine: bool,
        away: bool,
        started_at: Option<i64>,
        ended_at: Option<i64>,
    }
    let games: Vec<Row> = sqlx::query_as(
        "SELECT t.id, t.kind, t.setup, t.to_act IS s.seat AS mine, s.away, t.started_at, t.ended_at,
                (SELECT group_concat('@' || u.handle, ', ') FROM game_seats o
                   JOIN users u ON u.id = o.user_id AND u.disabled = 0
                  WHERE o.table_id = t.id AND o.user_id != s.user_id) AS others
           FROM game_seats s JOIN game_tables t ON t.id = s.table_id
          WHERE s.user_id = ?
          ORDER BY t.ended_at IS NOT NULL, NOT (mine AND NOT s.away), t.moved_at DESC",
    )
    .bind(sess.user_id.0)
    .fetch_all(&state.db().await)
    .await?;
    let choices = choices();
    let items: String = games
        .iter()
        .map(|g| {
            let key = format!("{}.{}", g.kind, g.setup);
            let what = choices.iter().find(|(k, _)| *k == key);
            let how = match g {
                Row {
                    ended_at: Some(_), ..
                } => "over",
                Row {
                    started_at: None, ..
                } => "not started yet",
                Row { away: true, .. } => "the computer is playing for you",
                Row { mine: true, .. } => "<strong>your turn</strong>",
                _ => "waiting for somebody else",
            };
            let with = match &g.others {
                Some(o) => format!(" with {}", esc(o)),
                None => String::new(),
            };
            format!(
                "<li><a href=\"{PATH}/{}\">{}{with}</a>: {how}</li>",
                g.id,
                what.map_or("a game", |(_, w)| w),
            )
        })
        .collect();
    let options: String = choices
        .iter()
        .map(|(v, w)| format!("<option value=\"{v}\">{w}</option>"))
        .collect();
    let counts: String = (2..=MAX_SEATS)
        .map(|n| format!("<option>{n}</option>"))
        .collect();
    let body = format!(
        "<h1>Games with friends</h1>
{note}{games}
<h2>A new game</h2>
<form method=\"post\" action=\"{PATH}\">
<label for=\"game\">Game</label><select id=\"game\" name=\"game\">{options}</select>
<label for=\"seats\">Players, with the computer in any seat your friends leave empty</label><select id=\"seats\" name=\"seats\">{counts}</select>
<p><button>Set it up</button></p>
</form>
<p class=\"hint\">You'll get a link to send to whoever you want to play. Only the players can see a game. It's deleted a while after it ends. <a href=\"/games\">All games</a></p>",
        games = if items.is_empty() {
            "<p>You're not in any yet.</p>".to_string()
        } else {
            format!("<ul>{items}</ul>")
        },
        note = said(note),
    );
    Ok(html(&body, StatusCode::OK, Some(sess)))
}

fn said(note: &str) -> String {
    if note.is_empty() {
        return String::new();
    }
    format!("<p class=\"err\" role=\"status\">{}</p>\n", esc(note))
}

type Form = Vec<(String, String)>;

/// The session and the form's fields, or the refusal.
fn posted(
    app: App,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<(Session, Form), Box<Response>> {
    let idp = app.site.idp_domain().to_string();
    let Some(sess) = app.session else {
        return Err(Box::new(invited(path, &idp)));
    };
    if !origin_ok(headers) || !is_form(headers) {
        return Err(Box::new(super::bad_origin(
            "games with friends",
            Some(&sess),
        )));
    }
    Ok((sess, form_pairs(body)))
}

fn field<'a>(form: &'a [(String, String)], key: &str) -> &'a str {
    let found = form.iter().find(|(k, _)| k == key);
    found.map_or("", |(_, v)| v)
}

pub async fn create(
    app: App,
    State(state): State<AppState>,
    Computed(l): Computed,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, form) = try_r!(posted(app, PATH, &headers, &body));
    let (kind, setup) = field(&form, "game").split_once('.').unwrap_or_default();
    let seats: u8 = field(&form, "seats").parse().unwrap_or(0);
    fn fits<G: Hosted>(setup: &str, seats: u8) -> Result<Result<(), Illegal>, AppError> {
        Ok(G::deal(0, setup, seats).map(|_| ()))
    }
    if let Err(why) = of_kind!(kind, fits(setup, seats))? {
        let note = format!("That game can't be set up: {why}.");
        let mut page = list_page(&state, &sess, &note).await?;
        *page.status_mut() = StatusCode::BAD_REQUEST;
        return Ok(page);
    }
    let db = state.db().await;
    let mut id = [0u8; 16];
    getrandom::getrandom(&mut id).map_err(|e| AppError::Internal(format!("OS RNG: {e}")))?;
    let id = b64u(&id);
    let mut tx = db.begin().await?;
    sqlx::query("INSERT INTO game_tables (id, kind, setup, seats, seed) VALUES (?, ?, ?, ?, 0)")
        .bind(&id)
        .bind(kind)
        .bind(setup)
        .bind(seats)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_seats (table_id, seat, user_id) VALUES (?, 0, ?)")
        .bind(&id)
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await?;
    if !within(&mut tx, sess.user_id.0, &l).await? {
        tx.rollback().await?;
        return list_page(&state, &sess, ENOUGH).await;
    }
    tx.commit().await?;
    Ok(super::redirect(&format!("{PATH}/{id}")))
}

pub async fn page(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
    OriginalUri(uri): OriginalUri,
    Computed(l): Computed,
) -> Result<Response, AppError> {
    let Some(sess) = &app.session else {
        return Ok(invited(uri.path(), app.site.idp_domain()));
    };
    show(&state, &app, sess, &id, &uri, &l, "").await
}

/// A game's page for this member, as things are now.
async fn show(
    state: &AppState,
    app: &App,
    sess: &Session,
    id: &str,
    uri: &Uri,
    l: &GameLimits,
    note: &str,
) -> Result<Response, AppError> {
    let db = state.db().await;
    if let Some(room) = Room::load(&db, id, l).await?
        && room.of(sess.user_id.0).is_some()
    {
        settle(&db, &room).await?;
    }
    let Some(room) = Room::load(&db, id, l).await? else {
        return Ok(no_such(sess));
    };
    let Some(me) = room.of(sess.user_id.0).cloned() else {
        return Ok(if room.table.started_at.is_some() {
            no_such(sess)
        } else {
            door(&room, sess, note)
        });
    };
    if room.table.started_at.is_none() {
        let link = format!("{}{}", state.origin(app.site.domain()), room.path());
        return Ok(lobby(&room, sess, &me, &link, note));
    }
    let overdue = room.overdue(l);
    let note = if note.is_empty() && room.running() && room.full() {
        FULL
    } else {
        note
    };
    let (uri, note) = (uri.clone(), note.to_string());
    let body = blocking(move || {
        of_kind!(
            room.table.kind.as_str(),
            board(&room, &me, &uri, overdue, &note)
        )
    })
    .await?;
    Ok(live(&body, sess))
}

/// A page the script keeps current.
fn live(body: &str, sess: &Session) -> Response {
    super::doc(
        "games with friends",
        body,
        StatusCode::OK,
        Some(sess),
        "<script type=\"module\" src=\"/games/friends.mjs\"></script>",
    )
}

fn title(room: &Room) -> String {
    let key = format!("{}.{}", room.table.kind, room.table.setup);
    let found = choices().into_iter().find(|(k, _)| *k == key);
    found.map_or_else(|| "a game".to_string(), |(_, w)| w)
}

fn seated(room: &Room) -> String {
    let each = room.players.iter();
    let names: Vec<String> = each.map(|p| format!("@{}", esc(&p.handle))).collect();
    names.join(", ")
}

/// For somebody with the link and no seat yet.
fn door(room: &Room, sess: &Session, note: &str) -> Response {
    let full = room.players.len() >= usize::from(room.table.seats);
    let body = format!(
        "<h1>Play with friends</h1>\n{}<p>{}. Here so far: {}.</p>\n{}\n<p class=\"hint\"><a href=\"{PATH}\">Your games with friends</a></p>",
        said(note),
        title(room),
        seated(room),
        if full {
            "<p>Every seat is taken.</p>".to_string()
        } else {
            format!(
                "<form method=\"post\" action=\"{}\"><p><button name=\"do\" value=\"join\">Take a seat</button></p></form>",
                room.path()
            )
        }
    );
    html(&body, StatusCode::OK, Some(sess))
}

/// Before the start: who's here, the link to send, and the button.
fn lobby(room: &Room, sess: &Session, me: &Player, link: &str, note: &str) -> Response {
    let first = room
        .players
        .first()
        .is_some_and(|p| p.user_id == me.user_id);
    let empty = usize::from(room.table.seats).saturating_sub(room.players.len());
    let fill = match empty {
        0 => "Every seat is taken.".to_string(),
        1 => "One seat is free; the computer takes it if nobody has by the start.".to_string(),
        n => format!("{n} seats are free; computers take any nobody has by the start."),
    };
    let start = if !first {
        format!(
            "<p>@{} starts the game.</p>",
            room.players
                .first()
                .map_or(String::new(), |p| esc(&p.handle))
        )
    } else {
        format!(
            "<p><button name=\"do\" value=\"start\">{}</button></p>",
            if room.players.len() == 1 {
                "Start now, against computers"
            } else {
                "Start the game"
            }
        )
    };
    let body = format!(
        "<h1>Play with friends</h1>
<p class=\"hint\" role=\"status\" id=\"said\">Not started yet. {n} of {seats} seats taken.</p>
<div id=\"game\" tabindex=\"-1\" data-rev=\"{rev}\">{note}<p>{title}. Here so far: {who}. {fill}</p>
<p>Send this link to whoever you want to play. Anyone who has it can take a seat until the start.</p>
<label for=\"link\">The link</label><input id=\"link\" readonly value=\"{link}\">
<form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"rev\" value=\"{rev}\">{start}<p><button name=\"do\" value=\"leave\">Leave</button></p></form>
<p class=\"hint\"><a href=\"{path}\">look again</a> · <a href=\"{PATH}\">your games with friends</a></p></div>",
        n = room.players.len(),
        seats = room.table.seats,
        rev = room.table.rev,
        note = said(note),
        title = title(room),
        who = seated(room),
        link = esc(link),
        path = room.path(),
    );
    live(&body, sess)
}

/// Most lines of what happened that a page shows at once, and behind "earlier".
const NEWS: usize = 8;
const OLDER: usize = 200;

/// What happened in a game, with the same thing done again and again said once.
#[derive(Default)]
pub(super) struct News(Vec<(String, u32)>);

impl News {
    pub fn tell(&mut self, line: Option<String>) {
        match (line, self.0.last_mut()) {
            (Some(line), Some((last, times))) if *last == line => *times += 1,
            (Some(line), _) => self.0.push((line, 1)),
            (None, _) => {}
        }
    }

    pub fn html(&self) -> String {
        let mut lines = self.0.iter().rev().map(|(line, times)| match times {
            1 => format!("<li>{}.</li>", esc(line)),
            n => format!("<li>{}, {n} times.</li>", esc(line)),
        });
        let latest: String = lines.by_ref().take(NEWS).collect();
        let older: String = lines.take(OLDER).collect();
        let mut out = String::new();
        if !latest.is_empty() {
            out =
                format!("<h2>What happened, newest first</h2>\n<ol class=\"hint\">{latest}</ol>\n");
        }
        if !older.is_empty() {
            out.push_str(&format!(
                "<details><summary>Earlier</summary><ol class=\"hint\">{older}</ol></details>\n"
            ));
        }
        out
    }
}

/// A running or finished game, from one player's seat.
fn board<G: Hosted>(
    room: &Room,
    me: &Player,
    uri: &Uri,
    overdue: bool,
    note: &str,
) -> Result<String, AppError> {
    let eyes = room.eyes(me);
    let mut news = News::default();
    let game: G = rebuild(&room.table, &room.moves, |before: &G, a, after| {
        news.tell(before.happened(&eyes, a, after));
    })?;
    let happened = news.html();

    let path = room.path();
    let rev = room.table.rev;
    let asked = query(uri, "p").filter(|_| eyes.to_move(game.to_act()));
    let asked = asked.and_then(|p| match &G::read(&p).ok()?[..] {
        [a] if game.legal().contains(a) => Some(format!(
            "<p>{}? {} <a href=\"{path}\">not now</a></p>\n",
            esc(&game.words(&eyes, a)),
            eyes.act(&G::write(a), "Do it")
        )),
        _ => None,
    });
    let running = room.running();
    let players: String = (0..room.table.seats)
        .map(|s| {
            let away = room.players.iter().any(|p| p.seat == s && p.away);
            let note = if away && running {
                ": the computer is playing for them"
            } else {
                ""
            };
            let name = super::games::capital(eyes.name(Seat(s)));
            format!("<li>{}{note}</li>", esc(&name))
        })
        .collect();
    let mut switches = String::new();
    if running && me.away {
        switches = "<p>The computer is playing for you. <button name=\"do\" value=\"back\">Take my seat back</button></p>".into();
    } else if running {
        if let Some(p) = room.waits_for().filter(|p| overdue && p.seat != me.seat) {
            switches = format!(
                "<p>@{} hasn't moved for a while. <button name=\"do\" value=\"standin\">Let the computer play for them</button> They can take their seat back whenever they return.</p>",
                esc(&p.handle)
            );
        }
        switches.push_str("<details><summary>Can't play on?</summary><p><button name=\"do\" value=\"away\">Let the computer play for me</button> You can take your seat back whenever you like.</p></details>");
    }
    Ok(format!(
        "<h1>{title} with friends</h1>
<p class=\"hint\" role=\"status\" id=\"said\">{status}</p>
<div id=\"game\" tabindex=\"-1\" data-rev=\"{rev}\">{note}<form id=\"mv\" hidden method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"n\" value=\"{n}\"></form>
{asked}{happened}{board}
<h2>Players, in turn order</h2>
<ol>{players}</ol>
<form method=\"post\" action=\"{path}\"{idle}>{switches}</form>
<p class=\"hint\">{rules} Only the players can see this game.</p>
<p class=\"hint\"><a href=\"{path}\">look again</a> · <a href=\"{PATH}\">your games with friends</a> · <a href=\"{alone}\">play the computer</a></p></div>",
        title = G::TITLE,
        n = room.moves.len(),
        status = esc(&game.status(&eyes)),
        note = said(note),
        asked = asked.unwrap_or_default(),
        board = game.board(&eyes, uri),
        idle = if switches.is_empty() { " hidden" } else { "" },
        rules = G::rules(),
        alone = G::PATH,
    ))
}

pub async fn act(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
    OriginalUri(uri): OriginalUri,
    Computed(l): Computed,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let site = App {
        site: app.site.clone(),
        session: None,
    };
    let (sess, form) = try_r!(posted(app, uri.path(), &headers, &body));
    let db = state.db().await;
    let mut done = Err(No::Raced);
    // A few goes, so somebody else stepping away or back meanwhile doesn't cost anyone their move.
    for _ in 0..RACES {
        let Some(room) = Room::load(&db, &id, &l).await? else {
            return Ok(no_such(&sess));
        };
        if room.of(sess.user_id.0).is_none() && room.table.started_at.is_some() {
            return Ok(no_such(&sess));
        }
        done = press(&db, &room, sess.user_id.0, &form, &l).await?;
        if !matches!(done, Err(No::Raced)) {
            break;
        }
    }
    let why = match done {
        Ok(()) if field(&form, "do") == "leave" => return Ok(super::redirect(PATH)),
        Ok(()) => return Ok(super::redirect(uri.path())),
        Err(No::Raced) => LATE,
        Err(No::Because(why)) => why,
    };
    show(&state, &site, &sess, &id, &uri, &l, why).await
}

const RACES: u32 = 8;

/// Do what a button asks, if it's this member's to ask.
async fn press(db: &SqlitePool, room: &Room, user: i64, form: &Form, l: &GameLimits) -> Done {
    let no = |why| Ok(Err(No::Because(why)));
    let me = room.of(user);
    let open = room.table.started_at.is_none();
    let running = room.running();
    match (field(form, "do"), me) {
        ("join", None) if open => join(db, room, user, l).await,
        ("join", Some(_)) => Ok(Ok(())),
        ("start", Some(me)) if open && room.players.first().is_some_and(|p| p.seat == me.seat) => {
            // Whoever joined or left since the page was made changes what this starts.
            if field(form, "rev") != room.table.rev.to_string() {
                return no(LATE);
            }
            start(db, room).await
        }
        ("leave", Some(me)) if open => leave(db, room, me).await,
        ("away", Some(me)) if running => switch(db, room, me, true).await,
        ("back", Some(me)) if running => switch(db, room, me, false).await,
        ("standin", Some(me)) if room.overdue(l) => match room.waits_for() {
            Some(p) if p.seat != me.seat => switch(db, room, p, true).await,
            _ => no(NOT_YOURS),
        },
        ("", Some(me)) if running && !me.away => {
            // How many moves they had seen: the same page twice, or an old one, plays nothing.
            if field(form, "n") != room.moves.len().to_string() {
                return no(LATE);
            }
            play(db, room, me, field(form, "p")).await
        }
        _ => no(NOT_YOURS),
    }
}

/// The table's `rev`, for the script to see whether anything changed. With `+` when it's the turn of
/// a seat whose account has gone, so the page is asked for and plays on.
pub async fn rev(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let user = app.session.ok_or_else(AppError::not_found)?.user_id.0;
    let rev: Option<String> = sqlx::query_scalar(
        "SELECT t.rev || CASE WHEN t.to_act IS NULL OR EXISTS (
                    SELECT 1 FROM game_seats o JOIN users u ON u.id = o.user_id AND u.disabled = 0
                     WHERE o.table_id = t.id AND o.seat = t.to_act) THEN '' ELSE '+' END
           FROM game_tables t JOIN game_seats s ON s.table_id = t.id
          WHERE t.id = ? AND s.user_id = ?",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(&state.db().await)
    .await?;
    let rev = rev.ok_or_else(AppError::not_found)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], rev).into_response())
}

pub async fn script() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        include_str!("../../static-pages/friends.mjs"),
    )
        .into_response()
}
