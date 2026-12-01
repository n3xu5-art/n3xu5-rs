//! RS-119: 0033 (member sites) applies to a database at 0032 that already holds data, and
//! leaves that data as it was.

use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

#[tokio::test]
async fn sites_apply_on_top_of_a_0032_database_with_data() {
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
    let migrator = &n3xu5_db::MIGRATOR;
    migrator.run_to(32, &db).await.unwrap();
    let has_sites: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name = 'sites'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(has_sites, 0, "the copy stops at 0032");
    let uid: i64 = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, role) VALUES ('host', 'x', 'user') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();

    migrator.run(&db).await.unwrap();
    let latest: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(latest >= 33);
    let handle: String = sqlx::query_scalar("SELECT handle FROM users WHERE id = ?")
        .bind(uid)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(handle, "host");

    let site: i64 =
        sqlx::query_scalar("INSERT INTO sites (host_user, name) VALUES (?, 'shop') RETURNING id")
            .bind(uid)
            .fetch_one(&db)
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
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE site_id = ?"
        )))
        .bind(site)
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(n, 0, "{table} exists and starts empty");
    }
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'
           AND name IN ('site_files', 'site_gone')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(tables, 2);
}
