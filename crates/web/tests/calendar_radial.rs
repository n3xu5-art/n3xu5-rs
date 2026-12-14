//! The radial calendar (`/cal/?view=radial`): year, month, week and day rings, each segment a
//! link into the next level, laid out at the `off` the page is given.
//!
//! The test client turns entities back into characters, so escaping is checked by the unit
//! tests in `radial.rs`.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::state::AppState;
use regex::Regex;

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn set_week_start(state: &AppState, handle: &str, week_start: i64) {
    sqlx::query("UPDATE users SET week_start = ? WHERE handle = ?")
        .bind(week_start)
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
}

/// A crew event on 2026-11-03, 18:00 to 20:30 UTC, that only crew (and admins) see.
async fn crew_meeting(root: &mut Client) {
    let r = root
        .post(
            "/cal/event",
            &[
                ("project", "savannah-underground"),
                ("title", "Crew <meeting> & plans"),
                ("starts_at", "2026-11-03T18:00"),
                ("ends_at", "2026-11-03T20:30"),
                ("location", ""),
                ("descr", ""),
                ("chat_url", ""),
                ("visibility", "crew"),
            ],
        )
        .await;
    assert!(
        r.status.is_redirection() || r.status == StatusCode::OK,
        "{}",
        r.body
    );
}

fn zoom_labels(body: &str) -> Vec<String> {
    Regex::new(r#"<a class="rv-zoom" href="[^"]*" aria-label="([^"]*)">"#)
        .unwrap()
        .captures_iter(body)
        // Whichever segment holds the real "now" says so; the tests don't depend on the date.
        .map(|c| c[1].trim_end_matches(", now").to_string())
        .collect()
}

fn zoom_hrefs(body: &str) -> Vec<String> {
    Regex::new(r#"<a class="rv-zoom" href="([^"]*)""#)
        .unwrap()
        .captures_iter(body)
        .map(|c| c[1].to_string())
        .collect()
}

#[tokio::test]
async fn the_year_is_twelve_months_that_zoom_into_months() {
    let (_, state) = Client::new().await;
    let mut root = member(&state, "root");
    crew_meeting(&mut root).await;
    let r = root.get("/cal/?view=radial&z=year&y=2026&off=0").await;
    assert_eq!(r.status, StatusCode::OK);
    let labels = zoom_labels(&r.body);
    assert_eq!(labels.len(), 12, "{labels:?}");
    assert_eq!(labels[0], "January 2026: no events");
    assert_eq!(labels[10], "November 2026: 1 event");
    let hrefs = zoom_hrefs(&r.body);
    assert!(
        hrefs[10].starts_with("/cal/?view=radial&z=month&y=2026&m=11&d=1&off=0"),
        "{}",
        hrefs[10]
    );
    // Each month's little circle is its weeks: November 2026 from Sunday is five.
    assert!(r.body.contains("<svg class=\"rv\""));
}

#[tokio::test]
async fn a_month_is_its_weeks_from_the_members_week_start() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/cal/?view=radial&z=month&y=2026&m=11").await;
    assert_eq!(r.status, StatusCode::OK);
    let labels = zoom_labels(&r.body);
    assert_eq!(labels.len(), 5, "{labels:?}");
    assert_eq!(labels[0], "week of November 1 to 7: no events");
    assert_eq!(labels[4], "week of November 29 to 30: no events");

    set_week_start(&state, "bob", 1).await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/cal/?view=radial&z=month&y=2026&m=11").await;
    let labels = zoom_labels(&r.body);
    assert_eq!(labels.len(), 6, "{labels:?}");
    assert_eq!(labels[0], "week of November 1: no events");
}

#[tokio::test]
async fn a_week_starts_on_the_members_day_and_zooms_into_days() {
    let (_, state) = Client::new().await;
    set_week_start(&state, "root", 1).await;
    let mut root = member(&state, "root");
    crew_meeting(&mut root).await;
    let r = root
        .get("/cal/?view=radial&z=week&y=2026&m=11&d=4&off=0")
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("week of Nov 2 – Nov 8, 2026"), "{}", r.body);
    let labels = zoom_labels(&r.body);
    assert_eq!(labels.len(), 7);
    assert_eq!(labels[0], "Monday November 2, 2026: no events");
    assert_eq!(labels[1], "Tuesday November 3, 2026: 1 event");
    assert!(zoom_hrefs(&r.body)[1].contains("z=day&y=2026&m=11&d=3"));
}

#[tokio::test]
async fn the_day_is_a_clock_face_at_the_given_offset() {
    let (_, state) = Client::new().await;
    let mut root = member(&state, "root");
    crew_meeting(&mut root).await;

    let r = root
        .get("/cal/?view=radial&z=day&y=2026&m=11&d=3&off=0")
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body
            .contains("aria-label=\"Crew <meeting> & plans, 18:00 to 20:30\""),
        "{}",
        r.body
    );
    assert!(r.body.contains("UTC+00:00"));
    // The hours are the dial; only the event is a control.
    assert!(zoom_labels(&r.body).is_empty());

    // Eastern standard time: the same meeting reads 13:00, and links to its list entry.
    let r = root
        .get("/cal/?view=radial&z=day&y=2026&m=11&d=3&off=-300")
        .await;
    assert!(
        r.body
            .contains("aria-label=\"Crew <meeting> & plans, 13:00 to 15:30\""),
        "{}",
        r.body
    );
    assert!(r.body.contains("UTC−05:00"));
    assert!(
        Regex::new(r#"href="/cal/\?view=list&y=2026&m=11#e\d+""#)
            .unwrap()
            .is_match(&r.body)
    );
}

#[tokio::test]
async fn the_twelve_hour_clock_labels_the_dial_and_the_events() {
    let (_, state) = Client::new().await;
    sqlx::query("UPDATE users SET clock_24h = 0 WHERE handle = 'root'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut root = member(&state, "root");
    crew_meeting(&mut root).await;
    let r = root
        .get("/cal/?view=radial&z=day&y=2026&m=11&d=3&off=0")
        .await;
    assert!(r.body.contains(", 6:00 pm to 8:30 pm\""), "{}", r.body);
    assert!(r.body.contains(">12a</text>"));
    assert!(r.body.contains(">6p</text>"));
}

#[tokio::test]
async fn crew_events_stay_with_the_crew() {
    let (_, state) = Client::new().await;
    let mut root = member(&state, "root");
    crew_meeting(&mut root).await;
    let mut bob = member(&state, "bob");
    let r = bob
        .get("/cal/?view=radial&z=day&y=2026&m=11&d=3&off=0")
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!r.body.contains("Crew <meeting>"));
    let r = bob.get("/cal/?view=radial&z=year&y=2026&off=0").await;
    assert_eq!(zoom_labels(&r.body)[10], "November 2026: no events");
}

#[tokio::test]
async fn a_monthly_ritual_shows_in_every_month_of_the_year() {
    let (_, state) = Client::new().await;
    let mut root = member(&state, "root");
    let body = r#"{"project":"savannah-underground","title":"Moon walk","starts_at":"2026-01-15T21:00:00Z","type":"ritual","recurrence":"monthly","visibility":"public"}"#;
    let r = root
        .send(
            axum::http::Request::builder()
                .method("POST")
                .uri("/api/cal/event")
                .header("content-type", "application/json"),
            axum::body::Body::from(body),
        )
        .await;
    assert!(r.status.is_success(), "{} {}", r.status, r.body);
    let mut bob = member(&state, "bob");
    let r = bob.get("/cal/?view=radial&z=year&y=2026&off=0").await;
    let labels = zoom_labels(&r.body);
    assert!(
        labels.iter().all(|l| l.ends_with(": 1 event")),
        "{labels:?}"
    );
}

#[tokio::test]
async fn odd_parameters_fall_back_instead_of_failing() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    for q in [
        "z=nonsense&y=abc&off=99999",
        "z=day&y=2026&m=2&d=31",
        "z=week&y=0&m=13&d=0&off=-99999",
        "z=month&y=99999",
    ] {
        let r = bob.get(&format!("/cal/?view=radial&{q}")).await;
        assert_eq!(r.status, StatusCode::OK, "{q}");
        assert!(r.body.contains("<svg class=\"rv\""), "{q}");
        assert!(!r.body.contains("NaN"), "{q}");
    }
    let r = bob.get("/cal/?view=radial&z=nonsense&off=99999").await;
    assert!(r.body.contains("UTC+14:00"));
    assert_eq!(zoom_labels(&r.body).len(), 12);
    // Feb 31 is held to Feb 28.
    let r = bob
        .get("/cal/?view=radial&z=day&y=2026&m=2&d=31&off=0")
        .await;
    assert!(r.body.contains("Saturday February 28, 2026"), "{}", r.body);
}

#[tokio::test]
async fn month_and_list_link_to_the_radial_view() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/cal/?view=month&y=2026&m=11").await;
    assert!(
        r.body
            .contains("href=\"/cal/?view=radial&z=month&y=2026&m=11\">radial</a>")
    );
    let r = bob.get("/cal/?view=list").await;
    assert!(r.body.contains("href=\"/cal/?view=radial\">radial</a>"));
}

#[tokio::test]
async fn signed_out_is_sent_to_sign_in() {
    let (_, state) = Client::new().await;
    let mut anon = Client::on(&state);
    anon.host = COOP.into();
    let r = anon.get("/cal/?view=radial").await;
    assert!(!r.body.contains("<svg class=\"rv\""));
    assert!(r.body.contains("/cal/login"), "{}", r.body);
}
