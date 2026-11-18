//! RS-90: the group keys JSON API (docs/design/GROUPS.md). The server stores opaque wrapped
//! strings and enforces who may do what: 404 to a non-member for everything under a group,
//! 403 for a member who isn't the owner, key versions that must exist, removals that only
//! land with a complete rekey, and saves that refuse a stale `rev`.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::Namespace;
use n3xu5_web::state::AppState;

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

/// The test data key, the one the keyless parity scenarios pin.
fn data_pubkey() -> String {
    let toml = std::fs::read_to_string(format!("{ROOT}/scenarios/pages/account-api.toml")).unwrap();
    let start = toml.find("\"data_pubkey\":\"").unwrap() + "\"data_pubkey\":\"".len();
    let end = start
        + toml[start..]
            .find("-----END PGP PUBLIC KEY BLOCK-----")
            .unwrap();
    format!("{}-----END PGP PUBLIC KEY BLOCK-----\n", &toml[start..end]).replace("\\n", "\n")
}

/// Every member gets a data key (lab-raised, set straight in the database).
async fn give_keys(state: &AppState) {
    sqlx::query("UPDATE users SET data_pubkey = ? WHERE handle IN ('alice','bob','carol','dana')")
        .bind(data_pubkey())
        .execute(&state.db().await)
        .await
        .unwrap();
    // The seed only gives alice, bob and root a session.
    for handle in ["carol", "dana"] {
        sqlx::query(
            "INSERT OR IGNORE INTO sessions (token_hash, user_id, stage, expires_at)
             SELECT ?, id, 'full', unixepoch() + 3600 FROM users WHERE handle = ?",
        )
        .bind(n3xu5_web::session::sha256_hex(handle))
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
    }
}

/// A member who hasn't opened mail or files yet, so has no keys.
async fn no_key(state: &AppState, handle: &str) {
    sqlx::query("UPDATE users SET data_pubkey = NULL WHERE handle = ?")
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
}

async fn uid(state: &AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

/// A read-only scalar, taken on a transaction so nothing is left behind.
async fn kv(state: &AppState, sql: &str) -> i64 {
    let mut tx = state.db().await.begin().await.unwrap();
    let v: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_optional(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    v.unwrap()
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

/// The browser's raw upload: no Content-Type, this site's Origin.
async fn raw_post(c: &mut Client, path: &str, bytes: &[u8]) -> Res {
    c.send(
        Request::post(path).header("origin", "https://n3xu5.art"),
        Body::from(bytes.to_vec()),
    )
    .await
}

const FILE_1: &str = r#"{"kind":"file","id":1}"#;

async fn trash_file(c: &mut Client) -> StatusCode {
    json_post(c, "/api/groups/1/trash", FILE_1).await.status
}

async fn purge_file(c: &mut Client) -> StatusCode {
    json_post(c, "/api/groups/1/purge", FILE_1).await.status
}

async fn create_group(c: &mut Client, kind: &str) -> i64 {
    let r = json_post(
        c,
        "/api/groups",
        &format!("{{\"kind\":\"{kind}\",\"name_ct\":\"NM-ABC\",\"wrapped\":\"W-v1\"}}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    cap(&r.body, r#""id":(\d+)"#).parse().unwrap()
}

/// `keys` for the current version 1, the wrapped copy the browser would have made.
fn keys_v1() -> String {
    "[{\"version\":1,\"wrapped\":\"W-new\"}]".to_string()
}

async fn add_member(owner: &mut Client, gid: i64, target: i64) -> Res {
    json_post(
        owner,
        &format!("/api/groups/{gid}/members"),
        &format!("{{\"user_id\":{target},\"keys\":{}}}", keys_v1()),
    )
    .await
}

#[tokio::test]
async fn create_and_list() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut alice = member(&state, "alice");
    let mut bob = member(&state, "bob");

    let r = json_post(
        &mut alice,
        "/api/groups",
        "{\"kind\":\"shared\",\"name_ct\":\"NM-ABC\",\"wrapped\":\"W-v1\"}",
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, "{\"id\":1}");

    let r = json_post(
        &mut alice,
        "/api/groups",
        "{\"kind\":\"board\",\"name_ct\":\"BD-XYZ\",\"wrapped\":\"W-v1\"}",
    )
    .await;
    assert_eq!(r.body, "{\"id\":2}", "{}", r.body);

    let list = alice.get("/api/groups").await;
    assert!(
        list.body.contains(
            "{\"id\":1,\"kind\":\"shared\",\"role\":\"owner\",\"name_ct\":\"NM-ABC\",\"name_version\":1,\"key_version\":1,\"keys\":[{\"version\":1,\"wrapped\":\"W-v1\"}]}"
        ),
        "{}",
        list.body
    );
    assert!(
        list.body
            .contains("{\"id\":2,\"kind\":\"board\",\"role\":\"owner\""),
        "{}",
        list.body
    );
    assert!(list.body.contains(r#"{"groups":[{"id":1"#), "{}", list.body);
    assert_eq!(bob.get("/api/groups").await.body, "{\"groups\":[]}");
}

#[tokio::test]
async fn the_creator_needs_a_data_key() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let r = json_post(
        &mut alice,
        "/api/groups",
        "{\"kind\":\"shared\",\"name_ct\":\"NM-ABC\",\"wrapped\":\"W-v1\"}",
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("no data key yet"), "{}", r.body);
}

#[tokio::test]
async fn every_route_needs_a_session() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    assert_eq!(
        nobody.get("/api/groups").await.status,
        StatusCode::UNAUTHORIZED
    );
    let r = json_post(
        &mut nobody,
        "/api/groups",
        "{\"kind\":\"shared\",\"name_ct\":\"x\",\"wrapped\":\"w\"}",
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let mut not_this_site = Client::on(&state);
    not_this_site.host = HOST.into();
    not_this_site
        .jar
        .insert("n3xu5_session".into(), "alice".into());
    assert_eq!(
        not_this_site.get("/api/groups").await.status,
        StatusCode::NOT_FOUND,
        "apps routes are for the co-op tenants"
    );
}

#[tokio::test]
async fn a_non_member_gets_404_for_everything_under_a_group() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut carol = member(&state, "carol");
    let mut bob = member(&state, "bob");
    let gid = create_group(&mut bob, "shared").await;
    // And a file and a post, for the per-item routes.
    assert_eq!(
        raw_post(
            &mut bob,
            &format!("/api/groups/{gid}/files?name=AAAAAAAAAAAAAAAAAAAAAAAA&key_version=1"),
            &[0; 32]
        )
        .await
        .status,
        StatusCode::OK
    );
    let board = create_group(&mut bob, "board").await;
    assert_eq!(
        json_post(
            &mut bob,
            &format!("/api/groups/{board}/posts"),
            "{\"body_ct\":\"T\",\"key_version\":1}"
        )
        .await
        .status,
        StatusCode::OK
    );

    for (method, path) in [
        ("GET", format!("/api/groups/{gid}")),
        ("POST", format!("/api/groups/{gid}/name")),
        ("POST", format!("/api/groups/{gid}/members")),
        ("POST", format!("/api/groups/{gid}/members/remove")),
        ("POST", format!("/api/groups/{gid}/leave")),
        ("POST", format!("/api/groups/{gid}/delete")),
        ("GET", format!("/api/groups/{gid}/files")),
        ("GET", format!("/api/groups/{gid}/files/1")),
        ("POST", format!("/api/groups/{gid}/posts")),
        ("GET", format!("/api/groups/{gid}/posts")),
        ("GET", format!("/api/groups/{board}/files")),
        ("GET", format!("/api/groups/{board}/posts")),
    ] {
        let r = if method == "GET" {
            carol.get(&path).await
        } else {
            json_post(&mut carol, &path, "{}").await
        };
        assert_eq!(
            r.status,
            StatusCode::NOT_FOUND,
            "{method} {path}: {}",
            r.body
        );
    }
}

#[tokio::test]
async fn a_member_gets_403_on_owner_only_routes() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let gid = create_group(&mut bob, "shared").await;
    let r = add_member(&mut bob, gid, uid(&state, "alice").await).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    for path in [
        format!("/api/groups/{gid}/name"),
        format!("/api/groups/{gid}/members"),
        format!("/api/groups/{gid}/members/remove"),
        format!("/api/groups/{gid}/delete"),
    ] {
        assert_eq!(
            json_post(&mut alice, &path, "{}").await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    // A plain member may leave.
    let r = json_post(&mut alice, &format!("/api/groups/{gid}/leave"), "{}").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        alice.get(&format!("/api/groups/{gid}")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn adding_someone_without_a_data_key_is_refused() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    no_key(&state, "dana").await;
    let mut bob = member(&state, "bob");
    let gid = create_group(&mut bob, "shared").await;
    let r = add_member(&mut bob, gid, uid(&state, "dana").await).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("no data key"), "{}", r.body);
    let r = add_member(&mut bob, gid, 99_999).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
}

#[tokio::test]
async fn a_second_add_conflicts() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let gid = create_group(&mut bob, "shared").await;
    let alice_id = uid(&state, "alice").await;
    assert_eq!(
        add_member(&mut bob, gid, alice_id).await.status,
        StatusCode::OK
    );
    let r = add_member(&mut bob, gid, alice_id).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
}

#[tokio::test]
async fn keys_must_be_versions_the_group_keeps() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let gid = create_group(&mut bob, "shared").await;
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members"),
        format!(
            "{{\"user_id\":{},\"keys\":[{{\"version\":7,\"wrapped\":\"W\"}}]}}",
            uid(&state, "alice").await
        )
        .as_str(),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("version"), "{}", r.body);
}

#[tokio::test]
async fn removal_rotates_only_with_a_complete_rekey() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let gid = create_group(&mut bob, "shared").await;
    let alice_id = uid(&state, "alice").await;
    let carol_id = uid(&state, "carol").await;
    assert_eq!(
        add_member(&mut bob, gid, alice_id).await.status,
        StatusCode::OK
    );
    assert_eq!(
        add_member(&mut bob, gid, carol_id).await.status,
        StatusCode::OK
    );

    // Incomplete: `rekey` covering only bob leaves everything as it was.
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members/remove"),
        &format!(
            "{{\"user_id\":{alice_id},\"rekey\":[{{\"user_id\":{alice_id},\"wrapped\":\"W2\"}}]}}"
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert_eq!(
        kv(
            &state,
            "SELECT COUNT(*) FROM key_group_members WHERE group_id = 1 AND user_id = 2"
        )
        .await,
        1,
        "nothing changed"
    );
    assert_eq!(
        kv(
            &state,
            "SELECT COUNT(*) FROM group_keys WHERE group_id = 1 AND user_id = 1"
        )
        .await,
        1,
        "alice keeps her key row"
    );
    assert_eq!(
        kv(&state, "SELECT key_version FROM groups WHERE id = 1").await,
        1
    );

    // An unknown id, or one twice, is refused too.
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members/remove"),
        &format!("{{\"user_id\":{alice_id},\"rekey\":[{{\"user_id\":{alice_id},\"wrapped\":\"W2\"}},{{\"user_id\":{alice_id},\"wrapped\":\"W2\"}}]}}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Complete: bob, carol and dana? No — bob, carol (the remaining members). Rotates to v2.
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members/remove"),
        &format!("{{\"user_id\":{alice_id},\"rekey\":[{{\"user_id\":{},\"wrapped\":\"W2bob\"}},{{\"user_id\":{carol_id},\"wrapped\":\"W2carol\"}}]}}", uid(&state, "bob").await),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        kv(&state, "SELECT key_version FROM groups WHERE id = 1").await,
        2
    );
    assert_eq!(
        kv(
            &state,
            "SELECT COUNT(*) FROM group_keys WHERE group_id = 1 AND user_id = 1"
        )
        .await,
        0,
        "the leaver's key rows go"
    );
    assert_eq!(
        kv(
            &state,
            "SELECT COUNT(*) FROM group_keys WHERE group_id = 1 AND version = 2"
        )
        .await,
        2
    );
    // The removed member is now a stranger to the group: 404, never 403.
    assert_eq!(
        alice.get(&format!("/api/groups/{gid}")).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(!alice.get("/api/groups").await.body.contains("\"id\":1"));

    // Adding someone back needs the *current* version, not just one that exists.
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members"),
        &format!("{{\"user_id\":{alice_id},\"keys\":[{{\"version\":1,\"wrapped\":\"W1\"}}]}}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let r = add_member(&mut bob, gid, alice_id).await;
    assert!(r.body.contains("current key version"), "{}", r.body);
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members"),
        &format!("{{\"user_id\":{alice_id},\"keys\":[{{\"version\":2,\"wrapped\":\"W2\"}}]}}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn the_owner_cannot_be_removed_and_cannot_leave() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let gid = create_group(&mut bob, "shared").await;
    assert_eq!(
        add_member(&mut bob, gid, uid(&state, "alice").await)
            .await
            .status,
        StatusCode::OK
    );

    let bob_id = uid(&state, "bob").await;
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members/remove"),
        &format!("{{\"user_id\":{bob_id},\"rekey\":[{{\"user_id\":2,\"wrapped\":\"W2\"}}]}}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    // And a member can't remove the owner either (owner-only route, then owner check).
    let r = json_post(
        &mut alice,
        &format!("/api/groups/{gid}/members/remove"),
        &format!("{{\"user_id\":{bob_id},\"rekey\":[]}}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);

    let r = json_post(&mut bob, &format!("/api/groups/{gid}/leave"), "{}").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("can't leave"), "{}", r.body);
}

#[tokio::test]
async fn deleting_the_group_takes_its_objects() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let gid = create_group(&mut bob, "shared").await;
    assert_eq!(
        add_member(&mut bob, gid, uid(&state, "alice").await)
            .await
            .status,
        StatusCode::OK
    );
    let r = raw_post(
        &mut alice,
        &format!("/api/groups/{gid}/files?name=AAAAAAAAAAAAAAAAAAAAAAAA&key_version=1"),
        &[1; 32],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r2key: String = sqlx::query_scalar("SELECT r2_key FROM group_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let k = n3xu5_store::Key::parse(&r2key).unwrap();
    assert!(
        state
            .store()
            .await
            .get(Namespace::Files, &k)
            .await
            .unwrap()
            .is_some()
    );

    // A member can't delete the group; the owner can.
    assert_eq!(
        json_post(&mut alice, &format!("/api/groups/{gid}/delete"), "{}")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        json_post(&mut bob, &format!("/api/groups/{gid}/delete"), "{}")
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        kv(&state, "SELECT COUNT(*) FROM groups").await,
        0,
        "rows cascade"
    );
    assert!(
        state
            .store()
            .await
            .get(Namespace::Files, &k)
            .await
            .unwrap()
            .is_none()
    );
}

async fn upload(c: &mut Client, gid: i64, key_version: i64, bytes: &[u8]) -> Res {
    raw_post(
        c,
        &format!("/api/groups/{gid}/files?name=AAAAAAAAAAAAAAAAAAAAAAAA&key_version={key_version}"),
        bytes,
    )
    .await
}

#[tokio::test]
async fn files_round_trip_under_the_current_key_version() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let gid = create_group(&mut bob, "shared").await;
    assert_eq!(
        add_member(&mut bob, gid, uid(&state, "alice").await)
            .await
            .status,
        StatusCode::OK
    );

    // A stale key_version is 409; the right one stores.
    assert_eq!(
        upload(&mut alice, gid, 3, &[1; 32]).await.status,
        StatusCode::CONFLICT
    );
    let r = upload(&mut alice, gid, 1, &[1; 32]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, "{\"ok\":true,\"id\":1}");

    // The bytes come back, with the download headers.
    let r = alice.get("/api/groups/1/files/1").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.as_bytes(), &[1u8; 32][..]);
    // Another member of the group reads it; a member of nobody doesn't.
    let mut carol = member(&state, "carol");
    assert_eq!(
        carol.get("/api/groups/1/files/1").await.status,
        StatusCode::NOT_FOUND
    );

    // Saving names the rev it started from; a stale one is 409 and changes nothing.
    let r = raw_post(
        &mut alice,
        "/api/groups/1/files/1?rev=1&key_version=1",
        &[2; 40],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, "{\"rev\":2}");
    let r = raw_post(
        &mut bob,
        "/api/groups/1/files/1?rev=1&key_version=1",
        &[3; 40],
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(r.body.contains("\"rev\":2"), "{}", r.body);
    assert_eq!(
        alice.get("/api/groups/1/files/1").await.body.as_bytes(),
        &[2u8; 40][..],
        "the stale save left the body alone"
    );
    let r = raw_post(
        &mut bob,
        "/api/groups/1/files/1?rev=2&key_version=1",
        &[3; 40],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, "{\"rev\":3}");

    // The list shows the ciphertext fields.
    let r = alice.get(&format!("/api/groups/{gid}/files")).await;
    assert!(
        r.body.contains("\"name_ct\":\"AAAAAAAAAAAAAAAAAAAAAAAA\""),
        "{}",
        r.body
    );
    assert!(r.body.contains("\"rev\":3"), "{}", r.body);
    assert!(r.body.contains("\"updated_by\":2"), "{}", r.body);

    // Deleting: the uploader or the owner, and the object goes.
    assert_eq!(trash_file(&mut bob).await, StatusCode::OK);
    assert_eq!(purge_file(&mut bob).await, StatusCode::OK);
    let key: Option<String> = sqlx::query_scalar("SELECT r2_key FROM group_files WHERE id = 1")
        .fetch_optional(&state.db().await)
        .await
        .unwrap();
    assert!(key.is_none());
}

#[tokio::test]
async fn file_delete_rules_and_409s() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let mut carol = member(&state, "carol");
    let gid = create_group(&mut bob, "shared").await;
    let _ = add_member(&mut bob, gid, uid(&state, "alice").await).await;
    let _ = add_member(&mut bob, gid, uid(&state, "carol").await).await;
    assert_eq!(
        upload(&mut alice, gid, 1, &[1; 32]).await.status,
        StatusCode::OK
    );

    // Not a member: 404. A member who isn't the uploader or the owner: 403.
    assert_eq!(
        json_post(&mut carol, "/api/groups/999/purge", FILE_1)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(trash_file(&mut carol).await, StatusCode::OK);
    assert_eq!(purge_file(&mut carol).await, StatusCode::FORBIDDEN);
    // The owner may delete anyone's upload.
    assert_eq!(purge_file(&mut bob).await, StatusCode::OK);
    // alice's save on the now-gone file is 404, as is one with no rev.
    assert_eq!(
        raw_post(
            &mut alice,
            "/api/groups/1/files/1?rev=1&key_version=1",
            &[2; 40]
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    let r = upload(&mut alice, gid, 1, &[1; 32]).await; // id 1 again: that row was deleted
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        raw_post(&mut alice, "/api/groups/1/files/1", &[2; 40])
            .await
            .status,
        StatusCode::BAD_REQUEST,
        "a save names the rev it started from"
    );
    // The uploader deletes this one.
    assert_eq!(trash_file(&mut alice).await, StatusCode::OK);
    assert_eq!(purge_file(&mut alice).await, StatusCode::OK);
}

#[tokio::test]
async fn group_files_count_against_the_owner_quota() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    sqlx::query("UPDATE users SET files_quota = 130 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let gid = create_group(&mut bob, "shared").await;
    let _ = add_member(&mut bob, gid, uid(&state, "alice").await).await;

    // The owner's own current_header files count in the same pot...
    assert_eq!(
        bob.send(
            Request::post("/api/files?name=AAAAAAAAAAAAAAAAAAAAAAAA")
                .header("origin", "https://n3xu5.art"),
            Body::from([9u8; 100].to_vec()),
        )
        .await
        .status,
        StatusCode::OK
    );
    // ... so alice's 32-byte upload that would fit alone now pushes the owner over.
    let r = upload(&mut alice, gid, 1, &[1; 32]).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    // Reaching the exact quota is fine.
    let r = upload(&mut alice, gid, 1, &[1; 30]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn boards_have_posts_and_no_files() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let board = create_group(&mut bob, "board").await;
    let _ = add_member(&mut bob, board, uid(&state, "alice").await).await;

    for path in [
        format!("/api/groups/{board}/files"),
        format!("/api/groups/{board}/files/1"),
    ] {
        assert_eq!(
            alice.get(&path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        upload(&mut alice, board, 1, &[1; 32]).await.status,
        StatusCode::NOT_FOUND,
        "no uploads either"
    );

    // A topic, then a reply, then a reply to the reply (refused: replies don't nest).
    let r = json_post(
        &mut alice,
        &format!("/api/groups/{board}/posts"),
        "{\"body_ct\":\"T-ALICE\",\"key_version\":1}",
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, "{\"id\":1}");
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{board}/posts"),
        "{\"parent_id\":1,\"body_ct\":\"R-BOB\",\"key_version\":1}",
    )
    .await;
    assert_eq!(r.body, "{\"id\":2}", "{}", r.body);
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{board}/posts"),
        "{\"parent_id\":2,\"body_ct\":\"NEST\",\"key_version\":1}",
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{board}/posts"),
        "{\"parent_id\":999,\"body_ct\":\"X\",\"key_version\":1}",
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{board}/posts"),
        "{\"parent_id\":1,\"body_ct\":\"X\",\"key_version\":9}",
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "a stale key_version is 409");

    // A member reads every post (the topics newest first, each thread oldest first).
    let r = alice.get(&format!("/api/groups/{board}/posts")).await;
    assert!(
        r.body.contains("{\"id\":1,\"parent_id\":null,\"key_version\":1,\"author_id\":1,\"author_handle\":\"alice\",\"body_ct\":\"T-ALICE\",\"created_at\":") && r.body.contains("\"reply_count\":1"),
        "{}",
        r.body
    );
    let r = alice
        .get(&format!("/api/groups/{board}/posts?topic=1"))
        .await;
    assert!(
        r.body.contains("T-ALICE") && r.body.contains("R-BOB"),
        "{}",
        r.body
    );
    assert!(r.body.contains("\"parent_id\":1"), "{}", r.body);
    // A bad topic id is refused.
    assert_eq!(
        alice
            .get(&format!("/api/groups/{board}/posts?topic=77"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Deleting: the author or the owner.
    assert_eq!(
        json_post(
            &mut alice,
            &format!("/api/groups/{board}/posts/2/delete"),
            "{}"
        )
        .await
        .status,
        StatusCode::FORBIDDEN,
        "alice's post is not this one... bob's reply; author bob or owner bob"
    );
}

#[tokio::test]
async fn shared_groups_have_no_post_routes() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let gid = create_group(&mut bob, "shared").await;
    let _ = add_member(&mut bob, gid, uid(&state, "alice").await).await;
    assert_eq!(
        alice.get(&format!("/api/groups/{gid}/posts")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        json_post(
            &mut alice,
            &format!("/api/groups/{gid}/posts"),
            "{\"body_ct\":\"X\",\"key_version\":1}"
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        json_post(
            &mut alice,
            &format!("/api/groups/{gid}/posts/1/delete"),
            "{}"
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn post_deletion_rules() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let mut carol = member(&state, "carol");
    let board = create_group(&mut bob, "board").await;
    let _ = add_member(&mut bob, board, uid(&state, "alice").await).await;
    let _ = add_member(&mut bob, board, uid(&state, "carol").await).await;
    json_post(
        &mut alice,
        &format!("/api/groups/{board}/posts"),
        "{\"body_ct\":\"T\",\"key_version\":1}",
    )
    .await;
    json_post(
        &mut bob,
        &format!("/api/groups/{board}/posts"),
        "{\"parent_id\":1,\"body_ct\":\"R\",\"key_version\":1}",
    )
    .await;

    // carol (member, neither author nor owner) is 403; a stranger's id doesn't exist.
    assert_eq!(
        json_post(
            &mut carol,
            &format!("/api/groups/{board}/posts/2/delete"),
            "{}"
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        json_post(
            &mut carol,
            &format!("/api/groups/{board}/posts/1/delete"),
            "{}"
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    // The author deletes their own reply.
    assert_eq!(
        json_post(
            &mut bob,
            &format!("/api/groups/{board}/posts/2/delete"),
            "{}"
        )
        .await
        .status,
        StatusCode::OK
    );
    // The owner can delete a post they didn't author — a topic, replies included.
    assert_eq!(
        json_post(
            &mut bob,
            &format!("/api/groups/{board}/posts"),
            "{\"parent_id\":1,\"body_ct\":\"R2\",\"key_version\":1}"
        )
        .await
        .body,
        "{\"id\":2}"
    );
    assert_eq!(
        json_post(
            &mut bob,
            &format!("/api/groups/{board}/posts/1/delete"),
            "{}"
        )
        .await
        .status,
        StatusCode::OK
    );
    assert_eq!(
        kv(&state, "SELECT COUNT(*) FROM group_posts").await,
        0,
        "the reply went with the topic"
    );
}

#[tokio::test]
async fn the_pubkey_route_serves_the_fingerprint() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    no_key(&state, "dana").await;
    let mut alice = member(&state, "alice");
    let r = alice.get("/api/groups/pubkey?handle=bob").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("\"user_id\":2"), "{}", r.body);
    assert!(r.body.contains("data_pubkey"), "{}", r.body);
    assert!(r.body.contains("\"fingerprint\":\""), "{}", r.body);
    assert!(!r.body.contains("not found"));

    // No key on file → 404; unknown handle → 404.
    let mut dana = member(&state, "dana");
    assert_eq!(
        dana.get("/api/groups/pubkey?handle=dana").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        alice.get("/api/groups/pubkey?handle=idol").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        alice.get("/api/groups/pubkey").await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_save_under_a_stale_key_is_refused_after_a_rotation() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut bob = member(&state, "bob");
    let gid = create_group(&mut bob, "shared").await;
    let alice_id = uid(&state, "alice").await;
    let bob_id = uid(&state, "bob").await;
    let r = add_member(&mut bob, gid, alice_id).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        upload(&mut bob, gid, 1, &[1; 32]).await.status,
        StatusCode::OK
    );
    let body = format!(
        "{{\"user_id\":{alice_id},\"rekey\":[{{\"user_id\":{bob_id},\"wrapped\":\"W-v2\"}}]}}"
    );
    let r = json_post(
        &mut bob,
        &format!("/api/groups/{gid}/members/remove"),
        &body,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    let stale = format!("/api/groups/{gid}/files/1?rev=1&key_version=1");
    let r = raw_post(&mut bob, &stale, &[2; 40]).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(r.body.contains("\"key_version\":2"), "{}", r.body);
    assert_eq!(
        raw_post(
            &mut bob,
            &format!("/api/groups/{gid}/files/1?rev=1"),
            &[2; 40]
        )
        .await
        .status,
        StatusCode::BAD_REQUEST,
        "a save names its key version"
    );
    let fresh = format!("/api/groups/{gid}/files/1?rev=1&key_version=2");
    let r = raw_post(&mut bob, &fresh, &[2; 40]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn a_member_owns_at_most_fifty_groups() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let alice_id = uid(&state, "alice").await;
    for _ in 0..49 {
        sqlx::query("INSERT INTO groups (kind, owner_id, name_ct) VALUES ('shared', ?, 'NM')")
            .bind(alice_id)
            .execute(&state.db().await)
            .await
            .unwrap();
    }
    let mut alice = member(&state, "alice");
    create_group(&mut alice, "shared").await;
    let r = json_post(
        &mut alice,
        "/api/groups",
        "{\"kind\":\"shared\",\"name_ct\":\"NM-ABC\",\"wrapped\":\"W-v1\"}",
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    assert!(r.body.contains("you own 50 groups"), "{}", r.body);
    let n = kv(
        &state,
        &format!("SELECT COUNT(*) FROM groups WHERE owner_id = {alice_id}"),
    )
    .await;
    assert_eq!(n, 50);
}

#[tokio::test]
async fn two_hundred_posts_a_day_then_a_wait() {
    let (_, state) = Client::new().await;
    give_keys(&state).await;
    let mut alice = member(&state, "alice");
    let board = create_group(&mut alice, "board").await;
    let alice_id = uid(&state, "alice").await;
    let fill = |at: &'static str| {
        let state = state.clone();
        async move {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
                 INSERT INTO group_posts (group_id, key_version, author_id, body_ct, created_at)
                 SELECT {board}, 1, {alice_id}, 'X', {at} FROM n"
            )))
            .execute(&state.db().await)
            .await
            .unwrap();
        }
    };
    let post = async |c: &mut Client| {
        json_post(
            c,
            &format!("/api/groups/{board}/posts"),
            "{\"body_ct\":\"T-ALICE\",\"key_version\":1}",
        )
        .await
    };

    // Two hundred from more than a day ago don't count.
    fill("unixepoch() - 90000").await;
    assert_eq!(post(&mut alice).await.status, StatusCode::OK);

    // Two hundred today do: the next is refused and not stored.
    sqlx::query("DELETE FROM group_posts WHERE body_ct = 'T-ALICE'")
        .execute(&state.db().await)
        .await
        .unwrap();
    fill("unixepoch()").await;
    let r = post(&mut alice).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    assert!(r.body.contains("posted 200 times today"), "{}", r.body);
    let n = kv(
        &state,
        "SELECT COUNT(*) FROM group_posts WHERE body_ct = 'T-ALICE'",
    )
    .await;
    assert_eq!(n, 0);
}
