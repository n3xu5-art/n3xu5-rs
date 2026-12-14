//! Queue row 53: `GET /api/cal/events` carries the caller's own RSVP as `my_rsvp`, so a client
//! (the desktop app's calendar tab, RS-131) shows it without asking per event.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use serde_json::Value;

fn member(state: &n3xu5_web::state::AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn id_of(state: &n3xu5_web::state::AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn event(state: &n3xu5_web::state::AppState, title: &str, by: i64) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by)
         VALUES ('savannah-underground', ?, unixepoch() + 86400, 'public', ?, ?) RETURNING id",
    )
    .bind(title)
    .bind(format!("rsvp-{title}"))
    .bind(by)
    .fetch_one(&state.db().await)
    .await
    .unwrap()
}

async fn listed(c: &mut Client) -> Vec<Value> {
    let r = c.get("/api/cal/events").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    serde_json::from_str::<Value>(&r.body)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn mine(list: &[Value], id: i64) -> Value {
    list.iter()
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("event {id} not listed"))["my_rsvp"]
        .clone()
}

#[tokio::test]
async fn each_listed_event_says_the_callers_own_answer_and_nobody_elses() {
    let (_, state) = Client::new().await;
    let alice = id_of(&state, "alice").await;
    let bob = id_of(&state, "bob").await;
    let answered = event(&state, "answered", alice).await;
    let open = event(&state, "open", alice).await;
    // bob's answer, and a stance without an RSVP, on events alice sees.
    sqlx::query(
        "INSERT INTO event_actions (event_id, user_id, handle, rsvp) VALUES (?, ?, 'bob', 'no')",
    )
    .bind(open)
    .bind(bob)
    .execute(&state.db().await)
    .await
    .unwrap();

    let mut a = member(&state, "alice");
    let r = a
        .send(
            Request::post("/api/cal/action")
                .header("content-type", "application/json")
                .header("origin", "https://n3xu5.art"),
            Body::from(format!(r#"{{"event_id":{answered},"rsvp":"maybe"}}"#)),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    let list = listed(&mut a).await;
    assert_eq!(mine(&list, answered), "maybe");
    assert_eq!(mine(&list, open), Value::Null, "bob's answer isn't alice's");
    // The row's own columns are all still there.
    let first = list.iter().find(|e| e["id"] == answered).unwrap();
    assert_eq!(first["title"], "answered");
    assert_eq!(first["uid"], "rsvp-answered");

    // The answer changes; a stance alone leaves it unanswered.
    sqlx::query("UPDATE event_actions SET rsvp = NULL, stance = 'approve' WHERE event_id = ?")
        .bind(answered)
        .execute(&state.db().await)
        .await
        .unwrap();
    assert_eq!(mine(&listed(&mut a).await, answered), Value::Null);

    // The typed client reads it.
    let typed: Vec<n3xu5_api::cal::ListedEvent> =
        serde_json::from_str(&a.get("/api/cal/events").await.body).unwrap();
    assert!(
        typed
            .iter()
            .any(|e| e.event.id == open && e.my_rsvp.is_none())
    );
}
