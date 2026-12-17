//! Review of #67: a server whose sealing key file isn't the one its database was first started
//! with refuses to start, even when no sealed row would show it, and a wrong key on the first
//! start is never recorded as the right one.

use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Production mode (a database file and a key file), in this test's own folder.
fn config(dir: &std::path::Path, key: &str) -> Config {
    let key_file = dir.join(format!("seal-{key}.key"));
    std::fs::write(&key_file, key.repeat(32)).unwrap();
    Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = false
        seed = "{ROOT}/scenarios/seed.json"
        data_dir = "{data}"
        secrets_key_file = "{key_file}"
        [[tenant]]
        domain = "n3xu5.art"
        kind = "coop"
        "#,
        data = dir.join("data").display(),
        key_file = key_file.display(),
    ))
    .unwrap()
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("n3xu5-keycheck-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn fingerprints(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM instance_keys WHERE purpose = 'seal'")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn stored(state: &AppState) -> Vec<u8> {
    sqlx::query_scalar("SELECT fingerprint FROM instance_keys WHERE purpose = 'seal'")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn another_key_file_is_refused_with_nothing_sealed() {
    let dir = folder("empty");
    let first = AppState::build(config(&dir, "11")).await.unwrap();
    assert_eq!(
        fingerprints(&first).await,
        1,
        "recorded on the first good start"
    );
    drop(first);

    let Err(e) = AppState::build(config(&dir, "22")).await else {
        panic!("another key must be refused");
    };
    assert!(e.to_string().contains("isn't the key this database"), "{e}");

    let again = AppState::build(config(&dir, "11")).await.unwrap();
    assert_eq!(fingerprints(&again).await, 1);
    drop(again);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A database from before the fingerprint (live on 12-23) with sealed rows: started with the wrong
/// key, the rows refuse it and nothing is recorded; the right key then starts and is recorded.
#[tokio::test]
async fn a_wrong_key_on_the_first_start_is_not_recorded() {
    let dir = folder("rows");
    let right = AppState::build(config(&dir, "33")).await.unwrap();
    let db = right.db().await;
    sqlx::query("DELETE FROM instance_keys")
        .execute(&db)
        .await
        .unwrap();
    let uid: i64 = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, role) VALUES ('kc', 'x', 'user') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method) VALUES (?, 'totp') RETURNING id",
    )
    .bind(uid)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(
            right
                .0
                .seal
                .seal(b"x", format!("totp:{uid}:{id}").as_bytes()),
        )
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    drop(db);
    drop(right);

    let Err(e) = AppState::build(config(&dir, "44")).await else {
        panic!("the sealed row must refuse the wrong key");
    };
    assert!(e.to_string().contains("sealed secrets opens"), "{e}");

    let right = AppState::build(config(&dir, "33")).await.unwrap();
    assert_eq!(fingerprints(&right).await, 1, "the right key, recorded now");
    assert_eq!(stored(&right).await, right.0.seal.fingerprint().to_vec());
    drop(right);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Second review: with upstream links and nothing sealed, nothing can show the key is right, so a
/// start doesn't record it (the first start that opens a sealed row will, as test 2 shows).
#[tokio::test]
async fn upstream_links_alone_dont_vouch_for_a_key() {
    let dir = folder("links");
    let first = AppState::build(config(&dir, "55")).await.unwrap();
    let db = first.db().await;
    sqlx::query("DELETE FROM instance_keys")
        .execute(&db)
        .await
        .unwrap();
    let uid: i64 = sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, role) VALUES ('ul', 'x', 'user') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO upstream_links (user_id, provider, subject_key) VALUES (?, 'gh', 'k')",
    )
    .bind(uid)
    .execute(&db)
    .await
    .unwrap();
    drop(db);
    drop(first);

    // Possibly the wrong key: it starts (nothing can tell), and isn't recorded.
    let unsure = AppState::build(config(&dir, "66")).await.unwrap();
    assert_eq!(fingerprints(&unsure).await, 0);
    drop(unsure);
    let _ = std::fs::remove_dir_all(&dir);
}
