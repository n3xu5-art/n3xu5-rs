//! A member's export (`/account/export`, PLAN-2026-11 §1.2): everything held about them, theirs
//! only, encrypted parts as stored, secrets left out; a recent sign-in first.

mod common;

use std::collections::BTreeMap;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;
use tower::ServiceExt;

async fn set_fresh(state: &AppState, handle: &str, fresh: bool) {
    sqlx::query("UPDATE sessions SET auth_time = CASE WHEN ? THEN unixepoch() - 5 ELSE NULL END WHERE user_id = (SELECT id FROM users WHERE handle = ?)")
        .bind(fresh)
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
}

/// The raw response (the shared client decodes bodies as text, which would spoil a tar).
async fn get_raw(
    state: &AppState,
    cookie: Option<&str>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut req = Request::get("/account/export").header("host", COOP);
    if let Some(c) = cookie {
        req = req.header("cookie", format!("n3xu5_session={c}"));
    }
    let res = n3xu5_web::router(state.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = res.into_parts();
    (
        parts.status,
        parts.headers,
        to_bytes(body, 1 << 26).await.unwrap().to_vec(),
    )
}

/// A minimal ustar reader: name → contents, checking each header's checksum.
fn untar(mut b: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    while b.len() >= 512 && b[..512].iter().any(|&x| x != 0) {
        let h = &b[..512];
        let field = |a: usize, n: usize| {
            String::from_utf8_lossy(&h[a..a + n])
                .trim_matches(|c| c == '\0' || c == ' ')
                .to_string()
        };
        let mut sum: u32 = h.iter().map(|&x| u32::from(x)).sum();
        sum -= h[148..156].iter().map(|&x| u32::from(x)).sum::<u32>();
        sum += 8 * 32;
        assert_eq!(
            u32::from_str_radix(&field(148, 8), 8).unwrap(),
            sum,
            "checksum"
        );
        assert_eq!(&h[257..263], b"ustar\0");
        let size = usize::from_str_radix(&field(124, 12), 8).unwrap();
        let name = field(0, 100);
        out.insert(name, b[512..512 + size].to_vec());
        b = &b[512 + size.div_ceil(512) * 512..];
    }
    assert!(
        b.len() >= 1024 && b.iter().all(|&x| x == 0),
        "ends with two zero blocks"
    );
    out
}

#[tokio::test]
async fn the_export_holds_my_data_and_only_mine() {
    let (_, state) = Client::new().await;
    let mut bob = Client::on(&state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    let r = bob
        .send(
            Request::post("/api/files?name=AAAAAAAAAAAAAAAAAAAAAAAA")
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![42u8; 100]),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    bob.post(
        "/account/page",
        &[
            ("slug", ""),
            ("title", "hi"),
            ("format", "md"),
            ("content", "# my page"),
        ],
    )
    .await;
    // SN-4b: a mailbox registered by its key, and a bundle for it waiting in the inbox.
    let mbkey = sneakernet_bundle::MailboxKey::from_bytes([9; 32]);
    bob.post("/sneakernet/mailboxes", &[("add", &mbkey.to_string())])
        .await;
    let bundle = sneakernet_bundle::Bundle::new(
        &mbkey.mailbox(),
        b"sealed".to_vec(),
        std::time::Duration::from_secs(86_400),
        true,
    )
    .unwrap()
    .encode();
    let (ct, form) = multipart(&[], "bundle", &[("a.bundle", &bundle)]);
    bob.send(
        Request::post("/sneakernet/drop").header("content-type", ct),
        Body::from(form),
    )
    .await;
    sqlx::raw_sql(
        "INSERT INTO sealed_events (user_id, body) SELECT id, 'sealed-' || handle FROM users WHERE handle IN ('alice', 'bob')",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    set_fresh(&state, "bob", true).await;

    let (status, headers, body) = get_raw(&state, Some("bob")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/x-tar");
    assert_eq!(headers["cache-control"], "no-store");
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment; filename=\"n3xu5-bob-")
    );
    let tar = untar(&body);

    for name in [
        "README.txt",
        "account.json",
        "files/index.json",
        "mail/index.json",
        "pages/index.json",
        "calendar.json",
        "podcasts.json",
        "forum.json",
        "board.json",
        "tickets.json",
        "storage.json",
        "sneakernet/mailboxes.json",
        "watch.json",
        "games.json",
    ] {
        assert!(
            tar.contains_key(name),
            "{name}: {:?}",
            tar.keys().collect::<Vec<_>>()
        );
    }
    let calendar = String::from_utf8(tar["calendar.json"].clone()).unwrap();
    assert!(
        calendar.contains("sealed-bob") && !calendar.contains("sealed-alice"),
        "{calendar}"
    );
    let sn = String::from_utf8(tar["sneakernet/mailboxes.json"].clone()).unwrap();
    assert!(sn.contains(&mbkey.mailbox().to_string()), "{sn}");
    assert!(!sn.contains("snkey:"), "the key is never kept");
    let inbox: Vec<&String> = tar
        .keys()
        .filter(|k| k.starts_with("sneakernet/inbox/"))
        .collect();
    assert_eq!(inbox.len(), 1, "{inbox:?}");
    assert_eq!(tar[inbox[0]], bundle);
    let account = String::from_utf8(tar["account.json"].clone()).unwrap();
    assert!(account.contains("\"handle\": \"bob\""), "{account}");
    for secret in ["pass_hash", "udk_verifier", "totp", "webauthn"] {
        assert!(!account.contains(secret), "{secret} left out");
    }
    assert_eq!(tar["files/1.bin"], vec![42u8; 100], "the file, as stored");
    assert_eq!(tar["pages/_home.md"], b"# my page");

    // Mail: bob's, never alice's.
    let db = state.db().await;
    let mine: Vec<i64> = sqlx::query_scalar(
        "SELECT m.id FROM mail_objects m JOIN users u ON u.id = m.user_id WHERE u.handle = 'bob'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let theirs: Vec<i64> = sqlx::query_scalar(
        "SELECT m.id FROM mail_objects m JOIN users u ON u.id = m.user_id WHERE u.handle = 'alice'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(
        !mine.is_empty() && !theirs.is_empty(),
        "the seed has mail for both"
    );
    for id in &mine {
        assert!(
            tar.contains_key(&format!("mail/{id}.pgp"))
                || tar.contains_key(&format!("mail/{id}.pgp.missing")),
            "bob's mail {id}"
        );
    }
    for id in &theirs {
        assert!(
            !tar.contains_key(&format!("mail/{id}.pgp")),
            "alice's mail {id}"
        );
    }
}

#[tokio::test]
async fn a_game_with_a_friend_exports_my_moves_and_not_who_i_played() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    for sql in [
        "INSERT INTO game_tables (id, kind, setup, seats, seed)
         VALUES ('AAAAAAAAAAAAAAAAAAAAAA', 'conquest', 'ring', 2, 77)",
        "INSERT INTO game_seats (table_id, seat, user_id)
         SELECT 'AAAAAAAAAAAAAAAAAAAAAA', handle = 'bob', id FROM users
          WHERE handle IN ('alice', 'bob')",
        "INSERT INTO game_moves (table_id, n, seat, action, roll)
         VALUES ('AAAAAAAAAAAAAAAAAAAAAA', 0, 0, 'p2', 88), ('AAAAAAAAAAAAAAAAAAAAAA', 1, 1, 'p1', 88)",
    ] {
        sqlx::query(sql).execute(&db).await.unwrap();
    }
    set_fresh(&state, "bob", true).await;
    let (_, _, body) = get_raw(&state, Some("bob")).await;
    let games = String::from_utf8(untar(&body)["games.json"].clone()).unwrap();
    assert!(
        games.contains("\"p1\"") && games.contains("AAAAAAAAAAAAAAAAAAAAAA"),
        "{games}"
    );
    for theirs in ["p2", "alice", "seed", "roll", "77", "88"] {
        assert!(!games.contains(theirs), "{theirs}: {games}");
    }
}

#[tokio::test]
async fn it_needs_a_recent_sign_in() {
    let (_, state) = Client::new().await;
    set_fresh(&state, "bob", false).await;
    let (status, headers, body) = get_raw(&state, Some("bob")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert!(
        String::from_utf8(body)
            .unwrap()
            .contains("needs a recent sign-in")
    );

    let (status, _, _) = get_raw(&state, None).await;
    assert!(
        status.is_redirection() || status == StatusCode::OK,
        "signed out: sent to sign in"
    );
}
