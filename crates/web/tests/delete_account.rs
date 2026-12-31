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

    // A game with a friend: bob's seat goes with him, and the game stays for the friend.
    let game = bob
        .post(
            "/games/friends",
            &[("game", "conquest.ring"), ("seats", "2")],
        )
        .await
        .location
        .unwrap();
    let mut alice = common::member(&state, "alice");
    alice.post(&game, &[("do", "join")]).await;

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
    assert_eq!(count(&state, "SELECT COUNT(*) FROM game_seats").await, 1);
    let page = alice.get(&game).await;
    assert!(!page.body.contains("bob"), "{}", page.body);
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

/// Everything bob shared, and everything shared with bob, goes with him (0038); what others share
/// between themselves stays.
#[tokio::test]
async fn no_share_outlives_the_account() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let bob = count(&state, "SELECT id FROM users WHERE handle = 'bob'").await;
    let alice = count(&state, "SELECT id FROM users WHERE handle = 'alice'").await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO projects (id, name) VALUES ('zines', 'Zines'), ('me:{bob}', 'bob');
         INSERT INTO events (id, project, title, starts_at, uid, created_by, visibility) VALUES
           (900, 'me:{bob}', 'his', 0, 'u900', {bob}, 'public'),
           (901, 'zines', 'hers', 0, 'u901', {alice}, 'public');
         INSERT INTO calendar_shares (event_id, shared_by, shared_with) VALUES
           (900, {bob}, {alice}), (901, {alice}, {bob});
         INSERT INTO grants (user_id, scope, granted_by) VALUES
           ({bob}, 'crew:zines', {alice}), ({alice}, 'crew:zines', {bob});
         UPDATE users SET cal_token = '1111111111111111111111111111111111111111111111111111111111111111'
          WHERE id = {bob};
         INSERT INTO user_pages (user_id, slug, r2_key, published) VALUES ({bob}, 'notes', 'k', 1);
         INSERT INTO sites (id, host_user, name) VALUES (20, {bob}, 'his'), (21, {alice}, 'hers');
         INSERT INTO site_versions (id, site_id, state, secret_hash, expires_at, made_by) VALUES
           (30, 20, 'draft', '2222222222222222222222222222222222222222222222222222222222222222', 9999999999, {bob}),
           (31, 21, 'draft', '3333333333333333333333333333333333333333333333333333333333333333', 9999999999, {bob});
         INSERT INTO site_people (site_id, user_id, role, invited_by) VALUES
           (20, {bob}, 'owner', NULL), (20, {alice}, 'editor', {bob}),
           (21, {alice}, 'owner', {bob}), (21, {bob}, 'editor', {alice});"
    )))
    .execute(&db)
    .await
    .unwrap();
    assert!(count(&state, "SELECT COUNT(*) FROM shares").await >= 14);

    let r = member(&state, "bob", true)
        .await
        .post("/account/delete", &[("confirm", "bob")])
        .await;
    assert!(r.body.contains("account deleted"), "{}", r.body);
    let left: Vec<String> = sqlx::query_scalar(
        "SELECT object_kind || ' ' || object_id || ' ' || grantee || ' ' || role FROM shares
          WHERE created_by IS NOT ?1 AND grantee_id IS NOT ?1 ORDER BY 1",
    )
    .bind(bob)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        left,
        [
            "calendar zines person write",
            "event 901 anyone read",
            "site 21 person manage",
            "site_version 31 link comment",
        ]
    );
    assert_eq!(count(&state, "SELECT COUNT(*) FROM shares").await, 4);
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

/// Mail to an address that a crew member had must come back, and never go to the admins (`role_mail.rs`).
#[tokio::test]
async fn all_addresses_of_a_deleted_account_are_retired() {
    let (_, state) = Client::new().await;
    sqlx::query("INSERT INTO crew_emails (address, user_id, forward_to) SELECT 'press@n3xu5.art', id, 'x@example.org' FROM users WHERE handle = 'alice'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut alice = member(&state, "alice", true).await;
    alice.post("/account/delete", &[("confirm", "alice")]).await;
    let gone = "SELECT COUNT(*) FROM deleted_handles WHERE handle IN ('alice', 'press')";
    assert_eq!(count(&state, gone).await, 2);
}
