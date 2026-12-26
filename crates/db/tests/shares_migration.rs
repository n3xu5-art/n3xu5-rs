//! RS-145 step 1: 0038 (`shares`) applies to a database at 0037 that holds data, backfills from
//! the columns it replaces as SHARING §8 says, and deletes shares with their object (§3.4).

use std::borrow::Cow;
use std::str::FromStr;

use sqlx::SqlitePool;
use sqlx::migrate::Migrator;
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

type Grant = (
    String,
    String,
    String,
    Option<i64>,
    String,
    Option<String>,
    Option<i64>,
);

/// What the backfill would make from the old columns as they are now.
async fn from_old_columns(db: &SqlitePool) -> Vec<Grant> {
    sqlx::query_as(
        "SELECT * FROM (
           SELECT 'event' k, CAST(id AS TEXT) o, 'anyone' g, NULL gi, 'read' r, NULL s, NULL a
             FROM events WHERE visibility = 'public'
           UNION ALL SELECT 'event', CAST(event_id AS TEXT), 'person', shared_with, 'read', NULL, NULL
             FROM calendar_shares
           UNION ALL SELECT 'calendar', p.id, 'person', g.user_id, 'write', NULL, NULL
             FROM grants g JOIN projects p ON g.scope = 'crew:' || p.id WHERE p.id NOT LIKE 'me:%'
           UNION ALL SELECT 'feed', CAST(id AS TEXT), 'link', NULL, 'read', cal_token, NULL
             FROM users WHERE length(cal_token) = 64
           UNION ALL SELECT 'page', CAST(user_id AS TEXT) || ':' || slug, 'anyone', NULL, 'read', NULL, NULL
             FROM user_pages WHERE published = 1
           UNION ALL SELECT 'site', CAST(site_id AS TEXT), 'person', user_id,
                  CASE role WHEN 'owner' THEN 'manage' ELSE 'write' END, NULL, accepted_at
             FROM site_people
           UNION ALL SELECT 'site', CAST(id AS TEXT), 'anyone', NULL, 'read', NULL, NULL
             FROM sites WHERE live_version IS NOT NULL
           UNION ALL SELECT 'site_version', CAST(id AS TEXT), 'link', NULL, 'comment', secret_hash, NULL
             FROM site_versions WHERE state = 'draft' AND secret_hash IS NOT NULL AND expires_at IS NOT NULL
         ) ORDER BY 1, 2, 3, 4, 6",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

async fn in_shares(db: &SqlitePool) -> Vec<Grant> {
    sqlx::query_as(
        "SELECT object_kind, object_id, grantee, grantee_id, role, secret_hash, accepted_at
           FROM shares ORDER BY 1, 2, 3, 4, 6",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

/// Until step 6, writes go to the old columns and the mirror triggers keep `shares` in step:
/// after any run of writes, `shares` is what the backfill would make from the columns.
#[tokio::test]
async fn the_mirror_keeps_shares_in_step_with_the_old_columns() {
    let db = at_0037().await;
    fill(&db).await;
    n3xu5_db::MIGRATOR.run(&db).await.unwrap();
    assert_eq!(
        in_shares(&db).await,
        from_old_columns(&db).await,
        "after the backfill"
    );

    let steps: &[&'static str] = &[
        // Events: made public, made private, a new public one, shared and unshared.
        "UPDATE events SET visibility = 'crew' WHERE id = 10",
        "UPDATE events SET visibility = 'public' WHERE id = 11",
        "INSERT INTO events (id, project, title, starts_at, uid, created_by, visibility)
           VALUES (12, 'zines', 'New', 0, 'u12', 2, 'public')",
        "INSERT INTO calendar_shares (event_id, shared_by, shared_with) VALUES (12, 2, 1)",
        "DELETE FROM calendar_shares WHERE event_id = 11",
        // Crew: added, removed, re-scoped; a grant before its project exists.
        "INSERT INTO grants (user_id, scope, level, granted_by) VALUES (3, 'crew:zines', 'write', 1)",
        "DELETE FROM grants WHERE user_id = 2 AND scope = 'crew:zines'",
        "INSERT INTO grants (user_id, scope, level, granted_by) VALUES (1, 'crew:later', 'read', 1)",
        "INSERT INTO projects (id, name) VALUES ('later', 'Later')",
        "UPDATE grants SET scope = 'crew:zines' WHERE user_id = 1 AND scope = 'crew:later'",
        // A crew grant never reaches a member's own calendar; a scope that only looks like one
        // (other case) is not a crew grant.
        "INSERT INTO projects (id, name) VALUES ('me:2', 'bo')",
        "INSERT INTO grants (user_id, scope, level, granted_by) VALUES (3, 'crew:me:2', 'write', 1)",
        "INSERT INTO grants (user_id, scope, level, granted_by) VALUES (3, 'CREW:later', 'write', 1)",
        // A member imported with a feed already hashed.
        "INSERT INTO users (id, handle, pass_hash, role, cal_token) VALUES
           (5, 'di', 'x', 'user', '1111111111111111111111111111111111111111111111111111111111111111')",
        // The feed: reset, set, cleared.
        "UPDATE users SET cal_token = 'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc' WHERE id = 1",
        "UPDATE users SET cal_token = 'dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd' WHERE id = 2",
        "UPDATE users SET cal_token = NULL WHERE id = 2",
        // Pages: published, unpublished, replaced while unpublished, upserted.
        "UPDATE user_pages SET published = 1 WHERE slug = 'notes'",
        "UPDATE user_pages SET published = 0 WHERE slug = ''",
        "INSERT OR REPLACE INTO user_pages (user_id, slug, r2_key, published) VALUES (1, 'notes', 'k3', 0)",
        "INSERT INTO user_pages (user_id, slug, r2_key, published) VALUES (2, '', 'k4', 1)
           ON CONFLICT (user_id, slug) DO UPDATE SET published = excluded.published",
        "INSERT INTO user_pages (user_id, slug, r2_key, published) VALUES (2, '', 'k4', 0)
           ON CONFLICT (user_id, slug) DO UPDATE SET published = excluded.published",
        // Sites: an invitation accepted, an editor removed, taken offline, a draft linked,
        // relinked and closed.
        "UPDATE site_people SET accepted_at = 5 WHERE site_id = 20 AND user_id = 2",
        "INSERT INTO site_people (site_id, user_id, role, invited_by) VALUES (20, 3, 'editor', 1)",
        "DELETE FROM site_people WHERE site_id = 20 AND user_id = 3",
        "UPDATE sites SET live_version = NULL WHERE id = 20",
        "UPDATE site_versions SET state = 'draft',
           secret_hash = 'eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee',
           expires_at = 9999999999 WHERE id = 30",
        "UPDATE site_versions SET secret_hash = 'ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff'
           WHERE id = 31",
        "UPDATE site_versions SET state = 'closed', secret_hash = NULL WHERE id = 30",
        "UPDATE sites SET live_version = 32 WHERE id = 20",
        "INSERT INTO site_versions (id, site_id, state, secret_hash, expires_at) VALUES
           (33, 21, 'draft', '0000000000000000000000000000000000000000000000000000000000000000', 9999999999)",
    ];
    for step in steps {
        exec(&db, step).await;
        assert_eq!(
            in_shares(&db).await,
            from_old_columns(&db).await,
            "after: {step}"
        );
    }
}

async fn schema(db: &SqlitePool) -> Vec<(String, Option<String>)> {
    sqlx::query_as("SELECT name, sql FROM sqlite_master ORDER BY type, name")
        .fetch_all(db)
        .await
        .unwrap()
}

/// The rows of the tables 0041 on added, as text.
async fn media(db: &SqlitePool) -> Vec<String> {
    let mut out = Vec::new();
    for sql in [
        "SELECT id || upstream || user_id FROM media_links",
        "SELECT link_id || ':' || user_id || jf_user FROM media_people ORDER BY 1",
        "SELECT token_hash || user_id || expires_at FROM media_invites",
        "SELECT link_id || month || bytes FROM media_usage",
        "SELECT token_hash || user_id FROM account_finishes",
        "SELECT id || handle || unfinished || coalesce(invited_by, '-') FROM users ORDER BY id",
    ] {
        out.extend(
            sqlx::query_scalar::<_, String>(sql)
                .fetch_all(db)
                .await
                .unwrap(),
        );
    }
    out
}

/// The live server has had 0041 to 0043 since 12-24, with rows in them, and takes 0038 after them.
/// The shares and the schema come out as in order, and nothing of the later tables' changes.
#[tokio::test]
async fn a_database_already_ahead_gets_the_same_shares() {
    // Gil, crew by an administrator's hand, will be a guest where 0043 is in.
    let gil = "INSERT INTO users (id, handle, pass_hash, role, invited_by) VALUES (4, 'gil', '!', 'user', 1);
               INSERT INTO grants (user_id, scope, level, granted_by) VALUES (4, 'crew:zines', 'read', 1);";
    let in_order = at_0037().await;
    fill(&in_order).await;
    sqlx::raw_sql(gil).execute(&in_order).await.unwrap();
    n3xu5_db::MIGRATOR.run(&in_order).await.unwrap();
    let want = in_shares(&in_order).await;
    assert!(want.iter().any(|s| s.0 == "calendar" && s.3 == Some(4)));

    for ahead in [43, 45, 47] {
        let db = at_0037().await;
        fill(&db).await;
        sqlx::raw_sql(gil).execute(&db).await.unwrap();
        let early = Migrator {
            migrations: Cow::Owned(
                n3xu5_db::MIGRATOR
                    .iter()
                    .filter(|m| m.version <= ahead && !(38..=40).contains(&m.version))
                    .cloned()
                    .collect(),
            ),
            ..Migrator::DEFAULT
        };
        early.run(&db).await.unwrap();
        let there = schema(&db).await.iter().any(|(name, _)| name == "shares");
        assert!(!there, "0038 comes last");
        sqlx::raw_sql(
            "UPDATE users SET unfinished = 1 WHERE id = 4;
             INSERT INTO media_links (id, user_id, upstream, link_key) VALUES (1, 1, 'http://100.64.0.1:8096', 'k');
             INSERT INTO media_people (link_id, user_id, jf_user, made_here) VALUES
               (1, 1, '11111111111111111111111111111111', 0), (1, 4, '44444444444444444444444444444444', 1);
             INSERT INTO media_invites (token_hash, link_id, expires_at, user_id) VALUES
               ('6666666666666666666666666666666666666666666666666666666666666666', 1, 9999999999, 4);
             INSERT INTO media_usage (link_id, month, bytes) VALUES (1, '2026-12', 5);
             INSERT INTO account_finishes (token_hash, user_id, expires_at) VALUES
               ('7777777777777777777777777777777777777777777777777777777777777777', 4, 9999999999);",
        )
        .execute(&db)
        .await
        .unwrap();
        if ahead >= 45 {
            sqlx::raw_sql(
                "INSERT INTO media_kids (link_id, user_id, jf_user, name, rating, opens, closes, minutes, ahead)
                   VALUES (1, 4, '55555555555555555555555555555555', 'Robin', 7, 0, 0, 60, 0);
                 INSERT INTO media_perf VALUES (1, '2026-12-21', 'page', 1, 1, 0, 0, 0, 0);",
            )
            .execute(&db)
            .await
            .unwrap();
        }
        if ahead >= 47 {
            exec(
                &db,
                "INSERT INTO hidden_pages (user_id, slug) VALUES (1, 'site:20')",
            )
            .await;
        }
        let before = media(&db).await;

        n3xu5_db::MIGRATOR.run(&db).await.unwrap();
        assert_eq!(in_shares(&db).await, want, "ahead at {ahead}");
        assert_eq!(from_old_columns(&db).await, want, "ahead at {ahead}");
        assert_eq!(media(&db).await, before, "ahead at {ahead}");
        assert_eq!(schema(&db).await, schema(&in_order).await);
        let broken = sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&db)
            .await
            .unwrap();
        assert!(broken.is_empty(), "ahead at {ahead}");

        // The mirror works there too, and a guest takes their shares and their children along.
        exec(&db, "UPDATE events SET visibility = 'public' WHERE id = 11").await;
        exec(&db, "DELETE FROM users WHERE id = 4").await;
        let now = in_shares(&db).await;
        assert_eq!(now, from_old_columns(&db).await, "ahead at {ahead}");
        assert!(!now.iter().any(|s| s.3 == Some(4)));
        let kids: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_kids")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(kids, 0);
        let hidden: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM hidden_pages")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(hidden, i64::from(ahead >= 47));
    }
}

/// The live server's own order (12-23): 0041 and 0043 went out alone, so everything else, 0042
/// between them too, comes to it at once with the 12-30 build.
#[tokio::test]
async fn the_live_server_takes_everything_waiting_for_it() {
    let in_order = at_0037().await;
    fill(&in_order).await;
    n3xu5_db::MIGRATOR.run(&in_order).await.unwrap();

    let live = at_0037().await;
    fill(&live).await;
    let apart = Migrator {
        migrations: Cow::Owned(
            (n3xu5_db::MIGRATOR.iter())
                .filter(|m| m.version <= 37 || [41, 43].contains(&m.version))
                .cloned()
                .collect(),
        ),
        ..Migrator::DEFAULT
    };
    apart.run(&live).await.unwrap();
    exec(
        &live,
        "INSERT INTO media_links (id, user_id, upstream) VALUES (1, 1, 'http://100.64.0.1:8096')",
    )
    .await;

    n3xu5_db::MIGRATOR.run(&live).await.unwrap();
    assert_eq!(schema(&live).await, schema(&in_order).await);
    assert_eq!(in_shares(&live).await, in_shares(&in_order).await);
    let broken = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&live)
        .await
        .unwrap();
    assert!(broken.is_empty());
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_links WHERE link_key IS NULL")
        .fetch_one(&live)
        .await
        .unwrap();
    assert_eq!(kept, 1);
}
