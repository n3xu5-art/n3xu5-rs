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

async fn run(db: &SqlitePool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(db).await.unwrap();
}

async fn ids(db: &SqlitePool, sql: &'static str) -> Vec<i64> {
    sqlx::query_scalar(sql).fetch_all(db).await.unwrap()
}

/// `keep_less` with the default settings.
async fn keep_less(db: &SqlitePool) -> u64 {
    n3xu5_web::purge::keep_less(db, &n3xu5_web::limits::Retention::default())
        .await
        .unwrap()
}

#[tokio::test]
async fn finished_tickets_go_and_the_ones_still_needed_stay() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    run(
        &db,
        "DELETE FROM tickets;
         INSERT INTO tickets (id, token, subject, status, updated_at) VALUES
           (1, 'a', 's', 'closed',      unixepoch() - 31 * 86400),
           (2, 'b', 's', 'resolved',    unixepoch() - 31 * 86400),
           (3, 'c', 's', 'closed',      unixepoch() - 29 * 86400),
           (4, 'd', 's', 'open',        unixepoch() - 900 * 86400),
           (5, 'e', 's', 'in_progress', unixepoch() - 900 * 86400),
           (6, 'f', 's', 'closed',      unixepoch() - 900 * 86400),
           (7, 'g', 's', 'closed',      unixepoch() - 900 * 86400),
           (8, 'h', 's', 'closed',      unixepoch() - 900 * 86400);
         INSERT INTO ticket_messages (ticket_id, author, body)
           SELECT id, 'guest', 'words' FROM tickets;
         INSERT INTO safety_events (category, ticket_id) VALUES ('csam-report', 6);
         INSERT INTO report_targets (ticket_id, user_id, reporter_id, decision)
           SELECT 7, a.id, b.id, 'upheld' FROM users a, users b WHERE a.handle = 'alice' AND b.handle = 'bob';
         INSERT INTO report_targets (ticket_id, user_id, reporter_id, decision)
           SELECT 8, a.id, b.id, 'cleared' FROM users a, users b WHERE a.handle = 'alice' AND b.handle = 'bob';",
    )
    .await;
    keep_less(&db).await;
    // 6 is behind a safety event (preserved); 7 still slows someone, who may contest it.
    let stay = vec![3, 4, 5, 6, 7];
    assert_eq!(ids(&db, "SELECT id FROM tickets ORDER BY id").await, stay);
    assert_eq!(
        ids(
            &db,
            "SELECT ticket_id FROM ticket_messages ORDER BY ticket_id"
        )
        .await,
        stay,
        "their words went with them"
    );
}

#[tokio::test]
async fn deleted_forum_words_are_gone_from_the_database() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    run(
        &db,
        "INSERT INTO forum_threads (id, forum_id, title, author_handle, deleted_at) VALUES
           (901, 2, 'a live thread', 'alice', NULL), (902, 2, 'a deleted thread', 'alice', 5);
         INSERT INTO forum_posts (id, thread_id, author_handle, body, deleted_at) VALUES
           (901, 901, 'alice', 'kept', NULL), (902, 901, 'alice', 'deleted', 5),
           (903, 902, 'bob', 'in a deleted thread', NULL);",
    )
    .await;
    assert!(keep_less(&db).await >= 3);
    let left: Vec<String> =
        sqlx::query_scalar("SELECT body FROM forum_posts WHERE id > 900 ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(left, ["kept", "", ""]);
    let titles: Vec<String> =
        sqlx::query_scalar("SELECT title FROM forum_threads WHERE id > 900 ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(titles, ["a live thread", ""]);
    assert_eq!(keep_less(&db).await, 0, "a second sweep finds nothing");
}

#[tokio::test]
async fn invites_and_who_asked_whom_are_forgotten() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    run(
        &db,
        "DELETE FROM invites;
         INSERT INTO invites (code_hash, created_by, used_by, created_at, expires_at)
           SELECT v.column1, a.id, CASE WHEN v.column2 THEN b.id END, unixepoch() - v.column3 * 86400,
                  unixepoch() - v.column4 * 86400
             FROM (VALUES ('used-old', 1, 31, 24), ('used-lately', 1, 29, 22),
                          ('expired-old', 0, 60, 31), ('expired-lately', 0, 60, 29),
                          ('open', 0, 60, -5), ('open-for-good', 0, 900, NULL)) v,
                  users a, users b
            WHERE a.handle = 'root' AND b.handle = 'bob';
         UPDATE users SET invited_by = (SELECT id FROM users WHERE handle = 'root')
          WHERE handle IN ('alice', 'bob');
         UPDATE users SET unfinished = 1 WHERE handle = 'bob';",
    )
    .await;
    keep_less(&db).await;
    let left: Vec<String> = sqlx::query_scalar("SELECT code_hash FROM invites ORDER BY code_hash")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(
        left,
        ["expired-lately", "open", "open-for-good", "used-lately"]
    );
    let known: Vec<String> =
        sqlx::query_scalar("SELECT handle FROM users WHERE invited_by IS NOT NULL")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(known, ["bob"], "only a guest who hasn't finished joining");
}

/// Every share, as text.
async fn shares(db: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT object_kind || ' ' || object_id || ' ' || grantee || ' ' || coalesce(grantee_id, '')
                || ' ' || role FROM shares ORDER BY 1",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

/// What is shared (0038) follows the sweeps: a guest nobody can open takes the shares made to them,
/// and forgetting who asked whom, or when someone signed in, shares and unshares nothing.
#[tokio::test]
async fn sweeps_leave_shares_right() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    run(
        &db,
        "INSERT INTO projects (id, name) VALUES ('zines', 'Zines');
         UPDATE users SET cal_token = '1111111111111111111111111111111111111111111111111111111111111111',
                invited_by = (SELECT id FROM users WHERE handle = 'root'), last_sign_in = 1798152784
          WHERE handle = 'alice';
         INSERT INTO sites (id, host_user, name) SELECT 20, id, 'shop' FROM users WHERE handle = 'alice';
         INSERT INTO grants (user_id, scope) SELECT id, 'crew:zines' FROM users WHERE handle = 'bob';",
    )
    .await;
    let before = shares(&db).await;
    assert!(before.len() >= 2, "{before:?}");
    // A guest given things by hand (no page offers it).
    run(
        &db,
        "INSERT INTO users (id, handle, pass_hash, role, unfinished, created_at) VALUES (900, 'sam', '!', 'user', 1, 1);
         INSERT INTO grants (user_id, scope) VALUES (900, 'crew:zines');
         INSERT INTO site_people (site_id, user_id, role) VALUES (20, 900, 'editor');",
    )
    .await;
    assert_eq!(shares(&db).await.len(), before.len() + 2);
    assert!(keep_less(&db).await >= 2);
    assert_eq!(shares(&db).await.len(), before.len() + 2);
    n3xu5_web::purge::purge_expired(&db).await.unwrap();
    assert_eq!(shares(&db).await, before);
}

#[tokio::test]
async fn a_sign_in_is_kept_as_its_week() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    run(
        &db,
        // Thursday 2026-12-24 22:53:04, Monday 2026-12-21 00:00:00, and the second before it.
        "UPDATE users SET last_sign_in = NULL;
         UPDATE users SET last_sign_in = 1798152784 WHERE handle = 'alice';
         UPDATE users SET last_sign_in = 1797811200 WHERE handle = 'bob';
         UPDATE users SET last_sign_in = 1797811199 WHERE handle = 'carol';",
    )
    .await;
    keep_less(&db).await;
    let at: Vec<(String, String)> = sqlx::query_as(
        "SELECT handle, strftime('%w %F %T', last_sign_in, 'unixepoch') FROM users
          WHERE last_sign_in IS NOT NULL ORDER BY handle",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let at: Vec<(&str, &str)> = at.iter().map(|(h, t)| (h.as_str(), t.as_str())).collect();
    assert_eq!(
        at,
        [
            ("alice", "1 2026-12-21 00:00:00"),
            ("bob", "1 2026-12-21 00:00:00"),
            ("carol", "1 2026-12-14 00:00:00"),
        ]
    );
}

/// The server's log outlives sessions and is read by whoever fixes the server, so no line may say
/// which member did something. The one exception is an admin's own act on a member.
#[test]
fn no_log_line_names_a_member() {
    fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                sources(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    for dir in [
        "crates/web/src",
        "crates/auth/src",
        "crates/store/src",
        "bins/n3xu5d/src",
    ] {
        sources(&std::path::Path::new(ROOT).join(dir), &mut files);
    }
    let call = regex::Regex::new(r"(?s)tracing::(?:info|warn|error)!\((.*?)\);").unwrap();
    let names = regex::Regex::new(
        r"\b(user_id|uid|user|member|handle|address|email|ip|token|session|by)\b\s*(=|,|\))",
    )
    .unwrap();
    let mut lines = 0;
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for c in call.captures_iter(&text) {
            lines += 1;
            if c[1].contains("safety hold placed by an admin") {
                continue;
            }
            assert!(!names.is_match(&c[1]), "{}: {}", f.display(), &c[0]);
        }
    }
    assert!(lines > 40, "the scan still finds the log lines ({lines})");
}
