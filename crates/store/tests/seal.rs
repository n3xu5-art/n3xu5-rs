//! The seal around files that leave the box: what opens, what doesn't, and what its length says.

use bytes::Bytes;
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use n3xu5_store::seal::{ObjectKey, PIECE, open, padded, seal, sealed_len};
use n3xu5_store::{ChunkStream, StoreError};

const TAG: usize = 16;
const SEALED_PIECE: usize = PIECE + TAG;

/// `bytes`, arriving `chunk` at a time.
fn arriving(bytes: &[u8], chunk: usize) -> ChunkStream {
    let chunks: Vec<_> = bytes
        .chunks(chunk)
        .map(|c| Ok(Bytes::copy_from_slice(c)))
        .collect();
    stream::iter(chunks).boxed()
}

fn file(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i * 31 + i / 251) as u8).collect()
}

async fn all(s: ChunkStream) -> Result<Vec<u8>, StoreError> {
    s.try_fold(Vec::new(), async |mut out, c| {
        out.extend_from_slice(&c);
        Ok(out)
    })
    .await
}

async fn sealed(key: &ObjectKey, plain: &[u8]) -> Vec<u8> {
    all(seal(key, plain.len() as u64, arriving(plain, 70_000)))
        .await
        .unwrap()
}

#[tokio::test]
async fn every_size_near_an_edge_comes_back_and_is_as_long_as_promised() {
    let key = ObjectKey::generate();
    let least = 64 * 1024;
    for near in [0, least, PIECE, 2 * PIECE, 1 << 20, (1 << 20) + (1 << 15)] {
        for size in near.saturating_sub(1)..=near + 1 {
            let plain = file(size);
            let s = sealed(&key, &plain).await;
            assert_eq!(s.len() as u64, sealed_len(size as u64), "{size}");
            for chunk in [1000, SEALED_PIECE, s.len()] {
                let back = all(open(&key, size as u64, arriving(&s, chunk))).await;
                assert!(back.unwrap() == plain, "{size} in chunks of {chunk}");
            }
        }
    }
}

#[tokio::test]
async fn one_changed_bit_anywhere_does_not_open() {
    let key = ObjectKey::generate();
    let size = 2 * PIECE as u64 + 5;
    let good = sealed(&key, &file(size as usize)).await;
    // In a piece, in its tag, in the padding, and in the last tag.
    for at in [
        0,
        PIECE - 1,
        PIECE,
        SEALED_PIECE,
        good.len() - TAG - 1,
        good.len() - 1,
    ] {
        let mut bad = good.clone();
        bad[at] ^= 1;
        let r = all(open(&key, size, arriving(&bad, 9999))).await;
        assert!(matches!(r, Err(StoreError::Seal)), "at {at}");
    }
}

#[tokio::test]
async fn pieces_cut_added_swapped_or_repeated_do_not_open() {
    let key = ObjectKey::generate();
    // Four full pieces and no padding, so every piece could stand in another's place.
    let size = 4 * PIECE as u64;
    assert_eq!(padded(size), size);
    let good = sealed(&key, &file(size as usize)).await;
    let piece = |n: usize| &good[n * SEALED_PIECE..(n + 1) * SEALED_PIECE];
    let bad = [
        ("nothing", vec![]),
        ("the last piece gone", good[..3 * SEALED_PIECE].to_vec()),
        ("a byte gone", good[..good.len() - 1].to_vec()),
        ("a byte more", [&good[..], b"x"].concat()),
        ("a piece more", [&good[..], piece(3)].concat()),
        (
            "two swapped",
            [piece(1), piece(0), piece(2), piece(3)].concat(),
        ),
        (
            "one repeated",
            [piece(0), piece(0), piece(2), piece(3)].concat(),
        ),
        (
            "the last one early",
            [piece(0), piece(3), piece(2), piece(3)].concat(),
        ),
    ];
    for (what, bytes) in bad {
        let r = all(open(&key, size, arriving(&bytes, 100_000))).await;
        assert!(matches!(r, Err(StoreError::Seal)), "{what}");
    }
}

#[tokio::test]
async fn only_its_own_key_and_length_open_it() {
    let key = ObjectKey::generate();
    let good = sealed(&key, &file(100_000)).await;
    let other = ObjectKey::generate();
    assert!(
        all(open(&other, 100_000, arriving(&good, 9999)))
            .await
            .is_err()
    );
    // The same padded length, so only the check of the length itself can tell.
    assert_eq!(padded(99_999), padded(100_000));
    let r = all(open(&key, 99_999, arriving(&good, 9999))).await;
    assert!(matches!(r, Err(StoreError::Seal)));
}

#[tokio::test]
async fn a_file_that_changed_length_is_never_sealed_whole() {
    let key = ObjectKey::generate();
    for (said, is) in [
        (100_000, 99_999),
        (100_000, 100_001),
        (PIECE, PIECE + 1),
        (PIECE + 1, PIECE),
        (0, 1),
    ] {
        let mut out = seal(&key, said as u64, arriving(&file(is), 9999));
        let (mut bytes, mut failed) = (0, false);
        while let Some(piece) = out.next().await {
            match piece {
                Ok(p) => bytes += p.len() as u64,
                Err(e) => failed = matches!(e, StoreError::WrongLength),
            }
        }
        assert!(failed, "said {said}, is {is}");
        assert!(bytes < sealed_len(said as u64), "said {said}, is {is}");
    }
}

#[tokio::test]
async fn an_error_in_the_source_is_passed_on() {
    let key = ObjectKey::generate();
    let half = stream::iter([
        Ok(Bytes::from(file(50_000))),
        Err(StoreError::from(std::io::Error::other("the disk"))),
    ]);
    let r = all(seal(&key, 100_000, half.boxed())).await;
    assert!(matches!(r, Err(StoreError::Backend(_))));
}

#[tokio::test]
async fn the_same_file_never_looks_the_same() {
    let plain = file(100_000);
    let a = sealed(&ObjectKey::generate(), &plain).await;
    let b = sealed(&ObjectKey::generate(), &plain).await;
    assert_ne!(a, b);
    // The padding, zeros before the seal, isn't told apart from the file.
    assert!(!a.windows(32).any(|w| w == [0; 32]));
}

#[test]
fn the_padding_hides_the_length_and_costs_little() {
    for tiny in [0, 1, 500, 64 * 1024] {
        assert_eq!(padded(tiny), 64 * 1024);
    }
    let mut size = 1u64 << 20;
    while size < 1 << 45 {
        let p = padded(size);
        assert!(p >= size);
        assert!((p - size) as f64 / size as f64 <= 0.032, "{size}");
        assert_eq!(padded(p), p, "a padded length stays");
        size = size * 1009 / 1000 + 1;
    }
    // Everything between 1 GiB and 2 GiB, a billion lengths, comes to 32.
    let mut lengths: Vec<u64> = (0..100_000u64)
        .map(|i| padded((1 << 30) + 1 + i * 10_737))
        .collect();
    lengths.dedup();
    assert_eq!(lengths.len(), 32);
    assert_eq!(padded(u64::MAX), u64::MAX, "no overflow");
    sealed_len(u64::MAX);
}

/// Bytes made outside this code (Python's `cryptography`), so a change of format can't pass.
#[tokio::test]
async fn the_format_is_the_one_written_down() {
    let key = ObjectKey::from_bytes(std::array::from_fn(|i| i as u8));
    let s = sealed(&key, b"n3xu5").await;
    assert_eq!(s.len(), 64 * 1024 + TAG);
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex(&s[..16]), "7be5c78971f4301e0e2e5139eca63af7");
    assert_eq!(hex(&s[s.len() - TAG..]), "9ba3f91347e88708291002e9a0f5cea7");
}
