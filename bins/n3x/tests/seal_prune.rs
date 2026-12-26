//! `n3x seal prune` through the binary: counts first, removes only with --apply, prints counts
//! and nothing else, and a database path that doesn't exist is an error that makes no file.

use std::process::Command;

fn n3x(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_n3x"))
        .args(["seal", "prune"])
        .args(args)
        .output()
        .unwrap()
}

#[tokio::test]
async fn prune_counts_then_removes_and_prints_counts_only() {
    let dir = std::env::temp_dir().join(format!("n3x-seal-prune-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (key_a, key_b) = (dir.join("a.key"), dir.join("b.key"));
    std::fs::write(&key_a, "a1".repeat(32)).unwrap();
    std::fs::write(&key_b, "b2".repeat(32)).unwrap();
    let a = n3xu5_web::sealed_rows::read_key_file(&key_a).unwrap();
    let b = n3xu5_web::sealed_rows::read_key_file(&key_b).unwrap();

    let db_path = dir.join("n3xu5.db");
    let db = n3xu5_db::open_file(&db_path).await.unwrap();
    let uid: i64 = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, role) VALUES ('sp', 'x', 'user') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    for key in [&a, &b] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO user_factors (user_id, method) VALUES (?, 'totp') RETURNING id",
        )
        .bind(uid)
        .fetch_one(&db)
        .await
        .unwrap();
        sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
            .bind(key.seal(b"x", format!("totp:{uid}:{id}").as_bytes()))
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
    }
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_factors")
            .fetch_one(&db)
            .await
            .unwrap()
    };
    let db_arg = db_path.to_str().unwrap();
    let key_arg = key_a.to_str().unwrap();

    let out = n3x(&["--db", db_arg, "--key-file", key_arg]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("1 sealed factor(s) open with this key; 1 open with none"),
        "{err}"
    );
    assert!(out.stdout.is_empty());
    let short = n3xu5_web::sealed_rows::short_fingerprint(a.fingerprint());
    assert!(
        err.contains(&format!("key on record: none; this key: {short}")),
        "{err}"
    );
    assert_eq!(count().await, 2, "counting removes nothing");

    let out = n3x(&["--db", db_arg, "--key-file", key_arg, "--apply"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("removed 1 factor(s)"), "{err}");
    assert_eq!(count().await, 1);

    let missing = dir.join("typo.db");
    let out = n3x(&["--db", missing.to_str().unwrap(), "--key-file", key_arg]);
    assert!(!out.status.success());
    assert!(!missing.exists(), "a mistyped path makes no database");

    // `seal fingerprint` prints the same short fingerprint, on stdout, and nothing else.
    let out = Command::new(env!("CARGO_BIN_EXE_n3x"))
        .args(["seal", "fingerprint", "--key-file", key_arg])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), short);

    db.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// The lost-key path through the binary: with nothing on record and nothing opening, a plain
/// prune refuses (the key looks wrong), `--key-lost none` needs the exact count, and with it
/// `--apply` removes the rows and exits cleanly.
#[tokio::test]
async fn a_lost_key_is_declared_with_the_exact_count_through_the_binary() {
    let dir = std::env::temp_dir().join(format!("n3x-seal-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (key_now, key_gone) = (dir.join("now.key"), dir.join("gone.key"));
    std::fs::write(&key_now, "c3".repeat(32)).unwrap();
    std::fs::write(&key_gone, "d4".repeat(32)).unwrap();
    let gone = n3xu5_web::sealed_rows::read_key_file(&key_gone).unwrap();

    let db_path = dir.join("n3xu5.db");
    let db = n3xu5_db::open_file(&db_path).await.unwrap();
    let uid: i64 = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, role) VALUES ('kl', 'x', 'user') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    for _ in 0..2 {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO user_factors (user_id, method) VALUES (?, 'totp') RETURNING id",
        )
        .bind(uid)
        .fetch_one(&db)
        .await
        .unwrap();
        sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
            .bind(gone.seal(b"x", format!("totp:{uid}:{id}").as_bytes()))
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
    }
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_factors")
            .fetch_one(&db)
            .await
            .unwrap()
    };
    let db_arg = db_path.to_str().unwrap();
    let key_arg = key_now.to_str().unwrap();

    let out = n3x(&["--db", db_arg, "--key-file", key_arg, "--apply"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "a key that opens nothing looks wrong"
    );
    assert!(err.contains("--key-lost none --expect 2"), "{err}");
    assert_eq!(count().await, 2);

    let out = n3x(&[
        "--db",
        db_arg,
        "--key-file",
        key_arg,
        "--key-lost",
        "none",
        "--expect",
        "3",
        "--apply",
    ]);
    assert!(!out.status.success(), "the wrong count is refused");
    assert_eq!(count().await, 2);

    let out = n3x(&[
        "--db",
        db_arg,
        "--key-file",
        key_arg,
        "--key-lost",
        "none",
        "--expect",
        "2",
        "--apply",
    ]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("removed 2 factor(s)"), "{err}");
    assert!(
        out.stdout.is_empty(),
        "counts go to stderr, nothing to stdout"
    );
    assert_eq!(count().await, 0);

    db.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}
