//! `n3x inbox hold` and `drop` through the binary: what they print, and that a wrong word changes nothing.

use std::process::Command;

#[tokio::test]
async fn a_person_gives_and_takes_an_inbox() {
    let dir = std::env::temp_dir().join(format!("n3x-inbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("n3xu5.db");
    let db = n3xu5_db::open_file(&path).await.unwrap();
    sqlx::query("INSERT INTO users (handle, pass_hash, role) VALUES ('ada', 'x', 'admin')")
        .execute(&db)
        .await
        .unwrap();
    db.close().await;
    let n3x = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_n3x"))
            .arg("inbox")
            .args(args)
            .arg("--db")
            .arg(&path)
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    };
    let (ok, all) = n3x(&["hold", "--handle", "Ada", "--group", "all", "--connector"]);
    assert!(ok && all.lines().count() == 5, "{all}");
    assert!(all.contains("law: ada and their connector"), "{all}");
    let (ok, rest) = n3x(&["drop", "--handle", "ada", "--group", "money"]);
    assert!(
        ok && rest.lines().count() == 4 && !rest.contains("money"),
        "{rest}"
    );
    let (ok, less) = n3x(&["hold", "--handle", "ada", "--group", "law"]);
    assert!(ok && less.contains("law: ada\n"), "{less}");
    for bad in [
        ["hold", "--handle", "ada", "--group", "loot"],
        ["hold", "--handle", "eve", "--group", "law"],
    ] {
        assert!(!n3x(&bad).0, "{bad:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
