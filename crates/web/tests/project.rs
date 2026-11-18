//! RS-25: what `scenarios/pages/project.toml` can't reach (the seed has no PGP keys): adding a
//! member with a key to a project group, and the manager's boundaries, checked in the database.

mod common;

use common::*;
use n3xu5_web::state::AppState;

const P: &str = "/project/savannah-underground";

async fn as_member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn scalar(state: &AppState, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_manager_runs_their_project_and_nothing_else() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    sqlx::query(
        "INSERT INTO grants (user_id, scope, level) SELECT id, 'crew:savannah-underground', 'manage' FROM users WHERE handle = 'alice'",
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("UPDATE users SET pgp_pubkey = 'armored' WHERE handle = 'bob'")
        .execute(&db)
        .await
        .unwrap();
    let mut alice = as_member(&state, "alice").await;

    let r = alice
        .post(
            &format!("{P}/group"),
            &[("name", "savannah-underground-crew")],
        )
        .await;
    assert!(r.body.contains("done."), "{}", r.body);
    let r = alice
        .post(
            &format!("{P}/group/member"),
            &[("handle", "bob"), ("group", "savannah-underground-crew")],
        )
        .await;
    assert!(r.body.contains("done."), "{}", r.body);
    assert!(
        r.body
            .contains("<td><strong>savannah-underground-crew</strong></td><td>bob</td>")
    );
    let r = alice
        .post(
            &format!("{P}/group/member/remove"),
            &[("handle", "bob"), ("group", "savannah-underground-crew")],
        )
        .await;
    assert!(r.body.contains("done."));
    assert_eq!(
        scalar(&state, "SELECT count(*) FROM group_members").await,
        0
    );

    // Members are crew:<project> at read or write; roles never change.
    alice
        .post(
            &format!("{P}/member"),
            &[("handle", "bob"), ("level", "write")],
        )
        .await;
    assert_eq!(
        scalar(&state, "SELECT count(*) FROM grants g JOIN users u ON u.id = g.user_id WHERE u.handle = 'bob' AND scope = 'crew:savannah-underground' AND level = 'write'").await,
        1
    );
    assert_eq!(
        scalar(
            &state,
            "SELECT count(*) FROM users WHERE handle = 'bob' AND role = 'user'"
        )
        .await,
        1
    );

    // A manager can't demote another manager: only an admin changes that.
    sqlx::query(
        "INSERT INTO grants (user_id, scope, level) SELECT id, 'crew:savannah-underground', 'manage' FROM users WHERE handle = 'dana'",
    )
    .execute(&db)
    .await
    .unwrap();
    let r = alice
        .post(
            &format!("{P}/member"),
            &[("handle", "dana"), ("level", "read")],
        )
        .await;
    assert!(
        r.body.contains("that member manages this project"),
        "{}",
        r.body
    );
    assert_eq!(
        scalar(&state, "SELECT count(*) FROM grants g JOIN users u ON u.id = g.user_id WHERE u.handle = 'dana' AND scope = 'crew:savannah-underground' AND level = 'manage'").await,
        1
    );

    // Another project's page and ops are closed to her.
    sqlx::query("INSERT INTO projects (id, name) VALUES ('zines', 'Zines')")
        .execute(&db)
        .await
        .unwrap();
    let r = alice
        .post(
            "/project/zines/member",
            &[("handle", "bob"), ("level", "read")],
        )
        .await;
    assert_eq!(r.status, axum::http::StatusCode::FORBIDDEN);
    assert_eq!(
        scalar(
            &state,
            "SELECT count(*) FROM grants WHERE scope = 'crew:zines'"
        )
        .await,
        0
    );

    // A write member isn't a manager.
    let r = as_member(&state, "bob").await.get(P).await;
    assert_eq!(r.status, axum::http::StatusCode::FORBIDDEN);
}
