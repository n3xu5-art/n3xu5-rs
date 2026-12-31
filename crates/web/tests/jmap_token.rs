//! The JMAP token (`docs/design/JMAP.md` §3): who can mint one, what `verify` accepts, and that
//! it reads nothing at the IdP's userinfo.

mod common;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode};
use common::*;
use n3xu5_web::jmap::token::{self, CLIENT_ID, PATH, SCOPE, TTL};
use n3xu5_web::state::AppState;

async fn mint(c: &mut Client, origin: Option<&str>) -> Res {
    let mut req = Request::post(PATH);
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    c.send(req, Body::empty()).await
}

fn bearer(tok: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {tok}")).unwrap(),
    );
    h
}

fn token_of(r: &Res) -> String {
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["expires_in"], TTL);
    v["token"].as_str().unwrap().to_string()
}

async fn user_id(state: &AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_signed_in_member_mints_a_jmap_only_token_that_verify_accepts() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let r = mint(&mut alice, Some("https://n3xu5.art")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers.get("cache-control").unwrap(), "no-store");
    let tok = token_of(&r);

    let db = state.db().await;
    let (client, scope, stored, ttl): (String, String, String, i64) = sqlx::query_as(
        "SELECT client_id, scope, token_hash, expires_at - unixepoch() FROM oidc_tokens
         WHERE client_id = ?",
    )
    .bind(CLIENT_ID)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((client.as_str(), scope.as_str()), (CLIENT_ID, SCOPE));
    assert_ne!(stored, tok, "only the hash is stored");
    assert!((TTL - 5..=TTL).contains(&ttl), "{ttl}");

    let who = token::verify(&db, &bearer(&tok)).await.unwrap();
    assert_eq!(who.map(|u| u.0), Some(user_id(&state, "alice").await));
}

#[tokio::test]
async fn minting_needs_a_session_this_origin_and_the_coop() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    for origin in [None, Some("https://office.n3xu5.art"), Some("null")] {
        let r = mint(&mut alice, origin).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{origin:?}");
    }
    let mut anon = Client::on(&state);
    anon.host = COOP.into();
    let r = mint(&mut anon, Some("https://n3xu5.art")).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // The IdP isn't the co-op: no such route there.
    let mut idp = Client::on(&state);
    idp.jar.insert("n3xu5_session".into(), "alice".into());
    let r = mint(&mut idp, Some(&format!("https://{HOST}"))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM oidc_tokens WHERE client_id = ?")
        .bind(CLIENT_ID)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 0, "nothing minted by a refused request");
}

#[tokio::test]
async fn verify_refuses_sessions_other_scopes_expired_tokens_and_disabled_members() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let mut alice = member(&state, "alice");
    let tok = token_of(&mint(&mut alice, Some("https://n3xu5.art")).await);

    // A session token, as a bearer or as a cookie, is not a JMAP token.
    assert_eq!(token::verify(&db, &bearer("alice")).await.unwrap(), None);
    let mut cookie = HeaderMap::new();
    cookie.insert("cookie", HeaderValue::from_static("n3xu5_session=alice"));
    assert_eq!(token::verify(&db, &cookie).await.unwrap(), None);
    assert_eq!(token::verify(&db, &bearer("nope")).await.unwrap(), None);

    // An OpenID token without `jmap` in its scope.
    let oid = "openid-only-token";
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (?, 'n3xu5-apex', ?, 'openid profile', unixepoch() + 600)",
    )
    .bind(n3xu5_web::session::sha256_hex(oid))
    .bind(user_id(&state, "alice").await)
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(token::verify(&db, &bearer(oid)).await.unwrap(), None);

    // Disabled, then expired.
    sqlx::query("UPDATE users SET disabled = 1 WHERE handle = 'alice'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(token::verify(&db, &bearer(&tok)).await.unwrap(), None);
    sqlx::query("UPDATE users SET disabled = 0 WHERE handle = 'alice'")
        .execute(&db)
        .await
        .unwrap();
    assert!(token::verify(&db, &bearer(&tok)).await.unwrap().is_some());
    sqlx::query("UPDATE oidc_tokens SET expires_at = unixepoch() - 1 WHERE client_id = ?")
        .bind(CLIENT_ID)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(token::verify(&db, &bearer(&tok)).await.unwrap(), None);
}

#[tokio::test]
async fn a_jmap_token_reads_nothing_at_userinfo() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let tok = token_of(&mint(&mut alice, Some("https://n3xu5.art")).await);
    let mut idp = Client::on(&state);
    let r = idp
        .send(
            Request::get("/oidc/userinfo").header("authorization", format!("Bearer {tok}")),
            Body::empty(),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.body);
    assert!(!r.body.contains("alice"), "{}", r.body);
}

#[tokio::test]
async fn a_member_holds_a_bounded_number_of_live_tokens() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    for _ in 0..n3xu5_web::limits::JmapLimits::default().max_live_tokens {
        let r = mint(&mut alice, Some("https://n3xu5.art")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    }
    let r = mint(&mut alice, Some("https://n3xu5.art")).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // Expired ones don't count.
    sqlx::query("UPDATE oidc_tokens SET expires_at = unixepoch() - 1 WHERE client_id = ?")
        .bind(CLIENT_ID)
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = mint(&mut alice, Some("https://n3xu5.art")).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn sign_out_everywhere_ends_a_jmap_token() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let mut alice = member(&state, "alice");
    let tok = token_of(&mint(&mut alice, Some("https://n3xu5.art")).await);
    assert!(token::verify(&db, &bearer(&tok)).await.unwrap().is_some());
    let id = user_id(&state, "alice").await.to_string();
    let mut root = member(&state, "root");
    root.post("/admin/members/act", &[("id", &id), ("action", "signout")])
        .await;
    assert_eq!(token::verify(&db, &bearer(&tok)).await.unwrap(), None);
}
