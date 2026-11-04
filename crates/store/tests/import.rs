//! RS-50: loading bucket dumps (one folder per bucket, as `rclone copy` writes them).

use n3xu5_store::import::{load_dir, namespace_for};
use n3xu5_store::{Key, Namespace, Store};

const DUMP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../db/tests/fixtures/r2");

#[tokio::test]
async fn each_bucket_folder_lands_in_its_namespace() {
    let store = Store::memory();
    for (folder, ns, key, body) in [
        (
            "n3xu5-mail",
            Namespace::Mail,
            "2/7d1f2a6c-0000-4000-8000-000000000001",
            &b"MAIL!"[..],
        ),
        ("n3xu5-pages", Namespace::Pages, "2/_home", &b"# hello"[..]),
        (
            "n3xu5-files",
            Namespace::Files,
            "u/2/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bin",
            &b"FILE!!"[..],
        ),
    ] {
        assert_eq!(namespace_for(folder), Some(ns));
        let loaded = load_dir(&store, ns, &std::path::Path::new(DUMP).join(folder))
            .await
            .unwrap();
        assert_eq!((loaded.objects, loaded.refused.len()), (1, 0), "{folder}");
        assert_eq!(
            &store
                .get(ns, &Key::parse(key).unwrap())
                .await
                .unwrap()
                .unwrap()[..],
            body
        );
    }
    assert_eq!(namespace_for("n3xu5-secrets"), None);
}

#[tokio::test]
async fn symlinks_are_refused_not_followed() {
    let dir = std::env::temp_dir().join(format!("n3xu5-r2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("1")).unwrap();
    std::fs::write(dir.join("1/ok"), b"fine").unwrap();
    std::os::unix::fs::symlink("/etc/hostname", dir.join("1/escape")).unwrap();
    let store = Store::memory();
    let loaded = load_dir(&store, Namespace::Mail, &dir).await.unwrap();
    assert_eq!(loaded.objects, 1);
    assert_eq!(loaded.refused, vec!["1/escape".to_string()]);
    assert!(
        store
            .get(Namespace::Mail, &Key::parse("1/escape").unwrap())
            .await
            .unwrap()
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
