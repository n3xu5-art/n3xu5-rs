//! `snapshot`: a consistent, checked copy of a live database, taken without migrating it.

#[tokio::test]
async fn a_snapshot_copies_a_live_database_without_touching_it() {
    let dir = std::env::temp_dir().join(format!("n3xu5-snap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("live.db");
    let out = dir.join("copy.db");
    let _ = std::fs::remove_file(&out);

    let live = n3xu5_db::open_file(&src).await.unwrap();
    sqlx::query("INSERT INTO users (handle, pass_hash, role) VALUES ('snap', 'x', 'user')")
        .execute(&live)
        .await
        .unwrap();
    // Taken while the live pool is still open, as the server would have it.
    let applied = n3xu5_db::snapshot(&src, &out).await.unwrap();
    assert_eq!(applied, n3xu5_db::MIGRATOR.iter().count() as i64);

    let copy = sqlx::SqlitePool::connect(&format!("sqlite://{}", out.display()))
        .await
        .unwrap();
    let handle: String = sqlx::query_scalar("SELECT handle FROM users WHERE handle = 'snap'")
        .fetch_one(&copy)
        .await
        .unwrap();
    assert_eq!(handle, "snap");

    assert!(
        n3xu5_db::snapshot(&src, &out).await.is_err(),
        "never overwrites an existing file"
    );
    assert!(
        n3xu5_db::snapshot(&dir.join("missing.db"), &dir.join("x.db"))
            .await
            .is_err(),
        "never creates the source"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Review of #68: a read-only open never creates a file, never migrates and can't write.
#[tokio::test]
async fn a_read_only_open_neither_creates_nor_writes() {
    let dir = std::env::temp_dir().join(format!("n3xu5-ro-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let missing = dir.join("typo.db");
    assert!(n3xu5_db::open_read_only(&missing).await.is_err());
    assert!(!missing.exists(), "a mistyped path makes no database");

    let src = dir.join("live.db");
    let live = n3xu5_db::open_file(&src).await.unwrap();
    sqlx::query("INSERT INTO users (handle, pass_hash, role) VALUES ('ro', 'x', 'user')")
        .execute(&live)
        .await
        .unwrap();
    let ro = n3xu5_db::open_read_only(&src).await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE handle = 'ro'")
        .fetch_one(&ro)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert!(
        sqlx::query("DELETE FROM users").execute(&ro).await.is_err(),
        "read-only"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
