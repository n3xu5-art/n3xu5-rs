//! `/cal/change`: a member changes and deletes their events with plain forms, and nobody else's.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;

async fn post(c: &mut Client, path: &str, origin: &str, form: &str) -> Res {
    c.send(
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("origin", origin),
        Body::from(form.to_string()),
    )
    .await
}
const OURS: &str = "https://n3xu5.art";

type Row = (String, i64, Option<i64>, Option<String>, String, String);
async fn event(state: &AppState, id: i64) -> Option<Row> {
    sqlx::query_as(
        "SELECT title, starts_at, ends_at, recurrence, location, visibility FROM events WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db().await)
    .await
    .unwrap()
}

/// An event that repeats, made with the page's own form.
async fn made(state: &AppState, c: &mut Client) -> i64 {
    let page = c.get("/cal/?view=list").await.body;
    let own = cap(&page, r#"<option value="(me:\d+)" selected>just me"#);
    let form = format!(
        "project={own}&title=Tea+%3Ccake&starts_at=2027-03-04T17:00:00.000Z&ends_at=2027-03-04T18:00&recurrence=weekly&location=Home"
    );
    let r = post(c, "/cal/event", OURS, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    sqlx::query_scalar("SELECT MAX(id) FROM events")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_member_changes_and_deletes_their_own_event() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let id = made(&state, &mut alice).await;
    let row = event(&state, id).await.unwrap();
    assert_eq!(row.1, 1_804_179_600);
    assert_eq!(row.3.as_deref(), Some("weekly"));

    let list = alice.get("/cal/?view=list&y=2027&m=3").await.body;
    assert!(list.contains(&format!("href=\"/cal/change?id={id}\"")));
    let page = alice.get(&format!("/cal/change?id={id}")).await.body;
    for there in [
        "value=\"Tea <cake\"",
        "value=\"2027-03-04T17:00\" data-unix=\"1804179600\"",
        "value=\"2027-03-04T18:00\"",
        "<option value=\"weekly\" selected>",
        "all its repeats",
    ] {
        assert!(
            page.contains(there),
            "{there}: {}",
            page.split("<main").last().unwrap()
        );
    }

    // What the page doesn't ask about stays: who can see it is the share sheet's.
    let form = format!(
        "id={id}&title=Coffee&starts_at=2027-03-05T09:30&ends_at=&recurrence=&location=&descr=&chat_url="
    );
    let r = post(&mut alice, "/cal/change", OURS, &form).await;
    assert_eq!(
        r.location.as_deref(),
        Some("/cal/?view=list&msg=event%20changed")
    );
    let row = event(&state, id).await.unwrap();
    let want = (
        "Coffee".into(),
        1_804_239_000,
        None,
        None,
        String::new(),
        "crew".into(),
    );
    assert_eq!(row, want);

    let r = post(&mut alice, "/cal/delete", OURS, &format!("id={id}")).await;
    assert_eq!(
        r.location.as_deref(),
        Some("/cal/?view=list&msg=event%20deleted")
    );
    assert_eq!(event(&state, id).await, None);
}

#[tokio::test]
async fn nobody_else_can_even_see_that_it_is_there() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let id = made(&state, &mut alice).await;
    let before = event(&state, id).await;
    // Seeing an event is not the right to change it.
    sqlx::query("UPDATE events SET visibility = 'public' WHERE id = ?")
        .bind(id)
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = member(&state, "bob");
    let gone = bob.get("/cal/change?id=999999").await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let r = bob.get(&format!("/cal/change?id={id}")).await;
    assert_eq!((r.status, &r.body), (gone.status, &gone.body));
    let form = format!("id={id}&title=Mine&starts_at=2027-03-05T09:30");
    for path in ["/cal/change", "/cal/delete"] {
        let r = post(&mut bob, path, OURS, &form).await;
        assert_eq!((r.status, &r.body), (gone.status, &gone.body), "{path}");
        // Nor another site, in alice's own browser.
        let r = post(&mut alice, path, "https://evil.example", &form).await;
        assert!(r.status.is_client_error(), "{path}: {}", r.status);
    }
    let after = event(&state, id).await.unwrap();
    assert_eq!(Some(&after.0), before.as_ref().map(|b| &b.0));
}

#[tokio::test]
async fn a_change_that_makes_no_event_is_refused() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let id = made(&state, &mut alice).await;
    let before = event(&state, id).await;
    let long = "x".repeat(5000);
    for (title, starts) in [
        ("", "2027-03-05T09:30"),
        ("A", ""),
        ("A", "soon"),
        (long.as_str(), "2027-03-05T09:30"),
    ] {
        let form = format!("id={id}&title={title}&starts_at={starts}");
        let r = post(&mut alice, "/cal/change", OURS, &form).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{starts}");
        assert!(r.body.contains("class=\"err\""), "{}", r.body);
    }
    assert_eq!(event(&state, id).await, before);
}

/// The month shows some days of the months beside it. An event there opens the list that holds it.
#[tokio::test]
async fn an_event_in_the_grid_opens_the_list_that_holds_it() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let page = alice.get("/cal/?view=list").await.body;
    let own = cap(&page, r#"<option value="(me:\d+)" selected>just me"#);
    let form = format!("project={own}&title=Tea&starts_at=2027-01-02T17:00");
    let r = post(&mut alice, "/cal/event", OURS, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    for month in ["y=2026&m=12", "y=2027&m=1"] {
        let grid = alice.get(&format!("/cal/?{month}")).await.body;
        let to = cap(&grid, r#"<a class="de" href="([^"]+)#e\d+" title="Tea""#);
        assert_eq!(to, "/cal/?view=list&y=2027&m=1", "from {month}");
        assert!(alice.get(&to).await.body.contains("change Tea"));
    }
}
