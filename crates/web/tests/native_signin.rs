//! `POST /auth/native`: a native client trades an ID token for an API session on the co-op site.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use serde_json::json;

async fn instance() -> AppState {
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        native_client = "n3x"
        "#
    ))
    .unwrap();
    AppState::build(config).await.unwrap()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// An ID token, and the access token's row that the token endpoint writes with it.
async fn token(state: &AppState, aud: &str, exp: i64, sub: &str) -> String {
    sqlx::query(
        "INSERT OR IGNORE INTO sso_clients (rp_id, secret_hash, redirects, oidc, public)
         VALUES ('n3x', '', '[]', 1, 1)",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (lower(hex(randomblob(32))), ?, ?, 'openid', unixepoch() + 3600)",
    )
    .bind(aud)
    .bind(sub)
    .execute(&state.db().await)
    .await
    .unwrap();
    let left: Vec<u8> = sqlx::query_scalar(
        "SELECT unhex(substr(token_hash, 1, 32)) FROM oidc_tokens ORDER BY rowid DESC LIMIT 1",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    let claims = json!({
        "iss": format!("https://{HOST}"), "aud": aud, "exp": exp, "sub": sub,
        "at_hash": n3xu5_web::util::b64u(&left),
    });
    state.0.oidc.as_ref().unwrap().sign(&claims)
}

async fn trade(state: &AppState, id_token: &str) -> Res {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.send(
        Request::post("/auth/native").header("content-type", "application/json"),
        Body::from(json!({ "id_token": id_token }).to_string()),
    )
    .await
}

#[tokio::test]
async fn an_id_token_buys_an_api_session() {
    let state = instance().await;
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let r = trade(
        &state,
        &token(&state, "n3x", now() + 60, &bob.to_string()).await,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    let session = v["token"].as_str().unwrap();

    let mut c = Client::on(&state);
    c.host = COOP.into();
    let r = c
        .send(
            Request::get("/api/files").header("authorization", format!("Bearer {session}")),
            Body::empty(),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn the_wrong_client_an_old_token_or_a_forgery_gets_nothing() {
    let state = instance().await;
    let bad = [
        token(&state, "n3xu5-apex", now() + 60, "1").await,
        token(&state, "n3x", now() - 60, "1").await,
        "not.a.token".to_string(),
    ];
    for t in bad {
        assert_eq!(trade(&state, &t).await.status, StatusCode::UNAUTHORIZED);
    }
}

/// "Sign out everywhere" deletes the access token, and the ID token that came with it stops too.
#[tokio::test]
async fn an_id_token_from_before_a_sign_out_everywhere_opens_nothing() {
    let state = instance().await;
    let id_token = token(&state, "n3x", now() + 60, "1").await;
    assert_eq!(trade(&state, &id_token).await.status, StatusCode::OK);
    let mut root = Client::on(&state);
    root.host = COOP.into();
    root.jar.insert("n3xu5_session".into(), "root".into());
    let r = root
        .post("/admin/members/act", &[("id", "1"), ("action", "signout")])
        .await;
    assert!(r.location.is_some_and(|l| l.contains("ended")));
    let r = trade(&state, &id_token).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.body);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE user_id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn an_id_token_opens_nothing_once_they_may_not_use_the_client() {
    let state = instance().await;
    let db = state.db().await;
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&db)
        .await
        .unwrap();
    let id_token = token(&state, "n3x", now() + 60, &bob.to_string()).await;
    assert_eq!(trade(&state, &id_token).await.status, StatusCode::OK);
    for sql in [
        "UPDATE sso_clients SET require_scope = 'a:grant' WHERE rp_id = 'n3x'",
        "DELETE FROM sso_clients WHERE rp_id = 'n3x'",
    ] {
        sqlx::query(sql).execute(&db).await.unwrap();
        let r = trade(&state, &id_token).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{sql}");
    }
}

#[tokio::test]
async fn off_without_a_native_client() {
    let (_, state) = Client::new().await;
    let r = trade(&state, "x").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
