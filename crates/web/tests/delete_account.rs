//! Deleting your own account (PLAN-2026-11 §1.1): everything the terms promise is removed,
//! stored objects included; forum threads stay for others; the handle is retired; it needs a
//! fresh sign-in and the handle typed back; the last admin can't.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::{Key, Namespace};
use n3xu5_web::state::AppState;

async fn member(state: &AppState, handle: &str, fresh: bool) -> Client {
    sqlx::query("UPDATE sessions SET auth_time = CASE WHEN ? THEN unixepoch() - 5 ELSE NULL END WHERE user_id = (SELECT id FROM users WHERE handle = ?)")
        .bind(fresh)
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn count(state: &AppState, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn deleting_removes_the_data_keeps_threads_and_retires_the_handle() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let mut bob = member(&state, "bob", true).await;

    // Some of bob's things: a file, a page, a forum thread with someone else's reply.
    let r = bob
        .send(
            Request::post("/api/files?name=AAAAAAAAAAAAAAAAAAAAAAAA")
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![7u8; 40]),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let file_key: String = sqlx::query_scalar("SELECT r2_key FROM user_files")
        .fetch_one(&db)
        .await
        .unwrap();
    bob.post(
        "/account/page",
        &[
            ("slug", ""),
            ("title", "hi"),
            ("format", "md"),
            ("content", "# hi"),
        ],
    )
    .await;
    let bob_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&db)
        .await
        .unwrap();
    let forum: i64 = sqlx::query_scalar(
        "INSERT INTO forum_forums (category, title) VALUES ('c', 'f') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let thread: i64 = sqlx::query_scalar("INSERT INTO forum_threads (forum_id, title, author_id, author_handle) VALUES (?, 't', ?, 'bob') RETURNING id")
        .bind(forum)
        .bind(bob_id)
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO forum_posts (thread_id, author_id, author_handle, body) VALUES (?1, ?2, 'bob', 'mine'), (?1, NULL, 'alice', 'a reply')")
        .bind(thread)
        .bind(bob_id)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO board_posts (author_id, author_handle, body_ct) VALUES (?, 'bob', 'x')",
    )
    .bind(bob_id)
    .execute(&db)
    .await
    .unwrap();
    // SN-4b: a registered mailbox and a bundle waiting in the inbox.
    sqlx::query("INSERT INTO sneakernet_mailboxes (mailbox, user_id, added_at) VALUES (?, ?, 0)")
        .bind("a".repeat(26))
        .bind(bob_id)
        .execute(&db)
        .await
        .unwrap();
    let inbox_key = Key::parse(&format!("inbox/{bob_id}/99999/{}.bundle", "b".repeat(64))).unwrap();
    state
        .store()
        .await
        .put(
            Namespace::Sneakernet,
            &inbox_key,
            axum::body::Bytes::from_static(b"sealed"),
        )
        .await
        .unwrap();

    // The wrong confirmation changes nothing.
    let r = bob.post("/account/delete", &[("confirm", "Bob")]).await;
    assert!(r.body.contains("type your handle exactly"), "{}", r.body);
    assert_eq!(
        count(&state, "SELECT COUNT(*) FROM users WHERE handle = 'bob'").await,
        1
    );

    let r = bob.post("/account/delete", &[("confirm", "bob")]).await;
    assert!(r.body.contains("account deleted"), "{}", r.body);

    assert_eq!(
        count(&state, "SELECT COUNT(*) FROM users WHERE handle = 'bob'").await,
        0
    );
    for t in ["user_files", "user_pages", "sessions", "board_posts"] {
        assert_eq!(
            count(
                &state,
                &format!(
                    "SELECT COUNT(*) FROM {t} WHERE {} = {bob_id}",
                    if t == "board_posts" {
                        "author_id"
                    } else {
                        "user_id"
                    }
                )
            )
            .await,
            0,
            "{t}"
        );
    }
    let store = state.store().await;
    assert!(
        store
            .get(Namespace::Files, &Key::parse(&file_key).unwrap())
            .await
            .unwrap()
            .is_none(),
        "the stored file is gone"
    );
    assert!(
        store
            .get(Namespace::Sneakernet, &inbox_key)
            .await
            .unwrap()
            .is_none(),
        "the Sneakernet inbox is gone"
    );
    assert_eq!(
        count(&state, "SELECT COUNT(*) FROM sneakernet_mailboxes").await,
        0
    );
    // The thread stays for alice's reply; bob's post is emptied and credited to "deleted".
    assert_eq!(
        count(
            &state,
            "SELECT COUNT(*) FROM forum_threads WHERE author_handle = 'deleted'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &state,
            "SELECT COUNT(*) FROM forum_posts WHERE author_handle = 'bob'"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &state,
            "SELECT COUNT(*) FROM forum_posts WHERE body = 'a reply'"
        )
        .await,
        1
    );
    // The old session no longer works, and the handle can't be taken again.
    assert!(!bob.get("/account").await.body.contains("account — bob"));
    assert_eq!(
        count(
            &state,
            "SELECT COUNT(*) FROM deleted_handles WHERE handle = 'BOB'"
        )
        .await,
        1
    );
    let mut idp = Client::on(&state);
    let r = idp
        .post(
            "/join",
            &[
                ("invite", "x"),
                ("handle", "bob"),
                ("password", "a long new password"),
            ],
        )
        .await;
    assert!(r.body.contains("that handle is reserved"), "{}", r.body);
}

#[tokio::test]
async fn it_needs_a_fresh_sign_in_and_the_last_admin_cannot() {
    let (_, state) = Client::new().await;
    let mut stale = member(&state, "alice", false).await;
    let r = stale.post("/account/delete", &[("confirm", "alice")]).await;
    assert!(r.body.contains("confirm it's you first"), "{}", r.body);
    assert_eq!(
        count(&state, "SELECT COUNT(*) FROM users WHERE handle = 'alice'").await,
        1
    );

    let mut root = member(&state, "root", true).await;
    let r = root.post("/account/delete", &[("confirm", "root")]).await;
    assert!(r.body.contains("you're the last admin"), "{}", r.body);
    assert_eq!(
        count(&state, "SELECT COUNT(*) FROM users WHERE handle = 'root'").await,
        1
    );
}
