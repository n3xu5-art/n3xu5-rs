//! Member sites' storage (RS-119, MEMBER-SITES.md §7): the 0033 tables' rules, one quota, the
//! blob sweep, and holds on a site. The API that fills these tables is RS-121's; here the rows
//! are written directly.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bytes::Bytes;
use common::*;
use n3xu5_store::{Key, Namespace, keys};
use n3xu5_web::state::AppState;
use serde_json::Value;
use sqlx::SqlitePool;

const NAME: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

fn sha(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

async fn uid(db: &SqlitePool, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn site(db: &SqlitePool, host: i64, name: &str) -> i64 {
    sqlx::query_scalar("INSERT INTO sites (host_user, name) VALUES (?, ?) RETURNING id")
        .bind(host)
        .bind(name)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn version(db: &SqlitePool, site: i64, files: &[(&str, &str)]) -> i64 {
    let v: i64 = sqlx::query_scalar(
        "INSERT INTO site_versions (site_id, state) VALUES (?, 'draft') RETURNING id",
    )
    .bind(site)
    .fetch_one(db)
    .await
    .unwrap();
    for (path, sha256) in files {
        sqlx::query(
            "INSERT INTO site_files (version_id, layer, path, sha256, size) VALUES (?, 'live', ?, ?, 1)",
        )
        .bind(v)
        .bind(path)
        .bind(sha256)
        .execute(db)
        .await
        .unwrap();
    }
    v
}

/// A blob row and its object in the store, made `age` seconds ago. Returns its store key.
async fn blob(state: &AppState, site: i64, sha256: &str, size: i64, age: i64) -> Key {
    let key = keys::site_blob(site, sha256).unwrap();
    state
        .store()
        .await
        .put(Namespace::Sites, &key, Bytes::from_static(b"blob"))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO site_blobs (site_id, sha256, size, store_key, created_at)
         VALUES (?, ?, ?, ?, unixepoch() - ?)",
    )
    .bind(site)
    .bind(sha256)
    .bind(size)
    .bind(key.as_str())
    .bind(age)
    .execute(&state.db().await)
    .await
    .unwrap();
    key
}

async fn upload(state: &AppState, site: i64, version: i64, size: i64) -> Key {
    let key = keys::site_upload(site);
    state
        .store()
        .await
        .put(Namespace::Sites, &key, Bytes::from_static(b"photo"))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO site_uploads (site_id, version_id, key, name, size, store_key)
         VALUES (?, ?, ?, 'photo.jpg', ?, ?)",
    )
    .bind(site)
    .bind(version)
    .bind(format!("k-{}", key.as_str()))
    .bind(size)
    .bind(key.as_str())
    .execute(&state.db().await)
    .await
    .unwrap();
    key
}

async fn stored(state: &AppState, key: &Key) -> bool {
    state
        .store()
        .await
        .get(Namespace::Sites, key)
        .await
        .unwrap()
        .is_some()
}

async fn count(db: &SqlitePool, sql: &str, id: i64) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(id)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn used(c: &mut Client) -> i64 {
    let list: Value = serde_json::from_str(&c.get("/api/drive/list").await.body).unwrap();
    list["used"].as_i64().unwrap()
}

#[tokio::test]
async fn the_quota_counts_a_sites_blob_once_and_its_uploads() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let mut c = member(&state, "alice");
    let before = used(&mut c).await;

    let s = site(&db, alice, "shop").await;
    let v1 = version(&db, s, &[("index.html", &sha(1)), ("a.css", &sha(2))]).await;
    version(&db, s, &[("index.html", &sha(1)), ("a.css", &sha(3))]).await;
    blob(&state, s, &sha(1), 1000, 0).await;
    blob(&state, s, &sha(2), 200, 0).await;
    blob(&state, s, &sha(3), 30, 0).await;
    upload(&state, s, v1, 4).await;
    assert_eq!(
        used(&mut c).await,
        before + 1234 + 4 * 256,
        "the blob both versions name counts once, the upload counts too, and so do four file rows"
    );

    // The drive's own check reads the same number: an upload that only fits without the site
    // is refused.
    sqlx::query("UPDATE users SET files_quota = ? WHERE id = ?")
        .bind(before + 1234 + 4 * 256 + 10)
        .bind(alice)
        .execute(&db)
        .await
        .unwrap();
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/files?name={NAME}"))
        .header("origin", format!("https://{COOP}"));
    let res = c.send(req, Body::from(vec![7u8; 32])).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", res.body);

    // Another member's site counts against them, not alice.
    let bob = uid(&db, "bob").await;
    let other = site(&db, bob, "shop").await;
    blob(&state, other, &sha(9), 5000, 0).await;
    assert_eq!(used(&mut c).await, before + 1234 + 4 * 256);
}

#[tokio::test]
async fn deleting_a_site_removes_its_rows_and_the_sweep_its_objects() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let bob = uid(&db, "bob").await;
    let s = site(&db, alice, "shop").await;
    let keep = site(&db, alice, "blog").await;
    let v = version(&db, s, &[("index.html", &sha(1))]).await;
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(v)
        .bind(s)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO site_people (site_id, user_id, role) VALUES (?, ?, 'editor')")
        .bind(s)
        .bind(bob)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO site_golive (site_id, version_id) VALUES (?, ?)")
        .bind(s)
        .bind(v)
        .execute(&db)
        .await
        .unwrap();
    let note: i64 = sqlx::query_scalar(
        "INSERT INTO site_notes (site_id, version_id, body) VALUES (?, ?, '{}') RETURNING id",
    )
    .bind(s)
    .bind(v)
    .fetch_one(&db)
    .await
    .unwrap();
    let b = blob(&state, s, &sha(1), 10, 0).await;
    let u = upload(&state, s, v, 5).await;
    let kept_v = version(&db, keep, &[("index.html", &sha(1))]).await;
    let kept = blob(&state, keep, &sha(1), 10, 0).await;

    sqlx::query("DELETE FROM sites WHERE id = ?")
        .bind(s)
        .execute(&db)
        .await
        .unwrap();
    for table in [
        "site_people",
        "site_versions",
        "site_blobs",
        "site_golive",
        "site_notes",
        "site_uploads",
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE site_id = ?");
        assert_eq!(
            count(&db, &sql, s).await,
            0,
            "{table} keeps nothing of the site"
        );
    }
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM site_files WHERE version_id = ?",
            v
        )
        .await,
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM site_notes WHERE id = ?", note).await,
        0
    );
    assert!(stored(&state, &b).await, "objects wait for the sweep");

    let swept = n3xu5_web::purge::sweep_sites(&db, &state.store().await)
        .await
        .unwrap();
    assert_eq!(swept, 2);
    assert!(!stored(&state, &b).await && !stored(&state, &u).await);
    assert!(
        stored(&state, &kept).await,
        "another site's same blob stays"
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM site_versions WHERE id = ?",
            kept_v
        )
        .await,
        1
    );
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_gone")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn the_sweep_keeps_every_blob_a_version_names() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let s = site(&db, alice, "shop").await;
    let live = version(&db, s, &[("index.html", &sha(1))]).await;
    let past = version(&db, s, &[("index.html", &sha(2))]).await;
    sqlx::query("UPDATE site_versions SET live_from = 1, live_until = 2 WHERE id = ?")
        .bind(past)
        .execute(&db)
        .await
        .unwrap();
    version(&db, s, &[("index.html", &sha(3))]).await;
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(live)
        .bind(s)
        .execute(&db)
        .await
        .unwrap();
    let hour = 7200;
    let named = [
        blob(&state, s, &sha(1), 1, hour).await,
        blob(&state, s, &sha(2), 1, hour).await,
        blob(&state, s, &sha(3), 1, hour).await,
    ];
    let unnamed_old = blob(&state, s, &sha(4), 1, hour).await;
    let unnamed_new = blob(&state, s, &sha(5), 1, 0).await;

    let swept = n3xu5_web::purge::sweep_sites(&db, &state.store().await)
        .await
        .unwrap();
    assert_eq!(swept, 1, "only the old blob nothing names");
    for key in &named {
        assert!(stored(&state, key).await, "live, past and draft blobs stay");
    }
    assert!(!stored(&state, &unnamed_old).await);
    assert!(
        stored(&state, &unnamed_new).await,
        "an unnamed blob gets an hour's grace"
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM site_blobs WHERE site_id = ?", s).await,
        4
    );

    // Deleting a past version frees the blob only it named.
    sqlx::query("UPDATE site_blobs SET created_at = 0 WHERE site_id = ?")
        .bind(s)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM site_versions WHERE id = ?")
        .bind(past)
        .execute(&db)
        .await
        .unwrap();
    n3xu5_web::purge::sweep_sites(&db, &state.store().await)
        .await
        .unwrap();
    assert!(!stored(&state, &named[1]).await);
    assert!(stored(&state, &named[0]).await && stored(&state, &named[2]).await);
}

#[tokio::test]
async fn the_live_version_belongs_to_its_site_and_cant_be_deleted() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let s = site(&db, alice, "shop").await;
    let other = site(&db, alice, "blog").await;
    let mine = version(&db, s, &[]).await;
    let theirs = version(&db, other, &[]).await;
    let set = |v: i64| {
        sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
            .bind(v)
            .bind(s)
    };
    assert!(
        set(theirs).execute(&db).await.is_err(),
        "another site's version"
    );
    set(mine).execute(&db).await.unwrap();
    assert!(
        sqlx::query("DELETE FROM site_versions WHERE id = ?")
            .bind(mine)
            .execute(&db)
            .await
            .is_err(),
        "the live version stays while it's live"
    );
    assert!(
        sqlx::query("INSERT INTO sites (host_user, name) VALUES (?, 'shop')")
            .bind(alice)
            .execute(&db)
            .await
            .is_err(),
        "one name per host"
    );

    // One pending go-live request per site.
    let ask = || {
        sqlx::query("INSERT INTO site_golive (site_id, version_id) VALUES (?, ?)")
            .bind(s)
            .bind(mine)
    };
    ask().execute(&db).await.unwrap();
    assert!(ask().execute(&db).await.is_err());
    sqlx::query("UPDATE site_golive SET state = 'superseded' WHERE site_id = ?")
        .bind(s)
        .execute(&db)
        .await
        .unwrap();
    ask().execute(&db).await.unwrap();
    assert!(
        sqlx::query("INSERT INTO site_golive (site_id, version_id) VALUES (?, ?)")
            .bind(other)
            .bind(mine)
            .execute(&db)
            .await
            .is_err(),
        "a request names a version of its own site"
    );
}

#[tokio::test]
async fn a_hold_on_the_site_or_its_host_holds_the_site() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let s = site(&db, alice, "shop").await;
    let other = site(&db, alice, "blog").await;
    let held = |id| {
        let db = db.clone();
        async move { n3xu5_web::apps::safety::site_held(&db, id).await.unwrap() }
    };
    assert!(!held(s).await);

    let event: i64 = sqlx::query_scalar(
        "INSERT INTO safety_events (category) VALUES ('csam-report') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let hold = |slug: String| {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO content_holds (user_id, slug, event_id) VALUES (?, ?, ?) RETURNING id",
        )
        .bind(alice)
        .bind(slug)
        .bind(event)
    };
    let one = hold(n3xu5_web::apps::safety::site_hold_slug(s))
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(held(s).await, "a hold on the site");
    assert!(!held(other).await, "not the host's other site");

    sqlx::query("UPDATE content_holds SET lifted_at = unixepoch() WHERE id = ?")
        .bind(one)
        .execute(&db)
        .await
        .unwrap();
    assert!(!held(s).await, "a lifted hold holds nothing");

    hold("*".to_string()).fetch_one(&db).await.unwrap();
    assert!(
        held(s).await && held(other).await,
        "a hold on everything of the host's"
    );
}

#[tokio::test]
async fn each_version_file_row_counts_256_bytes_against_the_host() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let mut c = member(&state, "alice");
    let before = used(&mut c).await;
    let s = site(&db, alice, "shop").await;
    version(&db, s, &[("a.html", &sha(1)), ("b.css", &sha(2))]).await;
    let v2 = version(&db, s, &[("a.html", &sha(1))]).await;
    assert_eq!(used(&mut c).await, before + 3 * 256, "three rows, no blobs");
    sqlx::query("DELETE FROM site_versions WHERE id = ?")
        .bind(v2)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(used(&mut c).await, before + 2 * 256);
    // Another host's rows are theirs.
    let bob = uid(&db, "bob").await;
    let other = site(&db, bob, "shop").await;
    version(&db, other, &[("a.html", &sha(1))]).await;
    assert_eq!(used(&mut c).await, before + 2 * 256);
}

#[tokio::test]
async fn the_sweep_deletes_an_upload_no_note_claimed_after_a_day() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let s = site(&db, alice, "shop").await;
    let v = version(&db, s, &[]).await;
    let note: i64 = sqlx::query_scalar(
        "INSERT INTO site_notes (site_id, version_id, body) VALUES (?, ?, '{}') RETURNING id",
    )
    .bind(s)
    .bind(v)
    .fetch_one(&db)
    .await
    .unwrap();
    let old_unclaimed = upload(&state, s, v, 1).await;
    let new_unclaimed = upload(&state, s, v, 1).await;
    let old_claimed = upload(&state, s, v, 1).await;
    sqlx::query(
        "UPDATE site_uploads SET received_at = unixepoch() - 90000 WHERE store_key IN (?, ?)",
    )
    .bind(old_unclaimed.as_str())
    .bind(old_claimed.as_str())
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("UPDATE site_uploads SET note_id = ? WHERE store_key = ?")
        .bind(note)
        .bind(old_claimed.as_str())
        .execute(&db)
        .await
        .unwrap();
    n3xu5_web::purge::sweep_sites(&db, &state.store().await)
        .await
        .unwrap();
    assert!(
        !stored(&state, &old_unclaimed).await,
        "a day-old unclaimed upload goes"
    );
    assert!(stored(&state, &new_unclaimed).await, "a newer one stays");
    assert!(stored(&state, &old_claimed).await, "a claimed one stays");
}
