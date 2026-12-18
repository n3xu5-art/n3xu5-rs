//! RS-145 step 1: 0038 (`shares`) applies to a database at 0037 that holds data, backfills from
//! the columns it replaces as SHARING §8 says, and deletes shares with their object (§3.4).

use std::str::FromStr;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn at_0037() -> SqlitePool {
    let options = SqliteConnectOptions::from_str("sqlite::memory:")
        .unwrap()
        .foreign_keys(true);
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(options)
        .await
        .unwrap();
    n3xu5_db::MIGRATOR.run_to(37, &db).await.unwrap();
    db
}

async fn exec(db: &SqlitePool, sql: &'static str) {
    if let Err(e) = sqlx::query(sql).execute(db).await {
        panic!("{sql}: {e}");
    }
}

/// Every share, as (kind, object, grantee, grantee id, role), sorted.
async fn shares(db: &SqlitePool) -> Vec<(String, String, String, Option<i64>, String)> {
    sqlx::query_as(
        "SELECT object_kind, object_id, grantee, grantee_id, role FROM shares
          ORDER BY object_kind, object_id, grantee, grantee_id",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

fn row(
    k: &str,
    o: &str,
    g: &str,
    id: Option<i64>,
    r: &str,
) -> (String, String, String, Option<i64>, String) {
    (k.into(), o.into(), g.into(), id, r.into())
}

/// A small instance shaped like production: one of everything the backfill reads, and one of
/// each thing it must leave alone.
async fn fill(db: &SqlitePool) {
    // Users 1 (ana), 2 (bo), 3 (cy). Ana's feed token is hashed (64 hex); bo has none.
    exec(
        db,
        "INSERT INTO users (id, handle, pass_hash, role, cal_token) VALUES
        (1, 'ana', 'x', 'user', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'),
        (2, 'bo', 'x', 'user', NULL),
        (3, 'cy', 'x', 'user', NULL)",
    )
    .await;
    exec(
        db,
        "INSERT INTO projects (id, name) VALUES ('zines', 'Zines')",
    )
    .await;
    // Event 10 public, 11 crew-only and shared with cy.
    exec(
        db,
        "INSERT INTO events (id, project, title, starts_at, uid, created_by, visibility) VALUES
        (10, 'zines', 'Open', 0, 'u10', 1, 'public'),
        (11, 'zines', 'Crew', 0, 'u11', 1, 'crew')",
    )
    .await;
    exec(
        db,
        "INSERT INTO calendar_shares (event_id, shared_by, shared_with) VALUES (11, 1, 3)",
    )
    .await;
    // Bo is crew of zines; a crew grant for a project that doesn't exist is left alone.
    exec(
        db,
        "INSERT INTO grants (user_id, scope, level, granted_by) VALUES
        (2, 'crew:zines', 'read', 1), (2, 'crew:gone', 'write', 1), (2, 'admin', 'manage', 1)",
    )
    .await;
    // Ana's homepage is published, her 'notes' page is not.
    exec(
        db,
        "INSERT INTO user_pages (user_id, slug, r2_key, published) VALUES
        (1, '', 'k1', 1), (1, 'notes', 'k2', 0)",
    )
    .await;
    // Site 20 is live, ana owns it, bo is invited as an editor and hasn't accepted.
    exec(
        db,
        "INSERT INTO sites (id, host_user, name) VALUES (20, 1, 'shop'), (21, 2, 'quiet')",
    )
    .await;
    exec(db, "INSERT INTO site_versions (id, site_id, state, secret_hash, expires_at) VALUES
        (30, 20, 'open', NULL, NULL),
        (31, 20, 'draft', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 9999999999),
        (32, 20, 'closed', NULL, NULL)").await;
    exec(db, "UPDATE sites SET live_version = 30 WHERE id = 20").await;
    exec(
        db,
        "INSERT INTO site_people (site_id, user_id, role, invited_by, accepted_at) VALUES
        (20, 1, 'owner', NULL, 1), (20, 2, 'editor', 1, NULL)",
    )
    .await;
}

#[tokio::test]
async fn the_backfill_keeps_what_each_person_sees() {
    let db = at_0037().await;
    fill(&db).await;
    n3xu5_db::MIGRATOR.run(&db).await.unwrap();

    assert_eq!(
        shares(&db).await,
        vec![
            row("calendar", "zines", "person", Some(2), "write"),
            row("event", "10", "anyone", None, "read"),
            row("event", "11", "person", Some(3), "read"),
            row("feed", "1", "link", None, "read"),
            row("page", "1:", "anyone", None, "read"),
            row("site", "20", "anyone", None, "read"),
            row("site", "20", "person", Some(1), "manage"),
            row("site", "20", "person", Some(2), "write"),
            row("site_version", "31", "link", None, "comment"),
        ]
    );
    // The feed keeps its secret, so subscribed calendar apps keep working, and expires.
    let (hash, expires): (String, Option<i64>) =
        sqlx::query_as("SELECT secret_hash, expires_at FROM shares WHERE object_kind = 'feed'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(hash, "a".repeat(64));
    assert!(expires.is_some());
    // The editor's invitation is still an invitation; the owner's acceptance is kept.
    let accepted: Vec<Option<i64>> = sqlx::query_scalar(
        "SELECT accepted_at FROM shares WHERE object_kind = 'site' AND grantee = 'person'
          ORDER BY grantee_id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(accepted, vec![Some(1), None]);
    // Nothing old was dropped.
    let cols: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM pragma_table_info('events') WHERE name = 'visibility')
              + (SELECT COUNT(*) FROM pragma_table_info('users') WHERE name = 'cal_token')
              + (SELECT COUNT(*) FROM pragma_table_info('user_pages') WHERE name = 'published')
              + (SELECT COUNT(*) FROM sqlite_master WHERE name IN ('calendar_shares', 'site_people'))",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(cols, 5);
}

#[tokio::test]
async fn one_grant_per_object_and_grantee() {
    let db = at_0037().await;
    n3xu5_db::MIGRATOR.run(&db).await.unwrap();
    exec(
        &db,
        "INSERT INTO shares (object_kind, object_id, grantee) VALUES ('event', '1', 'anyone')",
    )
    .await;
    let twice = sqlx::query(
        "INSERT INTO shares (object_kind, object_id, grantee) VALUES ('event', '1', 'anyone')",
    )
    .execute(&db)
    .await;
    assert!(
        twice.is_err(),
        "a second `anyone` share on one object is refused"
    );
    // Links may be many.
    for h in ["c", "d"] {
        sqlx::query(
            "INSERT INTO shares (object_kind, object_id, grantee, secret_hash, expires_at)
             VALUES ('event', '1', 'link', ?, 1)",
        )
        .bind(h.repeat(64))
        .execute(&db)
        .await
        .unwrap();
    }
    // The table's own rules: a link must expire; `anyone` can only read.
    for bad in [
        "INSERT INTO shares (object_kind, object_id, grantee, secret_hash)
         VALUES ('event', '2', 'link', 'eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee')",
        "INSERT INTO shares (object_kind, object_id, grantee, role) VALUES ('event', '2', 'anyone', 'write')",
        "INSERT INTO shares (object_kind, object_id, grantee) VALUES ('event', '2', 'person')",
        "INSERT INTO shares (object_kind, object_id, grantee) VALUES ('mailbox', '2', 'anyone')",
    ] {
        assert!(sqlx::query(bad).execute(&db).await.is_err(), "refused: {bad}");
    }
}

/// §3.4: every `object_kind` has its delete trigger, and deleting a person or group removes
/// the shares made to them.
#[tokio::test]
async fn deleting_an_object_or_a_person_deletes_its_shares() {
    let db = at_0037().await;
    fill(&db).await;
    n3xu5_db::MIGRATOR.run(&db).await.unwrap();
    exec(
        &db,
        "INSERT INTO drive_folders (id, user_id, name_ct) VALUES (40, 1, 'n')",
    )
    .await;
    exec(
        &db,
        "INSERT INTO user_files (id, user_id, r2_key, name_ct, size) VALUES (50, 1, 'f', 'n', 1)",
    )
    .await;
    exec(
        &db,
        "INSERT INTO groups (id, kind, owner_id, name_ct) VALUES (60, 'shared', 1, 'n')",
    )
    .await;
    exec(
        &db,
        "INSERT INTO shares (object_kind, object_id, grantee, grantee_id) VALUES
        ('drive_folder', '40', 'group', 60), ('drive_file', '50', 'person', 3),
        ('calendar', 'me:1', 'person', 3), ('page', '1:notes', 'person', 2)",
    )
    .await;

    let kinds = [
        ("event", "DELETE FROM events WHERE id = 10"),
        // A project going takes its events by cascade; their shares go too (event 11's).
        ("calendar", "DELETE FROM projects WHERE id = 'zines'"),
        (
            "page",
            "DELETE FROM user_pages WHERE user_id = 1 AND slug = 'notes'",
        ),
        ("site_version", "DELETE FROM site_versions WHERE id = 31"),
        ("drive_file", "DELETE FROM user_files WHERE id = 50"),
        ("drive_folder", "DELETE FROM drive_folders WHERE id = 40"),
    ];
    for (kind, delete) in kinds {
        let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shares WHERE object_kind = ?")
            .bind(kind)
            .fetch_one(&db)
            .await
            .unwrap();
        sqlx::query(delete).execute(&db).await.unwrap();
        let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shares WHERE object_kind = ?")
            .bind(kind)
            .fetch_one(&db)
            .await
            .unwrap();
        assert!(
            before > after,
            "{kind}: deleting the object removes a share"
        );
    }
    // Ana's homepage share survives her notes page going.
    let home: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM shares WHERE object_kind = 'page' AND object_id = '1:'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(home, 1);

    // A site going (with its versions) takes its shares.
    exec(&db, "UPDATE sites SET live_version = NULL WHERE id = 20").await;
    exec(&db, "DELETE FROM sites WHERE id = 20").await;
    // Cy going takes the shares made to cy; ana going takes her feed, calendar and page shares.
    exec(&db, "DELETE FROM users WHERE id = 3").await;
    let to_cy: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shares WHERE grantee_id = 3")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(to_cy, 0);
    // (Account deletion clears the grants ana made first; the table has no cascade.)
    exec(&db, "DELETE FROM grants").await;
    exec(&db, "DELETE FROM users WHERE id = 1").await;
    assert_eq!(
        shares(&db).await,
        vec![],
        "nothing points at a person or object that's gone"
    );

    // Every object_kind the table allows was covered above, or by ana going (feed).
    let allowed: String = sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE name = 'shares'")
        .fetch_one(&db)
        .await
        .unwrap();
    for kind in [
        "calendar",
        "event",
        "page",
        "site",
        "site_version",
        "drive_folder",
        "drive_file",
        "feed",
    ] {
        assert!(
            allowed.contains(&format!("'{kind}'")),
            "{kind} is an object kind"
        );
    }
}
