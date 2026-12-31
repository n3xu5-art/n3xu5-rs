//! The month and the list are in the member's own time zone, and a repeat keeps its clock time there.

mod common;

use common::*;
use n3xu5_web::state::AppState;

/// 2026-10-30, 23:30 in New York: the 31st in UTC. The clocks there go back on November 1st.
const LATE: i64 = 1_793_417_400;
const HOUR: i64 = 3600;

async fn add(state: &AppState, title: &str, starts_at: i64, recurrence: &str) {
    sqlx::query("INSERT OR IGNORE INTO projects (id, name) SELECT 'me:' || id, 'own' FROM users WHERE handle = 'alice'")
        .execute(&state.db().await)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by, recurrence)
         SELECT 'me:' || id, ?1, ?2, 'crew', ?1, id, ?3 FROM users WHERE handle = 'alice'",
    )
    .bind(title)
    .bind(starts_at)
    .bind(recurrence)
    .execute(&state.db().await)
    .await
    .unwrap();
}

async fn live_in(state: &AppState, zone: &str) {
    sqlx::query("UPDATE users SET time_zone = ?, clock_24h = 1 WHERE handle = 'alice'")
        .bind(zone)
        .execute(&state.db().await)
        .await
        .unwrap();
}

/// The days of the grid that show `title`.
fn days(grid: &str, title: &str) -> Vec<String> {
    (grid.split("<div class=\"cd").skip(1))
        .filter(|cell| cell.contains(&format!("title=\"{title}\"")))
        .map(|cell| cap(cell, r#"class="dn" data-unix="\d+">(\d+)<"#))
        .collect()
}

#[tokio::test]
async fn an_evening_event_is_on_its_own_day() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    add(&state, "Late film", LATE, "").await;
    let october = "/cal/?y=2026&m=10";
    // Nobody said where she is.
    let page = alice.get(october).await.body;
    assert_eq!(days(&page, "Late film"), ["31"]);
    assert!(page.contains("data-ask-zone"));
    // Her browser says it; a zone that nobody knows changes nothing.
    let said = format!("{october}&tz=America/New_York");
    assert_eq!(days(&alice.get(&said).await.body, "Late film"), ["30"]);
    let odd = format!("{october}&tz=../../etc/passwd");
    assert_eq!(days(&alice.get(&odd).await.body, "Late film"), ["31"]);
    // Her setting wins, and then no page asks the browser.
    live_in(&state, "America/New_York").await;
    let page = alice.get(&format!("{october}&tz=Asia/Tokyo")).await.body;
    assert_eq!(days(&page, "Late film"), ["30"]);
    assert!(!page.contains("data-ask-zone"));
    let list = alice.get("/cal/?view=list&y=2026&m=10").await.body;
    assert!(list.contains("2026-10-30 23:30 EDT"), "{list}");
}

#[tokio::test]
async fn a_repeat_keeps_its_clock_time_and_stays_in_the_list() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    live_in(&state, "America/New_York").await;
    add(&state, "Night walk", LATE, "daily").await;
    let grid = alice.get("/cal/?y=2026&m=11").await.body;
    // Each day of the grid, from Sunday the 1st to December 12th.
    let on = days(&grid, "Night walk");
    assert_eq!((on.len(), on[0].as_str()), (42, "1"));
    // The list of a later month holds it, at the same time in winter.
    let list = alice.get("/cal/?view=list&y=2026&m=12").await.body;
    assert_eq!(list.matches("dir=\"auto\">Night walk</strong>").count(), 31);
    assert!(list.contains("2026-12-01 23:30 EST") && list.contains("2026-12-31 23:30 EST"));
    assert!(!list.contains("22:30"));
    // The list without a month shows the next time only.
    let next = alice.get("/cal/?view=list").await.body;
    assert_eq!(next.matches("dir=\"auto\">Night walk</strong>").count(), 1);
}

#[tokio::test]
async fn the_app_says_where_it_is() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    sqlx::query(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by, recurrence)
         SELECT 'savannah-underground', 'Night walk', ?, 'public', 'u', id, 'daily' FROM users WHERE handle = 'bob'",
    )
    .bind(LATE)
    .execute(&state.db().await)
    .await
    .unwrap();
    // One day in winter, 40 days later.
    let from = LATE + 40 * 24 * HOUR;
    for (tz, at) in [("", from), ("&tz=America/New_York", from + HOUR)] {
        let to = from + 23 * HOUR;
        let path = format!("/api/cal/sealed?from={from}&to={to}{tz}");
        let r: serde_json::Value = serde_json::from_str(&alice.get(&path).await.body).unwrap();
        assert_eq!(r["others"][0]["starts_at"], at, "{tz}: {r}");
    }
}

#[tokio::test]
async fn an_odd_month_in_the_address_shows_this_one() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    for q in [
        "y=0&m=0",
        "y=2027&m=13",
        "y=99999&m=1",
        "y=-5&m=-5",
        "y=x&m=y",
        "y=9999&m=12",
        "y=1&m=1",
    ] {
        for view in ["month", "list"] {
            let r = alice.get(&format!("/cal/?view={view}&{q}")).await;
            assert_eq!(r.status, axum::http::StatusCode::OK, "{view} {q}");
        }
    }
}
