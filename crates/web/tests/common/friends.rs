//! Games with friends, as the tests play them: through the pages, as members.

use axum::http::StatusCode;
use n3xu5_web::state::AppState;
use sqlx::SqlitePool;

use super::{Client, Res, cap, member};

/// `handle` signed in, whether or not the seed gave them a session.
pub async fn player(state: &AppState, handle: &str) -> Client {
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
pub async fn set_up(c: &mut Client, game: &str, seats: &str) -> String {
    let r = c
        .post("/games/friends", &[("game", game), ("seats", seats)])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r.location.unwrap()
}

pub fn rev(body: &str) -> String {
    cap(body, r#"data-rev="(\d+)""#)
}

/// The moves the page's form says it has seen.
pub fn seen(body: &str) -> String {
    cap(body, r#"name="n" value="(\d+)""#)
}

/// Press a button on the page as it stands, and get the page after it.
pub async fn press(c: &mut Client, path: &str, key: &str, value: &str) -> Res {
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

pub fn my_turn(body: &str) -> bool {
    body.contains("Your turn: ")
}

/// The values of the page's move buttons.
pub fn moves(body: &str) -> Vec<String> {
    body.split("name=\"p\" value=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(str::to_string)
        .collect()
}

/// (whose turn it is, the other), by the pages they get.
pub async fn by_turn<'a>(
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

pub async fn one<T>(db: &SqlitePool, sql: &str) -> T
where
    T: Send + Unpin + sqlx::Type<sqlx::Sqlite> + for<'r> sqlx::Decode<'r, sqlx::Sqlite>,
{
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
        .fetch_one(db)
        .await
        .unwrap()
}

pub async fn run(db: &SqlitePool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
        .execute(db)
        .await
        .unwrap();
}

/// alice and bob at a started game: (alice, bob, path).
pub async fn started_at(state: &AppState, game: &str, seats: &str) -> (Client, Client, String) {
    let (mut alice, mut bob) = (member(state, "alice"), member(state, "bob"));
    let path = set_up(&mut alice, game, seats).await;
    let r = bob.post(&path, &[("do", "join")]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let r = press(&mut alice, &path, "do", "start").await;
    assert!(r.body.contains("Players, in turn order"), "{}", r.body);
    (alice, bob, path)
}
