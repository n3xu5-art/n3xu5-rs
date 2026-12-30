//! The bucket client against a server that acts as B2 does (`common/b2.rs`).

mod common {
    pub mod b2;
}

use std::time::Duration;

use axum::http::Method;
use bytes::Bytes;
use common::b2::{FakeB2, Fault, Version};
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use n3xu5_store::remote::{Name, Remote};
use n3xu5_store::seal::{ObjectKey, sealed_len};
use n3xu5_store::{ChunkStream, StoreError};

const MIB: usize = 1024 * 1024;

fn file(size: usize) -> Bytes {
    (0..size).map(|i| (i * 31 + i / 251) as u8).collect()
}

fn arriving(bytes: &Bytes) -> ChunkStream {
    let bytes = bytes.clone();
    let chunks = (0..bytes.len().div_ceil(MIB))
        .map(move |i| Ok(bytes.slice(i * MIB..((i + 1) * MIB).min(bytes.len()))));
    stream::iter(chunks).boxed()
}

async fn put(r: &Remote, name: &Name, key: &ObjectKey, f: &Bytes) -> Result<(), StoreError> {
    r.put(name, key, f.len() as u64, arriving(f)).await
}

async fn get(
    r: &Remote,
    name: &Name,
    key: &ObjectKey,
    size: usize,
) -> Result<Option<Bytes>, StoreError> {
    let Some(s) = r.get(name, key, size as u64).await? else {
        return Ok(None);
    };
    let all: Vec<Bytes> = s.try_collect().await?;
    Ok(Some(all.concat().into()))
}

#[tokio::test]
async fn small_and_large_files_come_back() {
    let b2 = FakeB2::start().await;
    let r = b2.remote();
    // In one request, around the size where parts begin, and in several parts.
    for size in [
        0,
        1,
        300_000,
        8 * MIB - 512,
        8 * MIB,
        8 * MIB + 1,
        17 * MIB + 7,
    ] {
        let (name, key, f) = (Name::generate(), ObjectKey::generate(), file(size));
        put(&r, &name, &key, &f).await.unwrap();
        assert!(
            get(&r, &name, &key, size).await.unwrap().unwrap() == f,
            "{size}"
        );
        let stored = b2.at(name.as_str()).unwrap();
        assert_eq!(stored.len() as u64, sealed_len(size as u64));
    }
    assert!(b2.bin.lock().unwrap().unfinished.is_empty());
}

#[tokio::test]
async fn the_store_sees_nothing_of_the_file() {
    let b2 = FakeB2::start().await;
    let (name, key) = (Name::generate(), ObjectKey::generate());
    let secret = b"-----BEGIN PGP MESSAGE----- u/4242/";
    let f: Bytes = secret.repeat(3000).into();
    put(&b2.remote(), &name, &key, &f).await.unwrap();
    let stored = b2.at(name.as_str()).unwrap();
    assert!(
        !stored
            .windows(8)
            .any(|w| w == &secret[..8] || w == b"u/4242/-")
    );
    let seen = b2.bin.lock().unwrap().seen.clone();
    assert!(
        !seen.contains(&f.len().to_string()),
        "the true length: {seen}"
    );
    assert!(!seen.contains("key-secret"));
}

#[tokio::test]
async fn hiding_hides_and_destroys_nothing() {
    let b2 = FakeB2::start().await;
    let r = b2.remote();
    let (name, key, f) = (Name::generate(), ObjectKey::generate(), file(1000));
    put(&r, &name, &key, &f).await.unwrap();
    r.hide(&name).await.unwrap();
    assert!(get(&r, &name, &key, 1000).await.unwrap().is_none());
    // One request by name: the bulk delete needs a right our key doesn't have.
    assert_eq!(b2.count(&Method::DELETE), 1);
    assert_eq!(b2.count(&Method::POST), 0);
    let versions = b2.bin.lock().unwrap().objects[name.as_str()].clone();
    assert!(matches!(versions[..], [Version::Data(_), Version::Hidden]));
    // Again, and one that was never there.
    r.hide(&name).await.unwrap();
    r.hide(&Name::generate()).await.unwrap();
}

#[tokio::test]
async fn a_missing_object_is_none_and_a_store_that_fails_is_an_error() {
    let b2 = FakeB2::start().await;
    let r = b2.remote();
    let (name, key) = (Name::generate(), ObjectKey::generate());
    assert!(get(&r, &name, &key, 5).await.unwrap().is_none());
    // Never `None`: that would tell a member that their file is gone.
    b2.fail(Method::GET, Fault::Status(403));
    assert!(get(&r, &name, &key, 5).await.is_err());
    let nobody = n3xu5_store::remote::Bucket {
        endpoint: "http://127.0.0.1:1".into(),
        ..b2.bucket()
    };
    assert!(
        get(&Remote::new(&nobody).unwrap(), &name, &key, 5)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_short_failure_is_tried_again() {
    let b2 = FakeB2::start().await;
    let r = b2.remote();
    let (name, key, f) = (Name::generate(), ObjectKey::generate(), file(12 * MIB));
    // One of the parts, then the download, in the middle.
    b2.fail(Method::PUT, Fault::Status(503));
    put(&r, &name, &key, &f).await.unwrap();
    b2.fail(Method::GET, Fault::Cut(5 * MIB));
    assert!(get(&r, &name, &key, f.len()).await.unwrap().unwrap() == f);
    assert_eq!(b2.count(&Method::GET), 2, "the second asks for the rest");
    b2.fail(Method::DELETE, Fault::Status(503));
    r.hide(&name).await.unwrap();
    assert!(b2.at(name.as_str()).is_none());
}

#[tokio::test]
async fn a_part_or_a_download_that_goes_quiet_is_asked_for_again() {
    let b2 = FakeB2::start().await;
    let r = Remote::new(&n3xu5_store::remote::Bucket {
        patience: Duration::from_secs(1),
        ..b2.bucket()
    })
    .unwrap();
    let (name, key, f) = (Name::generate(), ObjectKey::generate(), file(1000));
    b2.fail(Method::PUT, Fault::Slow(Duration::from_secs(20)));
    put(&r, &name, &key, &f).await.unwrap();
    b2.fail(Method::GET, Fault::Slow(Duration::from_secs(20)));
    assert!(get(&r, &name, &key, 1000).await.unwrap().unwrap() == f);
}

#[tokio::test]
async fn hiding_in_a_bucket_that_is_not_there_is_an_error() {
    let b2 = FakeB2::start().await;
    let r = Remote::new(&n3xu5_store::remote::Bucket {
        bucket: "mistyped".into(),
        ..b2.bucket()
    })
    .unwrap();
    let e = r.hide(&Name::generate()).await.unwrap_err();
    assert!(e.is_the_store(), "{e}");
}

#[tokio::test]
async fn a_list_has_every_object_that_shows() {
    let b2 = FakeB2::start().await;
    let r = b2.remote();
    assert!(r.list().await.unwrap().is_empty());
    let mut names = Vec::new();
    for size in 0..8 {
        let name = Name::generate();
        put(&r, &name, &ObjectKey::generate(), &file(size * 40_000))
            .await
            .unwrap();
        names.push((name.as_str().to_string(), sealed_len(size as u64 * 40_000)));
    }
    r.hide(&Name::parse(&names.pop().unwrap().0).unwrap())
        .await
        .unwrap();
    names.sort();
    assert_eq!(r.list().await.unwrap(), names);
}

#[tokio::test]
async fn a_key_that_can_destroy_is_found_out() {
    let b2 = FakeB2::start().await;
    let r = b2.remote();
    let name = Name::generate();
    put(&r, &name, &ObjectKey::generate(), &file(10))
        .await
        .unwrap();
    assert!(!r.can_destroy(&name).await.unwrap());
    assert!(b2.at(name.as_str()).is_some());
    b2.bin.lock().unwrap().can_destroy = true;
    assert!(r.can_destroy(&name).await.unwrap());
    assert!(
        r.can_destroy(&name).await.is_err(),
        "nothing there to try it on"
    );
}

#[tokio::test]
async fn an_upload_that_fails_leaves_no_parts() {
    let b2 = FakeB2::start().await;
    let (name, key) = (Name::generate(), ObjectKey::generate());
    assert!(!StoreError::WrongLength.is_the_store());
    let broken = arriving(&file(12 * MIB))
        .chain(stream::iter([Err(StoreError::WrongLength)]))
        .boxed();
    let r = b2.remote().put(&name, &key, 20 * MIB as u64, broken).await;
    assert!(matches!(r, Err(StoreError::WrongLength)));
    for _ in 0..200 {
        if b2.bin.lock().unwrap().unfinished.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let bin = b2.bin.lock().unwrap();
    assert!(bin.unfinished.is_empty(), "the parts were never aborted");
    assert!(bin.objects.is_empty());
}

#[tokio::test]
async fn a_changed_or_exchanged_object_does_not_open() {
    let b2 = FakeB2::start().await;
    let r = b2.remote();
    let (a, b, key_a, key_b) = (
        Name::generate(),
        Name::generate(),
        ObjectKey::generate(),
        ObjectKey::generate(),
    );
    put(&r, &a, &key_a, &file(1000)).await.unwrap();
    put(&r, &b, &key_b, &file(1000)).await.unwrap();
    let other = b2.at(b.as_str()).unwrap();
    b2.tamper(a.as_str(), |bytes| *bytes = other.to_vec());
    assert!(matches!(
        get(&r, &a, &key_a, 1000).await,
        Err(StoreError::Seal)
    ));
    b2.tamper(b.as_str(), |bytes| bytes.truncate(100));
    assert!(matches!(
        get(&r, &b, &key_b, 1000).await,
        Err(StoreError::Seal)
    ));
}

#[tokio::test]
async fn a_read_only_server_reads_and_changes_nothing() {
    let b2 = FakeB2::start().await;
    let (name, key, f) = (Name::generate(), ObjectKey::generate(), file(1000));
    put(&b2.remote(), &name, &key, &f).await.unwrap();
    let before = b2.bin.lock().unwrap().asked.len();

    let copy = Remote::new(&n3xu5_store::remote::Bucket {
        read_only: true,
        ..b2.bucket()
    })
    .unwrap();
    assert!(matches!(copy.hide(&name).await, Err(StoreError::ReadOnly)));
    let r = put(&copy, &Name::generate(), &key, &f).await;
    assert!(matches!(r, Err(StoreError::ReadOnly)));
    assert_eq!(
        b2.bin.lock().unwrap().asked.len(),
        before,
        "nothing was sent"
    );
    assert!(get(&copy, &name, &key, 1000).await.unwrap().unwrap() == f);

    // The key's own limits hold where the setting was forgotten.
    b2.bin.lock().unwrap().cannot_write = true;
    assert!(b2.remote().hide(&name).await.is_err());
    assert!(b2.at(name.as_str()).is_some());
}
