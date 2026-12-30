//! Drive's folders (`docs/design/DRIVE.md`): a member's tree, what can move where, what the
//! trash does to a folder, and that nothing crosses between members.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use serde_json::{Value, json};

const NAME: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

async fn folder(c: &mut Client, parent: Value) -> i64 {
    let (status, body) = api_post(
        c,
        "/api/drive/folders",
        json!({"parent_id": parent, "name_ct": NAME}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["id"].as_i64().unwrap()
}

async fn upload(c: &mut Client, folder: Option<i64>) -> i64 {
    let q = folder.map_or(String::new(), |f| format!("&folder={f}"));
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/files?name={NAME}{q}"))
        .header("origin", format!("https://{COOP}"));
    let res = c.send(req, Body::from(vec![7u8; 32])).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    serde_json::from_str::<Value>(&res.body).unwrap()["id"]
        .as_i64()
        .unwrap()
}

async fn list(c: &mut Client) -> Value {
    serde_json::from_str(&c.get("/api/drive/list").await.body).unwrap()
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
async fn folders_nest_and_files_land_in_them() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, Value::Null).await;
    let inner = folder(&mut bob, json!(top)).await;
    let file = upload(&mut bob, Some(inner)).await;

    let l = list(&mut bob).await;
    assert_eq!(find(&l, "folders", inner)["parent_id"], top);
    assert_eq!(find(&l, "files", file)["folder_id"], inner);
}

#[tokio::test]
async fn nothing_crosses_between_members() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let top = folder(&mut bob, Value::Null).await;
    let file = upload(&mut bob, Some(top)).await;

    let new = json!({"parent_id": top, "name_ct": NAME});
    assert_eq!(
        api_post(&mut alice, "/api/drive/folders", new).await.0,
        StatusCode::NOT_FOUND
    );
    let rename = json!({"kind": "folder", "id": top, "name_ct": NAME});
    assert_eq!(
        api_post(&mut alice, "/api/drive/rename", rename).await.0,
        StatusCode::NOT_FOUND
    );
    let moved = json!({"kind": "file", "id": file, "folder_id": null});
    assert_eq!(
        api_post(&mut alice, "/api/drive/move", moved).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api_post(&mut alice, "/api/drive/trash", json!({"id": top}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api_post(&mut alice, "/api/drive/purge", json!({"id": top}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Into someone else's folder, either.
    let mine = upload(&mut alice, None).await;
    let into = json!({"kind": "file", "id": mine, "folder_id": top});
    assert_eq!(
        api_post(&mut alice, "/api/drive/move", into).await.0,
        StatusCode::NOT_FOUND
    );
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/files?name={NAME}&folder={top}"))
        .header("origin", format!("https://{COOP}"));
    let res = alice.send(req, Body::from(vec![7u8; 32])).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert!(
        list(&mut alice).await["folders"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

/// The callers never write a folder id that isn't the owner's, but if one ever were, a folder's
/// trash, restore and purge still reach only its owner's files (critique 2026-12-20, ruling 2).
#[tokio::test]
async fn a_file_pointed_into_someone_elses_folder_is_left_alone() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");
    let top = folder(&mut bob, Value::Null).await;
    let hers = upload(&mut alice, None).await;
    sqlx::query("UPDATE user_files SET folder_id = ? WHERE id = ?")
        .bind(top)
        .bind(hers)
        .execute(&state.db().await)
        .await
        .unwrap();
    let live = |l: &Value| find(l, "files", hers)["deleted_at"].is_null();

    assert_eq!(
        api_post(&mut bob, "/api/drive/trash", json!({"id": top}))
            .await
            .0,
        StatusCode::OK
    );
    assert!(live(&list(&mut alice).await));

    // Trashed on her side too, at the same moment, so a restore by timestamp would match it.
    let when: i64 = sqlx::query_scalar("SELECT deleted_at FROM drive_folders WHERE id = ?")
        .bind(top)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    sqlx::query("UPDATE user_files SET deleted_at = ? WHERE id = ?")
        .bind(when)
        .bind(hers)
        .execute(&state.db().await)
        .await
        .unwrap();
    let body = json!({"kind": "folder", "id": top});
    assert_eq!(
        api_post(&mut bob, "/api/drive/trash", json!({"id": top}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api_post(&mut bob, "/api/drive/restore", body).await.0,
        StatusCode::OK
    );
    assert!(!live(&list(&mut alice).await));

    api_post(&mut bob, "/api/drive/trash", json!({"id": top})).await;
    assert_eq!(
        api_post(&mut bob, "/api/drive/purge", json!({"id": top}))
            .await
            .0,
        StatusCode::OK
    );
    let l = list(&mut alice).await;
    assert!(find(&l, "files", hers)["deleted_at"].is_i64(), "{l}");
}

#[tokio::test]
async fn a_folder_cant_move_inside_itself() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, Value::Null).await;
    let inner = folder(&mut bob, json!(top)).await;
    for dest in [top, inner] {
        let body = json!({"kind": "folder", "id": top, "folder_id": dest});
        assert_eq!(
            api_post(&mut bob, "/api/drive/move", body).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let out = json!({"kind": "folder", "id": inner, "folder_id": null});
    assert_eq!(
        api_post(&mut bob, "/api/drive/move", out).await.0,
        StatusCode::OK
    );
    assert_eq!(
        find(&list(&mut bob).await, "folders", inner)["parent_id"],
        Value::Null
    );
}

#[tokio::test]
async fn trash_takes_a_folders_contents_and_restore_brings_back_only_those() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, Value::Null).await;
    let inner = folder(&mut bob, json!(top)).await;
    let kept = upload(&mut bob, Some(inner)).await;
    let earlier = upload(&mut bob, Some(top)).await;
    // Trashed on its own first, and a second earlier by the clock.
    assert_eq!(
        api_post(&mut bob, "/api/files/del", json!({"id": earlier}))
            .await
            .0,
        StatusCode::OK
    );
    sqlx::query("UPDATE user_files SET deleted_at = deleted_at - 5 WHERE id = ?")
        .bind(earlier)
        .execute(&state.db().await)
        .await
        .unwrap();

    assert_eq!(
        api_post(&mut bob, "/api/drive/trash", json!({"id": top}))
            .await
            .0,
        StatusCode::OK
    );
    let l = list(&mut bob).await;
    assert!(find(&l, "folders", inner)["deleted_at"].is_i64());
    assert!(find(&l, "files", kept)["deleted_at"].is_i64());

    let body = json!({"kind": "folder", "id": top});
    assert_eq!(
        api_post(&mut bob, "/api/drive/restore", body).await.0,
        StatusCode::OK
    );
    let l = list(&mut bob).await;
    assert!(find(&l, "folders", inner)["deleted_at"].is_null());
    assert!(find(&l, "files", kept)["deleted_at"].is_null());
    assert!(find(&l, "files", earlier)["deleted_at"].is_i64());
}

#[tokio::test]
async fn a_file_restored_from_a_trashed_folder_comes_back_to_the_root() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, Value::Null).await;
    let file = upload(&mut bob, Some(top)).await;
    api_post(&mut bob, "/api/drive/trash", json!({"id": top})).await;

    let body = json!({"kind": "file", "id": file});
    assert_eq!(
        api_post(&mut bob, "/api/drive/restore", body).await.0,
        StatusCode::OK
    );
    let l = list(&mut bob).await;
    assert!(find(&l, "files", file)["deleted_at"].is_null());
    assert_eq!(find(&l, "files", file)["folder_id"], Value::Null);
}

#[tokio::test]
async fn purging_a_folder_deletes_what_is_in_it_and_frees_the_space() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, Value::Null).await;
    let inner = folder(&mut bob, json!(top)).await;
    upload(&mut bob, Some(inner)).await;
    // Not while it's live.
    assert_eq!(
        api_post(&mut bob, "/api/drive/purge", json!({"id": top}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    api_post(&mut bob, "/api/drive/trash", json!({"id": top})).await;
    assert_eq!(
        api_post(&mut bob, "/api/drive/purge", json!({"id": top}))
            .await
            .0,
        StatusCode::OK
    );
    let l = list(&mut bob).await;
    assert!(l["folders"].as_array().unwrap().is_empty(), "{l}");
    assert!(l["files"].as_array().unwrap().is_empty(), "{l}");
    assert_eq!(l["used"], 0);
}

#[tokio::test]
async fn emptying_the_trash_takes_folders_too() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let top = folder(&mut bob, Value::Null).await;
    api_post(&mut bob, "/api/drive/trash", json!({"id": top})).await;
    api_post(&mut bob, "/api/files/purge", json!({"all": true})).await;
    assert!(
        list(&mut bob).await["folders"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn the_page_needs_a_session() {
    let (_, state) = Client::new().await;
    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    assert!(!nobody.get("/drive").await.body.contains("id=\"drive\""));
    let page = member(&state, "bob").get("/drive").await.body;
    assert!(
        page.contains("/drive.mjs") || page.contains("in-browser decryption"),
        "{page}"
    );
}

/// A size reads the same in the browser as in the app, which uses the Rust one.
#[test]
fn a_size_reads_the_same_in_the_scripts() {
    let sizes: Vec<i64> = (0..46)
        .flat_map(|n| [-1, 0, 1].map(|by| (1_i64 << n) + by))
        .chain([
            999,
            248_000,
            1_048_063,
            1_048_064,
            12_300_000,
            1_073_689_395,
            2_000_000_000_000,
        ])
        .collect();
    let script = "return a.sizes.map(t.size)";
    let args = serde_json::json!({ "sizes": sizes });
    let theirs = common::node::browser("shared.mjs", script, &args, "UTC");
    let ours: Vec<String> = sizes.iter().map(|&b| n3xu5_core::words::size(b)).collect();
    assert_eq!(theirs, serde_json::json!(ours));
}
