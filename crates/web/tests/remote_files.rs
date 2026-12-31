//! Drive and group files in a bucket (`remote_files`, STORAGE.md §5): what the mover does, what a
//! member sees meanwhile, and that no stop, fault or delete on the way loses a file or leaves one.

#[path = "../../store/tests/common/b2.rs"]
mod b2;
mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use b2::{FakeB2, Fault, Version};
use common::on_disk::{Box, on_disk};
use common::*;
use n3xu5_auth::sealed::SealKey;
use n3xu5_store::{Key, Namespace};
use n3xu5_web::config::Config;
use n3xu5_web::remote_files::{self, turn};
use n3xu5_web::state::AppState;

const NAME: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";
const MIB: usize = 1024 * 1024;

/// A server whose files go to `b2` at once, unless `more` (keys of `[files.remote]`) says otherwise.
async fn with_bucket(b2: &FakeB2, more: &str, read_only: bool) -> Box {
    let key_file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("b2-{}.toml", uuid::Uuid::new_v4()));
    let k = b2.bucket();
    std::fs::write(
        &key_file,
        format!(
            "endpoint = \"{}\"\nregion = \"{}\"\nbucket = \"{}\"\nkey_id = \"{}\"\nkey = \"{}\"\nread_only = {read_only}\n",
            k.endpoint, k.region, k.bucket, k.key_id, k.key
        ),
    )
    .unwrap();
    let after = if more.contains("after_secs") {
        ""
    } else {
        "after_secs = 0"
    };
    let tables = format!(
        "[files.remote]\nkey_file = \"{}\"\n{after}\n{more}",
        key_file.display()
    );
    let mut b = on_disk("", "", &tables).await;
    // The same instance key for every server here, as a key file would give.
    let inner = std::sync::Arc::get_mut(&mut b.state.0).expect("nobody else has it yet");
    inner.seal = SealKey::from_bytes(&[5; 32]);
    b
}

/// Another server on the same database and disk: `b`, started again with other settings.
async fn restarted(b: &Box, b2: &FakeB2, more: &str, read_only: bool) -> Box {
    let new = with_bucket(b2, more, read_only).await;
    let (db, store) = (b.state.db().await, b.state.store().await);
    let mut live = new.state.0.live.write().await;
    (live.db, live.store) = (db, store);
    drop(live);
    new
}

/// Bytes that tell one file from another, and any part of it from the rest.
fn file(seed: u8, size: usize) -> Vec<u8> {
    (0..size).map(|i| (i * 7 + i / 253) as u8 ^ seed).collect()
}

async fn upload(b: &Box, who: &str, query: &str, bytes: &[u8]) -> i64 {
    let req = Request::post(format!("/api/files?name={NAME}{query}"))
        .header("origin", format!("https://{COOP}"))
        .header("content-length", bytes.len());
    let r = member(&b.state, who)
        .send(req, Body::from(bytes.to_vec()))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    cap(&r.body, r#""id":(\d+)"#).parse().unwrap()
}

async fn download(b: &Box, who: &str, id: i64) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut c = member(&b.state, who);
    c.get_bytes(&format!("/api/files/dl?id={id}")).await
}

/// Trash it, then empty the trash.
async fn delete(b: &Box, who: &str, id: i64) {
    let mut c = member(&b.state, who);
    for path in ["/api/files/del", "/api/files/purge"] {
        let r = api_post(&mut c, path, serde_json::json!({ "id": id })).await;
        assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    }
}

async fn states(b: &Box) -> Vec<String> {
    sqlx::query_scalar("SELECT state FROM remote_objects ORDER BY state")
        .fetch_all(&b.state.db().await)
        .await
        .unwrap()
}

/// One turn, in which nothing fails; how many files moved.
async fn moved(b: &Box) -> u64 {
    let done = turn(&b.state).await.unwrap();
    assert_eq!(done.failed, 0);
    done.moved
}

async fn key_of(b: &Box, id: i64) -> String {
    sqlx::query_scalar("SELECT r2_key FROM user_files WHERE id = ?")
        .bind(id)
        .fetch_one(&b.state.db().await)
        .await
        .unwrap()
}

/// How many objects can be read by name, and how many only hide.
fn shown_and_hidden(b2: &FakeB2) -> (usize, usize) {
    let bin = b2.bin.lock().unwrap();
    let hidden = (bin.objects.values())
        .filter(|v| matches!(v.last(), Some(Version::Hidden)))
        .count();
    (bin.objects.len() - hidden, hidden)
}

// ── the move ──────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn files_move_and_a_member_sees_no_difference() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let small = file(1, 1000);
    let large = file(2, 9 * MIB + 3);
    let ids = [
        upload(&b, "bob", "", &small).await,
        upload(&b, "bob", "", &large).await,
    ];
    let list = member(&b.state, "bob").get("/api/files").await.body;

    assert_eq!(moved(&b).await, 2);
    assert!(
        b.files().is_empty(),
        "nothing is left here: {:?}",
        b.files()
    );
    assert_eq!(states(&b).await, ["there", "there"]);
    for (id, bytes) in ids.iter().zip([&small, &large]) {
        let (status, headers, got) = download(&b, "bob", *id).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-length"], bytes.len().to_string());
        assert!(got == **bytes);
        let (status, _, _) = download(&b, "root", *id).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "still only bob's");
    }
    assert_eq!(member(&b.state, "bob").get("/api/files").await.body, list);
    // The bucket has neither the file, nor whose it is.
    let objects = b2.bin.lock().unwrap().objects.clone();
    for (name, versions) in &objects {
        let [Version::Data(d)] = &versions[..] else {
            panic!("{name}: {} versions", versions.len());
        };
        assert!(
            !d.windows(64)
                .any(|w| w == &small[..64] || w == &large[..64])
        );
        assert!(name.len() == 32 && !name.contains('/'));
    }
    assert_eq!(moved(&b).await, 0, "and once is enough");
}

#[tokio::test]
async fn a_group_file_moves_and_its_save_and_its_group_take_it_along() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let db = b.state.db().await;
    let store = b.state.store().await;
    for q in [
        "INSERT INTO groups (id, owner_id, kind, name_ct) SELECT 77, id, 'shared', 'x' FROM users WHERE handle = 'bob'",
        "INSERT INTO group_files (id, group_id, key_version, r2_key, name_ct, size, updated_at) VALUES (5, 77, 1, 'u/1/one.bin', 'n', 20, 0)",
    ] {
        sqlx::query(q).execute(&db).await.unwrap();
    }
    let put = async |key: &str| {
        let key = Key::parse(key).unwrap();
        store
            .put(Namespace::Files, &key, file(1, 20).into())
            .await
            .unwrap();
    };
    put("u/1/one.bin").await;
    assert_eq!(moved(&b).await, 1);
    assert!(
        remote_files::open(&b.state, "u/1/one.bin")
            .await
            .unwrap()
            .is_some()
    );

    put("u/1/two.bin").await;
    sqlx::query("UPDATE group_files SET r2_key = 'u/1/two.bin' WHERE id = 5")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(states(&b).await, ["gone"]);
    assert_eq!(moved(&b).await, 1);
    assert_eq!(shown_and_hidden(&b2), (1, 1));

    sqlx::query("DELETE FROM groups WHERE id = 77")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(states(&b).await, ["gone"], "by the cascade");
    turn(&b.state).await.unwrap();
    assert_eq!(shown_and_hidden(&b2), (0, 2));
}

#[tokio::test]
async fn a_new_file_waits_unless_the_disk_is_nearly_full() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "after_secs = 3600", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    assert_eq!(moved(&b).await, 0);
    assert_eq!(b2.bin.lock().unwrap().asked.len(), 0);
    *b.state.0.pretend_free.lock().unwrap() = Some(3 << 30);
    assert_eq!(moved(&b).await, 1);
    assert!(download(&b, "bob", id).await.2 == file(1, 1000));
}

#[tokio::test]
async fn the_operators_limit_stops_the_move_and_nothing_else() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "most_bytes = 2500", false).await;
    let mut ids = Vec::new();
    for i in 0..3 {
        ids.push(upload(&b, "bob", "", &file(i, 1000)).await);
    }
    assert_eq!(moved(&b).await, 2);
    assert_eq!(b.files().len(), 1);
    for (i, id) in ids.iter().enumerate() {
        assert!(download(&b, "bob", *id).await.2 == file(i as u8, 1000));
    }
}

// ── deletes ───────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_delete_destroys_the_key_at_once_and_the_bucket_hides_the_rest() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    let mut bob = member(&b.state, "bob");
    api_post(&mut bob, "/api/files/del", serde_json::json!({ "id": id })).await;
    assert_eq!(
        states(&b).await,
        ["there"],
        "in the trash it can still come back"
    );
    let r = api_post(
        &mut bob,
        "/api/files/purge",
        serde_json::json!({ "id": id }),
    )
    .await;
    assert_eq!(r.0, StatusCode::OK);

    let kept: (Option<String>, Option<Vec<u8>>, String) =
        sqlx::query_as("SELECT store_key, sealed_key, state FROM remote_objects")
            .fetch_one(&b.state.db().await)
            .await
            .unwrap();
    assert_eq!(
        kept,
        (None, None, "gone".into()),
        "before the bucket hears of it"
    );
    turn(&b.state).await.unwrap();
    assert!(states(&b).await.is_empty());
    assert_eq!(shown_and_hidden(&b2), (0, 1));
}

#[tokio::test]
async fn a_save_replaces_the_moved_file() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    upload(&b, "bob", &format!("&replace={id}"), &file(2, 2000)).await;
    assert!(download(&b, "bob", id).await.2 == file(2, 2000));
    assert_eq!(states(&b).await, ["gone"]);
    assert_eq!(moved(&b).await, 1);
    assert!(download(&b, "bob", id).await.2 == file(2, 2000));
    assert_eq!(shown_and_hidden(&b2), (1, 1));
}

#[tokio::test]
async fn deleting_an_account_takes_its_files_out_of_the_bucket() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let kept = upload(&b, "root", "", &file(9, 500)).await;
    for i in 0..3 {
        upload(&b, "bob", "", &file(i, 1000)).await;
    }
    // One in a group bob owns, which goes with him.
    let last = "(SELECT MAX(id) FROM user_files)";
    for q in [
        "INSERT INTO groups (id, owner_id, kind, name_ct) SELECT 77, id, 'shared', 'x' FROM users WHERE handle = 'bob'".to_string(),
        format!("INSERT INTO group_files (group_id, key_version, r2_key, name_ct, size, updated_at) SELECT 77, 1, r2_key, 'n', size, 0 FROM user_files WHERE id = {last}"),
        format!("DELETE FROM user_files WHERE id = {last}"),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(q)).execute(&b.state.db().await).await.unwrap();
    }
    turn(&b.state).await.unwrap();
    sqlx::query("UPDATE sessions SET auth_time = unixepoch()")
        .execute(&b.state.db().await)
        .await
        .unwrap();
    let mut bob = member(&b.state, "bob");
    let r = bob.post("/account/delete", &[("confirm", "bob")]).await;
    assert!(r.body.contains("account deleted"), "{}", r.body);
    assert_eq!(states(&b).await, ["gone", "gone", "gone", "there"]);
    turn(&b.state).await.unwrap();
    assert_eq!(shown_and_hidden(&b2), (1, 3));
    assert!(download(&b, "root", kept).await.2 == file(9, 500));
}

#[tokio::test]
async fn a_delete_during_the_copy_wins() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    // While it is sent, and while it is read back.
    for method in [Method::PUT, Method::GET] {
        let id = upload(&b, "bob", "", &file(1, 1000)).await;
        let before = b2.count(&method);
        b2.fail(method.clone(), Fault::Slow(Duration::from_millis(400)));
        let state = b.state.clone();
        let moving = tokio::spawn(async move { turn(&state).await });
        while b2.count(&method) == before {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        delete(&b, "bob", id).await;
        assert!(b.files().is_empty(), "gone from here at once");
        moving.await.unwrap().unwrap();
        turn(&b.state).await.unwrap();
        assert!(states(&b).await.is_empty(), "{method}");
        assert_eq!(shown_and_hidden(&b2).0, 0, "{method}");
        assert!(b.files().is_empty());
    }
}

// ── stops and faults ──────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_stop_at_any_moment_loses_nothing_and_leaves_nothing() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let mut ids = Vec::new();
    for i in 0..12u8 {
        // One in parts, so a stop also falls between them.
        let size = if i == 3 {
            9 * MIB
        } else {
            1000 + usize::from(i)
        };
        ids.push((upload(&b, "bob", "", &file(i, size)).await, file(i, size)));
    }
    let all_there = async |when: &str| {
        for (id, bytes) in &ids {
            let (status, _, got) = download(&b, "bob", *id).await;
            if status != StatusCode::OK || got != *bytes {
                let rows: Vec<(String, Option<String>)> =
                    sqlx::query_as("SELECT state, store_key FROM remote_objects")
                        .fetch_all(&b.state.db().await)
                        .await
                        .unwrap();
                let said = String::from_utf8_lossy(&got[..got.len().min(200)]).into_owned();
                panic!(
                    "file {id} {when}: {status}, {} of {} bytes, {said:?}; here {:?}; {rows:?}",
                    got.len(),
                    bytes.len(),
                    b.files(),
                );
            }
        }
    };
    let mut stops = 0;
    // A dropped turn stops wherever it waits, as a killed server does.
    // Each turn may take a little longer than the last, so the stops fall in every step.
    let mut long = Duration::from_millis(2);
    loop {
        long = long.mul_f32(1.5);
        match tokio::time::timeout(long, turn(&b.state)).await {
            Err(_) => stops += 1,
            Ok(done) => {
                done.unwrap();
                if moved(&b).await == 0 {
                    break;
                }
            }
        }
        if stops % 5 == 0 {
            all_there(&format!("after {stops} stops")).await;
        }
    }
    assert!(stops > 5, "only {stops} stops");
    turn(&b.state).await.unwrap();
    all_there("at the end").await;
    assert!(b.files().is_empty());
    assert_eq!(states(&b).await, vec!["there"; 12]);
    assert_eq!(shown_and_hidden(&b2).0, 12, "one object for each file");
}

#[tokio::test]
async fn a_stop_between_the_check_and_the_delete_here_is_finished_later() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    // As the server left it: checked, and still here.
    let key = Key::parse(&key_of(&b, id).await).unwrap();
    let store = b.state.store().await;
    store
        .put(Namespace::Files, &key, file(1, 1000).into())
        .await
        .unwrap();
    sqlx::query("UPDATE remote_objects SET state = 'both'")
        .execute(&b.state.db().await)
        .await
        .unwrap();
    assert!(download(&b, "bob", id).await.2 == file(1, 1000));
    turn(&b.state).await.unwrap();
    assert!(b.files().is_empty());
    assert_eq!(states(&b).await, ["there"]);
    assert!(download(&b, "bob", id).await.2 == file(1, 1000));
}

/// What `a_stop_at_any_moment…` met once in many thousand runs, one step after the other: a turn that
/// saw a file as `copying` is stopped, and its write lands after the file here has gone.
#[tokio::test]
async fn a_late_write_of_a_stopped_turn_does_not_lose_the_file() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    // As a stop during the copy left it: in the bucket and here, and not checked yet.
    let db = b.state.db().await;
    let key = Key::parse(&key_of(&b, id).await).unwrap();
    let store = b.state.store().await;
    let bytes = file(1, 1000);
    store
        .put(Namespace::Files, &key, bytes.clone().into())
        .await
        .unwrap();
    sqlx::query("UPDATE remote_objects SET state = 'copying'")
        .execute(&db)
        .await
        .unwrap();

    // Another write holds the database, so this turn's decision to forget the copy has to wait …
    let mut first = db.begin_with("BEGIN IMMEDIATE").await.unwrap();
    let stopped = tokio::time::timeout(Duration::from_millis(500), turn(&b.state)).await;
    assert!(stopped.is_err(), "it waits for the database");
    // … while the check of the copy is written down, and the file here goes.
    sqlx::query("UPDATE remote_objects SET state = 'both'")
        .execute(&mut *first)
        .await
        .unwrap();
    store.delete(Namespace::Files, &key).await.unwrap();
    first.commit().await.unwrap();
    // Time for the late write to land.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let (status, _, got) = download(&b, "bob", id).await;
    assert_eq!(status, StatusCode::OK);
    assert!(got == bytes);
    turn(&b.state).await.unwrap();
    assert_eq!(states(&b).await, ["there"]);
    assert!(download(&b, "bob", id).await.2 == bytes);
}

#[tokio::test]
async fn a_damaged_copy_is_found_before_the_file_goes() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    b2.fail(Method::PUT, Fault::Damage);
    assert_eq!(turn(&b.state).await.unwrap().failed, 1);
    assert_eq!(b.files().len(), 1);
    assert!(download(&b, "bob", id).await.2 == file(1, 1000));
    assert_eq!(moved(&b).await, 1, "and it moves the next time");
    assert_eq!(shown_and_hidden(&b2), (1, 1));
}

#[tokio::test]
async fn an_answer_that_got_lost_leaves_no_second_object() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    b2.fail(Method::PUT, Fault::DoneBut(400));
    turn(&b.state).await.unwrap();
    turn(&b.state).await.unwrap();
    assert!(download(&b, "bob", id).await.2 == file(1, 1000));
    assert_eq!(shown_and_hidden(&b2), (1, 1));
}

#[tokio::test]
async fn when_the_bucket_refuses_everything_members_keep_working() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let away = upload(&b, "bob", "", &file(1, 1000)).await;
    let doomed = upload(&b, "bob", "", &file(2, 1000)).await;
    turn(&b.state).await.unwrap();

    // Past its spending cap, say: every request is refused, with no use in trying again.
    let refuse_all = |n: usize| {
        for method in [Method::PUT, Method::GET, Method::DELETE] {
            for _ in 0..n {
                b2.fail(method.clone(), Fault::Status(403));
            }
        }
    };
    refuse_all(50);
    let mut here = Vec::new();
    for i in 10..15 {
        here.push((upload(&b, "bob", "", &file(i, 1000)).await, i));
    }
    assert!(turn(&b.state).await.is_err());
    assert!(b2.count(&Method::PUT) <= 2 + 3, "it gives up after three");
    for (id, i) in &here {
        assert!(download(&b, "bob", *id).await.2 == file(*i, 1000));
    }
    let (status, headers, body) = download(&b, "bob", away).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(headers["retry-after"], "60");
    assert!(
        String::from_utf8(body)
            .unwrap()
            .contains("this file is safe")
    );
    delete(&b, "bob", doomed).await;
    assert_eq!(states(&b).await.iter().filter(|s| *s == "there").count(), 1);
    assert!(turn(&b.state).await.is_err(), "the hiding waits");

    b2.bin.lock().unwrap().faults.clear();
    assert_eq!(moved(&b).await, 5);
    assert!(download(&b, "bob", away).await.2 == file(1, 1000));
    assert_eq!(states(&b).await, vec!["there"; 6]);
    assert_eq!(shown_and_hidden(&b2).0, 6);
}

#[tokio::test]
async fn an_object_that_vanished_is_never_called_missing() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    b2.bin.lock().unwrap().objects.clear();
    let (status, _, _) = download(&b, "bob", id).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn an_export_with_a_file_that_cant_be_read_breaks_off() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    sqlx::query("UPDATE sessions SET auth_time = unixepoch()")
        .execute(&b.state.db().await)
        .await
        .unwrap();
    let export = async || {
        let req = Request::get("/account/export")
            .header("host", COOP)
            .header("cookie", "n3xu5_session=bob")
            .body(Body::empty())
            .unwrap();
        let r = tower::ServiceExt::oneshot(n3xu5_web::router(b.state.clone()), req)
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        axum::body::to_bytes(r.into_body(), usize::MAX).await
    };
    let whole = export().await.unwrap();
    assert!(whole.windows(1000).any(|w| w == &file(1, 1000)[..]));
    b2.fail(Method::GET, Fault::Status(403));
    assert!(export().await.is_err());
}

#[tokio::test]
async fn a_restored_backup_keeps_the_files_that_were_on_their_way() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    let lost = upload(&b, "bob", "", &file(2, 1000)).await;
    turn(&b.state).await.unwrap();
    // The database was copied while they were being sent, and the disk after they had gone. One of
    // them never arrived.
    let db = b.state.db().await;
    sqlx::query("UPDATE remote_objects SET state = 'copying'")
        .execute(&db)
        .await
        .unwrap();
    let name: String = sqlx::query_scalar("SELECT name FROM remote_objects WHERE store_key = ?")
        .bind(key_of(&b, lost).await)
        .fetch_one(&db)
        .await
        .unwrap();
    b2.bin.lock().unwrap().objects.remove(&name);
    // Before any turn, too: a copy that may only read never has one.
    assert!(download(&b, "bob", id).await.2 == file(1, 1000));
    let (status, ..) = download(&b, "bob", lost).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let found = check(&b, 0).await;
    assert_eq!((found.files, found.missing), (2, vec![name]));
    let done = turn(&b.state).await.unwrap();
    assert_eq!((done.moved, done.failed), (0, 1));
    assert!(download(&b, "bob", id).await.2 == file(1, 1000));
    assert_eq!(
        states(&b).await,
        ["copying", "there"],
        "its key is kept, in case"
    );
    assert_eq!(shown_and_hidden(&b2), (1, 0));
}

/// The backup was made between the check and the delete here, and the bucket has hidden the object since.
#[tokio::test]
async fn a_restored_backup_keeps_its_own_copy_if_the_bucket_has_none() {
    for home in ["", "home = \"server\""] {
        for state in ["both", "there"] {
            let b2 = FakeB2::start().await;
            let b = with_bucket(&b2, "", false).await;
            let id = upload(&b, "bob", "", &file(1, 1000)).await;
            turn(&b.state).await.unwrap();
            let key = Key::parse(&key_of(&b, id).await).unwrap();
            let store = b.state.store().await;
            store
                .put(Namespace::Files, &key, file(1, 1000).into())
                .await
                .unwrap();
            sqlx::query("UPDATE remote_objects SET state = ?")
                .bind(state)
                .execute(&b.state.db().await)
                .await
                .unwrap();
            b2.bin.lock().unwrap().objects.clear();
            let new = restarted(&b, &b2, home, false).await;
            let whole = async |when: &str| {
                let got = download(&new, "bob", id).await.2;
                assert!(got == file(1, 1000), "{home} {state} {when}");
            };
            // An answer that says nothing about the object is no reason to delete either copy.
            b2.fail(Method::GET, Fault::Status(403));
            let _ = turn(&new.state).await;
            whole("while the bucket refuses").await;
            b2.bin.lock().unwrap().faults.clear();
            for _ in 0..2 {
                assert_eq!(moved(&new).await / 2, 0);
                whole("after").await;
            }
            if !home.is_empty() {
                assert!(states(&new).await.is_empty(), "{state}");
            }
        }
    }
}

#[tokio::test]
async fn bad_files_do_not_keep_the_good_ones_from_moving() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let mut ids = Vec::new();
    for i in 0..9 {
        ids.push(upload(&b, "bob", "", &file(i, 1000)).await);
    }
    for _ in 0..4 {
        b2.fail(Method::PUT, Fault::Damage);
    }
    let done = turn(&b.state).await.unwrap();
    assert_eq!((done.moved, done.failed), (5, 4));
    assert_eq!(moved(&b).await, 4);

    // And home, with some of them gone from the bucket: the first four it will ask for.
    let names: Vec<String> =
        sqlx::query_scalar("SELECT name FROM remote_objects ORDER BY name LIMIT 4")
            .fetch_all(&b.state.db().await)
            .await
            .unwrap();
    for name in &names {
        b2.bin.lock().unwrap().objects.remove(name);
    }
    let home = restarted(&b, &b2, "home = \"server\"", false).await;
    let done = turn(&home.state).await.unwrap();
    assert_eq!((done.moved, done.failed), (5, 4));
    assert_eq!(b.files().len(), 5);
}

/// The seal can't tell this one: the bucket's copy is whole, and the file here isn't what was sent.
#[tokio::test]
async fn a_file_that_reads_differently_the_second_time_stays() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    upload(&b, "bob", "", &file(1, 1000)).await;
    b2.fail(Method::GET, Fault::Slow(Duration::from_millis(400)));
    let state = b.state.clone();
    let moving = tokio::spawn(async move { turn(&state).await });
    while b2.count(&Method::GET) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    std::fs::write(&b.files()[0], file(2, 1000)).unwrap();
    assert_eq!(moving.await.unwrap().unwrap().failed, 1);
    assert_eq!(std::fs::read(&b.files()[0]).unwrap(), file(2, 1000));
}

#[tokio::test]
async fn a_deleted_files_key_is_nowhere_on_the_disk() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT sealed_key FROM remote_objects")
        .fetch_one(&b.state.db().await)
        .await
        .unwrap();
    let on_disk = || {
        ["n3xu5.db", "n3xu5.db-wal"].iter().any(|f| {
            let bytes = std::fs::read(b.dir.join(f)).unwrap_or_default();
            bytes.windows(sealed.len()).any(|w| w == sealed)
        })
    };
    assert!(on_disk());
    // Someone reads the database, as the nightly backup does, so its log can't start afresh.
    let db = b.state.db().await;
    let mut reader = db.begin().await.unwrap();
    let _: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&mut *reader)
        .await
        .unwrap();
    delete(&b, "bob", id).await;
    turn(&b.state).await.unwrap();
    assert!(on_disk(), "the reader holds it");
    reader.rollback().await.unwrap();
    // A bucket that refuses doesn't keep the key alive either.
    b2.fail(Method::DELETE, Fault::Status(403));
    let _ = turn(&b.state).await;
    assert!(!on_disk());
}

/// Files go out and come home again and again while a member reads them.
#[tokio::test]
async fn a_member_who_reads_while_files_move_always_gets_the_file() {
    let b2 = FakeB2::start().await;
    let away = with_bucket(&b2, "", false).await;
    let home = restarted(&away, &b2, "home = \"server\"", false).await;
    let mut ids = Vec::new();
    for i in 0..3u8 {
        ids.push((upload(&away, "bob", "", &file(i, 1000)).await, i));
    }
    let (out, back) = (away.state.clone(), home.state.clone());
    let moving = tokio::spawn(async move {
        for _ in 0..25 {
            assert_eq!(turn(&out).await.unwrap().moved, 3);
            assert_eq!(turn(&back).await.unwrap().moved, 3);
        }
    });
    let mut reads = 0;
    while !moving.is_finished() {
        for (id, i) in &ids {
            let (status, _, got) = download(&away, "bob", *id).await;
            assert!(
                status == StatusCode::OK && got == file(*i, 1000),
                "{status} after {reads}"
            );
            reads += 1;
        }
    }
    moving.await.unwrap();
    assert!(reads > 50, "{reads}");
}

// ── the way back, and copies of the server ────────────────────────────────────────────────

#[tokio::test]
async fn files_come_home_and_leave_the_bucket() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let mut ids = Vec::new();
    for i in 0..4 {
        ids.push(upload(&b, "bob", "", &file(i, 1000)).await);
    }
    turn(&b.state).await.unwrap();
    delete(&b, "bob", ids.pop().unwrap()).await;

    let home = restarted(&b, &b2, "home = \"server\"", false).await;
    // Room for the first only: the guard keeps 2 GiB.
    *home.state.0.pretend_free.lock().unwrap() = Some(2 << 30);
    assert_eq!(moved(&home).await, 0);
    *home.state.0.pretend_free.lock().unwrap() = None;
    assert_eq!(moved(&home).await, 3);
    assert_eq!(b.files().len(), 3);
    assert!(states(&b).await.is_empty());
    assert_eq!(shown_and_hidden(&b2), (0, 4));
    for (i, id) in ids.iter().enumerate() {
        assert!(download(&home, "bob", *id).await.2 == file(i as u8, 1000));
    }
    assert_eq!(moved(&home).await, 0, "and they stay");
}

#[tokio::test]
async fn coming_home_keeps_a_file_that_is_still_here() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    let key = Key::parse(&key_of(&b, id).await).unwrap();
    let store = b.state.store().await;
    store
        .put(Namespace::Files, &key, file(1, 1000).into())
        .await
        .unwrap();
    sqlx::query("UPDATE remote_objects SET state = 'both'")
        .execute(&b.state.db().await)
        .await
        .unwrap();
    // The bucket has lost it, which is why the operator is leaving.
    b2.bin.lock().unwrap().objects.clear();
    let home = restarted(&b, &b2, "home = \"server\"", false).await;
    turn(&home.state).await.unwrap();
    assert!(download(&home, "bob", id).await.2 == file(1, 1000));
}

#[tokio::test]
async fn a_delete_while_a_file_comes_home_wins() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let id = upload(&b, "bob", "", &file(1, 1000)).await;
    turn(&b.state).await.unwrap();
    let home = restarted(&b, &b2, "home = \"server\"", false).await;
    let before = b2.count(&Method::GET);
    b2.fail(Method::GET, Fault::Slow(Duration::from_millis(400)));
    let state = home.state.clone();
    let moving = tokio::spawn(async move { turn(&state).await });
    while b2.count(&Method::GET) == before {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    delete(&b, "bob", id).await;
    moving.await.unwrap().unwrap();
    assert!(b.files().is_empty());
    assert!(states(&b).await.is_empty());
    assert_eq!(shown_and_hidden(&b2), (0, 1));
}

/// The canary and the restore test start a copy of the server on a copy of its database. Without
/// this, that copy would hide the live files its own deletes and moves name.
#[tokio::test]
async fn a_copy_that_may_only_read_reads_and_changes_nothing() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    let (kept, deleted) = (
        upload(&b, "bob", "", &file(1, 1000)).await,
        upload(&b, "bob", "", &file(2, 1000)).await,
    );
    turn(&b.state).await.unwrap();
    let copy = restarted(&b, &b2, "", true).await;
    upload(&copy, "bob", "", &file(3, 1000)).await;
    delete(&copy, "bob", deleted).await;
    let writes = |b2: &FakeB2| b2.count(&Method::PUT) + b2.count(&Method::DELETE);
    let before = writes(&b2);
    // It returns: there is nothing for it to do, ever.
    tokio::time::timeout(
        Duration::from_secs(5),
        remote_files::run(copy.state.clone()),
    )
    .await
    .unwrap();
    let _ = turn(&copy.state).await;
    assert_eq!(writes(&b2), before);
    assert!(download(&copy, "bob", kept).await.2 == file(1, 1000));
}

#[tokio::test]
async fn a_server_that_lost_its_bucket_setting_or_key_does_not_start() {
    let b2 = FakeB2::start().await;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("lost-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("seal.key"), "ab".repeat(32)).unwrap();
    let key = dir.join("b2.toml");
    let config = |remote: bool| {
        let remote = match remote {
            true => format!("[files.remote]\nkey_file = \"{}\"", key.display()),
            false => String::new(),
        };
        Config::from_toml(&format!(
            "listen = \"127.0.0.1:0\"\nstatic_dir = \"{ROOT}/static\"\nseed = \"\"\n\
             data_dir = \"{d}/data\"\nsecrets_key_file = \"{d}/seal.key\"\n\
             [[tenant]]\ndomain = \"n3xu5.art\"\nkind = \"coop\"\n{remote}",
            d = dir.display()
        ))
        .unwrap()
    };
    let error = async |remote| match AppState::build(config(remote)).await {
        Ok(_) => String::new(),
        Err(e) => e.to_string(),
    };
    assert_eq!(
        error(false).await,
        "",
        "a server without a bucket is as it was"
    );
    assert!(error(true).await.contains("b2.toml"), "no key file");
    for wrong in ["colour = 1", "key = 987654321", "read_only = \"987654321\""] {
        std::fs::write(&key, format!("endpoint = \"x\"\n{wrong}")).unwrap();
        let e = error(true).await;
        assert!(
            e.contains("b2.toml: line 2") || wrong.starts_with("colour"),
            "{e}"
        );
        assert!(
            e.contains("[files.remote]") && !e.contains("987654321"),
            "{e}"
        );
    }
    std::fs::write(
        &key,
        format!(
            "endpoint = \"{}\"\nregion = \"r\"\nbucket = \"b\"\nkey_id = \"i\"\nkey = \"k\"",
            b2.endpoint
        ),
    )
    .unwrap();
    assert_eq!(error(true).await, "");

    let db = n3xu5_db::open_file(&dir.join("data/n3xu5.db"))
        .await
        .unwrap();
    sqlx::query("INSERT INTO remote_objects VALUES (?, 'u/1/a.bin', x'00', 1, 'there')")
        .bind("a".repeat(32))
        .execute(&db)
        .await
        .unwrap();
    db.close().await;
    assert!(error(false).await.contains("1 files are in a bucket"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Nova approved these words on 2026-12-31: a change to them needs a new yes.
#[tokio::test]
async fn the_privacy_page_speaks_of_the_bucket_from_the_start_that_uses_it() {
    let words = "Backblaze B2 stores the files that you put in Drive and in groups. Your app encrypts them before we receive them, and we encrypt them again. Backblaze sees random names, approximate sizes and times. It does not see your name or what is in a file. When you delete a file, we destroy its key on the server immediately, and Backblaze deletes the data 14 days later. A copy of the key stays in our old backups until those backups go. There is one copy of your files there. Our backups have the keys, but not the files. So keep your own copy of all that you must not lose. Backblaze also stores our nightly backups. We encrypt them before they leave the server, with a key that is not on the server.";
    let page = async |b: &Box| {
        let body = member(&b.state, "bob").get("/privacy").await.body;
        let text = body.replace("<strong>", "").replace("</strong>", "");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let without = page(&on_disk("", "", "").await).await;
    assert!(!without.contains("files that you put in Drive"));
    assert!(without.contains("Backblaze B2 stores our nightly backups. We encrypt them before"));
    let b2 = FakeB2::start().await;
    let with = page(&with_bucket(&b2, "", false).await).await;
    assert!(with.contains(words), "{with}");
    assert_eq!(with.matches("nightly backups").count(), 1);
    for text in [&without, &with] {
        // What was true before stays: the copies on the server.
        assert!(
            text.contains("Copies that we make on the server before an update are not encrypted")
        );
        assert!(text.contains("If you pay for storage, they show how much you store, as an average for each month. We keep this for two months."));
    }
}

// ── checking ──────────────────────────────────────────────────────────────────────────────

async fn check(b: &Box, sample: u32) -> remote_files::Checked {
    let remote = b.state.0.remote.as_ref().unwrap();
    let (db, store) = (b.state.db().await, b.state.store().await);
    remote_files::check(&db, &store, &b.state.0.seal, remote, sample)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_check_finds_what_is_missing_cut_changed_or_unknown() {
    let b2 = FakeB2::start().await;
    let b = with_bucket(&b2, "", false).await;
    for i in 0..5 {
        upload(&b, "bob", "", &file(i, 1000)).await;
    }
    // Deleted and not hidden yet: neither missing nor a stranger.
    let gone = upload(&b, "bob", "", &file(9, 1000)).await;
    turn(&b.state).await.unwrap();
    delete(&b, "bob", gone).await;
    let good = check(&b, 100).await;
    assert_eq!((good.files, good.opened), (5, 5));
    assert!(good.missing.is_empty() && good.unreadable.is_empty() && good.strangers.is_empty());
    assert_eq!(check(&b, 2).await.opened, 2);

    let names: Vec<String> =
        sqlx::query_scalar("SELECT name FROM remote_objects WHERE state = 'there' ORDER BY name")
            .fetch_all(&b.state.db().await)
            .await
            .unwrap();
    b2.bin.lock().unwrap().objects.remove(&names[0]);
    b2.tamper(&names[1], |bytes| bytes.truncate(100));
    b2.tamper(&names[2], |bytes| bytes[7] ^= 1);
    let stranger = "f".repeat(32);
    let data = Version::Data(vec![0; 10].into());
    b2.bin
        .lock()
        .unwrap()
        .objects
        .insert(stranger.clone(), vec![data]);
    let mut bad = check(&b, 100).await;
    bad.unreadable.sort();
    assert_eq!(bad.missing, names[..2]);
    assert_eq!(bad.unreadable, names[..3]);
    assert_eq!(bad.strangers, [stranger]);
}

#[tokio::test]
async fn trying_a_bucket_out_leaves_nothing_that_shows_and_refuses_a_key_that_can_destroy() {
    let b2 = FakeB2::start().await;
    let remote = b2.remote();
    let mut said = Vec::new();
    remote_files::try_out(&remote, |line| said.push(line.to_string()))
        .await
        .unwrap();
    assert_eq!(said.len(), 5);
    assert_eq!(shown_and_hidden(&b2), (0, 1));

    b2.bin.lock().unwrap().can_destroy = true;
    let e = remote_files::try_out(&remote, |_| {}).await.unwrap_err();
    assert!(e.contains("without deleteFiles"), "{e}");
    b2.bin.lock().unwrap().cannot_write = true;
    let e = remote_files::try_out(&remote, |_| {}).await.unwrap_err();
    assert!(e.starts_with("sending"), "{e}");
}
