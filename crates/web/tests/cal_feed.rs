//! A member's private calendar feed link (`/cal/me/<link>.ics`) is stored only as its SHA-256,
//! like sessions and draft links: shown once when made, and a copy of the database opens no one's
//! feed (audit 2026-11-11, D-57 finding 2, fixed 12-16). Links stored before that are hashed at
//! startup and keep working.

mod common;

use axum::http::{StatusCode, header};
use common::*;

fn feed_in(body: &str) -> Option<String> {
    let start = body.find("/cal/me/")? + "/cal/me/".len();
    let end = start + body[start..].find(".ics")?;
    Some(body[start..end].to_string())
}

async fn stored(state: &n3xu5_web::state::AppState, handle: &str) -> Option<String> {
    sqlx::query_scalar("SELECT cal_token FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_link_is_shown_once_and_only_its_hash_is_kept() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");

    // No link yet: the page offers to make one and shows none.
    let page = alice.get("/cal/?view=list").await;
    assert!(
        page.body.contains("make my private feed link"),
        "{}",
        page.body
    );
    assert_eq!(feed_in(&page.body), None);

    // Making it shows it on that answer, uncached.
    let made = alice.post("/cal/token?regen=1", &[]).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!(made.headers[header::CACHE_CONTROL], "no-store");
    let link = feed_in(&made.body).expect("the new link is shown");
    assert!(made.body.contains("shown only this once"));

    // The database holds its SHA-256, never the link.
    let kept = stored(&state, "alice").await.unwrap();
    assert_ne!(kept, link);
    assert_eq!(kept, n3xu5_web::session::sha256_hex(&link));

    // The link works; the stored value doesn't.
    let mut anon = Client::on(&state);
    anon.host = COOP.into();
    let ics = anon.get(&format!("/cal/me/{link}.ics")).await;
    assert_eq!(ics.status, StatusCode::OK, "{}", ics.body);
    assert!(ics.body.starts_with("BEGIN:VCALENDAR"), "{}", ics.body);
    assert_eq!(
        anon.get(&format!("/cal/me/{kept}.ics")).await.status,
        StatusCode::NOT_FOUND
    );

    // Afterwards the page says it's on but can't show it again.
    let page = alice.get("/cal/?view=list").await;
    assert_eq!(feed_in(&page.body), None, "{}", page.body);
    assert!(page.body.contains("regenerate feed link"));

    // A new one replaces it.
    let again = alice.post("/cal/token?regen=1", &[]).await;
    let link2 = feed_in(&again.body).unwrap();
    assert_ne!(link2, link);
    assert_eq!(
        anon.get(&format!("/cal/me/{link}.ics")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        anon.get(&format!("/cal/me/{link2}.ics")).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_link_stored_before_the_change_is_hashed_and_keeps_working() {
    let (_, state) = Client::new().await;
    let old = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"; // 43 chars, as idp::new_token makes
    sqlx::query("UPDATE users SET cal_token = ? WHERE handle = 'bob'")
        .bind(old)
        .execute(&state.db().await)
        .await
        .unwrap();

    let db = state.db().await;
    assert_eq!(
        n3xu5_web::apps::calendar::hash_feed_tokens(&db)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        n3xu5_web::apps::calendar::hash_feed_tokens(&db)
            .await
            .unwrap(),
        0,
        "runs once"
    );
    assert_eq!(
        stored(&state, "bob").await.unwrap(),
        n3xu5_web::session::sha256_hex(old)
    );
    let mut anon = Client::on(&state);
    anon.host = COOP.into();
    assert_eq!(
        anon.get(&format!("/cal/me/{old}.ics")).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn the_feed_carries_the_crew_events_its_owner_can_see() {
    let (_, state) = Client::new().await;
    let mut root = member(&state, "root");
    join_crew(&mut root).await;
    root.send(
        axum::http::Request::post("/auth/grant").header("content-type", "application/json"),
        axum::body::Body::from(
            r#"{"handle":"alice","scope":"crew:savannah-underground","level":"read"}"#,
        ),
    )
    .await;
    root.post(
        "/cal/event",
        &[
            ("project", "savannah-underground"),
            ("title", "Crew meeting"),
            ("starts_at", "2026-11-03T18:00"),
            ("visibility", "crew"),
        ],
    )
    .await;
    let mut alice = member(&state, "alice");
    let link = feed_in(&alice.post("/cal/token?regen=1", &[]).await.body).unwrap();
    let mut anon = Client::on(&state);
    anon.host = COOP.into();
    let ics = anon.get(&format!("/cal/me/{link}.ics")).await;
    assert_eq!(ics.status, StatusCode::OK);
    assert!(ics.body.contains("SUMMARY:Crew meeting"), "{}", ics.body);
    assert!(ics.body.contains("END:VCALENDAR"), "{}", ics.body);
}

/// The feed box lives on the list view, and `/cal` opens on the month grid, so on a phone it
/// couldn't be found (hand test 3, 12-23). The month and radial views now lead to it.
#[tokio::test]
async fn every_view_leads_to_the_feed_box() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    for path in ["/cal", "/cal/?view=month", "/cal/?view=radial"] {
        let r = alice.get(path).await;
        assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.body);
        assert!(
            r.body.contains("href=\"/cal/?view=list#feed\""),
            "{path} has no way to the feed box: {}",
            r.body
        );
    }
    let list = alice.get("/cal/?view=list").await;
    assert!(list.body.contains("id=\"feed\""), "{}", list.body);
    assert!(list.body.contains("From URL"), "{}", list.body);
}
