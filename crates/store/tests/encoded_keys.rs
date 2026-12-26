//! Regression guard (Claude review of RS-13, 2026-10-24): percent-encoded dot segments and
//! encoded slashes pass `Key::parse` (they aren't literally `.`/`..`), so the local backend must
//! store them as literal names under `root/<namespace>/` and never decode them into a path
//! that leaves the root. object_store 0.14 does this today; this test catches an upgrade
//! that changes it.

use bytes::Bytes;
use n3xu5_store::{Key, Namespace, Store};

#[tokio::test]
async fn percent_encoded_dot_segments_never_escape_local_root() {
    let base = std::env::temp_dir().join(format!("n3xu5-store-enc-{}", uuid::Uuid::new_v4()));
    let root = base.join("root");
    let store = Store::local(&root).unwrap();
    let keys = [
        "a/%2E%2E/%2E%2E/escape1.txt",
        "%2e%2e/%2e%2e/escape2.txt",
        "a/.%2E/.%2E/escape3.txt",
        "x/%2e/y.txt",
        "a%2F..%2F..%2Fescape4.txt",
    ];
    for k in keys {
        let key = Key::parse(k).unwrap();
        store
            .put(Namespace::Media, &key, Bytes::from_static(b"p"))
            .await
            .unwrap();
        assert_eq!(
            store.get(Namespace::Media, &key).await.unwrap().as_deref(),
            Some(&b"p"[..])
        );
    }
    // Listing a folder whose name holds an escape finds what was written there (SN-4b review:
    // the walk starts at the prefix's folder, written as keys are).
    let listed: Vec<String> = store
        .list(Namespace::Media, "a/%2E%2E/")
        .await
        .unwrap()
        .into_iter()
        .map(|(k, _)| k.as_str().to_string())
        .collect();
    assert_eq!(listed, vec!["a/%2E%2E/%2E%2E/escape1.txt".to_string()]);

    let mut on_disk = Vec::new();
    let mut stack = vec![base.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                on_disk.push(path.strip_prefix(&base).unwrap().display().to_string());
            }
        }
    }
    on_disk.sort();
    let mut want: Vec<_> = keys.iter().map(|k| format!("root/media/{k}")).collect();
    want.sort();
    assert_eq!(
        on_disk, want,
        "objects must land, literally named, under root/media"
    );

    let listed: Vec<_> = store
        .list(Namespace::Media, "")
        .await
        .unwrap()
        .into_iter()
        .map(|(k, _)| k.as_str().to_string())
        .collect();
    let mut want_keys: Vec<_> = keys.iter().map(|k| k.to_string()).collect();
    want_keys.sort();
    assert_eq!(
        listed, want_keys,
        "list() must return the exact keys that were put"
    );

    std::fs::remove_dir_all(&base).unwrap();
}
