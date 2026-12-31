//! The pass of the swarm (`apps/member_pass.rs`, docs/design/SWARM.md §16.2).

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_swarm_base::pass;
use serde_json::{Value, json};

const PASS: &str = "/api/member-pass";
const SECRET: &[u8] = b"a secret of 32 bytes, for a test";

async fn world(tail: &str) -> n3xu5_web::state::AppState {
    Client::with_tables(tail).await.1
}

async fn ask(state: &n3xu5_web::state::AppState, who: &str) -> Value {
    let mut c = member(state, who);
    let r = c.get(PASS).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers["cache-control"], "no-store");
    serde_json::from_str(&r.body).unwrap()
}

#[tokio::test]
async fn all_members_get_the_same_pass_and_nobody_else_gets_one() {
    let key = std::env::temp_dir().join(format!("n3xu5-pass-key-{}", std::process::id()));
    std::fs::write(&key, SECRET).unwrap();
    let id = "ab".repeat(32);
    let config =
        format!("[swarm]\npass_key = {key:?}\nmeet = \"203.0.113.7:4443\"\nmeet_id = \"{id}\"\n");
    let state = world(&config).await;
    std::fs::remove_file(&key).unwrap();
    let before = everything(&state).await;
    let bob = ask(&state, "bob").await;
    assert!(
        everything(&state).await == before,
        "the server keeps nothing about it"
    );
    let mine = bob["pass"].as_str().unwrap();
    assert!(pass::is_good(SECRET, mine, unix_now() as i64));
    assert_eq!(bob["meet"], json!({ "at": "203.0.113.7:4443", "id": id }));
    assert_eq!(ask(&state, "alice").await, bob);

    let mut c = Client::on(&state);
    c.host = COOP.into();
    assert_eq!(c.get(PASS).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn while_the_swarm_is_off_the_answer_is_null() {
    assert_eq!(ask(&world("").await, "bob").await, Value::Null);
}
