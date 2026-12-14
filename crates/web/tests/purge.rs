//! The hourly sweep of expired rows (audit 2026-11-11, §7.2): it removes every table's expired
//! rows and leaves the live ones alone. Every reader treats an expired row like a missing one,
//! so this changes no behaviour, only what stays on disk.

mod common;

use common::*;
use sqlx::SqlitePool;

async fn insert_pair(
    db: &SqlitePool,
    expired_sql: &str,
    live_sql: &str,
    uid: i64,
    (old, live): (i64, i64),
) {
    for (sql, expiry) in [(expired_sql, old), (live_sql, live)] {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(uid)
            .bind(expiry)
            .execute(db)
            .await
            .unwrap();
    }
}

async fn insert_expiry_pair(
    db: &SqlitePool,
    expired_sql: &str,
    live_sql: &str,
    (old, live): (i64, i64),
) {
    for (sql, expiry) in [(expired_sql, old), (live_sql, live)] {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(expiry)
            .execute(db)
            .await
            .unwrap();
    }
}

async fn count(db: &SqlitePool, sql: &str, key: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(key)
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn expired_rows_are_swept_and_live_ones_stay() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'alice'")
        .fetch_one(&db)
        .await
        .unwrap();
    let now = unix_now() as i64;
    // Two hours gone: past the hour OIDC rows are kept after they expire.
    let (old, live) = (now - 7200, now + 3600);

    insert_pair(
        &db,
        "INSERT INTO sessions (token_hash, user_id, stage, expires_at)
         VALUES ('expired-sessions', ?, 'full', ?)",
        "INSERT INTO sessions (token_hash, user_id, stage, expires_at)
         VALUES ('live-sessions', ?, 'full', ?)",
        uid,
        (old, live),
    )
    .await;

    insert_pair(
        &db,
        "INSERT INTO idp_sessions (token_hash, user_id, stage, auth_time, expires_at)
         VALUES ('expired-idp_sessions', ?, 'full', 0, ?)",
        "INSERT INTO idp_sessions (token_hash, user_id, stage, auth_time, expires_at)
         VALUES ('live-idp_sessions', ?, 'full', 0, ?)",
        uid,
        (old, live),
    )
    .await;

    insert_pair(
        &db,
        "INSERT INTO pgp_challenges (nonce_hash, user_id, expires_at)
         VALUES ('expired-pgp_challenges', ?, ?)",
        "INSERT INTO pgp_challenges (nonce_hash, user_id, expires_at)
         VALUES ('live-pgp_challenges', ?, ?)",
        uid,
        (old, live),
    )
    .await;

    insert_expiry_pair(
        &db,
        "INSERT INTO rp_logins (state_hash, tenant, verifier, nonce, return_to, expires_at)
         VALUES ('expired-rp_logins', 'n3xu5.art', 'v', 'n', '/mail', ?)",
        "INSERT INTO rp_logins (state_hash, tenant, verifier, nonce, return_to, expires_at)
         VALUES ('live-rp_logins', 'n3xu5.art', 'v', 'n', '/mail', ?)",
        (old, live),
    )
    .await;

    insert_pair(
        &db,
        "INSERT INTO recovery_tokens (user_id, method, token_hash, expires_at)
         VALUES (?, 'admin', 'expired-recovery_tokens', ?)",
        "INSERT INTO recovery_tokens (user_id, method, token_hash, expires_at)
         VALUES (?, 'admin', 'live-recovery_tokens', ?)",
        uid,
        (old, live),
    )
    .await;

    insert_pair(
        &db,
        "INSERT INTO oidc_codes
           (code_hash, client_id, user_id, redirect_uri, code_challenge, auth_time, expires_at)
         VALUES ('expired-oidc_codes', 'n3xu5-apex', ?, 'https://n3xu5.art/auth/callback', 'c', 0, ?)",
        "INSERT INTO oidc_codes
           (code_hash, client_id, user_id, redirect_uri, code_challenge, auth_time, expires_at)
         VALUES ('live-oidc_codes', 'n3xu5-apex', ?, 'https://n3xu5.art/auth/callback', 'c', 0, ?)",
        uid,
        (old, live),
    )
    .await;

    insert_pair(
        &db,
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, expires_at)
         VALUES ('expired-oidc_tokens', 'n3xu5-apex', ?, ?)",
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, expires_at)
         VALUES ('live-oidc_tokens', 'n3xu5-apex', ?, ?)",
        uid,
        (old, live),
    )
    .await;

    insert_pair(
        &db,
        "INSERT INTO oidc_refresh (token_hash, client_id, user_id, auth_time, expires_at)
         VALUES ('expired-oidc_refresh', 'claude-calendar', ?, 0, ?)",
        "INSERT INTO oidc_refresh (token_hash, client_id, user_id, auth_time, expires_at)
         VALUES ('live-oidc_refresh', 'claude-calendar', ?, 0, ?)",
        uid,
        (old, live),
    )
    .await;

    let expired_factor: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method, confirmed) VALUES (?, 'totp', 0) RETURNING id",
    )
    .bind(uid)
    .fetch_one(&db)
    .await
    .unwrap();
    let live_factor: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method, confirmed) VALUES (?, 'totp', 0) RETURNING id",
    )
    .bind(uid)
    .fetch_one(&db)
    .await
    .unwrap();
    for (factor, expiry) in [(expired_factor, old), (live_factor, live)] {
        sqlx::query(
            "INSERT INTO email_codes (factor_id, code_hash, expires_at, sent_at)
             VALUES (?, 'x', ?, ?)",
        )
        .bind(factor)
        .bind(expiry)
        .bind(now)
        .execute(&db)
        .await
        .unwrap();
    }

    let gone = n3xu5_web::purge::purge_expired(&db).await.unwrap();
    assert_eq!(gone, 9, "one expired row in each of nine tables");

    for (table, column) in [
        ("sessions", "token_hash"),
        ("idp_sessions", "token_hash"),
        ("pgp_challenges", "nonce_hash"),
        ("rp_logins", "state_hash"),
        ("recovery_tokens", "token_hash"),
        ("oidc_codes", "code_hash"),
        ("oidc_tokens", "token_hash"),
        ("oidc_refresh", "token_hash"),
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?");
        assert_eq!(
            count(&db, &sql, &format!("expired-{table}")).await,
            0,
            "{table}"
        );
        assert_eq!(
            count(&db, &sql, &format!("live-{table}")).await,
            1,
            "{table}"
        );
    }
    for (factor, expected) in [(expired_factor, 0), (live_factor, 1)] {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_codes WHERE factor_id = ?")
            .bind(factor)
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(n, expected, "email_codes factor {factor}");
    }
}
