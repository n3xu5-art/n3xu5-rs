//! RS-83: the member's display settings (week start and clock format) shape the calendar pages,
//! while the machine formats (ICS, JSON) keep the 24-hour clock.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::apps::jsdate;
use n3xu5_web::state::AppState;
use regex::Regex;

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn set_prefs(state: &AppState, handle: &str, week_start: i64, clock_24h: i64) {
    sqlx::query("UPDATE users SET week_start = ?, clock_24h = ? WHERE handle = ?")
        .bind(week_start)
        .bind(clock_24h)
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
}

fn header_order(body: &str) -> Vec<String> {
    Regex::new(r#"<div class="ch">([A-Za-z]+)</div>"#)
        .unwrap()
        .captures_iter(body)
        .map(|c| c[1].to_string())
        .collect()
}

fn first_day(body: &str) -> i64 {
    cap(body, r#"<div class="dn" data-unix="\d+">(\d+)</div>"#)
        .parse()
        .unwrap()
}

#[tokio::test]
async fn every_week_start_rotates_the_header_and_the_grid() {
    let (_, state) = Client::new().await;
    let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    // 2026-11-01 is a Sunday. With week start s, the grid starts (7 - s) % 7 days before it.
    let expected_first = [1, 26, 27, 28, 29, 30, 31];
    for start in 0..=6i64 {
        set_prefs(&state, "bob", start, 1).await;
        let mut bob = member(&state, "bob");
        let r = bob.get("/cal/?view=month&y=2026&m=11").await;
        assert_eq!(r.status, StatusCode::OK, "week_start={start}");
        let want: Vec<String> = (0..7)
            .map(|i| names[((start as usize) + i) % 7].to_string())
            .collect();
        assert_eq!(header_order(&r.body), want, "week_start={start}");
        assert_eq!(
            first_day(&r.body),
            expected_first[start as usize],
            "week_start={start}"
        );
    }
}

#[tokio::test]
async fn default_week_starts_on_sunday() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/cal/?view=month&y=2026&m=11").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        header_order(&r.body),
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    );
    // 2026-11-01 is a Sunday, so the grid starts on the 1st.
    assert_eq!(first_day(&r.body), 1);
}

#[tokio::test]
async fn monday_week_puts_monday_first_and_starts_the_grid_on_a_monday() {
    let (_, state) = Client::new().await;
    set_prefs(&state, "bob", 1, 1).await;
    let mut bob = member(&state, "bob");

    // 2026-11-01 is a Sunday: the grid starts on Monday 2026-10-26.
    let r = bob.get("/cal/?view=month&y=2026&m=11").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        header_order(&r.body),
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    );
    assert_eq!(first_day(&r.body), 26);

    // 2026-06-01 is a Monday: the grid starts on the 1st.
    let r = bob.get("/cal/?view=month&y=2026&m=6").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(first_day(&r.body), 1);
}

async fn add_event(state: &AppState, starts_at: i64) -> i64 {
    sqlx::query(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by)
         VALUES ('savannah-underground', 'a test event', ?, 'public', 'test-uid',
                 (SELECT id FROM users WHERE handle = 'bob'))",
    )
    .bind(starts_at)
    .execute(&state.db().await)
    .await
    .unwrap()
    .last_insert_rowid()
}

#[tokio::test]
async fn the_list_shows_twelve_hour_times_when_chosen() {
    let (_, state) = Client::new().await;
    set_prefs(&state, "bob", 0, 0).await;
    add_event(&state, jsdate::utc(2026, 0, 1, 9, 30, 0)).await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/cal/?view=list&y=2026&m=1").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body.contains("2026-01-01 9:30 am UTC"),
        "12-hour time missing:\n{}",
        r.body
    );
}

#[tokio::test]
async fn ics_stays_24_hour_regardless_of_the_clock_preference() {
    let (_, state) = Client::new().await;
    set_prefs(&state, "bob", 0, 0).await;
    let id = add_event(&state, jsdate::utc(2026, 0, 1, 9, 30, 0)).await;
    let mut bob = member(&state, "bob");
    let r = bob.get(&format!("/cal/event/{id}.ics")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body.contains("DTSTART:20260101T093000"),
        "ICS must keep the 24-hour form:\n{}",
        r.body
    );
}
