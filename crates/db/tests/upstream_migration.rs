//! RS-125: 0035 (upstream sign-in) applies to a database at 0034 that holds data: existing
//! sessions and codes read as password sign-ins, and links go with their account.

use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

#[tokio::test]
async fn upstream_applies_on_top_of_a_0034_database_with_data() {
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
    migrator.run_to(34, &db).await.unwrap();
    let uid: i64 = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, role) VALUES ('carol', 'x', 'user') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO idp_sessions (token_hash, user_id, stage, auth_time, expires_at)
         VALUES ('t', ?, 'full', unixepoch(), unixepoch() + 60)",
    )
    .bind(uid)
    .execute(&db)
    .await
    .unwrap();

    migrator.run(&db).await.unwrap();
    let first: String = sqlx::query_scalar("SELECT first_factor FROM idp_sessions")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(
        first, "pwd",
        "a session from before reads as a password sign-in"
    );
    assert!(
        sqlx::query("UPDATE idp_sessions SET first_factor = 'other'")
            .execute(&db)
            .await
            .is_err(),
        "only pwd or fed"
    );

    let link = |provider: &'static str, key: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query(
                "INSERT INTO upstream_links (user_id, provider, subject_key) VALUES (?, ?, ?)",
            )
            .bind(uid)
            .bind(provider)
            .bind(key)
            .execute(&db)
            .await
        }
    };
    link("gitlab", "k1").await.unwrap();
    assert!(
        link("gitlab", "k2").await.is_err(),
        "one link per provider per account"
    );
    assert!(
        link("github", "k1").await.is_err(),
        "a subject links one account"
    );
    sqlx::query(
        "INSERT INTO upstream_logins (state_hash, provider, verifier, nonce, link_user_id, expires_at)
         VALUES ('s', 'gitlab', 'v', 'n', ?, unixepoch() + 600)",
    )
    .bind(uid)
    .execute(&db)
    .await
    .unwrap();

    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(uid)
        .execute(&db)
        .await
        .unwrap();
    for (table, sql) in [
        ("upstream_links", "SELECT COUNT(*) FROM upstream_links"),
        ("upstream_logins", "SELECT COUNT(*) FROM upstream_logins"),
    ] {
        let n: i64 = sqlx::query_scalar(sql).fetch_one(&db).await.unwrap();
        assert_eq!(n, 0, "{table} goes with the account");
    }
}
