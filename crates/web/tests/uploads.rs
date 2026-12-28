//! Uploads go to disk as they arrive (queue row 89): what is left when one is cut off, goes quiet,
//! meets a full disk, or races another. Against a store on disk, as the server runs it, and over
//! real connections where the connection is the point.

mod common;

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bytes::Bytes;
use common::on_disk::*;
use common::*;
use n3xu5_store::{Key, Namespace};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;

const NAME: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";
const MIB: usize = 1024 * 1024;

/// A body fed by hand: it ends when the sender goes.
fn fed() -> (mpsc::Sender<Bytes>, Body) {
    let (tx, rx) = mpsc::channel::<Bytes>(1);
    let pieces = futures_util::stream::unfold(rx, |mut rx| async move {
        let piece = rx.recv().await?;
        Some((Ok::<_, std::io::Error>(piece), rx))
    });
    (tx, Body::from_stream(pieces))
}

fn post(path: &str, declared: usize) -> axum::http::request::Builder {
    Request::post(path)
        .header("origin", format!("https://{COOP}"))
        .header("content-length", declared)
}

/// `who` sends `path` a body fed by hand, on a task of its own.
fn sending(
    b: &Box,
    who: &str,
    path: &str,
    declared: usize,
) -> (mpsc::Sender<Bytes>, tokio::task::JoinHandle<Res>) {
    let (tx, body) = fed();
    let mut c = member(&b.state, who);
    let req = post(path, declared);
    (tx, tokio::spawn(async move { c.send(req, body).await }))
}

fn file() -> String {
    format!("/api/files?name={NAME}")
}

// ── a connection that goes ───────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_connection_that_drops_halfway_leaves_nothing_and_frees_the_member() {
    let b = on_disk("", "", "").await;
    let addr = b.serve().await;
    let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!(
        "POST {} HTTP/1.1\r\nhost: {COOP}\r\norigin: https://{COOP}\r\ncookie: n3xu5_session=bob\r\ncontent-length: {}\r\n\r\n",
        file(),
        8 * MIB
    );
    c.write_all(head.as_bytes()).await.unwrap();
    c.write_all(&vec![7u8; 5 * MIB]).await.unwrap();
    until("some of it is on disk", || !b.files().is_empty()).await;
    let store = b.state.store().await;
    assert!(
        store.list(Namespace::Files, "").await.unwrap().is_empty(),
        "and it isn't an object while it's only part of one"
    );
    drop(c);
    b.nothing_kept().await;
    let r = member(&b.state, "bob")
        .send(post(&file(), 64), Body::from(vec![7u8; 64]))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

/// The member goes at the last moment, when all of it has come and the server is making the object
/// and its row. Whenever that is, there are both or neither.
#[tokio::test]
async fn a_connection_that_drops_at_the_end_never_leaves_an_object_without_its_row() {
    let b = on_disk("", "", "").await;
    let whole = Bytes::from(vec![7u8; 3 * MIB]);
    let mut kept = 0;
    for i in 0..30u64 {
        let mut c = member(&b.state, "bob");
        let sent = c.send(post(&file(), whole.len()), Body::from(whole.clone()));
        let answered = tokio::time::timeout(Duration::from_micros(1500 * i), sent)
            .await
            .is_ok();
        until("the server is done with it", || {
            b.state.0.upload_slots.lock().unwrap().is_empty()
        })
        .await;
        until("as many files as rows", || {
            b.files().iter().all(|f| !f.to_string_lossy().contains('#'))
        })
        .await;
        let rows = b.rows("user_files").await as usize;
        assert_eq!(b.files().len(), rows, "round {i}");
        assert!(!answered || rows > kept, "an answer means it was kept");
        kept = rows;
    }
    assert!(kept > 0, "some rounds got to the end");
}

#[tokio::test]
async fn an_upload_that_goes_quiet_is_dropped_and_says_so() {
    let b = on_disk("", "upload_idle_secs = 1", "").await;
    let (tx, answer) = sending(&b, "bob", &file(), 8 * MIB);
    tx.send(vec![7u8; 3 * MIB].into()).await.unwrap();
    let r = answer.await.unwrap();
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("stopped before its end"), "{}", r.body);
    b.nothing_kept().await;
}

#[tokio::test]
async fn what_a_killed_server_was_writing_goes_at_the_next_start() {
    let b = on_disk("", "", "").await;
    let (tx, answer) = sending(&b, "bob", &file(), 8 * MIB);
    tx.send(vec![7u8; 3 * MIB].into()).await.unwrap();
    until("some of it is on disk", || !b.files().is_empty()).await;
    let half = b.files().remove(0);
    let bytes = std::fs::read(&half).unwrap();
    drop(tx);
    answer.await.unwrap();
    b.nothing_kept().await;

    // As a kill leaves it: the half file, a letter's attachments, and a whole object beside them.
    std::fs::write(&half, bytes).unwrap();
    let store = b.state.store().await;
    let whole = Key::parse("u/2/whole.bin").unwrap();
    for (ns, key) in [
        (Namespace::Files, &whole),
        (Namespace::Stash, &Key::parse("letter").unwrap()),
    ] {
        store.put(ns, key, Bytes::from_static(b"x")).await.unwrap();
    }
    assert_eq!(b.files().len(), 3);
    let clear = n3xu5_web::purge::after_a_restart;
    assert_eq!(clear(&b.state).await.unwrap(), 2);
    assert_eq!(b.files(), [b.dir.join("objects/files/u/2/whole.bin")]);
    assert_eq!(clear(&b.state).await.unwrap(), 0);
}

// ── the disk ─────────────────────────────────────────────────────────────────────────────

fn free() -> u64 {
    n3xu5_web::disk::available(Path::new(env!("CARGO_TARGET_TMPDIR"))).unwrap()
}

const GIB: u64 = 1 << 30;

/// A floor `room` below what's free now. The margins here are hundreds of MiB, so what other tests
/// write meanwhile doesn't matter.
fn floor(room: u64) -> String {
    format!("min_free_bytes = {}", free() - room)
}

#[tokio::test]
async fn a_disk_that_fills_while_an_upload_arrives_stops_it() {
    let b = on_disk(&floor(GIB), "", "").await;
    let (tx, answer) = sending(&b, "bob", &file(), 60 * MIB);
    tx.send(vec![7u8; 8 * MIB].into()).await.unwrap();
    until("some of it is on disk", || !b.files().is_empty()).await;
    // Something else takes the rest: allocated, not written, so it's instant.
    let other = std::fs::File::create(b.dir.join("ballast")).unwrap();
    rustix::fs::fallocate(&other, rustix::fs::FallocateFlags::empty(), 0, 2 * GIB).unwrap();
    while tx.send(vec![7u8; MIB].into()).await.is_ok() {}
    let r = answer.await.unwrap();
    assert_eq!(r.status, StatusCode::INSUFFICIENT_STORAGE, "{}", r.body);
    assert!(r.body.contains("nearly full"), "{}", r.body);
    b.nothing_kept().await;
}

#[tokio::test]
async fn two_uploads_cant_both_be_promised_the_same_room() {
    let b = on_disk(&floor(2 * GIB), "max_upload_bytes = 4294967296", "").await;
    let big = 1300 * MIB;
    let (tx, first) = sending(&b, "bob", &file(), big);
    tx.send(vec![7u8; MIB].into()).await.unwrap();
    // Refused before a byte of it is read, though the disk still has room for either.
    let (_tx, second) = sending(&b, "alice", &file(), big);
    assert_eq!(
        second.await.unwrap().status,
        StatusCode::INSUFFICIENT_STORAGE
    );
    let (tx2, small) = sending(&b, "alice", &file(), 64);
    tx2.send(vec![7u8; 64].into()).await.unwrap();
    drop(tx2);
    assert_eq!(small.await.unwrap().status, StatusCode::OK);
    // The first one's room comes back with it.
    drop(tx);
    first.await.unwrap();
    until("the room is back", || {
        b.state.0.arriving.load(Ordering::SeqCst) == 0
    })
    .await;
    let (tx, third) = sending(&b, "alice", &file(), big);
    tx.send(vec![7u8; MIB].into()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!third.is_finished(), "it is being taken");
}

// ── limits ───────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_member_past_the_servers_turns_waits_and_is_then_told() {
    let b = on_disk("", "uploads_at_once = 1\nupload_idle_secs = 1", "").await;
    let (tx, first) = sending(&b, "bob", &file(), 40);
    let trickle = tokio::spawn(async move {
        // Slow, never quiet: 2 seconds in all.
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tx.send(Bytes::from_static(b"x")).await.unwrap();
        }
    });
    until("the first has its turn", || {
        b.state.0.upload_bodies.available_permits() == 0
    })
    .await;
    let mut alice = member(&b.state, "alice");
    let r = alice
        .send(post(&file(), 64), Body::from(vec![7u8; 64]))
        .await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE, "{}", r.body);
    trickle.await.unwrap();
    assert_eq!(first.await.unwrap().status, StatusCode::OK);
    let r = alice
        .send(post(&file(), 64), Body::from(vec![7u8; 64]))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn a_second_upload_by_one_member_is_refused_while_the_first_runs() {
    let b = on_disk("", "", "").await;
    let (tx, first) = sending(&b, "alice", &file(), 64);
    until("the first is running", || {
        !b.state.0.upload_slots.lock().unwrap().is_empty()
    })
    .await;
    let mut alice = member(&b.state, "alice");
    let r = alice
        .send(post(&file(), 64), Body::from(vec![7u8; 64]))
        .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    // A letter's attachments aren't held up by it.
    let (ct, body) = letter(&[("a.txt", b"hello")]);
    let r = compose(&mut alice, &ct, body).await;
    assert!(r.body.contains("a.txt"), "{}", r.body);
    tx.send(vec![7u8; 64].into()).await.unwrap();
    drop(tx);
    assert_eq!(first.await.unwrap().status, StatusCode::OK);
}

#[tokio::test]
async fn the_operators_limit_is_the_one_every_page_names() {
    let b = on_disk("", "max_upload_bytes = 2147483648", "").await;
    let mut bob = member(&b.state, "bob");
    let page = bob.get("/drive").await.body;
    if !page.contains("in-browser decryption") {
        assert!(page.contains("data-max-upload=\"2147483648\""), "{page}");
    }
    let r = bob.send(post(&file(), 1 << 31 | 1), Body::empty()).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("16 bytes..2048 MB"), "{}", r.body);
}

/// No declared length gets round a quota, however far the operator's own limit is raised.
#[tokio::test]
async fn a_length_past_counting_is_over_quota() {
    let b = on_disk("", "max_upload_bytes = 9223372036854775807", "").await;
    let mut bob = member(&b.state, "bob");
    let r = bob
        .send(post(&file(), i64::MAX as usize), Body::empty())
        .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    b.nothing_kept().await;
}

// ── what goes while a big one arrives ────────────────────────────────────────────────────

#[tokio::test]
async fn a_file_whose_folder_went_meanwhile_lands_in_the_root() {
    let b = on_disk("", "", "").await;
    let mut bob = member(&b.state, "bob");
    let new = serde_json::json!({"parent_id": null, "name_ct": NAME});
    let (_, made) = api_post(&mut bob, "/api/drive/folders", new).await;
    let id = made["id"].as_i64().unwrap();
    let (tx, answer) = sending(&b, "bob", &format!("{}&folder={id}", file()), 64);
    tx.send(vec![7u8; 32].into()).await.unwrap();
    until("it is arriving", || {
        b.state.0.upload_bodies.available_permits() < 16
    })
    .await;
    let gone = serde_json::json!({"kind": "folder", "id": id});
    let (status, body) = api_post(&mut bob, "/api/drive/trash", gone).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    tx.send(vec![7u8; 32].into()).await.unwrap();
    drop(tx);
    let r = answer.await.unwrap();
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let folder: Option<i64> = sqlx::query_scalar("SELECT folder_id FROM user_files")
        .fetch_one(&b.state.db().await)
        .await
        .unwrap();
    assert_eq!(folder, None);
}

/// Bob's group with Alice in it, by the database: how one is made is `groups.rs`'s subject.
async fn group(b: &Box) -> i64 {
    let db = b.state.db().await;
    let id = |h: &'static str| {
        sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE handle = ?").bind(h)
    };
    let (bob, alice) = (
        id("bob").fetch_one(&db).await.unwrap(),
        id("alice").fetch_one(&db).await.unwrap(),
    );
    let gid = sqlx::query("INSERT INTO groups (kind, name_ct, owner_id) VALUES ('shared', 'N', ?)")
        .bind(bob)
        .execute(&db)
        .await
        .unwrap()
        .last_insert_rowid();
    for (who, role) in [(bob, "owner"), (alice, "member")] {
        sqlx::query("INSERT INTO key_group_members (group_id, user_id, role) VALUES (?, ?, ?)")
            .bind(gid)
            .bind(who)
            .bind(role)
            .execute(&db)
            .await
            .unwrap();
    }
    gid
}

#[tokio::test]
async fn someone_removed_from_a_group_meanwhile_adds_nothing_to_it() {
    let b = on_disk("", "", "").await;
    let gid = group(&b).await;
    let path = format!("/api/groups/{gid}/files?name={NAME}&key_version=1");
    let (tx, answer) = sending(&b, "alice", &path, 64);
    tx.send(vec![7u8; 32].into()).await.unwrap();
    until("it is arriving", || {
        b.state.0.upload_bodies.available_permits() < 16
    })
    .await;
    sqlx::query("DELETE FROM key_group_members WHERE role = 'member'")
        .execute(&b.state.db().await)
        .await
        .unwrap();
    tx.send(vec![7u8; 32].into()).await.unwrap();
    drop(tx);
    let r = answer.await.unwrap();
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    b.nothing_kept().await;
}

#[tokio::test]
async fn a_group_deleted_meanwhile_leaves_no_file_behind() {
    let b = on_disk("", "", "").await;
    let gid = group(&b).await;
    let path = format!("/api/groups/{gid}/files?name={NAME}&key_version=1");
    let (tx, answer) = sending(&b, "bob", &path, 3 * MIB);
    tx.send(vec![7u8; 2 * MIB].into()).await.unwrap();
    until("some of it is on disk", || !b.files().is_empty()).await;
    sqlx::query("DELETE FROM groups")
        .execute(&b.state.db().await)
        .await
        .unwrap();
    tx.send(vec![7u8; MIB].into()).await.unwrap();
    drop(tx);
    assert_eq!(answer.await.unwrap().status, StatusCode::NOT_FOUND);
    b.nothing_kept().await;
}

#[tokio::test]
async fn a_groups_big_file_comes_back_as_it_went() {
    let b = on_disk("", "", "").await;
    let gid = group(&b).await;
    let bytes: Vec<u8> = (0..5 * MIB + 7).map(|i| (i % 251) as u8).collect();
    let path = format!("/api/groups/{gid}/files?name={NAME}&key_version=1");
    let mut bob = member(&b.state, "bob");
    let r = bob
        .send(post(&path, bytes.len()), Body::from(bytes.clone()))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let id = cap(&r.body, r#""id":(\d+)"#);
    let (status, headers, back) = member(&b.state, "alice")
        .get_bytes(&format!("/api/groups/{gid}/files/{id}"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-length"], bytes.len().to_string().as_str());
    assert!(back == bytes);
}

// ── Sneakernet posts ─────────────────────────────────────────────────────────────────────

fn bundle(payload: &[u8]) -> Vec<u8> {
    let week = Duration::from_secs(7 * 86_400);
    sneakernet_bundle::Bundle::new(
        &sneakernet_bundle::Mailbox::BLIND,
        payload.to_vec(),
        week,
        true,
    )
    .unwrap()
    .encode()
}

#[tokio::test]
async fn posts_arriving_together_cant_fill_the_same_room_twice_or_keep_one_bundle_twice() {
    let one = bundle(&[1; 5000]);
    let cap = format!(
        "[limits.sneakernet]\ndrop_cap_bytes = {}",
        one.len() * 3 + 10
    );
    let b = on_disk("", "", &cap).await;
    // Both send one bundle to have seen the drop, then wait, then the rest at the same moment.
    let same = bundle(&[9; 5000]);
    let mut waiting = Vec::new();
    for (who, n) in [("bob", 2u8), ("alice", 3), ("root", 4)] {
        let own = bundle(&[n; 5000]);
        let (ct, body) = multipart(&[], "bundle", &[("same", &same), ("own", &own)]);
        let (tx, fed) = fed();
        let mut c = member(&b.state, who);
        let req = post("/sneakernet/drop", body.len()).header("content-type", ct);
        let answer = tokio::spawn(async move { c.send(req, fed).await });
        let half = body.len() / 2 + 200;
        tx.send(Bytes::copy_from_slice(&body[..half]))
            .await
            .unwrap();
        waiting.push((tx, Bytes::copy_from_slice(&body[half..]), answer));
    }
    until("the shared bundle is there", || b.files().len() == 1).await;
    for (tx, rest, _) in &waiting {
        tx.send(rest.clone()).await.unwrap();
    }
    let (mut left, mut already, mut full) = (0, 0, 0);
    for (tx, _, answer) in waiting {
        drop(tx);
        let page = answer.await.unwrap().body;
        left +=
            page.matches("Left 1 bundle.").count() + 2 * page.matches("Left 2 bundles.").count();
        already += page.matches("1 bundle was already here.").count();
        full += page.matches("own: there's no room for it").count();
    }
    assert_eq!((left, already, full), (3, 2, 1), "room for three");
    assert_eq!(b.files().len(), 3);
}

#[tokio::test]
async fn a_post_that_stops_partway_keeps_the_bundles_that_came_whole_and_no_other() {
    let b = on_disk("", "upload_idle_secs = 1", "").await;
    let (first, second) = (bundle(&[1; 5000]), bundle(&[2; 5000]));
    let (ct, body) = multipart(&[], "bundle", &[("first", &first), ("second", &second)]);
    let (tx, fed) = fed();
    let mut bob = member(&b.state, "bob");
    let req = post("/sneakernet/drop", body.len()).header("content-type", ct);
    tx.send(Bytes::copy_from_slice(&body[..body.len() - 1000]))
        .await
        .unwrap();
    let r = bob.send(req, fed).await;
    assert!(r.body.contains("Left 1 bundle."), "{}", r.body);
    assert!(
        r.body.contains("the rest: the post stopped before its end"),
        "{}",
        r.body
    );
    let kept = b.files();
    assert_eq!(kept.len(), 1);
    assert!(std::fs::read(&kept[0]).unwrap() == first);
}

#[tokio::test]
async fn a_file_too_big_to_be_a_bundle_is_passed_over_and_the_next_one_kept() {
    let b = on_disk("", "", "").await;
    let good = bundle(b"small");
    let (ct, body) = multipart(
        &[],
        "bundle",
        &[("huge", &vec![0u8; 20 * MIB]), ("good", &good)],
    );
    let mut bob = member(&b.state, "bob");
    let req = post("/sneakernet/drop", body.len()).header("content-type", ct);
    let r = bob.send(req, Body::from(body)).await;
    assert!(r.body.contains("huge: not a bundle"), "{}", r.body);
    assert!(r.body.contains("Left 1 bundle."), "{}", r.body);
}

// ── a letter's attachments ───────────────────────────────────────────────────────────────

fn letter(files: &[(&str, &[u8])]) -> (String, Vec<u8>) {
    let words = [
        ("to", "someone@example.org"),
        ("subject", "files"),
        ("body", "see attached"),
    ];
    multipart(&words, "attach", files)
}

async fn compose(c: &mut Client, ct: &str, body: Vec<u8>) -> Res {
    let req = post("/mail/compose", body.len()).header("content-type", ct);
    c.send(req, Body::from(body)).await
}

#[tokio::test]
async fn attachments_wait_on_disk_sealed_and_go_once_sent() {
    let b = on_disk("", "", "").await;
    let mut alice = member(&b.state, "alice");
    // Across a sealed piece's edge, an empty one between, and one that ends on an edge.
    let words = b"plain words, over and over. ".repeat(6000);
    let edge = vec![5u8; 3 * 65536 - words.len()];
    let files: [(&str, &[u8]); 4] = [
        ("words.txt", &words),
        ("empty", b""),
        ("edge.bin", &edge),
        ("last.txt", b"plain words"),
    ];
    let (ct, body) = letter(&files);
    let preview = compose(&mut alice, &ct, body).await;
    for (name, _) in files {
        assert!(preview.body.contains(name), "{}", preview.body);
    }
    let waiting = b.files();
    assert_eq!(waiting.len(), 1);
    let on_disk = std::fs::read(&waiting[0]).unwrap();
    assert!(on_disk.len() > words.len() + edge.len());
    assert!(!on_disk.windows(11).any(|w| w == b"plain words"));

    let att = cap(&preview.body, r#"name="att" value="([^"]+)""#);
    let send = [
        ("to", "someone@example.org"),
        ("subject", "files"),
        ("body", "see attached"),
        ("att", &att),
    ];
    let r = alice.post("/mail/send", &send).await;
    assert!(r.body.contains("delivered to"), "{}", r.body);
    let sent = b.state.0.mailer.outbox().pop().unwrap().attachments;
    assert_eq!(sent.len(), files.len());
    for (got, (name, bytes)) in sent.iter().zip(files) {
        assert_eq!(got.filename, name);
        assert!(got.bytes == bytes, "{name}");
    }
    until("the file is gone", || b.files().is_empty()).await;
}

#[tokio::test]
async fn attachments_changed_on_disk_are_not_sent() {
    let b = on_disk("", "", "").await;
    let mut alice = member(&b.state, "alice");
    let (ct, body) = letter(&[("a.bin", &[7u8; 200_000])]);
    let preview = compose(&mut alice, &ct, body).await;
    let att = cap(&preview.body, r#"name="att" value="([^"]+)""#);
    let path = b.files().remove(0);
    let whole = std::fs::read(&path).unwrap();
    let piece = 65536 + 29;
    let mut flipped = whole.clone();
    flipped[70_000] ^= 1;
    let swapped = [
        &whole[piece..2 * piece],
        &whole[..piece],
        &whole[2 * piece..],
    ]
    .concat();
    for spoiled in [flipped, swapped, whole[..2 * piece].to_vec()] {
        std::fs::write(&path, spoiled).unwrap();
        let send = [
            ("to", "someone@example.org"),
            ("body", "see attached"),
            ("att", &att),
        ];
        let r = alice.post("/mail/send", &send).await;
        assert_eq!(r.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", r.body);
    }
    assert!(b.state.0.mailer.outbox().is_empty());
}

#[tokio::test]
async fn attachments_over_the_limit_or_a_full_disk_keep_the_words_and_no_file() {
    let limit = "[limits.mail]\nmax_attachment_bytes = 100000";
    for (files, note) in [
        ("", "attachments: up to 97.7 KiB in all"),
        (
            "min_free_bytes = 9223372036854775807",
            "the server is nearly full",
        ),
    ] {
        let b = on_disk(files, "", limit).await;
        let mut alice = member(&b.state, "alice");
        let (ct, body) = letter(&[("a.bin", &[7u8; 60_000]), ("b.bin", &[7u8; 60_000])]);
        let r = compose(&mut alice, &ct, body).await;
        assert!(r.body.contains(note), "{}", r.body);
        assert!(r.body.contains(">see attached</textarea>"), "{}", r.body);
        b.nothing_kept().await;
        // A letter with no file needs no room.
        let (ct, body) = letter(&[]);
        let r = compose(&mut alice, &ct, body).await;
        assert!(r.body.contains("send this?"), "{}", r.body);
    }
}

#[tokio::test]
async fn a_letter_cut_off_while_its_files_arrive_keeps_nothing() {
    let b = on_disk("", "", "").await;
    let (ct, body) = letter(&[("a.bin", &vec![7u8; 6 * MIB])]);
    let (tx, fed) = fed();
    let mut alice = member(&b.state, "alice");
    let req = post("/mail/compose", body.len()).header("content-type", ct);
    let asked = tokio::spawn(async move { alice.send(req, fed).await });
    tx.send(Bytes::copy_from_slice(&body[..4 * MIB]))
        .await
        .unwrap();
    until("some of it is on disk", || !b.files().is_empty()).await;
    asked.abort();
    b.nothing_kept().await;
}

// ── taking it all out again ──────────────────────────────────────────────────────────────

/// An export streams each file: every one comes out whole, and the archive stays in step.
#[tokio::test]
async fn an_export_carries_big_files_whole() {
    let b = on_disk("", "", "").await;
    let mut bob = member(&b.state, "bob");
    let mut sent = Vec::new();
    for (n, len) in [(1u8, 2 * MIB + 1), (2, 512), (3, MIB)] {
        let bytes = vec![n; len];
        let r = bob
            .send(post(&file(), len), Body::from(bytes.clone()))
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        sent.push((format!("files/{n}.bin"), bytes));
    }
    sqlx::query("UPDATE sessions SET auth_time = unixepoch()")
        .execute(&b.state.db().await)
        .await
        .unwrap();
    let (status, _, tar) = bob.get_bytes("/account/export").await;
    assert_eq!(status, StatusCode::OK);
    let mut files = Vec::new();
    let mut rest = &tar[..];
    while rest[0] != 0 {
        let text = |r: std::ops::Range<usize>| {
            let s = std::str::from_utf8(&rest[r]).unwrap();
            s.trim_end_matches('\0').to_string()
        };
        let (name, size) = (text(0..100), text(124..136));
        let size = usize::from_str_radix(&size, 8).unwrap();
        files.push((name, rest[512..512 + size].to_vec()));
        rest = &rest[512 + size.next_multiple_of(512)..];
    }
    files.retain(|(name, _)| name.ends_with(".bin"));
    assert!(
        files == sent,
        "{:?}",
        files.iter().map(|f| (&f.0, f.1.len())).collect::<Vec<_>>()
    );
}
