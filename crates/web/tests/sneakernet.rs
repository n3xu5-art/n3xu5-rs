//! Sneakernet on n3xu5: the guide at `/sneakernet`, and the online drop at `/sneakernet/drop`.

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use sneakernet_bundle::{Bundle, FOLDER_CAP, Mailbox, MailboxKey};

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

/// The hourly sweep: an inbox nobody opens empties by itself, and only of what is past its day.
#[tokio::test]
async fn expired_bundles_go_with_nobody_looking() {
    use n3xu5_store::{Key, Namespace};
    let (_, state) = Client::new().await;
    let store = state.store().await;
    let today = n3xu5_web::ratelimit::utc_day();
    let sha = "a".repeat(64);
    let gone = [
        format!("drop/{}/{sha}.bundle", today - 1),
        format!("inbox/7/{}/{sha}.bundle", today - 1),
        format!("inbox/70/1/{sha}.bundle"),
    ];
    let kept = [
        format!("drop/{today}/{sha}.bundle"),
        format!("inbox/7/{today}/{sha}.bundle"),
        format!("inbox/70/{}/{sha}.bundle", today + 30),
        "drop/notes.txt".to_string(),
    ];
    for key in gone.iter().chain(&kept) {
        let key = Key::parse(key).unwrap();
        store
            .put(Namespace::Sneakernet, &key, bundle(b"x").into())
            .await
            .unwrap();
    }
    let sweep = n3xu5_web::apps::sneakernet::sweep;
    assert_eq!(sweep(&store).await.unwrap(), 3);
    assert_eq!(sweep(&store).await.unwrap(), 0, "nothing left to do");
    let mut left: Vec<String> = (store.list(Namespace::Sneakernet, "").await.unwrap())
        .into_iter()
        .map(|(key, _)| key.as_str().to_string())
        .collect();
    left.sort();
    let mut kept = kept.to_vec();
    kept.sort();
    assert_eq!(left, kept);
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
    let (status, _, _) = alice.get_bytes("/sneakernet/inbox.tar").await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "taking the inbox counts against the same hour"
    );
    let mut bob = member(&state, "bob");
    let (status, _, _) = bob.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "another member's takes are their own"
    );
    let (status, _, _) = bob.get_bytes("/sneakernet/inbox.tar").await;
    assert_eq!(status, StatusCode::OK);
}

fn bundle_to(mailbox: &Mailbox, payload: &[u8]) -> Vec<u8> {
    Bundle::new(
        mailbox,
        payload.to_vec(),
        Duration::from_secs(86_400 * 7),
        true,
    )
    .expect("a bundle")
    .encode()
}

fn shas(tar: &[u8]) -> Vec<Vec<u8>> {
    untar(tar)
        .into_iter()
        .filter(|(n, _)| n.starts_with("bundles/"))
        .map(|(_, d)| d)
        .collect()
}

fn key(n: u8) -> MailboxKey {
    MailboxKey::from_bytes([n; 32])
}

fn letters(m: &Mailbox) -> String {
    m.to_string().trim_start_matches("dtn://sn/").to_string()
}

fn sha(data: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[tokio::test]
async fn bundles_for_a_registered_mailbox_wait_in_that_members_inbox() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let mut bob = member(&state, "bob");
    let (one, two) = (key(1), key(2));
    let (first, second) = (one.mailbox(), two.mailbox());

    // Lines as `sn`'s `mailbox-keys` file writes them. A mailbox alone proves nothing: anyone who
    // saw a bundle to it knows it.
    let lines = format!("{one}\n{two}\n{first}\nnot a key\ndtn://sn/~drop\n\n");
    let r = alice
        .post("/sneakernet/mailboxes", &[("add", &lines)])
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("Registered 2 mailboxes."), "{}", r.body);
    assert!(
        r.body.contains("1 line was a mailbox, not the key"),
        "{}",
        r.body
    );
    assert!(
        r.body.contains("2 lines didn't start with a mailbox key"),
        "{}",
        r.body
    );
    assert!(
        r.body.contains(&format!("dtn://sn/{}", letters(&first))),
        "{}",
        r.body
    );
    assert!(
        !r.body.contains(&one.to_string()),
        "the key is not kept or shown"
    );
    let again = alice
        .post("/sneakernet/mailboxes", &[("add", &one.to_string())])
        .await;
    assert!(
        again.body.contains("1 was already yours."),
        "{}",
        again.body
    );
    // Even someone holding the key can't take a mailbox registered already.
    let theirs = bob
        .post("/sneakernet/mailboxes", &[("add", &one.to_string())])
        .await;
    assert!(
        theirs.body.contains("1 mailbox can't be registered here"),
        "{}",
        theirs.body
    );
    let bare = bob
        .post("/sneakernet/mailboxes", &[("add", &first.to_string())])
        .await;
    assert!(bare.body.contains("1 line was a mailbox"), "{}", bare.body);

    // Whoever leaves them is told the same, wherever they go.
    let mine = bundle_to(&first, b"for alice");
    let blind = bundle(b"for whoever opens it");
    let r = leave(&mut bob, &[("a.bundle", &mine), ("b.bundle", &blind)]).await;
    assert!(r.body.contains("Left 2 bundles."), "{}", r.body);

    let (_, _, drop) = bob.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(
        shas(&drop),
        vec![blind.clone()],
        "only the blind bundle is at the drop"
    );
    let empty = bob.get("/sneakernet/inbox").await;
    assert!(
        empty.body.contains("Nothing is waiting for you"),
        "{}",
        empty.body
    );
    let (_, _, bobs) = bob.get_bytes("/sneakernet/inbox.tar").await;
    assert!(shas(&bobs).is_empty());
    let page = alice.get("/sneakernet/inbox").await;
    assert!(page.body.contains("1 bundle"), "{}", page.body);
    let (status, headers, inbox) = alice.get_bytes("/sneakernet/inbox.tar").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/x-tar");
    assert_eq!(shas(&inbox), vec![mine.clone()]);

    // Emptying takes only what was listed, and only from one's own inbox.
    let none = bob
        .post("/sneakernet/inbox", &[("taken", &sha(&mine))])
        .await;
    assert!(none.body.contains("Emptied 0 bundles."), "{}", none.body);
    let later = bundle_to(&first, b"arrived after the page");
    leave(&mut bob, &[("c.bundle", &later)]).await;
    let r = alice
        .post("/sneakernet/inbox", &[("taken", &sha(&mine))])
        .await;
    assert!(r.body.contains("Emptied 1 bundle."), "{}", r.body);
    let (_, _, rest) = alice.get_bytes("/sneakernet/inbox.tar").await;
    assert_eq!(shas(&rest), vec![later], "what arrived later stays");

    // A mailbox removed is the drop's again.
    let r = alice
        .post("/sneakernet/mailboxes", &[("remove", &letters(&second))])
        .await;
    assert!(r.body.contains("Removed."), "{}", r.body);
    let nobodys = bob
        .post("/sneakernet/mailboxes", &[("remove", &letters(&first))])
        .await;
    assert!(
        nobodys.body.contains("isn't one of yours"),
        "{}",
        nobodys.body
    );
    let to_second = bundle_to(&second, b"to a mailbox no longer registered");
    leave(&mut bob, &[("d.bundle", &to_second)]).await;
    let (_, _, drop) = bob.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(shas(&drop).len(), 2);
}

#[tokio::test]
async fn one_inbox_never_lists_another_whose_number_starts_the_same() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let alice_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'alice'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    // A bundle in the inbox of the member whose number is alice's with a digit after it.
    let other = n3xu5_store::Key::parse(&format!(
        "inbox/{alice_id}0/99999/{}.bundle",
        "c".repeat(64)
    ))
    .unwrap();
    state
        .store()
        .await
        .put(
            n3xu5_store::Namespace::Sneakernet,
            &other,
            axum::body::Bytes::from_static(b"x"),
        )
        .await
        .unwrap();
    let page = alice.get("/sneakernet/inbox").await;
    assert!(
        page.body.contains("Nothing is waiting for you"),
        "{}",
        page.body
    );
    assert!(
        state
            .store()
            .await
            .get(n3xu5_store::Namespace::Sneakernet, &other)
            .await
            .unwrap()
            .is_some(),
        "the other member's bundle is neither listed nor swept"
    );
}

#[tokio::test]
async fn a_member_registers_at_most_the_cap() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let lines: Vec<String> = (0..=255u8).map(|n| key(n).to_string()).collect();
    let r = alice
        .post("/sneakernet/mailboxes", &[("add", &lines.join("\n"))])
        .await;
    assert!(r.body.contains("Registered 256 mailboxes."), "{}", r.body);
    let one_more = MailboxKey::from_bytes(std::array::from_fn(|i| u8::try_from(i + 1).unwrap()));
    let more = format!(
        "{}\n{}",
        one_more,
        MailboxKey::from_bytes(std::array::from_fn(|i| u8::try_from(i).unwrap()))
    );
    let r = alice.post("/sneakernet/mailboxes", &[("add", &more)]).await;
    assert!(
        r.body.contains("2 mailboxes would be more than 256"),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn the_mailboxes_and_the_inbox_are_for_members_and_refuse_a_foreign_origin() {
    let mut guest = coop_guest().await;
    for path in [
        "/sneakernet/mailboxes",
        "/sneakernet/inbox",
        "/sneakernet/inbox.tar",
    ] {
        let r = guest.get(path).await;
        assert!(r.body.contains("sign in"), "{path}: {}", r.body);
        assert!(!r.body.contains("Your Sneakernet"), "{path}");
    }
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let k = key(3).to_string();
    let foreign = |path: &str, body: String| {
        (
            Request::post(path.to_string())
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", "https://evil.example"),
            Body::from(body),
        )
    };
    let (req, body) = foreign(
        "/sneakernet/mailboxes",
        format!("add={}", k.replace(':', "%3A")),
    );
    let r = alice.send(req, body).await;
    assert!(!r.body.contains("Registered"), "{}", r.body);
    let page = alice.get("/sneakernet/mailboxes").await;
    assert!(page.body.contains("None yet."), "{}", page.body);

    // An inbox emptied only from its own page.
    alice.post("/sneakernet/mailboxes", &[("add", &k)]).await;
    let mut bob = member(&state, "bob");
    let mine = bundle_to(&key(3).mailbox(), b"for alice");
    leave(&mut bob, &[("a.bundle", &mine)]).await;
    let (req, body) = foreign("/sneakernet/inbox", format!("taken={}", sha(&mine)));
    let r = alice.send(req, body).await;
    assert!(!r.body.contains("Emptied"), "{}", r.body);
    let (_, _, inbox) = alice.get_bytes("/sneakernet/inbox.tar").await;
    assert_eq!(shas(&inbox), vec![mine]);
}

/// The operator's `limits.sneakernet` rule an inbox as they do the drop, and neither's room is
/// the other's.
#[tokio::test]
async fn an_inbox_keeps_to_the_operators_limits_and_its_own_room() {
    let k = key(4);
    let mine = bundle_to(&k.mailbox(), b"first for alice");
    let more = bundle_to(&k.mailbox(), b"again for alice");
    let (one, two) = (bundle(b"first for all."), bundle(b"again for all."));
    // Room for one bundle in each place.
    let (_, state) = Client::with_settings(&format!(
        "[limits.sneakernet]\ndrop_cap_bytes = {}\ninbox_cap_bytes = {}\ndrop_stay_days = 2\nmax_mailboxes = 1\nmax_files_per_post = 4",
        one.len() + 1,
        mine.len() + 1,
    ))
    .await;
    let mut alice = member(&state, "alice");
    let mut bob = member(&state, "bob");
    let r = alice
        .post(
            "/sneakernet/mailboxes",
            &[("add", &format!("{k}\n{}", key(5)))],
        )
        .await;
    assert!(
        r.body.contains("Registered 1 mailbox.")
            && r.body.contains("1 mailbox would be more than 1")
            && r.body.contains("Registered (1 of 1)"),
        "{}",
        r.body
    );

    let r = leave(
        &mut bob,
        &[
            ("one", &one),
            ("mine", &mine),
            ("two", &two),
            ("more", &more),
            ("fifth", &one),
        ],
    )
    .await;
    assert!(r.body.contains("Left 2 bundles."), "{}", r.body);
    // The same words for a full drop and a full inbox: they don't say which it was.
    for refused in ["two", "more"] {
        let said = format!("<li>{refused}: there's no room for it until some bundles expire");
        assert!(r.body.contains(&said), "{said}: {}", r.body);
    }
    assert!(r.body.contains("only 4 files at a time"), "{}", r.body);
    let (_, _, inbox) = alice.get_bytes("/sneakernet/inbox.tar").await;
    assert_eq!(shas(&inbox), vec![mine]);
    let (_, _, drop) = bob.get_bytes("/sneakernet/drop.tar").await;
    assert_eq!(shas(&drop), vec![one]);

    // A bundle good for a week stays two days in either.
    let page = alice.get("/sneakernet/inbox").await.body;
    assert!(page.contains("after 2 days here"), "{page}");
    let kept = state
        .store()
        .await
        .list(n3xu5_store::Namespace::Sneakernet, "")
        .await
        .unwrap();
    let until = format!("/{}/", unix_now() / 86_400 + 2);
    assert_eq!(kept.len(), 2);
    for (k, _) in kept {
        assert!(k.as_str().contains(&until), "{k:?}");
    }
}

/// Bundles for a member count toward whoever leaves them, as the drop's do.
#[tokio::test]
async fn what_goes_to_an_inbox_is_in_the_same_hours_allowance() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let k = key(6);
    alice
        .post("/sneakernet/mailboxes", &[("add", &k.to_string())])
        .await;
    let mut bob = member(&state, "bob");
    let bob_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let mine = bundle_to(&k.mailbox(), &[7; 4096]);
    assert_eq!(
        leave(&mut bob, &[("a", &mine)]).await.status,
        StatusCode::OK
    );
    let limiters = state.limiters().await;
    assert!(!limiters.allow_drop_bytes(bob_id, 64 * 1024 * 1024));
    assert!(limiters.allow_drop_bytes(bob_id + 1000, 64 * 1024 * 1024));
}
