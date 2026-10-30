//! The admin levers added in the review round (Nova, 2026-10-30): the member directory with
//! disable/enable and "sign out everywhere", and the invite list with revoke.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::state::AppState;

fn on_coop(state: &AppState, session: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), session.into());
    c
}

async fn id_of(state: &AppState, handle: &str) -> String {
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    id.to_string()
}

async fn signed_in(state: &AppState, handle: &str) -> bool {
    !on_coop(state, handle)
        .get("/account")
        .await
        .body
        .contains("href=\"/account/login\"")
}

#[tokio::test]
async fn the_directory_disables_and_signs_out() {
    let (_, state) = Client::new().await;
    let mut root = on_coop(&state, "root");
    let page = root.get("/admin/members").await;
    assert_eq!(page.status, StatusCode::OK);
    for h in ["alice", "bob", "carol", "dana", "root"] {
        assert!(page.body.contains(&format!("<strong>{h}</strong>")), "{h}");
    }
    assert!(page.body.contains("alice@n3xu5.art"), "crew address shown");
    assert!(
        !page.body.contains("pass_hash") && !page.body.contains("$argon2"),
        "no secrets"
    );
    assert_eq!(
        on_coop(&state, "bob").get("/admin/members").await.status,
        StatusCode::FORBIDDEN
    );

    // Sign out everywhere: the session goes, the account stays usable.
    let bob = id_of(&state, "bob").await;
    assert!(signed_in(&state, "bob").await);
    let r = root
        .post("/admin/members/act", &[("id", &bob), ("action", "signout")])
        .await;
    assert!(r.location.unwrap().contains("bob%3A%201%20session%20ended"));
    assert!(!signed_in(&state, "bob").await);

    // Disable: every sign-in refused until enabled again.
    let alice = id_of(&state, "alice").await;
    root.post(
        "/admin/members/act",
        &[("id", &alice), ("action", "disable")],
    )
    .await;
    assert!(!signed_in(&state, "alice").await, "the session is gone");
    let disabled: i64 = sqlx::query_scalar("SELECT disabled FROM users WHERE handle = 'alice'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(disabled, 1);
    assert!(
        root.get("/admin/members")
            .await
            .body
            .contains("<span class=\"err\">disabled</span>")
    );
    root.post(
        "/admin/members/act",
        &[("id", &alice), ("action", "enable")],
    )
    .await;
    let disabled: i64 = sqlx::query_scalar("SELECT disabled FROM users WHERE handle = 'alice'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(disabled, 0);

    // Not yourself.
    let me = id_of(&state, "root").await;
    let r = root
        .post("/admin/members/act", &[("id", &me), ("action", "disable")])
        .await;
    assert!(r.location.unwrap().contains("can't%20disable%20yourself"));
}

#[tokio::test]
async fn invites_are_listed_and_revocable() {
    let (_, state) = Client::new().await;
    let mut root = on_coop(&state, "root");
    assert!(
        root.get("/admin/invites")
            .await
            .body
            .contains("no invites yet")
    );
    for _ in 0..2 {
        root.post("/auth/invite", &[("role", "user"), ("scope", "zines:read")])
            .await;
    }
    let page = root.get("/admin/invites").await;
    assert!(page.body.contains("2 open · 2 in all"), "{}", page.body);
    assert!(page.body.contains("zines:read"));

    let rowid: i64 = sqlx::query_scalar("SELECT rowid FROM invites ORDER BY rowid LIMIT 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let r = root
        .post("/admin/invites/revoke", &[("id", &rowid.to_string())])
        .await;
    assert!(r.location.unwrap().contains("invite%20revoked"));
    let again = root
        .post("/admin/invites/revoke", &[("id", &rowid.to_string())])
        .await;
    assert!(again.location.unwrap().contains("isn't%20open"));
    let page = root.get("/admin/invites").await;
    assert!(page.body.contains("1 open · 2 in all") && page.body.contains("expired"));
}
