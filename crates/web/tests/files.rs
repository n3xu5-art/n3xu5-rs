//! RS-27: what `scenarios/pages/files.toml` can't send. The reference's own browser client
//! uploads raw ciphertext with no Content-Type, which the reference refused (`415 json only`);
//! here it's accepted from this site's Origin. Also the quota, the stored bytes round trip, and
//! deletion removing the object.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::Namespace;
use n3xu5_web::apps::uploads::Kind;
use n3xu5_web::state::AppState;

const NAME: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

async fn upload(
    c: &mut Client,
    content_type: Option<&str>,
    origin: Option<&str>,
    bytes: &[u8],
) -> Res {
    let mut req = Request::post(format!("/api/files?name={NAME}"));
    if let Some(ct) = content_type {
        req = req.header("content-type", ct);
    }
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    c.send(req, Body::from(bytes.to_vec())).await
}

#[tokio::test]
async fn the_browser_clients_raw_upload_works_from_this_site_only() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let ct: Vec<u8> = (0u8..64).collect();

    for (content_type, origin) in [
        (None, Some("https://n3xu5.art")),
        (Some("application/octet-stream"), Some("https://n3xu5.art")),
        (None, None),
    ] {
        let r = upload(&mut bob, content_type, origin, &ct).await;
        assert_eq!(
            r.status,
            StatusCode::OK,
            "{content_type:?} {origin:?}: {}",
            r.body
        );
    }
    for (content_type, origin) in [
        (None, Some("https://evil.example")),
        (
            Some("application/octet-stream"),
            Some("https://evil.example"),
        ),
        (Some("text/plain"), Some("https://n3xu5.art")),
        (
            Some("application/x-www-form-urlencoded"),
            Some("https://n3xu5.art"),
        ),
    ] {
        let r = upload(&mut bob, content_type, origin, &ct).await;
        assert_eq!(
            r.status,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "{content_type:?} {origin:?}"
        );
    }

    // The stored bytes come back exactly, to their owner only.
    let r = bob.get("/api/files/dl?id=1").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.as_bytes(), &ct[..]);
    let r = member(&state, "alice").get("/api/files/dl?id=1").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Deleting moves the file to the trash: the row and its object stay.
    let key: String = sqlx::query_scalar("SELECT r2_key FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let k = n3xu5_store::Key::parse(&key).unwrap();
    let r = bob.post("/files/del", &[("id", "1")]).await;
    assert!(r.body.contains("deleted."), "{}", r.body);
    assert!(
        state
            .store()
            .await
            .get(Namespace::Files, &k)
            .await
            .unwrap()
            .is_some(),
        "the object stays until the trash is purged"
    );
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

async fn store_has(state: &AppState, id: i64) -> bool {
    let key: Option<String> = sqlx::query_scalar("SELECT r2_key FROM user_files WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db().await)
        .await
        .unwrap();
    let Some(key) = key else {
        return false;
    };
    let k = n3xu5_store::Key::parse(&key).unwrap();
    state
        .store()
        .await
        .get(Namespace::Files, &k)
        .await
        .unwrap()
        .is_some()
}

#[tokio::test]
async fn trash_lists_restores_and_purges() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let ct: Vec<u8> = (0u8..64).collect();
    assert_eq!(
        upload(&mut bob, None, None, &ct).await.status,
        StatusCode::OK
    );
    assert_eq!(
        upload(&mut bob, None, None, &ct).await.status,
        StatusCode::OK
    );

    // Delete one: the live list hides it, the quota still counts it, the trash shows it.
    let r = bob.post("/files/del", &[("id", "1")]).await;
    assert!(r.body.contains("deleted."), "{}", r.body);
    let list = bob.get("/api/files").await;
    assert!(!list.body.contains("\"id\":1"), "{}", list.body);
    assert!(list.body.contains("\"id\":2"), "{}", list.body);
    let used: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(size), 0) FROM user_files")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(used, 128, "trash still counts toward the quota");
    let trash = bob.get("/api/files/trash").await;
    assert_eq!(trash.status, StatusCode::OK);
    assert!(trash.body.contains("\"id\":1"), "{}", trash.body);
    assert!(!trash.body.contains("\"id\":2"), "{}", trash.body);
    assert!(trash.body.contains("\"deleted_at\":"), "{}", trash.body);

    // The JS-off page shows the trash section with its forms.
    let page = bob.get("/files").await;
    assert!(page.body.contains("<h2>trash</h2>"), "{}", page.body);
    assert!(page.body.contains("/files/trash/restore"), "{}", page.body);
    assert!(page.body.contains("empty trash"), "{}", page.body);

    // A trashed file can't be replaced.
    assert!(store_has(&state, 1).await);
    let r = bob
        .send(
            Request::post("/api/files?name=BBBBBBBBBBBBBBBBBBBBBBBB&replace=1")
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![2u8; 40]),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);

    // Restore brings it back.
    let r = json_post(&mut bob, "/api/files/restore", "{\"id\":1}").await;
    assert_eq!(r.body, "{\"ok\":true}");
    let list = bob.get("/api/files").await;
    assert!(list.body.contains("\"id\":1"), "{}", list.body);
    let trash = bob.get("/api/files/trash").await;
    assert!(!trash.body.contains("\"id\":1"), "{}", trash.body);

    // Purge removes both the row and its stored object.
    let r = bob.post("/files/del", &[("id", "1")]).await;
    assert!(r.body.contains("deleted."), "{}", r.body);
    let r = json_post(&mut bob, "/api/files/purge", "{\"id\":1}").await;
    assert_eq!(r.body, "{\"ok\":true,\"purged\":1}");
    assert!(!store_has(&state, 1).await);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(count, 0);

    // Emptying the trash purges the rest.
    let r = bob.post("/files/del", &[("id", "2")]).await;
    assert!(r.body.contains("deleted."), "{}", r.body);
    let r = json_post(&mut bob, "/api/files/purge", "{\"all\":true}").await;
    assert_eq!(r.body, "{\"ok\":true,\"purged\":1}");
    assert!(!store_has(&state, 2).await);
}

#[tokio::test]
async fn expired_trash_is_purged_by_the_next_list() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let ct: Vec<u8> = (0u8..64).collect();
    for _ in 0..2 {
        assert_eq!(
            upload(&mut bob, None, None, &ct).await.status,
            StatusCode::OK
        );
    }
    let old = unix_now() as i64 - 31 * 86400;
    let fresh = unix_now() as i64 - 29 * 86400;
    sqlx::query("UPDATE user_files SET deleted_at = ? WHERE id = 1")
        .bind(old)
        .execute(&state.db().await)
        .await
        .unwrap();
    sqlx::query("UPDATE user_files SET deleted_at = ? WHERE id = 2")
        .bind(fresh)
        .execute(&state.db().await)
        .await
        .unwrap();

    let _ = bob.get("/api/files").await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(count, 0, "31 days old is purged");
    assert!(!store_has(&state, 1).await);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_files WHERE id = 2")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(count, 1, "29 days old stays");
    assert!(store_has(&state, 2).await);
}

#[tokio::test]
async fn another_member_cannot_restore_or_purge_your_trash() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let ct: Vec<u8> = (0u8..64).collect();
    assert_eq!(
        upload(&mut bob, None, None, &ct).await.status,
        StatusCode::OK
    );
    let _ = bob.post("/files/del", &[("id", "1")]).await;

    let mut alice = member(&state, "alice");
    let r = json_post(&mut alice, "/api/files/restore", "{\"id\":1}").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    let r = json_post(&mut alice, "/api/files/purge", "{\"id\":1}").await;
    assert_eq!(r.body, "{\"ok\":true,\"purged\":0}");
    let r = json_post(&mut alice, "/api/files/purge", "{\"all\":true}").await;
    assert_eq!(r.body, "{\"ok\":true,\"purged\":0}");
    assert!(store_has(&state, 1).await, "bob's trash is untouched");
}

#[tokio::test]
async fn the_quota_and_the_js_page() {
    let (_, state) = Client::new().await;
    sqlx::query("UPDATE users SET files_quota = 100, js_enabled = 1 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = member(&state, "bob");
    assert_eq!(
        upload(&mut bob, None, None, &[7; 60]).await.status,
        StatusCode::OK
    );
    let r = upload(&mut bob, None, None, &[7; 60]).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(r.body.contains("quota exceeded"));
    let r = upload(&mut bob, None, None, &[7; 15]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "under 16 bytes");

    let page = bob.get("/files").await;
    assert!(
        page.body
            .contains("<script src=\"/files.mjs\" type=\"module\"></script>")
    );
    assert!(page.body.contains("1 KB of 1 KB used"), "{}", page.body);
}

#[tokio::test]
async fn the_default_quota_comes_from_config() {
    let config = n3xu5_web::config::Config::from_toml(&format!(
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
        [files]
        default_quota = 50
        "#
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    let mut bob = member(&state, "bob");
    let r = upload(&mut bob, None, None, &[7; 60]).await;
    assert_eq!(
        r.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "over the configured default"
    );
    assert_eq!(
        upload(&mut bob, None, None, &[7; 40]).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn the_no_js_trash_forms_restore_and_empty() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let ct: Vec<u8> = (0u8..64).collect();
    for _ in 0..2 {
        assert_eq!(
            upload(&mut bob, None, None, &ct).await.status,
            StatusCode::OK
        );
    }
    bob.post("/files/del", &[("id", "1")]).await;
    bob.post("/files/del", &[("id", "2")]).await;
    let page = bob.get("/files").await;
    assert!(
        page.body
            .contains("1 KB in the trash still counts toward your quota"),
        "{}",
        page.body
    );

    let r = bob.post("/files/trash/restore", &[("id", "1")]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(bob.get("/api/files").await.body.contains("\"id\":1"));

    let r = bob.post("/files/trash/purge", &[("all", "1")]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(bob.get("/api/files/trash").await.body, r#"{"files":[]}"#);
    assert!(!store_has(&state, 2).await, "emptied: row and object gone");
    assert!(store_has(&state, 1).await, "the restored file stays");
}

#[tokio::test]
async fn a_declared_length_over_the_quota_is_refused_before_the_body() {
    let (_, state) = Client::new().await;
    sqlx::query("UPDATE users SET files_quota = 100 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = member(&state, "bob");
    // The header claims far more than the quota; only a short body is sent.
    let req = Request::post(format!("/api/files?name={NAME}"))
        .header("content-length", "1000")
        .header("origin", "https://n3xu5.art");
    let r = bob.send(req, Body::from(vec![7u8; 20])).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    assert!(r.body.contains("quota exceeded"), "{}", r.body);
    let stored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user_files WHERE user_id = (SELECT id FROM users WHERE handle = 'bob')",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(stored, 0, "nothing was stored");
}

#[tokio::test]
async fn one_upload_at_a_time_per_member() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    // Hold the member's slot the way `UploadSlot` does.
    assert!(
        state
            .0
            .upload_slots
            .lock()
            .unwrap()
            .insert((Kind::Quota, uid))
    );
    let r = upload(&mut bob, None, None, &[7; 64]).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    assert!(
        r.body.contains("one upload at a time, please"),
        "{}",
        r.body
    );
    state
        .0
        .upload_slots
        .lock()
        .unwrap()
        .remove(&(Kind::Quota, uid));
    assert_eq!(
        upload(&mut bob, None, None, &[7; 64]).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn the_ten_thousand_file_limit() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
         INSERT INTO user_files (user_id, r2_key, name_ct, size, uploaded_at)
         SELECT ?, 'u/' || ? || '/' || i || '.bin', 'n', 0, 0 FROM n",
    )
    .bind(uid)
    .bind(uid)
    .execute(&state.db().await)
    .await
    .unwrap();
    let r = upload(&mut bob, None, None, &[7; 64]).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    assert!(r.body.contains("file limit reached (10,000)"), "{}", r.body);
    // A replacement at the limit isn't a new file.
    let req = Request::post(format!("/api/files?name={NAME}&replace=1"))
        .header("origin", "https://n3xu5.art");
    let r = bob.send(req, Body::from(vec![7u8; 64])).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn a_large_file_downloads_byte_identical_with_its_length() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let bytes: Vec<u8> = b"abcdefghijklmnopqrstuvwxyz"
        .iter()
        .cycle()
        .take(2 * 1024 * 1024)
        .copied()
        .collect();
    let r = upload(
        &mut bob,
        Some("application/octet-stream"),
        Some("https://n3xu5.art"),
        &bytes,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let id: i64 = sqlx::query_scalar(
        "SELECT MAX(id) FROM user_files WHERE user_id = (SELECT id FROM users WHERE handle = 'bob')",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    let r = bob.get(&format!("/api/files/dl?id={id}")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.headers.get("content-length").unwrap().to_str().unwrap(),
        (2 * 1024 * 1024).to_string()
    );
    assert_eq!(r.body.as_bytes(), &bytes[..]);
}

/// The member's stored objects, whatever the database says.
async fn objects(state: &AppState) -> Vec<String> {
    state
        .store()
        .await
        .list(Namespace::Files, "")
        .await
        .unwrap()
        .into_iter()
        .map(|(k, _)| k.as_str().to_string())
        .collect()
}

fn in_pieces(bytes: &[u8], piece: usize) -> Body {
    let pieces: Vec<Result<bytes::Bytes, std::io::Error>> = bytes
        .chunks(piece)
        .map(|p| Ok(bytes::Bytes::copy_from_slice(p)))
        .collect();
    Body::from_stream(futures_util::stream::iter(pieces))
}

#[tokio::test]
async fn an_upload_arriving_in_pieces_is_stored_across_parts_and_reads_back() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    // Over two of the store's 5 MiB parts, sent the way a browser does, a piece at a time.
    let bytes: Vec<u8> = (0..(12 * 1024 * 1024 + 7))
        .map(|i| (i % 253) as u8)
        .collect();
    let req = Request::post(format!("/api/files?name={NAME}"))
        .header("content-length", bytes.len())
        .header("origin", "https://n3xu5.art");
    let r = bob.send(req, in_pieces(&bytes, 64 * 1024)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let size: i64 = sqlx::query_scalar("SELECT size FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(size, bytes.len() as i64);
    let key: String = sqlx::query_scalar("SELECT r2_key FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let back = state
        .store()
        .await
        .get(Namespace::Files, &n3xu5_store::Key::parse(&key).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(back[..] == bytes[..], "the bytes are stored exactly");
}

#[tokio::test]
async fn a_body_longer_than_it_declares_keeps_nothing() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let req = Request::post(format!("/api/files?name={NAME}"))
        .header("content-length", "6000000")
        .header("origin", "https://n3xu5.art");
    let r = bob
        .send(req, in_pieces(&vec![7u8; 6_000_100], 100_000))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_files")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    assert!(
        objects(&state).await.is_empty(),
        "{:?}",
        objects(&state).await
    );
}

#[tokio::test]
async fn a_body_that_breaks_off_keeps_nothing_and_frees_the_slot() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let mut pieces: Vec<Result<bytes::Bytes, std::io::Error>> =
        vec![Ok(bytes::Bytes::from(vec![7u8; 6 * 1024 * 1024]))];
    pieces.push(Err(std::io::Error::other("the connection went")));
    let req = Request::post(format!("/api/files?name={NAME}"))
        .header("content-length", 8 * 1024 * 1024)
        .header("origin", "https://n3xu5.art");
    let r = bob
        .send(req, Body::from_stream(futures_util::stream::iter(pieces)))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(
        objects(&state).await.is_empty(),
        "{:?}",
        objects(&state).await
    );
    // The member's one upload slot came back.
    assert_eq!(
        upload(&mut bob, None, None, &[7; 64]).await.status,
        StatusCode::OK
    );
    assert_eq!(objects(&state).await.len(), 1);
}

/// `DRIVE-ADAPTER.md` §5: `&if=<version>` makes a replace conditional, so two devices saving
/// the same file can't silently overwrite each other.
#[tokio::test]
async fn a_replace_that_names_an_old_version_is_refused_and_leaves_nothing_behind() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = upload(&mut bob, None, Some("https://n3xu5.art"), &[1; 40]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let uid: i64 = sqlx::query_scalar("SELECT user_id FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let version_of = |body: &str| {
        let v: serde_json::Value = serde_json::from_str(body).unwrap();
        let file = v.get("files").map_or(&v, |f| &f[0]);
        file["version"].as_str().unwrap().to_string()
    };
    let list = bob.get("/api/drive/list").await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let first = version_of(&list.body);
    assert!(
        !list.body.contains("u/"),
        "the object key isn't sent: {}",
        list.body
    );

    let save = |v: &str| {
        Request::post(format!("/api/files?name={NAME}&replace=1&if={v}"))
            .header("origin", "https://n3xu5.art")
    };
    // A save from the current version lands and moves the version on.
    let r = bob.send(save(&first), Body::from(vec![2u8; 40])).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let second = version_of(&r.body);
    assert_ne!(first, second);
    assert_eq!(second, version_of(&bob.get("/api/drive/list").await.body));

    // A second device still holding the first version is refused, and told the current one.
    let r = bob.send(save(&first), Body::from(vec![3u8; 40])).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert_eq!(version_of(&r.body), second);
    let r = bob.get("/api/files/dl?id=1").await;
    assert_eq!(
        r.body.as_bytes(),
        &[2u8; 40][..],
        "the refused save changed nothing"
    );
    let objects = state
        .store()
        .await
        .list(Namespace::Files, &format!("u/{uid}/"))
        .await
        .unwrap();
    assert_eq!(objects.len(), 1, "no orphan object: {objects:?}");

    // Without `if=` a replace still overwrites, as the web office's Save does.
    let r = bob
        .send(
            Request::post(format!("/api/files?name={NAME}&replace=1"))
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![4u8; 40]),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // `if=` alone means nothing, and someone else's file is still not found.
    let r = bob
        .send(
            Request::post(format!("/api/files?name={NAME}&if={second}"))
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![5u8; 40]),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let mut alice = member(&state, "alice");
    let r = alice.send(save(&second), Body::from(vec![6u8; 40])).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
}
