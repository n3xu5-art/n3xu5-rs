//! The password split at the IdP (`docs/design/PASSWORD-SPLIT.md`): a device that derives, one
//! that can't, and the move from an old account, all reach the same account.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use n3xu5_client::split_password;
use n3xu5_web::state::AppState;

const PASSWORD: &str = "a long enough password";
const OLD_PASSWORD: &str = "correct-horse-battery";

async fn account(state: &AppState, handle: &str) -> (String, Option<String>, i64) {
    sqlx::query_as("SELECT pass_hash, auth_salt, auth_v FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn ask_salt(c: &mut Client, handle: &str) -> (StatusCode, serde_json::Value) {
    let r = c
        .send(
            Request::post("/login/salt").header("content-type", "application/json"),
            Body::from(serde_json::json!({ "handle": handle }).to_string()),
        )
        .await;
    (r.status, serde_json::from_str(&r.body).unwrap_or_default())
}

async fn join(c: &mut Client, handle: &str, password: &str, salt: &str) -> Res {
    c.post(
        "/join",
        &[
            ("handle", handle),
            ("password", password),
            ("auth_salt", salt),
        ],
    )
    .await
}

fn signed_in(r: &Res) -> bool {
    r.status == StatusCode::SEE_OTHER
}

#[tokio::test]
async fn the_salt_endpoint_is_rate_limited() {
    let (mut c, _) = Client::split_with_limit(5).await;
    for _ in 0..5 {
        assert_eq!(ask_salt(&mut c, "carol").await.0, StatusCode::OK);
    }
    let (status, body) = ask_salt(&mut c, "carol").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"], "slow down");
}

#[tokio::test]
async fn off_by_default_nothing_changes() {
    let (mut c, state) = Client::new().await;
    assert_eq!(ask_salt(&mut c, "carol").await.0, StatusCode::NOT_FOUND);
    assert!(signed_in(&c.login("carol", OLD_PASSWORD).await));
    assert_eq!(account(&state, "carol").await.2, 0);
}

#[tokio::test]
async fn an_old_account_moves_at_its_next_sign_in() {
    let (mut c, state) = Client::split().await;
    let before = account(&state, "carol").await;
    assert_eq!(before.2, 0);
    assert_eq!(ask_salt(&mut c, "carol").await.1["v"], 0);

    assert!(signed_in(&c.login("carol", OLD_PASSWORD).await));
    let (hash, salt, v) = account(&state, "carol").await;
    assert_eq!(v, 1);
    assert_ne!(hash, before.0);
    let salt = salt.unwrap();

    // Now both kinds of client reach it, and the page is told to derive.
    let mut js = Client::on(&state);
    let (_, info) = ask_salt(&mut js, "carol").await;
    assert_eq!(
        (info["v"].as_i64(), info["salt"].as_str()),
        (Some(1), Some(salt.as_str()))
    );
    let derived = split_password(OLD_PASSWORD, &salt).unwrap().auth;
    assert!(signed_in(&js.login("carol", &derived).await));
    assert!(signed_in(
        &Client::on(&state).login("carol", OLD_PASSWORD).await
    ));
    assert!(!signed_in(
        &Client::on(&state)
            .login("carol", "not the password at all")
            .await
    ));
}

#[tokio::test]
async fn a_derived_value_cant_stand_in_for_an_old_password() {
    let (mut c, state) = Client::split().await;
    let salt = STANDARD.encode([1u8; 16]);
    let derived = split_password(OLD_PASSWORD, &salt).unwrap().auth;
    assert!(!signed_in(&c.login("carol", &derived).await));
    assert_eq!(account(&state, "carol").await.2, 0, "still on the old hash");
}

#[tokio::test]
async fn after_the_date_an_old_account_looks_like_nobody_and_its_password_is_refused() {
    let (mut c, state) = Client::split_v0_closed().await;
    assert_eq!(account(&state, "carol").await.2, 0);

    // The salt answer has the same shape as a stranger's, and stays the same.
    let (status, old) = ask_salt(&mut c, "carol").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(old["v"], 1);
    let salt = old["salt"].as_str().unwrap().to_string();
    assert_eq!(STANDARD.decode(&salt).unwrap().len(), 16);
    assert_eq!(ask_salt(&mut c, "carol").await.1, old);

    // Neither the password as typed nor a value derived with that salt opens it.
    assert!(!signed_in(&c.login("carol", OLD_PASSWORD).await));
    let derived = split_password(OLD_PASSWORD, &salt).unwrap().auth;
    assert!(!signed_in(
        &Client::on(&state).login("carol", &derived).await
    ));
    assert_eq!(account(&state, "carol").await.2, 0, "nothing moved");

    // An account already on the split isn't touched by the date.
    let mut js = Client::on(&state);
    let (_, made_up) = ask_salt(&mut js, "newbie").await;
    let fresh = made_up["salt"].as_str().unwrap();
    let auth = split_password(PASSWORD, fresh).unwrap().auth;
    join(&mut js, "newbie", &auth, fresh).await;
    assert_eq!(account(&state, "newbie").await.2, 1);
    assert!(signed_in(
        &Client::on(&state).login("newbie", PASSWORD).await
    ));
}

#[tokio::test]
async fn joining_with_and_without_javascript() {
    let (mut c, state) = Client::split().await;
    let salt = STANDARD.encode([2u8; 16]);
    let derived = split_password(PASSWORD, &salt).unwrap().auth;
    join(&mut c, "withjs", &derived, &salt).await;
    let (_, stored, v) = account(&state, "withjs").await;
    assert_eq!((stored.as_deref(), v), (Some(salt.as_str()), 1));
    assert!(signed_in(
        &Client::on(&state).login("withjs", PASSWORD).await
    ));

    join(&mut Client::on(&state), "nojs", PASSWORD, "").await;
    let (_, stored, v) = account(&state, "nojs").await;
    assert_eq!(v, 1);
    let derived = split_password(PASSWORD, &stored.unwrap()).unwrap().auth;
    assert!(signed_in(&Client::on(&state).login("nojs", &derived).await));
}

#[tokio::test]
async fn a_bad_salt_is_refused_at_join() {
    let (mut c, state) = Client::split().await;
    let derived = split_password(PASSWORD, &STANDARD.encode([3u8; 16]))
        .unwrap()
        .auth;
    join(&mut c, "badsalt", &derived, "short").await;
    // The same request with a good salt does make the account, so the refusal above is the salt.
    let fine = STANDARD.encode([3u8; 16]);
    join(&mut Client::on(&state), "goodsalt", &derived, &fine).await;
    assert_eq!(account(&state, "goodsalt").await.2, 1);
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'badsalt'")
        .fetch_optional(&state.db().await)
        .await
        .unwrap();
    assert_eq!(exists, None);
}

#[tokio::test]
async fn a_made_up_salt_is_stable_and_looks_real() {
    let (mut c, _) = Client::split().await;
    let (status, first) = ask_salt(&mut c, "nobody-here").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["v"], 1);
    assert_eq!(
        STANDARD
            .decode(first["salt"].as_str().unwrap())
            .unwrap()
            .len(),
        16
    );
    assert_eq!(ask_salt(&mut c, "nobody-here").await.1, first);
    assert_ne!(
        ask_salt(&mut c, "someone-else").await.1["salt"],
        first["salt"]
    );
}

#[tokio::test]
async fn changing_a_password_after_the_move() {
    let (mut c, state) = Client::split().await;
    assert!(signed_in(&c.login("carol", OLD_PASSWORD).await));
    let salt = account(&state, "carol").await.1.unwrap();
    let current = split_password(OLD_PASSWORD, &salt).unwrap().auth;
    let fresh = STANDARD.encode([4u8; 16]);
    let next = split_password(PASSWORD, &fresh).unwrap().auth;
    c.post(
        "/password",
        &[
            ("current", current.as_str()),
            ("next", next.as_str()),
            ("confirm", next.as_str()),
            ("auth_salt", fresh.as_str()),
        ],
    )
    .await;
    assert_eq!(
        account(&state, "carol").await.1.as_deref(),
        Some(fresh.as_str())
    );
    assert!(signed_in(
        &Client::on(&state).login("carol", PASSWORD).await
    ));
    assert!(!signed_in(
        &Client::on(&state).login("carol", OLD_PASSWORD).await
    ));
}
