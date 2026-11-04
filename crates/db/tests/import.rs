//! RS-50: importing a real-format `wrangler d1 export` (tests/fixtures/d1-export.sql, made with
//! wrangler 2026-11-04 from the baseline schema plus a reference-only chat table and the old
//! session `label` column, with a few rows).

use n3xu5_db::import::{ImportError, import_d1};

fn dump() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/d1-export.sql"
    ))
    .unwrap()
}

fn fresh(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("n3xu5-import-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("n3xu5.db")
}

#[tokio::test]
async fn a_wrangler_export_imports_into_a_fresh_database() {
    let target = fresh("ok");
    let report = import_d1(&target, &dump()).await.unwrap();
    let copied = |t: &str| report.copied.iter().find(|(n, _)| n == t).map(|(_, c)| *c);
    assert_eq!(copied("users"), Some(2));
    assert_eq!(copied("mail_objects"), Some(1));
    assert_eq!(copied("user_pages"), Some(1));
    assert_eq!(copied("user_files"), Some(1));
    assert!(
        report.skipped_tables.contains(&"chat_messages".to_string()),
        "reference-only"
    );
    assert!(
        report.skipped_tables.contains(&"sessions".to_string()),
        "transient"
    );
    assert!(
        report.dropped_columns.is_empty()
            || report.dropped_columns.iter().all(|(t, _)| t != "users"),
        "{:?}",
        report.dropped_columns
    );

    let db = n3xu5_db::open_file(&target).await.unwrap();
    let (handle, key, invited): (String, String, Option<i64>) =
        sqlx::query_as("SELECT handle, pgp_pubkey, invited_by FROM users WHERE id = 2 OR handle = 'alice' ORDER BY id LIMIT 1")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(handle, "alice");
    assert_eq!(
        key, "line1\nline2 'quoted'",
        "multi-line values and quotes survive"
    );
    assert_eq!(invited, None);
    let bob_invited: Option<i64> =
        sqlx::query_scalar("SELECT invited_by FROM users WHERE handle = 'bob'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(bob_invited, Some(1), "references keep their ids");
    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(sessions, 0, "sessions don't survive the cutover");
    // Columns n3xu5d added take their defaults; new rows don't reuse imported ids.
    let (week_start, joined_open): (i64, i64) =
        sqlx::query_as("SELECT week_start, joined_open FROM users WHERE handle = 'bob'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!((week_start, joined_open), (0, 0));
    let next: i64 = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash) VALUES ('carol', 'x') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(next, 3);
    assert!(
        !target.with_extension("import-staging.db").exists(),
        "staging cleaned up"
    );
}

#[tokio::test]
async fn it_imports_only_once_and_refuses_a_broken_dump() {
    let target = fresh("once");
    import_d1(&target, &dump()).await.unwrap();
    assert!(matches!(
        import_d1(&target, &dump()).await,
        Err(ImportError::NotEmpty(_))
    ));
    let other = fresh("broken");
    assert!(matches!(
        import_d1(&other, "CREATE TABLE users (; nonsense").await,
        Err(ImportError::BadDump(_))
    ));
}
