//! Folders and Trash inside a shared folder (`docs/design/DRIVE.md`): who may do what, and that
//! everything from a non-member or on a board is a 404.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::Namespace;
use n3xu5_web::state::AppState;
use serde_json::{Value, json};

const NAME: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";
const WRAPPED: &str = "-----BEGIN PGP MESSAGE-----\nx\n-----END PGP MESSAGE-----\n";

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn post(c: &mut Client, path: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    let res = c.send(req, Body::from(body.to_string())).await;
    (
        res.status,
        serde_json::from_str(&res.body).unwrap_or(Value::Null),
    )
}

/// A group owned by bob with alice in it. Groups need data keys, set straight in the database.
async fn group(state: &AppState, kind: &str) -> i64 {
    sqlx::query("UPDATE users SET data_pubkey = 'x' WHERE handle IN ('alice','bob')")
        .execute(&state.db().await)
        .await
        .unwrap();
    let db = state.db().await;
    let gid = sqlx::query(
        "INSERT INTO groups (kind, owner_id, name_ct) SELECT ?, id, ? FROM users WHERE handle = 'bob'",
    )
    .bind(kind)
    .bind(NAME)
    .execute(&db)
    .await
    .unwrap()
    .last_insert_rowid();
    for (handle, role) in [("bob", "owner"), ("alice", "member")] {
        sqlx::query(
            "INSERT INTO key_group_members (group_id, user_id, role) SELECT ?, id, ? FROM users WHERE handle = ?",
        )
        .bind(gid)
        .bind(role)
        .bind(handle)
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO group_keys (group_id, version, user_id, wrapped) SELECT ?, 1, id, ? FROM users WHERE handle = ?",
        )
        .bind(gid)
        .bind(WRAPPED)
        .bind(handle)
        .execute(&db)
        .await
        .unwrap();
    }
    gid
}

async fn folder(c: &mut Client, gid: i64, parent: Value) -> i64 {
    let (status, body) = post(
        c,
        &format!("/api/groups/{gid}/folders"),
        json!({"parent_id": parent, "name_ct": NAME, "key_version": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["id"].as_i64().unwrap()
}

async fn upload(c: &mut Client, gid: i64, folder: Option<i64>) -> i64 {
    let q = folder.map_or(String::new(), |f| format!("&folder={f}"));
    let req = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/groups/{gid}/files?name={NAME}&key_version=1{q}"
        ))
        .header("origin", format!("https://{COOP}"));
    let res = c.send(req, Body::from(vec![7u8; 32])).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    serde_json::from_str::<Value>(&res.body).unwrap()["id"]
        .as_i64()
        .unwrap()
}

async fn tree(c: &mut Client, gid: i64) -> Value {
    serde_json::from_str(&c.get(&format!("/api/groups/{gid}/tree")).await.body).unwrap()
}

fn find<'a>(list: &'a Value, key: &str, id: i64) -> &'a Value {
    list[key]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == id)
        .unwrap()
}

#[tokio::test]
async fn members_share_a_tree_and_uploads_land_in_folders() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let (mut bob, mut alice) = (member(&state, "bob"), member(&state, "alice"));
    let top = folder(&mut bob, gid, Value::Null).await;
    let inner = folder(&mut alice, gid, json!(top)).await;
    let file = upload(&mut alice, gid, Some(inner)).await;
    let t = tree(&mut bob, gid).await;
    assert_eq!(find(&t, "folders", inner)["parent_id"], top);
    assert_eq!(find(&t, "files", file)["folder_id"], inner);
}

#[tokio::test]
async fn a_non_member_and_a_board_get_404_everywhere() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let board = group(&state, "board").await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, gid, Value::Null).await;
    let mut root = member(&state, "root");
    let body = json!({"kind": "folder", "id": top, "name_ct": NAME, "key_version": 1});
    for (who, g) in [(&mut root, gid), (&mut bob, board)] {
        assert_eq!(
            who.get(&format!("/api/groups/{g}/tree")).await.status,
            StatusCode::NOT_FOUND
        );
        for path in ["folders", "rename", "move", "trash", "restore", "purge"] {
            let (status, _) = post(who, &format!("/api/groups/{g}/{path}"), body.clone()).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
    }
}

#[tokio::test]
async fn items_of_another_group_are_out_of_reach() {
    let (_, state) = Client::new().await;
    let one = group(&state, "shared").await;
    let two = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, one, Value::Null).await;
    let file = upload(&mut bob, one, None).await;
    let moved = json!({"kind": "file", "id": file, "folder_id": null});
    assert_eq!(
        post(&mut bob, &format!("/api/groups/{two}/move"), moved)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let into = json!({"kind": "file", "id": upload(&mut bob, two, None).await, "folder_id": top});
    assert_eq!(
        post(&mut bob, &format!("/api/groups/{two}/move"), into)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_folder_cant_move_inside_itself() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, gid, Value::Null).await;
    let inner = folder(&mut bob, gid, json!(top)).await;
    let body = json!({"kind": "folder", "id": top, "folder_id": inner});
    assert_eq!(
        post(&mut bob, &format!("/api/groups/{gid}/move"), body)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn trash_and_restore_keep_what_was_trashed_earlier_in_the_trash() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut alice = member(&state, "alice");
    let top = folder(&mut alice, gid, Value::Null).await;
    let kept = upload(&mut alice, gid, Some(top)).await;
    let earlier = upload(&mut alice, gid, Some(top)).await;
    let path = format!("/api/groups/{gid}/trash");
    post(&mut alice, &path, json!({"kind": "file", "id": earlier})).await;
    sqlx::query("UPDATE group_files SET deleted_at = deleted_at - 5 WHERE id = ?")
        .bind(earlier)
        .execute(&state.db().await)
        .await
        .unwrap();
    post(&mut alice, &path, json!({"kind": "folder", "id": top})).await;
    assert!(find(&tree(&mut alice, gid).await, "files", kept)["deleted_at"].is_i64());

    let path = format!("/api/groups/{gid}/restore");
    let (status, _) = post(&mut alice, &path, json!({"kind": "folder", "id": top})).await;
    assert_eq!(status, StatusCode::OK);
    let t = tree(&mut alice, gid).await;
    assert!(find(&t, "files", kept)["deleted_at"].is_null());
    assert!(find(&t, "files", earlier)["deleted_at"].is_i64());
}

#[tokio::test]
async fn a_restored_file_whose_folder_is_gone_comes_back_to_the_root() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, gid, Value::Null).await;
    let file = upload(&mut bob, gid, Some(top)).await;
    post(
        &mut bob,
        &format!("/api/groups/{gid}/trash"),
        json!({"kind": "folder", "id": top}),
    )
    .await;
    post(
        &mut bob,
        &format!("/api/groups/{gid}/restore"),
        json!({"kind": "file", "id": file}),
    )
    .await;
    let t = tree(&mut bob, gid).await;
    assert!(find(&t, "files", file)["deleted_at"].is_null());
    assert_eq!(find(&t, "files", file)["folder_id"], Value::Null);
}

#[tokio::test]
async fn only_the_owner_or_uploader_deletes_forever() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let (mut bob, mut alice) = (member(&state, "bob"), member(&state, "alice"));
    let file = upload(&mut bob, gid, None).await;
    let top = folder(&mut bob, gid, Value::Null).await;
    let (trash, purge) = (
        format!("/api/groups/{gid}/trash"),
        format!("/api/groups/{gid}/purge"),
    );
    let f = json!({"kind": "file", "id": file});
    // Not while it's live.
    assert_eq!(
        post(&mut bob, &purge, f.clone()).await.0,
        StatusCode::NOT_FOUND
    );
    post(&mut alice, &trash, f.clone()).await;
    post(&mut alice, &trash, json!({"kind": "folder", "id": top})).await;
    assert_eq!(
        post(&mut alice, &purge, f.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let d = json!({"kind": "folder", "id": top});
    assert_eq!(
        post(&mut alice, &purge, d.clone()).await.0,
        StatusCode::FORBIDDEN
    );

    let key: String = sqlx::query_scalar("SELECT r2_key FROM group_files WHERE id = ?")
        .bind(file)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(post(&mut bob, &purge, f).await.0, StatusCode::OK);
    assert_eq!(post(&mut bob, &purge, d).await.0, StatusCode::OK);
    let t = tree(&mut bob, gid).await;
    assert!(t["files"].as_array().unwrap().is_empty(), "{t}");
    assert!(t["folders"].as_array().unwrap().is_empty(), "{t}");
    let k = n3xu5_store::Key::parse(&key).unwrap();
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

#[tokio::test]
async fn a_stale_key_version_is_refused() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let body = json!({"parent_id": null, "name_ct": NAME, "key_version": 9});
    assert_eq!(
        post(&mut bob, &format!("/api/groups/{gid}/folders"), body)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let top = folder(&mut bob, gid, Value::Null).await;
    let body = json!({"kind": "folder", "id": top, "name_ct": NAME, "key_version": 9});
    assert_eq!(
        post(&mut bob, &format!("/api/groups/{gid}/rename"), body)
            .await
            .0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn a_trashed_file_cant_be_read_or_saved() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let file = upload(&mut bob, gid, None).await;
    post(
        &mut bob,
        &format!("/api/groups/{gid}/trash"),
        json!({"kind": "file", "id": file}),
    )
    .await;
    assert_eq!(
        bob.get(&format!("/api/groups/{gid}/files/{file}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let req = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/groups/{gid}/files/{file}?rev=1&key_version=1"
        ))
        .header("origin", format!("https://{COOP}"));
    assert_eq!(
        bob.send(req, Body::from(vec![7u8; 32])).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn saving_after_a_key_change_keeps_the_name_readable() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let file = upload(&mut bob, gid, None).await;
    let db = state.db().await;
    sqlx::query("UPDATE groups SET key_version = 2 WHERE id = ?")
        .bind(gid)
        .execute(&db)
        .await
        .unwrap();
    let req = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/groups/{gid}/files/{file}?rev=1&key_version=2"
        ))
        .header("origin", format!("https://{COOP}"));
    assert_eq!(
        bob.send(req, Body::from(vec![7u8; 32])).await.status,
        StatusCode::OK
    );
    let t = tree(&mut bob, gid).await;
    assert_eq!(find(&t, "files", file)["key_version"], 2);
    assert_eq!(find(&t, "files", file)["name_version"], 1);
}

#[tokio::test]
async fn old_space_links_land_in_drive_or_boards() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let board = group(&state, "board").await;
    let mut bob = member(&state, "bob");
    for (from, to) in [
        (format!("/spaces/{gid}"), format!("/drive#g{gid}")),
        (format!("/spaces/{board}"), format!("/boards/{board}")),
        ("/spaces".to_string(), "/boards".to_string()),
    ] {
        assert_eq!(bob.get(&from).await.location, Some(to));
    }
    assert_eq!(
        bob.get(&format!("/boards/{board}")).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn an_upload_over_two_mib_is_accepted() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/groups/{gid}/files?name={NAME}&key_version=1"))
        .header("origin", format!("https://{COOP}"));
    let res = bob.send(req, Body::from(vec![7u8; 3 * 1024 * 1024])).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
}

#[tokio::test]
async fn a_declared_length_over_the_quota_is_refused_before_the_body() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    sqlx::query("UPDATE users SET files_quota = 100 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    // The header claims far more than the quota; only a short body is sent.
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/groups/{gid}/files?name={NAME}&key_version=1"))
        .header("origin", format!("https://{COOP}"))
        .header("content-length", "1000");
    let res = bob.send(req, Body::from(vec![7u8; 20])).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", res.body);
    assert!(res.body.contains("quota exceeded"), "{}", res.body);
    let stored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM group_files WHERE group_id = ?")
        .bind(gid)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(stored, 0, "nothing was stored");
}

#[tokio::test]
async fn the_ten_thousand_file_limit_per_group() {
    let (_, state) = Client::new().await;
    let gid = group(&state, "shared").await;
    let mut bob = member(&state, "bob");
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
         INSERT INTO group_files (group_id, key_version, r2_key, name_ct, size, uploaded_by, updated_by)
         SELECT ?, 1, 'u/' || ? || '/' || i || '.bin', 'n', 0, ?, ? FROM n",
    )
    .bind(gid)
    .bind(uid)
    .bind(uid)
    .bind(uid)
    .execute(&state.db().await)
    .await
    .unwrap();
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/groups/{gid}/files?name={NAME}&key_version=1"))
        .header("origin", format!("https://{COOP}"));
    let res = bob.send(req, Body::from(vec![7u8; 32])).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", res.body);
    assert!(
        res.body.contains("file limit reached (10,000)"),
        "{}",
        res.body
    );
}
