//! Sneakernet on n3xu5: the guide at `/sneakernet`, and the online drop at `/sneakernet/drop`.

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use sneakernet_bundle::{Bundle, FOLDER_CAP, Mailbox};

fn bundle(payload: &[u8]) -> Vec<u8> {
    Bundle::new(
        &Mailbox::BLIND,
        payload.to_vec(),
        Duration::from_secs(86_400 * 7),
        true,
    )
    .expect("a bundle")
    .encode()
}

async fn leave(c: &mut Client, files: &[(&str, &[u8])]) -> Res {
    let (ct, body) = multipart(&[], "bundle", files);
    c.send(
        Request::post("/sneakernet/drop").header("content-type", ct),
        Body::from(body),
    )
    .await
}

/// The files of a ustar archive, by name.
fn untar(mut t: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    while t.len() >= 512 && t[..512].iter().any(|&b| b != 0) {
        let name = String::from_utf8_lossy(&t[..100])
            .trim_end_matches('\0')
            .to_string();
        let size = usize::from_str_radix(
            String::from_utf8_lossy(&t[124..135]).trim_end_matches('\0'),
            8,
        )
        .expect("an octal size");
        out.push((name, t[512..512 + size].to_vec()));
        t = &t[512 + size.div_ceil(512) * 512..];
    }
    out
}

#[tokio::test]
async fn the_guide_is_open_to_anyone_and_the_drop_is_for_members() {
    let mut guest = coop_guest().await;
    let guide = guest.get("/sneakernet").await;
    assert_eq!(guide.status, StatusCode::OK);
    for words in [
        "sn id new",
        "sn take /media/stick",
        "Not yet post-quantum",
        "/sneakernet/drop",
    ] {
        assert!(guide.body.contains(words), "{words}");
    }
    let drop = guest.get("/sneakernet/drop").await;
    assert!(!drop.body.contains("Leave them here"), "{}", drop.body);
    let (_, headers, _) = guest.get_bytes("/sneakernet/drop.tar").await;
    assert_ne!(
        headers
            .get("content-type")
            .map(|v| v.to_str().unwrap_or("")),
        Some("application/x-tar"),
        "the archive is for members: a guest gets the sign-in page"
    );
}

#[tokio::test]
async fn a_member_leaves_bundles_and_another_takes_them_as_a_folder_sn_reads() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let mut bob = member(&state, "bob");

    let empty = bob.get("/sneakernet/drop").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(empty.body.contains("Nothing is here right now"));

    let one = bundle(b"sealed for someone");
    let two = bundle(b"sealed for someone else");
    let r = leave(
        &mut alice,
        &[
            ("one.bundle", &one),
            ("two.bundle", &two),
            ("one-again.bundle", &one),
            ("notes.txt", b"not a bundle at all"),
            ("\u{1b}[31mred.bundle", &[0x9f, 0xff]),
        ],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("Left 2 bundles."), "{}", r.body);
    assert!(r.body.contains("1 bundle was already here."), "{}", r.body);
    assert!(r.body.contains("notes.txt: not a bundle"), "{}", r.body);
    assert!(
        !r.body.contains('\u{1b}'),
        "control characters are dropped from names"
    );
    assert!(r.body.contains("2 bundles"), "{}", r.body);

    let (status, headers, tar) = bob.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/x-tar");
    let files = untar(&tar);
    assert_eq!(
        files.len(),
        3,
        "{:?}",
        files.iter().map(|f| &f.0).collect::<Vec<_>>()
    );
    assert_eq!(files[0].0, "README.txt");
    let mut got: Vec<Vec<u8>> = Vec::new();
    for (name, data) in &files[1..] {
        let sha = name
            .strip_prefix("bundles/")
            .and_then(|n| n.strip_suffix(".bundle"))
            .expect(name);
        use sha2::Digest as _;
        let want: String = sha2::Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            sha, want,
            "named by the SHA-256 of its bytes, as a stick names it"
        );
        Bundle::decode(data, FOLDER_CAP).expect("still a bundle");
        got.push(data.clone());
    }
    got.sort();
    let mut want = vec![one, two];
    want.sort();
    assert_eq!(got, want);
}

#[tokio::test]
async fn nothing_kept_is_a_bad_request_and_a_foreign_origin_is_refused() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let r = leave(&mut alice, &[("x.bundle", b"junk")]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = leave(&mut alice, &[]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("Choose one or more bundle files first"));

    let (ct, body) = multipart(&[], "bundle", &[("a.bundle", &bundle(b"x"))]);
    let r = alice
        .send(
            Request::post("/sneakernet/drop")
                .header("content-type", ct)
                .header("origin", "https://evil.example"),
            Body::from(body),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let (_, _, tar) = alice.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(untar(&tar).len(), 1, "only the README: nothing was left");
}

#[tokio::test]
async fn leaving_is_limited_per_member_per_hour() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let mut last = StatusCode::OK;
    for i in 0..=n3xu5_web::config::RateLimits::default().drop_leave.limit {
        last = leave(&mut alice, &[("a.bundle", &bundle(&i.to_be_bytes()))])
            .await
            .status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    // Another member is not held back by Alice's posts.
    let mut bob = member(&state, "bob");
    assert_eq!(
        leave(&mut bob, &[("b.bundle", &bundle(b"bob"))])
            .await
            .status,
        StatusCode::OK
    );
}

/// What the drop keeps: a bundle past its day goes the next time anyone looks, and so does
/// anything in its folder that isn't a bundle it named; neither reaches the archive.
#[tokio::test]
async fn expired_bundles_and_strays_go_when_the_drop_is_next_read() {
    use n3xu5_store::{Key, Namespace};
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let fresh = bundle(b"still good");
    assert_eq!(
        leave(&mut alice, &[("fresh.bundle", &fresh)]).await.status,
        StatusCode::OK
    );

    let store = state.store().await;
    let yesterday = n3xu5_web::ratelimit::utc_day() - 1;
    let old = Key::parse(&format!("drop/{yesterday}/{}.bundle", "a".repeat(64))).unwrap();
    let stray = Key::parse("drop/notes.txt").unwrap();
    for key in [&old, &stray] {
        store
            .put(Namespace::Sneakernet, key, bundle(b"old").into())
            .await
            .unwrap();
    }

    let (_, _, tar) = alice.get_bytes("/sneakernet/drop.tar").await;
    let names: Vec<String> = untar(&tar).into_iter().map(|f| f.0).collect();
    assert_eq!(
        names.len(),
        2,
        "README and the fresh bundle only: {names:?}"
    );
    for key in [&old, &stray] {
        assert!(
            store
                .get(Namespace::Sneakernet, key)
                .await
                .unwrap()
                .is_none(),
            "{} is removed",
            key.as_str()
        );
    }
}

/// One post carries at most 64 files; the rest are named as not kept, and the first 64 are.
#[tokio::test]
async fn one_post_keeps_at_most_sixty_four_files() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let bundles: Vec<Vec<u8>> = (0u32..65).map(|i| bundle(&i.to_be_bytes())).collect();
    let names: Vec<String> = (0..65).map(|i| format!("b{i}.bundle")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .zip(&bundles)
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let r = leave(&mut alice, &files).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("Left 64 bundles."), "{}", r.body);
    assert!(
        r.body.contains("b64.bundle: only 64 files at a time"),
        "{}",
        r.body
    );
}

/// One member leaves at most `RL_DROP_KIB` an hour, whatever the number of posts, so no
/// one fills the shared drop alone in a few minutes (audit 2026-12-23 §3.1). Another member's
/// allowance is their own.
#[tokio::test]
async fn one_member_leaves_at_most_an_hours_allowance() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let big: Vec<Vec<u8>> = (0u8..5)
        .map(|i| bundle(&vec![i; 14 * 1024 * 1024]))
        .collect();
    let first: Vec<(&str, &[u8])> = big[..4]
        .iter()
        .map(|b| ("big.bundle", b.as_slice()))
        .collect();
    let r = leave(&mut alice, &first).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("Left 4 bundles."), "{}", r.body);

    let r = leave(&mut alice, &[("more.bundle", &big[4])]).await;
    assert_eq!(
        r.status,
        StatusCode::TOO_MANY_REQUESTS,
        "past 64 MiB in the hour"
    );
    let mut bob = member(&state, "bob");
    assert_eq!(
        leave(&mut bob, &[("bob.bundle", &big[4])]).await.status,
        StatusCode::OK
    );
}

/// Taking the whole drop is limited per member per hour (audit 2026-12-23 §3.3).
#[tokio::test]
async fn taking_the_drop_is_limited_per_member_per_hour() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    for i in 0..n3xu5_web::config::RateLimits::default().drop_take.limit {
        let (status, _, _) = alice.get_bytes("/sneakernet/drop.tar").await;
        assert_eq!(status, StatusCode::OK, "take {i}");
    }
    let (status, _, _) = alice.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let mut bob = member(&state, "bob");
    let (status, _, _) = bob.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "another member's takes are their own"
    );
}
