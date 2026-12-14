//! F2 before open sign-up (PLAN-2026-11 §2.1): one member can't reach another's data by guessing
//! ids, on any route that takes one. Each case is an attempt that must fail **and** leave the
//! victim's data as it was. Carol (a plain member) is the intruder throughout, except where a
//! role matters.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::{Key, Namespace};
use n3xu5_web::state::AppState;

/// A signed-in client for `handle`. The seed gives sessions only to alice, bob and root, so
/// carol (the intruder) gets a real one here: without it every "refused" would only mean "not
/// signed in", and prove nothing.
async fn signed_in(state: &AppState, handle: &str) -> Client {
    sqlx::query(
        "INSERT OR IGNORE INTO sessions (token_hash, user_id, stage, expires_at)
         SELECT ?, id, 'full', unixepoch() + 3600 FROM users WHERE handle = ?",
    )
    .bind(n3xu5_web::session::sha256_hex(handle))
    .bind(handle)
    .execute(&state.db().await)
    .await
    .unwrap();
    as_member(state, handle)
}

fn as_member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn json_post(c: &mut Client, path: &str, body: &str) -> Res {
    c.send(
        Request::post(path)
            .header("content-type", "application/json")
            .header("origin", "https://n3xu5.art"),
        Body::from(body.to_string()),
    )
    .await
}

async fn scalar(state: &AppState, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

fn refused(r: &Res) -> bool {
    matches!(
        r.status,
        StatusCode::NOT_FOUND | StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED
    )
}

#[tokio::test]
async fn files_belong_to_their_owner() {
    let (_, state) = Client::new().await;
    let mut bob = as_member(&state, "bob");
    let r = bob
        .send(
            Request::post("/api/files?name=AAAAAAAAAAAAAAAAAAAAAAAA")
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![9u8; 40]),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let key: String = sqlx::query_scalar("SELECT r2_key FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();

    let mut carol = signed_in(&state, "carol").await;
    assert!(
        carol.get("/api/files").await.body.contains("\"files\":["),
        "carol really is signed in"
    );
    assert!(refused(&carol.get("/api/files/dl?id=1").await), "download");
    assert!(
        !carol.get("/api/files").await.body.contains("\"id\":1"),
        "listed"
    );
    assert!(
        refused(&json_post(&mut carol, "/api/files/del", r#"{"id":1}"#).await),
        "delete"
    );
    let r = carol
        .send(
            Request::post("/api/files?name=BBBBBBBBBBBBBBBBBBBBBBBB&replace=1")
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![1u8; 40]),
        )
        .await;
    assert!(refused(&r), "overwrite");
    carol.post("/files/del", &[("id", "1")]).await;

    // Even once it's in bob's trash, carol can't restore or purge it.
    json_post(&mut bob, "/api/files/del", r#"{"id":1}"#).await;
    assert!(
        refused(&json_post(&mut carol, "/api/files/restore", r#"{"id":1}"#).await),
        "restore"
    );
    let r = json_post(&mut carol, "/api/files/purge", r#"{"id":1}"#).await;
    assert!(r.body.contains("\"purged\":0"), "purge: {}", r.body);
    carol.post("/files/trash/purge", &[("all", "1")]).await;

    assert_eq!(
        scalar(&state, "SELECT COUNT(*) FROM user_files WHERE id = 1").await,
        1
    );
    assert!(
        state
            .store()
            .await
            .get(Namespace::Files, &Key::parse(&key).unwrap())
            .await
            .unwrap()
            .is_some(),
        "bob's object is untouched"
    );
}

#[tokio::test]
async fn mail_belongs_to_its_owner() {
    let (_, state) = Client::new().await;
    let id = scalar(
        &state,
        "SELECT m.id FROM mail_objects m JOIN users u ON u.id = m.user_id WHERE u.handle = 'bob' ORDER BY m.id LIMIT 1",
    )
    .await;
    let mut carol = signed_in(&state, "carol").await;
    assert!(
        refused(&carol.get(&format!("/api/mail/obj?id={id}")).await),
        "read object"
    );
    assert!(
        refused(&carol.get(&format!("/mail/dl?id={id}")).await),
        "download"
    );
    assert!(
        !carol
            .get("/api/mail/list")
            .await
            .body
            .contains(&format!("\"id\":{id},")),
        "listed"
    );
    let before = scalar(
        &state,
        &format!("SELECT read * 10 + (deleted_at IS NOT NULL) FROM mail_objects WHERE id = {id}"),
    )
    .await;
    json_post(&mut carol, "/api/mail/read", &format!(r#"{{"id":{id}}}"#)).await;
    carol
        .post("/mail/act", &[("action", "trash"), ("id", &id.to_string())])
        .await;
    let after = scalar(
        &state,
        &format!("SELECT read * 10 + (deleted_at IS NOT NULL) FROM mail_objects WHERE id = {id}"),
    )
    .await;
    assert_eq!(before, after, "neither marked read nor trashed");
}

#[tokio::test]
async fn crew_only_events_stay_with_the_crew() {
    let (_, state) = Client::new().await;
    let alice_id = scalar(&state, "SELECT id FROM users WHERE handle = 'alice'").await;
    let ev: i64 = sqlx::query_scalar(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by)
         VALUES ('savannah-underground', 'crew only', unixepoch() + 86400, 'crew', 'iso-uid', ?) RETURNING id",
    )
    .bind(alice_id)
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    let mut carol = signed_in(&state, "carol").await;
    assert!(
        refused(&carol.get(&format!("/api/cal/event?id={ev}")).await),
        "read"
    );
    assert!(
        !carol
            .get("/api/cal/events")
            .await
            .body
            .contains("crew only"),
        "listed"
    );
    let r = carol
        .send(
            Request::put("/api/cal/event")
                .header("content-type", "application/json")
                .header("origin", "https://n3xu5.art"),
            Body::from(format!(r#"{{"id":{ev},"title":"hijacked"}}"#)),
        )
        .await;
    assert!(refused(&r), "update: {}", r.status);
    let r = carol
        .send(
            Request::delete("/api/cal/event")
                .header("content-type", "application/json")
                .header("origin", "https://n3xu5.art"),
            Body::from(format!(r#"{{"id":{ev}}}"#)),
        )
        .await;
    assert!(refused(&r), "delete: {}", r.status);
    json_post(
        &mut carol,
        "/api/cal/share",
        &format!(r#"{{"event_id":{ev},"handle":"carol"}}"#),
    )
    .await;
    assert_eq!(
        scalar(
            &state,
            &format!("SELECT COUNT(*) FROM events WHERE id = {ev} AND title = 'crew only'")
        )
        .await,
        1
    );
    assert_eq!(
        scalar(
            &state,
            &format!("SELECT COUNT(*) FROM calendar_shares WHERE event_id = {ev}")
        )
        .await,
        0,
        "can't share herself in"
    );
}

#[tokio::test]
async fn a_private_child_event_does_not_leak_through_its_public_parent() {
    let (_, state) = Client::new().await;
    let alice_id = scalar(&state, "SELECT id FROM users WHERE handle = 'alice'").await;
    let parent: i64 = sqlx::query_scalar(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by)
         VALUES ('savannah-underground', 'public parent', unixepoch() + 86400, 'public', 'iso-parent', ?) RETURNING id",
    )
    .bind(alice_id)
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO events (project, title, starts_at, visibility, uid, created_by, parent_id)
         VALUES ('savannah-underground', 'crew child', unixepoch() + 90000, 'crew', 'iso-child', ?, ?)",
    )
    .bind(alice_id)
    .bind(parent)
    .execute(&state.db().await)
    .await
    .unwrap();
    let mut carol = signed_in(&state, "carol").await;
    let r = carol.get(&format!("/api/cal/event?id={parent}")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("public parent"), "{}", r.body);
    assert!(!r.body.contains("crew child"), "{}", r.body);
}

#[tokio::test]
async fn forum_posts_are_edited_only_by_their_author() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let bob_id = scalar(&state, "SELECT id FROM users WHERE handle = 'bob'").await;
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
    let post: i64 = sqlx::query_scalar("INSERT INTO forum_posts (thread_id, author_id, author_handle, body) VALUES (?, ?, 'bob', 'original') RETURNING id")
        .bind(thread)
        .bind(bob_id)
        .fetch_one(&db)
        .await
        .unwrap();
    let mut carol = signed_in(&state, "carol").await;
    let r = carol
        .post(&format!("/board/p/{post}/edit"), &[("body", "defaced")])
        .await;
    assert!(refused(&r), "edit: {}", r.status);
    let r = carol.post(&format!("/board/p/{post}/delete"), &[]).await;
    assert!(refused(&r), "delete: {}", r.status);
    assert_eq!(
        scalar(&state, &format!("SELECT COUNT(*) FROM forum_posts WHERE id = {post} AND body = 'original' AND deleted_at IS NULL")).await,
        1
    );
}

#[tokio::test]
async fn admin_routes_and_tickets_refuse_members() {
    let (_, state) = Client::new().await;
    let mut carol = signed_in(&state, "carol").await;
    for path in ["/admin/members", "/admin/invites", "/api/admin/tickets"] {
        let r = carol.get(path).await;
        assert!(
            r.status != StatusCode::OK || !r.body.contains("<table"),
            "{path}: {} {}",
            r.status,
            r.body.chars().take(200).collect::<String>()
        );
    }
    for (path, body) in [
        (
            "/auth/grant",
            r#"{"handle":"carol","scope":"crew:x","level":"write"}"#,
        ),
        ("/auth/elevate", r#"{"handle":"carol","role":"admin"}"#),
        ("/auth/invite", r#"{"role":"crew"}"#),
    ] {
        let r = json_post(&mut carol, path, body).await;
        assert!(!r.body.contains("\"ok\":true"), "{path}: {}", r.body);
    }
    assert_eq!(
        scalar(
            &state,
            "SELECT COUNT(*) FROM users WHERE handle = 'carol' AND role = 'user'"
        )
        .await,
        1
    );
    assert_eq!(scalar(&state, "SELECT COUNT(*) FROM grants g JOIN users u ON u.id = g.user_id WHERE u.handle = 'carol'").await, 0);

    // A ticket opens only with its random token.
    let mut guest = Client::on(&state);
    guest.host = COOP.into();
    guest
        .post("/support", &[("subject", "private"), ("body", "my secret")])
        .await;
    for guess in [
        "/support/t/1",
        "/support/t/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        let r = carol.get(guess).await;
        assert!(!r.body.contains("my secret"), "{guess}");
    }
}

/// Every action behind the one shared admin check (#22) refuses a member who isn't an admin,
/// before it reads a field, and changes nothing.
#[tokio::test]
async fn each_shared_admin_check_action_refuses_a_member() {
    let (_, state) = Client::new().await;
    let groups = scalar(&state, "SELECT COUNT(*) FROM mail_groups").await;
    let projects = scalar(&state, "SELECT COUNT(*) FROM projects").await;
    let mut carol = signed_in(&state, "carol").await;
    for (path, body) in [
        ("/auth/group", r#"{"name":"zines"}"#),
        (
            "/auth/group/member",
            r#"{"group":"zines","handle":"carol"}"#,
        ),
        ("/auth/group/alias", r#"{"group":"zines","alias":"zine"}"#),
        ("/auth/elevate", r#"{"handle":"carol","role":"admin"}"#),
        ("/auth/grant/revoke", r#"{"handle":"bob","scope":"crew:x"}"#),
        (
            "/auth/email",
            r#"{"handle":"carol","address":"c@example.org"}"#,
        ),
    ] {
        let r = json_post(&mut carol, path, body).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}: {}", r.body);
    }
    // A form answers with a redirect that carries the refusal, as every admin form does.
    let r = carol
        .post("/auth/project", &[("id", "zines"), ("name", "Zines")])
        .await;
    assert_eq!(
        r.location.as_deref(),
        Some("/admin?msg=error%3A%20admin%20only"),
        "/auth/project: {} {}",
        r.status,
        r.body
    );

    assert_eq!(
        scalar(&state, "SELECT COUNT(*) FROM mail_groups").await,
        groups
    );
    assert_eq!(
        scalar(&state, "SELECT COUNT(*) FROM projects").await,
        projects
    );
    assert_eq!(
        scalar(
            &state,
            "SELECT COUNT(*) FROM users WHERE handle = 'carol' AND role = 'user'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn the_two_hundred_and_first_forum_post_in_a_day_is_refused() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let bob_id = scalar(&state, "SELECT id FROM users WHERE handle = 'bob'").await;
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
    // A minute old, so the four-second spacing check isn't what refuses the next one.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
         INSERT INTO forum_posts (thread_id, author_id, author_handle, body, created_at)
         SELECT {thread}, {bob_id}, 'bob', 'x', unixepoch() - 60 FROM n"
    )))
    .execute(&db)
    .await
    .unwrap();
    let mut bob = signed_in(&state, "bob").await;
    let r = bob
        .post(&format!("/board/t/{thread}"), &[("body", "one too many")])
        .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    assert!(r.body.contains("posted 200 times today"), "{}", r.body);
    assert_eq!(
        scalar(
            &state,
            "SELECT COUNT(*) FROM forum_posts WHERE body = 'one too many'"
        )
        .await,
        0
    );
}
