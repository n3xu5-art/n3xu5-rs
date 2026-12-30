//! A member's private calendar feed link (`/cal/me/<link>.ics`) is stored only as its SHA-256,
//! like sessions and draft links: shown once when made, and a copy of the database opens no one's
//! feed (audit 2026-11-11, D-57 finding 2, fixed 12-16). Links stored before that are hashed at
//! startup and keep working.

mod common;

use axum::http::{StatusCode, header};
use common::*;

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

    // No link yet: the page leads to where one is made and shows none.
    let page = alice.get("/cal/?view=list").await;
    assert!(page.body.contains("href=\"/share/feed/me\""));
    assert!(!page.body.contains("Your private feed is on"));
    assert!(!page.body.contains("/cal/me/"), "{}", page.body);

    // Making it asks first, then shows it on that answer, uncached.
    let asked = alice
        .post("/share/feed/me", &[("do", "link"), ("label", "phone")])
        .await;
    assert!(
        asked
            .body
            .contains("every event you can see, private ones too"),
        "{}",
        asked.body
    );
    let made = share(
        &mut alice,
        "feed/me",
        &[("do", "link"), ("label", "phone"), ("days", "365")],
    )
    .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!(made.headers[header::CACHE_CONTROL], "no-store");
    let link = cap(&made.body, r"/cal/me/([a-z2-7]{26})\.ics");
    assert!(made.body.contains("shown only this once"));

    // The database holds its SHA-256, never the link.
    let db = state.db().await;
    let kept: Vec<String> =
        sqlx::query_scalar("SELECT secret_hash FROM shares WHERE object_kind = 'feed'")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(kept, vec![n3xu5_web::session::sha256_hex(&link)]);

    // The link works; the stored value doesn't.
    let mut anon = Client::on(&state);
    anon.host = COOP.into();
    let ics = anon.get(&format!("/cal/me/{link}.ics")).await;
    assert_eq!(ics.status, StatusCode::OK, "{}", ics.body);
    assert!(ics.body.starts_with("BEGIN:VCALENDAR"), "{}", ics.body);
    assert_eq!(
        anon.get(&format!("/cal/me/{}.ics", kept[0])).await.status,
        StatusCode::NOT_FOUND
    );

    // Afterwards the pages say it's on but can't show it again.
    let page = alice.get("/cal/?view=list").await;
    assert!(page.body.contains("Your private feed is on"));
    assert!(!page.body.contains(&link), "{}", page.body);
    let sheet = alice.get("/share/feed/me").await;
    assert!(sheet.body.contains("phone"), "{}", sheet.body);
    assert!(!sheet.body.contains(&link), "{}", sheet.body);

    // A second one works beside it; stopping the first leaves the second alone.
    let second = feed_link(&mut alice).await;
    let first = cap(&sheet.body, r#"name="share" value="([0-9.]+)""#);
    alice
        .post("/share/feed/me", &[("do", "stop"), ("share", &first)])
        .await;
    for (l, want) in [(&link, StatusCode::NOT_FOUND), (&second, StatusCode::OK)] {
        assert_eq!(anon.get(&format!("/cal/me/{l}.ics")).await.status, want);
    }

    // "New link instead" swaps one: the old stops as the new one starts.
    let sheet = alice.get("/share/feed/me").await;
    let old = cap(&sheet.body, r#"name="instead" value="([0-9.]+)""#);
    let made = share(&mut alice, "feed/me", &[("do", "link"), ("instead", &old)]).await;
    let third = cap(&made.body, r"/cal/me/([a-z2-7]{26})\.ics");
    for (l, want) in [(&second, StatusCode::NOT_FOUND), (&third, StatusCode::OK)] {
        assert_eq!(anon.get(&format!("/cal/me/{l}.ics")).await.status, want);
    }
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
    let link = feed_link(&mut alice).await;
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
