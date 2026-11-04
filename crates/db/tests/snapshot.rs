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
