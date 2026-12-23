//! One answer to "who may see this event" (D-57 finding 1): public events to anyone; others to
//! the calendar's crew, the event's creator and the people it was shared with. Before, the month
//! and list pages and the private feed left out events shared with a member or made by them in a
//! calendar they've since left, and the single `.ics` and RSVP refused them, while the JSON list
//! and the connector included them.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;

async fn id_of(state: &n3xu5_web::state::AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

/// A crew-only event tomorrow in `project`, made by `by`.
async fn crew_event(
    state: &n3xu5_web::state::AppState,
    project: &str,
    title: &str,
    by: i64,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by)
         VALUES (?, ?, unixepoch() + 86400, 'crew', ?, ?) RETURNING id",
    )
    .bind(project)
    .bind(title)
    .bind(format!("access-{title}"))
    .bind(by)
    .fetch_one(&state.db().await)
    .await
    .unwrap()
}

async fn share(state: &n3xu5_web::state::AppState, event: i64, by: i64, with: i64) {
    sqlx::query("INSERT INTO calendar_shares (event_id, shared_by, shared_with) VALUES (?, ?, ?)")
        .bind(event)
        .bind(by)
        .bind(with)
        .execute(&state.db().await)
        .await
        .unwrap();
}

async fn rsvp_api(c: &mut Client, event: i64) -> StatusCode {
    c.send(
        Request::post("/api/cal/action")
            .header("content-type", "application/json")
            .header("origin", "https://n3xu5.art"),
        Body::from(format!(r#"{{"event_id":{event},"rsvp":"going"}}"#)),
    )
    .await
    .status
}

/// The member's private feed, through a link made for the purpose.
async fn feed(state: &n3xu5_web::state::AppState, c: &mut Client) -> String {
    let made = c.post("/cal/token?regen=1", &[]).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let start = made.body.find("/cal/me/").expect("a feed link") + "/cal/me/".len();
    let end = start + made.body[start..].find(".ics").unwrap();
    let mut anon = Client::on(state);
    anon.host = COOP.into();
    let r = anon
        .get(&format!("/cal/me/{}.ics", &made.body[start..end]))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body
}

#[tokio::test]
async fn an_event_shared_with_a_member_reads_the_same_everywhere() {
    let (_, state) = Client::new().await;
    let root = id_of(&state, "root").await;
    let bob = id_of(&state, "bob").await;
    let ev = crew_event(&state, "savannah-underground", "Shared supper", root).await;
    share(&state, ev, root, bob).await;

    // bob isn't crew on savannah-underground; alice, without a grant, has nothing to do with it.
    let mut b = member(&state, "bob");
    let mut c = member(&state, "alice");

    let page = b.get("/cal/?view=list").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("Shared supper"), "{}", page.body);
    assert!(
        !c.get("/cal/?view=list")
            .await
            .body
            .contains("Shared supper")
    );

    // The month grid and the radial view show it too (#62 named all three; hand test 6, 12-23).
    let (y, m): (i64, i64) = sqlx::query_as(
        "SELECT CAST(strftime('%Y', starts_at, 'unixepoch') AS INTEGER),
                CAST(strftime('%m', starts_at, 'unixepoch') AS INTEGER) FROM events WHERE id = ?",
    )
    .bind(ev)
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    for path in [
        format!("/cal/?view=month&y={y}&m={m}"),
        format!("/cal/?view=radial&z=month&y={y}&m={m}&d=1&off=0"),
    ] {
        let r = b.get(&path).await;
        assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.body);
        assert!(r.body.contains("Shared supper"), "{path}: {}", r.body);
        assert!(
            !c.get(&path).await.body.contains("Shared supper"),
            "{path} shows alice an event that isn't hers"
        );
    }

    assert_eq!(
        b.get(&format!("/cal/event/{ev}.ics")).await.status,
        StatusCode::OK
    );
    assert_eq!(
        c.get(&format!("/cal/event/{ev}.ics")).await.status,
        StatusCode::FORBIDDEN
    );

    assert_eq!(rsvp_api(&mut b, ev).await, StatusCode::OK);
    assert_eq!(rsvp_api(&mut c, ev).await, StatusCode::FORBIDDEN);
    let id = ev.to_string();
    let web = b
        .post("/cal/action", &[("event_id", &id), ("rsvp", "maybe")])
        .await;
    assert_eq!(web.status, StatusCode::SEE_OTHER, "{}", web.body);
    let web = c
        .post("/cal/action", &[("event_id", &id), ("rsvp", "maybe")])
        .await;
    assert_eq!(web.status, StatusCode::FORBIDDEN, "{}", web.body);
    let answers: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT handle, rsvp FROM event_actions WHERE event_id = ?")
            .bind(ev)
            .fetch_all(&state.db().await)
            .await
            .unwrap();
    assert_eq!(
        answers,
        vec![("bob".to_string(), Some("maybe".to_string()))],
        "bob's web answer replaced his JSON one; alice's were refused"
    );

    assert!(feed(&state, &mut b).await.contains("SUMMARY:Shared supper"));
    assert!(!feed(&state, &mut c).await.contains("SUMMARY:Shared supper"));
}

#[tokio::test]
async fn a_member_still_sees_what_they_made_in_a_calendar_they_left() {
    let (_, state) = Client::new().await;
    let bob = id_of(&state, "bob").await;
    // bob made it while crew on the bakery; he has no grant there now.
    sqlx::query("INSERT OR IGNORE INTO projects (id, name) VALUES ('bakery', 'Bakery')")
        .execute(&state.db().await)
        .await
        .unwrap();
    let ev = crew_event(&state, "bakery", "Proofing", bob).await;
    let mut b = member(&state, "bob");
    let mut a = member(&state, "alice");

    let l = b.get("/cal/?view=list").await;
    assert!(l.body.contains("Proofing"), "{}", l.body);
    assert_eq!(
        b.get(&format!("/cal/event/{ev}.ics")).await.status,
        StatusCode::OK
    );
    assert_eq!(rsvp_api(&mut b, ev).await, StatusCode::OK);
    assert!(feed(&state, &mut b).await.contains("SUMMARY:Proofing"));

    assert!(!a.get("/cal/?view=list").await.body.contains("Proofing"));
    assert_eq!(
        a.get(&format!("/cal/event/{ev}.ics")).await.status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn signed_out_only_public_events_open() {
    let (_, state) = Client::new().await;
    let root = id_of(&state, "root").await;
    let bob = id_of(&state, "bob").await;
    let ev = crew_event(&state, "savannah-underground", "Not for the street", root).await;
    share(&state, ev, root, bob).await;
    let mut anon = Client::on(&state);
    anon.host = COOP.into();
    assert_eq!(
        anon.get(&format!("/cal/event/{ev}.ics")).await.status,
        StatusCode::FORBIDDEN
    );
}
