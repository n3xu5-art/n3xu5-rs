//! RS-108: calendar text is bounded — title and location at most 200 characters, description
//! at the guest-message limit, each counted like JavaScript counts length (UTF-16 units).

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;

fn member(state: &n3xu5_web::state::AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

const TITLE_LONG_MSG: &str = "that title is too long (200 characters at most)";
const STARTS: &str = "2026-11-01T09:30";

#[tokio::test]
async fn the_form_create_refuses_an_over_long_title_and_keeps_a_200_one() {
    let (_, state) = Client::new().await;
    let mut root = member(&state, "root");

    let long = "x".repeat(201);
    let r = root
        .post(
            "/cal/event",
            &[
                ("project", "savannah-underground"),
                ("title", &long),
                ("starts_at", STARTS),
            ],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains(TITLE_LONG_MSG), "{}", r.body);

    let ok = "x".repeat(200);
    let r = root
        .post(
            "/cal/event",
            &[
                ("project", "savannah-underground"),
                ("title", &ok),
                ("starts_at", STARTS),
            ],
        )
        .await;
    assert_ne!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(!r.body.contains("too long"), "{}", r.body);
}

#[tokio::test]
async fn the_api_create_refuses_an_over_long_title() {
    let (_, state) = Client::new().await;
    let mut root = member(&state, "root");

    let long = "x".repeat(201);
    let body =
        format!(r#"{{"project":"savannah-underground","title":"{long}","starts_at":"{STARTS}"}}"#);
    let r = root
        .send(
            Request::post("/api/cal/event").header("content-type", "application/json"),
            Body::from(body),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.body, format!(r#"{{"error":"{TITLE_LONG_MSG}"}}"#));
}

#[tokio::test]
async fn the_api_update_refuses_an_over_long_title_and_keeps_a_200_one() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by)
         VALUES ('savannah-underground', 'a test event', 1794000000, 'crew', 'bounds-uid',
                 (SELECT id FROM users WHERE handle = 'root'))
         RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();

    let mut root = member(&state, "root");
    let long = "x".repeat(201);
    let body = format!(r#"{{"id":{id},"title":"{long}"}}"#);
    let r = root
        .send(
            Request::put("/api/cal/event").header("content-type", "application/json"),
            Body::from(body),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.body, format!(r#"{{"error":"{TITLE_LONG_MSG}"}}"#));

    let ok = "x".repeat(200);
    let body = format!(r#"{{"id":{id},"title":"{ok}"}}"#);
    let r = root
        .send(
            Request::put("/api/cal/event").header("content-type", "application/json"),
            Body::from(body),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let title: String = sqlx::query_scalar("SELECT title FROM events WHERE id = ?")
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(title, ok);
}
