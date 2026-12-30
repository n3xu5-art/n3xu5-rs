use std::ffi::OsString;
use std::path::PathBuf;

use bytes::Bytes;
use n3xu5_store::{Key, Namespace, Store, StoreError, keys};
use uuid::Uuid;

struct TempParent(PathBuf);

impl TempParent {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("n3xu5-store-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        TempParent(path)
    }

    fn root(&self) -> PathBuf {
        self.0.join("root")
    }
}

impl Drop for TempParent {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn backends() -> (TempParent, Store, Store) {
    let parent = TempParent::new();
    let local = Store::local(&parent.root()).unwrap();
    (parent, Store::memory(), local)
}

#[test]
fn malformed_keys_are_rejected() {
    let mut cases = vec![
        String::new(),
        "../x".into(),
        "a/../b".into(),
        "./a".into(),
        "/abs".into(),
        "a/".into(),
        "a//b".into(),
        "a\\b".into(),
        "a\u{0}b".into(),
        "a\nb".into(),
        "a\rb".into(),
        "a\u{7f}b".into(),
    ];
    cases.push("a".repeat(1025));

    for case in cases {
        assert!(
            matches!(Key::parse(&case), Err(StoreError::InvalidKey(_))),
            "expected rejection: {case:?}"
        );
    }
}

#[test]
fn keys_round_trip_through_parse() {
    for case in [
        "7/550e8400-e29b-41d4-a716-446655440000",
        "videos/My%20Clip.mp4",
        "audio/a b.mp3",
        "ünï/cödé.ogg",
        "x+y.bin",
        "a..b",
    ] {
        let key = Key::parse(case).unwrap();
        assert_eq!(key.as_str(), case);
        assert_eq!(key.to_string(), case);
    }
}

#[test]
fn builders_match_the_legacy_shapes() {
    let mail = keys::mail(
        42,
        Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000").unwrap(),
    );
    let (user, id) = mail.as_str().split_once('/').unwrap();
    assert_eq!(user, "42");
    assert_eq!(id.len(), 36);
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
    assert_eq!(Uuid::parse_str(id).unwrap().to_string(), id);

    assert_eq!(keys::page(7, None).unwrap().as_str(), "7/_home");
    assert_eq!(keys::page(7, Some("a_b-c9")).unwrap().as_str(), "7/a_b-c9");
    assert!(matches!(
        keys::page(7, Some("Bad Slug")),
        Err(StoreError::InvalidKey(_))
    ));
    assert!(matches!(
        keys::page(7, Some("UPPER")),
        Err(StoreError::InvalidKey(_))
    ));
    assert!(matches!(
        keys::page(7, Some("")),
        Err(StoreError::InvalidKey(_))
    ));
    assert!(matches!(
        keys::page(7, Some(&"a".repeat(33))),
        Err(StoreError::InvalidKey(_))
    ));

    let first = keys::file(7);
    let rest = first.as_str().strip_prefix("u/7/").unwrap();
    let token = rest.strip_suffix(".bin").unwrap();
    assert_eq!(token.len(), 43);
    assert!(
        token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    );
    assert_ne!(first, keys::file(7));
}

#[test]
fn site_keys_are_per_site_and_never_reused() {
    let sha = "0123456789abcdef".repeat(4);
    let first = keys::site_blob(7, &sha).unwrap();
    let again = keys::site_blob(7, &sha).unwrap();
    assert!(first.as_str().starts_with(&format!("7/{sha}-")));
    assert_ne!(first, again, "a blob stored again gets a new object");
    assert_eq!(Key::parse(first.as_str()).unwrap(), first);
    for bad in [
        "",
        "abc",
        &"0123456789ABCDEF".repeat(4),
        &"g".repeat(64),
        &format!("{sha}0"),
    ] {
        assert!(keys::site_blob(7, bad).is_err(), "{bad:?} isn't a sha256");
    }
    let upload = keys::site_upload(7);
    assert!(upload.as_str().starts_with("7/u/") && upload.as_str().ends_with(".bin"));
    assert_ne!(upload, keys::site_upload(7));
}

#[tokio::test]
async fn put_get_head_delete_list_round_trip() {
    let (_parent, memory, local) = backends();
    for store in [&memory, &local] {
        for ns in [
            Namespace::Mail,
            Namespace::Pages,
            Namespace::Files,
            Namespace::Media,
            Namespace::Sites,
        ] {
            let key = Key::parse("7/round-trip.bin").unwrap();
            let data = Bytes::from_static(b"payload");

            store.put(ns, &key, data.clone()).await.unwrap();
            assert_eq!(store.get(ns, &key).await.unwrap(), Some(data.clone()));
            assert_eq!(store.head(ns, &key).await.unwrap(), Some(7));
            assert!(
                store
                    .list(ns, "")
                    .await
                    .unwrap()
                    .contains(&(key.clone(), 7))
            );

            store.delete(ns, &key).await.unwrap();
            assert_eq!(store.get(ns, &key).await.unwrap(), None);
            assert_eq!(store.head(ns, &key).await.unwrap(), None);
            store.delete(ns, &key).await.unwrap();
        }
    }
}

#[tokio::test]
async fn get_stream_returns_the_bytes_and_none_for_missing() {
    use futures_util::StreamExt;

    let (_parent, memory, local) = backends();
    for store in [&memory, &local] {
        let key = Key::parse("7/stream.bin").unwrap();
        let data = Bytes::from_static(b"streamed payload");
        store
            .put(Namespace::Files, &key, data.clone())
            .await
            .unwrap();

        let (size, mut stream) = store
            .get_stream(Namespace::Files, &key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(size, data.len() as u64);
        let mut got = Vec::new();
        while let Some(chunk) = stream.next().await {
            got.extend_from_slice(&chunk.unwrap());
        }
        assert_eq!(got, &data[..]);

        let missing = Key::parse("7/nope.bin").unwrap();
        assert!(
            store
                .get_stream(Namespace::Files, &missing)
                .await
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn namespaces_are_isolated() {
    let (_parent, memory, local) = backends();
    for store in [&memory, &local] {
        let key = Key::parse("same/key").unwrap();
        store
            .put(Namespace::Mail, &key, Bytes::from_static(b"mail"))
            .await
            .unwrap();
        store
            .put(Namespace::Files, &key, Bytes::from_static(b"files"))
            .await
            .unwrap();

        assert_eq!(
            store.get(Namespace::Mail, &key).await.unwrap(),
            Some(Bytes::from_static(b"mail"))
        );
        assert_eq!(
            store.get(Namespace::Files, &key).await.unwrap(),
            Some(Bytes::from_static(b"files"))
        );
        assert_eq!(store.get(Namespace::Media, &key).await.unwrap(), None);
    }
}

#[tokio::test]
async fn get_range_covers_edges_and_rejects_past_end() {
    let (_parent, memory, local) = backends();
    for store in [&memory, &local] {
        let key = Key::parse("range.bin").unwrap();
        store
            .put(Namespace::Files, &key, Bytes::from_static(b"0123456789"))
            .await
            .unwrap();

        assert_eq!(
            store.get_range(Namespace::Files, &key, 0..3).await.unwrap(),
            Some(Bytes::from_static(b"012"))
        );
        assert_eq!(
            store.get_range(Namespace::Files, &key, 3..6).await.unwrap(),
            Some(Bytes::from_static(b"345"))
        );
        assert_eq!(
            store
                .get_range(Namespace::Files, &key, 9..10)
                .await
                .unwrap(),
            Some(Bytes::from_static(b"9"))
        );
        assert!(matches!(
            store.get_range(Namespace::Files, &key, 8..11).await,
            Err(StoreError::InvalidRange)
        ));
        assert!(matches!(
            store.get_range(Namespace::Files, &key, 11..11).await,
            Err(StoreError::InvalidRange)
        ));

        let missing = Key::parse("missing.bin").unwrap();
        assert_eq!(
            store
                .get_range(Namespace::Files, &missing, 0..1)
                .await
                .unwrap(),
            None
        );
    }
}

#[tokio::test]
async fn legacy_key_shapes_survive_list() {
    let (_parent, memory, local) = backends();
    for store in [&memory, &local] {
        let cases = [
            (Namespace::Mail, "7/550e8400-e29b-41d4-a716-446655440000"),
            (Namespace::Pages, "7/_home"),
            (Namespace::Pages, "7/posts"),
            (
                Namespace::Files,
                "u/7/ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopq.bin",
            ),
            (Namespace::Media, "videos/My%20Clip.mp4"),
            (Namespace::Media, "audio/a b.mp3"),
            (Namespace::Media, "ünï/cödé.ogg"),
            (Namespace::Media, "x+y.bin"),
        ];

        for (ns, raw) in cases {
            store
                .put(ns, &Key::parse(raw).unwrap(), Bytes::from_static(b"x"))
                .await
                .unwrap();
        }

        for ns in [
            Namespace::Mail,
            Namespace::Pages,
            Namespace::Files,
            Namespace::Media,
        ] {
            let mut expected: Vec<Key> = cases
                .iter()
                .filter(|(case_ns, _)| *case_ns == ns)
                .map(|(_, raw)| Key::parse(raw).unwrap())
                .collect();
            expected.sort();
            expected.dedup();

            let listed: Vec<Key> = store
                .list(ns, "")
                .await
                .unwrap()
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            assert_eq!(listed, expected);
        }
    }
}

#[tokio::test]
async fn list_filters_by_prefix_and_sorts() {
    let (_parent, memory, local) = backends();
    for store in [&memory, &local] {
        for raw in ["videos/b", "videos/a", "audio/c"] {
            store
                .put(
                    Namespace::Media,
                    &Key::parse(raw).unwrap(),
                    Bytes::from_static(b"x"),
                )
                .await
                .unwrap();
        }

        let videos: Vec<String> = store
            .list(Namespace::Media, "videos/")
            .await
            .unwrap()
            .into_iter()
            .map(|(key, _)| key.to_string())
            .collect();
        assert_eq!(videos, ["videos/a", "videos/b"]);

        let all: Vec<String> = store
            .list(Namespace::Media, "")
            .await
            .unwrap()
            .into_iter()
            .map(|(key, _)| key.to_string())
            .collect();
        assert_eq!(all, ["audio/c", "videos/a", "videos/b"]);
    }
}

#[tokio::test]
async fn local_store_writes_only_under_root() {
    let parent = TempParent::new();
    let root = parent.root();
    let store = Store::local(&root).unwrap();
    let key = Key::parse("7/thing").unwrap();

    for ns in [
        Namespace::Mail,
        Namespace::Pages,
        Namespace::Files,
        Namespace::Media,
    ] {
        store.put(ns, &key, Bytes::from_static(b"x")).await.unwrap();
        assert!(root.join(ns.as_str()).join("7/thing").is_file());
    }

    let mut entries: Vec<OsString> = std::fs::read_dir(&parent.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    entries.sort();
    assert_eq!(entries, [OsString::from("root")]);
}

/// Every file under `dir`, at any depth.
fn files_under(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[tokio::test]
async fn an_upload_written_in_pieces_reads_back_whole_across_parts() {
    let (_parent, memory, local) = backends();
    // Two and a bit parts, in uneven pieces.
    let whole: Vec<u8> = (0..(2 * n3xu5_store::Upload::PART + 12_345))
        .map(|i| (i % 251) as u8)
        .collect();
    for store in [&memory, &local] {
        let key = keys::file(7);
        let mut up = store.begin(Namespace::Files, &key).await.unwrap();
        for piece in whole.chunks(1_000_003) {
            up.write(Bytes::copy_from_slice(piece)).await.unwrap();
        }
        assert_eq!(up.written(), whole.len() as u64);
        assert_eq!(
            store.head(Namespace::Files, &key).await.unwrap(),
            None,
            "nothing until finish"
        );
        assert_eq!(up.finish().await.unwrap(), whole.len() as u64);
        let back = store.get(Namespace::Files, &key).await.unwrap().unwrap();
        assert_eq!(back.len(), whole.len());
        assert!(back[..] == whole[..]);
    }
}

#[tokio::test]
async fn an_empty_upload_makes_an_empty_object() {
    let (_parent, memory, local) = backends();
    for store in [&memory, &local] {
        let key = keys::file(8);
        let up = store.begin(Namespace::Files, &key).await.unwrap();
        assert_eq!(up.finish().await.unwrap(), 0);
        assert_eq!(store.head(Namespace::Files, &key).await.unwrap(), Some(0));
    }
}

#[tokio::test]
async fn an_aborted_or_dropped_upload_leaves_nothing() {
    let (parent, memory, local) = backends();
    for store in [&memory, &local] {
        let key = keys::file(9);
        let mut up = store.begin(Namespace::Files, &key).await.unwrap();
        up.write(Bytes::from(vec![1u8; n3xu5_store::Upload::PART + 10]))
            .await
            .unwrap();
        up.abort().await.unwrap();
        assert_eq!(store.head(Namespace::Files, &key).await.unwrap(), None);

        let mut up = store.begin(Namespace::Files, &key).await.unwrap();
        up.write(Bytes::from(vec![2u8; n3xu5_store::Upload::PART + 10]))
            .await
            .unwrap();
        drop(up);
        assert_eq!(store.head(Namespace::Files, &key).await.unwrap(), None);
    }
    // The local store's staged file goes too (removed in the background, so give it a moment).
    for _ in 0..50 {
        if files_under(&parent.root()).is_empty() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("left behind: {:?}", files_under(&parent.root()));
}

#[tokio::test]
async fn clearing_takes_only_what_an_upload_was_still_writing() {
    let parent = TempParent::new();
    let root = parent.root();
    let store = Store::local(&root).unwrap();
    let key = Key::parse("u/7/whole.bin").unwrap();
    store
        .put(Namespace::Files, &key, Bytes::from_static(b"whole"))
        .await
        .unwrap();
    let mut up = store
        .begin(Namespace::Files, &Key::parse("u/7/half.bin").unwrap())
        .await
        .unwrap();
    up.write(Bytes::from(vec![1; 3 << 20])).await.unwrap();
    let dir = root.join("files/u/7");
    let names = || -> Vec<String> {
        let mut n: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        n.sort();
        n
    };
    assert_eq!(names(), ["half.bin#1", "whole.bin"]);
    // Names that only look a little like one, and a folder that looks just like one.
    for odd in ["a#", "b#1x", "#", "c.1"] {
        std::fs::write(dir.join(odd), b"").unwrap();
    }
    std::fs::create_dir(dir.join("d#1")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("whole.bin"), dir.join("e#1")).unwrap();
    assert_eq!(Store::clear_unfinished(&root).unwrap(), 1);
    let left = names();
    assert_eq!(left, ["#", "a#", "b#1x", "c.1", "d#1", "e#1", "whole.bin"]);
    assert_eq!(
        store.get(Namespace::Files, &key).await.unwrap().unwrap(),
        "whole"
    );
}

#[test]
fn a_full_disk_is_told_from_other_failures() {
    use std::io::{Error, ErrorKind};
    for (kind, full) in [
        (ErrorKind::StorageFull, true),
        (ErrorKind::QuotaExceeded, true),
        (ErrorKind::PermissionDenied, false),
    ] {
        assert_eq!(StoreError::from(Error::from(kind)).is_full(), full);
    }
    assert!(!StoreError::InvalidRange.is_full());
}
