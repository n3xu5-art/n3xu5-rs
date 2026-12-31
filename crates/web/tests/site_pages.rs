//! RS-123: a member's site pages and the approval gate (MEMBER-SITES.md §3, §5.3, §9). Only a
//! person, on the co-op origin, with a fresh sign-in and as an owner, makes a version live.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::session::sha256_hex;
use n3xu5_web::state::AppState;
use sqlx::SqlitePool;

async fn uid(db: &SqlitePool, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(db)
        .await
        .unwrap()
}

/// How `handle`'s seeded session was signed in: `ago` seconds ago, with `amr`.
async fn signed_in(db: &SqlitePool, handle: &str, ago: i64, amr: &str) {
    sqlx::query("UPDATE sessions SET auth_time = unixepoch() - ?, amr = ? WHERE token_hash = ?")
        .bind(ago)
        .bind(amr)
        .bind(sha256_hex(handle))
        .execute(db)
        .await
        .unwrap();
}

async fn site(db: &SqlitePool, host: i64, name: &str) -> i64 {
    let id: i64 =
        sqlx::query_scalar("INSERT INTO sites (host_user, name) VALUES (?, ?) RETURNING id")
            .bind(host)
            .bind(name)
            .fetch_one(db)
            .await
            .unwrap();
    join(db, id, host, "owner").await;
    id
}

async fn join(db: &SqlitePool, site: i64, user: i64, role: &str) {
    sqlx::query(
        "INSERT INTO site_people (site_id, user_id, role, accepted_at) VALUES (?, ?, ?, unixepoch())",
    )
    .bind(site)
    .bind(user)
    .bind(role)
    .execute(db)
    .await
    .unwrap();
}

/// A finished draft whose live layer is `files` (path, content), its blobs held.
async fn draft(db: &SqlitePool, site: i64, files: &[(&str, &str)]) -> i64 {
    let v: i64 = sqlx::query_scalar(
        "INSERT INTO site_versions (site_id, state, secret_hash, expires_at)
         VALUES (?, 'draft', NULL, unixepoch() + 3600) RETURNING id",
    )
    .bind(site)
    .fetch_one(db)
    .await
    .unwrap();
    for (path, content) in files {
        let sha = sha256_hex(content);
        sqlx::query(
            "INSERT INTO site_files (version_id, layer, path, sha256, size) VALUES (?, 'live', ?, ?, ?)",
        )
        .bind(v)
        .bind(path)
        .bind(&sha)
        .bind(content.len() as i64)
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT OR IGNORE INTO site_blobs (site_id, sha256, size, store_key) VALUES (?, ?, ?, ?)",
        )
        .bind(site)
        .bind(&sha)
        .bind(content.len() as i64)
        .bind(format!("{site}/{sha}-test"))
        .execute(db)
        .await
        .unwrap();
    }
    v
}

async fn ask(db: &SqlitePool, site: i64, version: i64, by: i64) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO site_golive (site_id, version_id, asked_by) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(site)
    .bind(version)
    .bind(by)
    .fetch_one(db)
    .await
    .unwrap()
}

/// How the site's share sheet names `user`'s share.
async fn token(db: &SqlitePool, site: i64, user: i64) -> String {
    n3xu5_web::access::shares_on(db, &n3xu5_web::access::ObjectRef::Site(site))
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.grantee_id == Some(user))
        .unwrap()
        .token()
}

async fn live(db: &SqlitePool, site: i64) -> Option<i64> {
    sqlx::query_scalar("SELECT live_version FROM sites WHERE id = ?")
        .bind(site)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn request_state(db: &SqlitePool, r: i64) -> String {
    sqlx::query_scalar("SELECT state FROM site_golive WHERE id = ?")
        .bind(r)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn post(c: &mut Client, path: &str, form: &[(&str, &str)]) -> Res {
    let body: Vec<String> = form
        .iter()
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect();
    c.send(
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("origin", format!("https://{COOP}")),
        Body::from(body.join("&")),
    )
    .await
}

/// An owner hears at their confirmed email factor's address (no mail bridge here).
async fn mailbox(state: &AppState, user: i64, address: &str) {
    let db = state.db().await;
    let fid: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method, confirmed) VALUES (?, 'email_code', 1) RETURNING id",
    )
    .bind(user)
    .fetch_one(&db)
    .await
    .unwrap();
    let sealed = state
        .0
        .seal
        .seal(address.as_bytes(), format!("email:{user}:{fid}").as_bytes());
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(sealed)
        .bind(fid)
        .execute(&db)
        .await
        .unwrap();
}

struct Setup {
    state: AppState,
    db: SqlitePool,
    alice: i64,
    bob: i64,
    shop: i64,
    v1: i64,
    v2: i64,
}

/// alice hosts `shop` (v1 live, v2 a finished draft); bob is an editor.
async fn setup() -> Setup {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alice = uid(&db, "alice").await;
    let bob = uid(&db, "bob").await;
    let shop = site(&db, alice, "shop").await;
    join(&db, shop, bob, "editor").await;
    let v1 = draft(&db, shop, &[("index.html", "one"), ("old.css", "x")]).await;
    sqlx::query("UPDATE site_versions SET live_from = unixepoch() - 100 WHERE id = ?")
        .bind(v1)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(v1)
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    let v2 = draft(&db, shop, &[("index.html", "two"), ("new.css", "y")]).await;
    Setup {
        state,
        db,
        alice,
        bob,
        shop,
        v1,
        v2,
    }
}

#[tokio::test]
async fn an_owner_with_a_fresh_sign_in_approves_and_it_is_recorded() {
    let t = setup().await;
    mailbox(&t.state, t.alice, "alice@example.org").await;
    let r = ask(&t.db, t.shop, t.v2, t.bob).await;
    let mut a = member(&t.state, "alice");
    signed_in(&t.db, "alice", 30, "pwd mfa otp").await;
    let path = format!("/sites/{}/approve/{r}", t.shop);

    let page = a.get(&path).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("Make it live?"));
    assert!(page.body.contains("bob asked for this"));
    assert!(page.body.contains("<code>index.html</code>"), "changed");
    assert!(page.body.contains("<code>new.css</code>"), "added");
    assert!(page.body.contains("<code>old.css</code>"), "removed");

    let before = t.state.0.mailer.outbox().len();
    let r2 = post(&mut a, &path, &[("answer", "make")]).await;
    assert_eq!(r2.status, StatusCode::OK, "{}", r2.body);
    assert!(r2.body.contains(&format!("Version {} is live.", t.v2)));
    assert_eq!(live(&t.db, t.shop).await, Some(t.v2));
    let (state, decided_by, auth_time, amr): (String, i64, i64, String) =
        sqlx::query_as("SELECT state, decided_by, auth_time, amr FROM site_golive WHERE id = ?")
            .bind(r)
            .fetch_one(&t.db)
            .await
            .unwrap();
    assert_eq!((state.as_str(), decided_by), ("approved", t.alice));
    assert!(auth_time > 0);
    assert_eq!(amr, "pwd mfa otp");
    let (old_until, new_from): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT (SELECT live_until FROM site_versions WHERE id = ?1),
                (SELECT live_from FROM site_versions WHERE id = ?2)",
    )
    .bind(t.v1)
    .bind(t.v2)
    .fetch_one(&t.db)
    .await
    .unwrap();
    assert!(old_until.is_some() && new_from.is_some());
    let outbox = t.state.0.mailer.outbox();
    let mails: Vec<_> = outbox[before..].iter().collect();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].to, "alice@example.org");
    assert!(
        mails[0]
            .text
            .contains(&format!("put back version {}", t.v1))
    );

    // The request is answered: it can't be approved twice.
    let again = post(&mut a, &path, &[("answer", "make")]).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn an_editor_is_refused() {
    let t = setup().await;
    let r = ask(&t.db, t.shop, t.v2, t.bob).await;
    let mut b = member(&t.state, "bob");
    signed_in(&t.db, "bob", 10, "pwd mfa").await;
    let path = format!("/sites/{}/approve/{r}", t.shop);
    assert_eq!(b.get(&path).await.status, StatusCode::FORBIDDEN);
    let res = post(&mut b, &path, &[("answer", "make")]).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
    assert_eq!(request_state(&t.db, r).await, "pending");
    // Nor can an editor put a version back.
    let res = post(
        &mut b,
        &format!("/sites/{}/drafts/{}", t.shop, t.v2),
        &[("answer", "make")],
    )
    .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
}

#[tokio::test]
async fn a_stale_sign_in_is_sent_to_sign_in_again_and_changes_nothing() {
    let t = setup().await;
    let r = ask(&t.db, t.shop, t.v2, t.bob).await;
    let mut a = member(&t.state, "alice");
    signed_in(&t.db, "alice", 601, "pwd").await;
    let path = format!("/sites/{}/approve/{r}", t.shop);
    let page = a.get(&path).await;
    assert!(page.body.contains("Sign in again"), "{}", page.body);
    let res = post(&mut a, &path, &[("answer", "make")]).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    let to = res.location.unwrap();
    assert!(to.starts_with("/sites/login?fresh=1&return="), "{to}");
    assert!(to.contains(&enc(&path)), "{to}");
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
    assert_eq!(request_state(&t.db, r).await, "pending");

    // The sign-in round trip remembers where to come back to, and asks the IdP for a fresh one.
    let login = a.get(&to).await;
    assert_eq!(login.status, StatusCode::SEE_OTHER);
    assert!(login.location.unwrap().contains("prompt=login"));
    let back: String =
        sqlx::query_scalar("SELECT return_to FROM rp_logins ORDER BY rowid DESC LIMIT 1")
            .fetch_one(&t.db)
            .await
            .unwrap();
    assert_eq!(back, path);
    // Anywhere outside /sites/ (or anything that isn't a plain path) isn't taken.
    for bad in [
        "/mail",
        "//evil.example/sites/1",
        "/sites/../mail",
        "/sites/1?x=y",
    ] {
        a.get(&format!("/sites/login?return={}", enc(bad))).await;
        let back: String =
            sqlx::query_scalar("SELECT return_to FROM rp_logins ORDER BY rowid DESC LIMIT 1")
                .fetch_one(&t.db)
                .await
                .unwrap();
        assert_eq!(back, "/sites", "{bad}");
    }
}

#[tokio::test]
async fn a_bearer_token_gets_nowhere_near_the_approval() {
    let t = setup().await;
    let r = ask(&t.db, t.shop, t.v2, t.bob).await;
    // A site token for alice, as WebCraft holds one.
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (?, 'webcraft', ?, ?, unixepoch() + 600)",
    )
    .bind(sha256_hex("webcraft-token"))
    .bind(t.alice)
    .bind(format!("openid site:{}", t.shop))
    .execute(&t.db)
    .await
    .unwrap();
    let mut anon = Client::on(&t.state);
    anon.host = COOP.into();
    let res = anon
        .send(
            Request::post(format!("/sites/{}/approve/{r}", t.shop))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", format!("https://{COOP}"))
                .header("authorization", "Bearer webcraft-token"),
            Body::from("answer=make"),
        )
        .await;
    assert_eq!(res.status, StatusCode::SEE_OTHER, "sent to sign in");
    assert!(res.location.unwrap().starts_with("/sites/login"));
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
    assert_eq!(request_state(&t.db, r).await, "pending");
}

#[tokio::test]
async fn a_declined_request_leaves_the_site_as_it_was() {
    let t = setup().await;
    let r = ask(&t.db, t.shop, t.v2, t.bob).await;
    let mut a = member(&t.state, "alice");
    signed_in(&t.db, "alice", 10, "pwd").await;
    let res = post(
        &mut a,
        &format!("/sites/{}/approve/{r}", t.shop),
        &[("answer", "decline")],
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert!(res.body.contains("Nothing changed."));
    assert_eq!(request_state(&t.db, r).await, "declined");
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
}

#[tokio::test]
async fn putting_an_old_version_back_is_one_update() {
    let t = setup().await;
    let mut a = member(&t.state, "alice");
    signed_in(&t.db, "alice", 10, "pwd").await;
    // v2 live first, through its own page.
    let res = post(
        &mut a,
        &format!("/sites/{}/drafts/{}", t.shop, t.v2),
        &[("answer", "make")],
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(live(&t.db, t.shop).await, Some(t.v2));
    // A pending request from before is superseded by the owner's own choice.
    let stale = ask(&t.db, t.shop, t.v1, t.bob).await;
    let res = post(
        &mut a,
        &format!("/sites/{}/drafts/{}", t.shop, t.v1),
        &[("answer", "make")],
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
    assert_eq!(request_state(&t.db, stale).await, "superseded");
    let approved: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM site_golive WHERE site_id = ? AND state = 'approved' AND decided_by = ?",
    )
    .bind(t.shop)
    .bind(t.alice)
    .fetch_one(&t.db)
    .await
    .unwrap();
    assert_eq!(approved, 2, "each choice is recorded");
    // The live one can't be made live again.
    let res = post(
        &mut a,
        &format!("/sites/{}/drafts/{}", t.shop, t.v1),
        &[("answer", "make")],
    )
    .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_second_factor_when_the_site_asks_and_nothing_on_a_held_site() {
    let t = setup().await;
    sqlx::query("UPDATE sites SET golive_mfa = 1 WHERE id = ?")
        .bind(t.shop)
        .execute(&t.db)
        .await
        .unwrap();
    let mut a = member(&t.state, "alice");
    let path = format!("/sites/{}/drafts/{}", t.shop, t.v2);
    signed_in(&t.db, "alice", 10, "pwd").await;
    let res = post(&mut a, &path, &[("answer", "make")]).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
    signed_in(&t.db, "alice", 10, "pwd mfa swk").await;

    // Held: nothing goes live, whatever the sign-in.
    let event: i64 = sqlx::query_scalar(
        "INSERT INTO safety_events (category) VALUES ('csam-report') RETURNING id",
    )
    .fetch_one(&t.db)
    .await
    .unwrap();
    let hold: i64 = sqlx::query_scalar(
        "INSERT INTO content_holds (user_id, slug, event_id) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(t.alice)
    .bind(n3xu5_web::apps::safety::site_hold_slug(t.shop))
    .bind(event)
    .fetch_one(&t.db)
    .await
    .unwrap();
    let res = post(&mut a, &path, &[("answer", "make")]).await;
    assert_eq!(res.status, StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS);
    assert_eq!(live(&t.db, t.shop).await, Some(t.v1));
    sqlx::query("UPDATE content_holds SET lifted_at = unixepoch() WHERE id = ?")
        .bind(hold)
        .execute(&t.db)
        .await
        .unwrap();
    let res = post(&mut a, &path, &[("answer", "make")]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(live(&t.db, t.shop).await, Some(t.v2));
}

#[tokio::test]
async fn people_invitations_and_deleting_a_site() {
    let t = setup().await;
    let carol = uid(&t.db, "carol").await;
    let mut a = member(&t.state, "alice");
    let mut b = member(&t.state, "bob");

    // Only an owner invites; the invitee accepts on their own page.
    let res = post(
        &mut b,
        &format!("/share/site/{}", t.shop),
        &[("do", "people"), ("handles", "carol"), ("role", "editor")],
    )
    .await;
    assert!(res.body.contains("You can't do that here."), "{}", res.body);
    let res = post(
        &mut a,
        &format!("/share/site/{}", t.shop),
        &[("do", "people"), ("handles", "root"), ("role", "editor")],
    )
    .await;
    assert!(res.body.contains("Invited root"), "{}", res.body);
    let mut root = member(&t.state, "root");
    let list = root.get("/sites").await;
    assert!(
        list.body
            .contains("alice asks you to be an editor of <b>shop</b>"),
        "{}",
        list.body
    );
    post(
        &mut root,
        &format!("/sites/invitations/{}", t.shop),
        &[("answer", "accept")],
    )
    .await;
    assert!(root.get("/sites").await.body.contains(">shop</a>"));

    // The host is always an owner; others can be removed, and can leave.
    let res = post(
        &mut a,
        &format!("/share/site/{}", t.shop),
        &[
            ("do", "stop"),
            ("share", &token(&t.db, t.shop, t.alice).await),
        ],
    )
    .await;
    assert!(res.body.contains("The host is always an owner."));
    let res = post(
        &mut b,
        &format!("/share/site/{}", t.shop),
        &[
            ("do", "stop"),
            ("share", &token(&t.db, t.shop, t.bob).await),
        ],
    )
    .await;
    assert_eq!(res.location.as_deref(), Some("/sites"), "{}", res.body);
    assert_eq!(
        b.get(&format!("/sites/{}", t.shop)).await.status,
        StatusCode::NOT_FOUND
    );
    let _ = carol;

    // Deleting needs a fresh sign-in and the exact name.
    signed_in(&t.db, "alice", 3600, "pwd").await;
    let res = post(
        &mut a,
        &format!("/sites/{}/delete", t.shop),
        &[("confirm", "shop")],
    )
    .await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    signed_in(&t.db, "alice", 5, "pwd").await;
    let res = post(
        &mut a,
        &format!("/sites/{}/delete", t.shop),
        &[("confirm", "Shop")],
    )
    .await;
    assert!(res.body.contains("Nothing was deleted."));
    let res = post(
        &mut a,
        &format!("/sites/{}/delete", t.shop),
        &[("confirm", "shop")],
    )
    .await;
    assert!(res.body.contains("Deleted shop."), "{}", res.body);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sites WHERE id = ?")
        .bind(t.shop)
        .fetch_one(&t.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn pages_work_signed_out_by_sending_to_sign_in_and_back() {
    let t = setup().await;
    let mut anon = Client::on(&t.state);
    anon.host = COOP.into();
    let res = anon.get(&format!("/sites/{}", t.shop)).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(
        res.location.unwrap(),
        format!("/sites/login?return=%2Fsites%2F{}", t.shop)
    );
    // Someone not on the site sees nothing of it.
    let mut root = member(&t.state, "root");
    assert_eq!(
        root.get(&format!("/sites/{}", t.shop)).await.status,
        StatusCode::NOT_FOUND
    );
}

/// §9.1: nothing but the approval handler makes a version live. A site's share sheet can take one
/// offline (`access::revoke`), and nothing else touches `live_version`.
#[test]
fn only_the_approval_handler_moves_a_live_version() {
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let (mut live, mut offline, mut any) = (Vec::new(), Vec::new(), 0);
    let mut stack = vec![std::path::PathBuf::from(src)];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let flat: String = std::fs::read_to_string(&path)
                    .unwrap()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let times = |what: &str| flat.matches(what).count();
                live.extend(std::iter::repeat_n(
                    name.clone(),
                    times("SET live_version = ?"),
                ));
                offline.extend(std::iter::repeat_n(name, times("SET live_version = NULL")));
                any += times("SET live_version");
            }
        }
    }
    assert_eq!(live, vec!["site_pages.rs"], "one statement, in make_live");
    assert_eq!(offline, vec!["access.rs"], "one statement, in revoke");
    assert_eq!(any, 2);
}

#[tokio::test]
async fn a_reviewers_name_is_cut_to_a_hundred_characters_where_it_is_shown() {
    let t = setup().await;
    let name = format!("{}{}", "a".repeat(100), "ZZZ");
    let body = serde_json::json!({
        "format": "webcraft-review-notes", "version": 1, "name": name, "general": "hi",
    })
    .to_string();
    sqlx::query("INSERT INTO site_notes (site_id, version_id, body) VALUES (?, ?, ?)")
        .bind(t.shop)
        .bind(t.v2)
        .bind(body)
        .execute(&t.db)
        .await
        .unwrap();
    let mut a = member(&t.state, "alice");
    let page = a.get(&format!("/sites/{}", t.shop)).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains(&"a".repeat(100)), "{}", page.body);
    assert!(!page.body.contains("ZZZ"), "the name wasn't cut");
}

async fn version_exists(db: &SqlitePool, v: i64) -> bool {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_versions WHERE id = ?")
        .bind(v)
        .fetch_one(db)
        .await
        .unwrap();
    n == 1
}

async fn blobs_of(db: &SqlitePool, site: i64) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM site_blobs WHERE site_id = ?")
        .bind(site)
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_owner_deletes_a_version_and_the_sweep_frees_only_what_it_alone_named() {
    let t = setup().await;
    let mut a = member(&t.state, "alice");
    // v3 shares index.html's bytes with live v1 ("one") and has one file of its own.
    let v3 = draft(&t.db, t.shop, &[("index.html", "one"), ("own.css", "mine")]).await;
    let note: i64 = sqlx::query_scalar(
        "INSERT INTO site_notes (site_id, version_id, body) VALUES (?, ?, '{}') RETURNING id",
    )
    .bind(t.shop)
    .bind(v3)
    .fetch_one(&t.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO site_uploads (site_id, version_id, note_id, key, name, size, store_key)
         VALUES (?, ?, ?, 'k1', 'p.jpg', 3, 'up-1')",
    )
    .bind(t.shop)
    .bind(v3)
    .bind(note)
    .execute(&t.db)
    .await
    .unwrap();
    let blobs_before = blobs_of(&t.db, t.shop).await;
    let path = format!("/sites/{}/versions/{v3}/delete", t.shop);

    // The button's form asks first; nothing goes yet.
    let res = post(&mut a, &path, &[]).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.contains(&format!("delete version {v3} for good")));
    assert!(version_exists(&t.db, v3).await);
    // The site page offers the button with a plain label, for v2 and v3 but not the live v1.
    let page = a.get(&format!("/sites/{}", t.shop)).await.body;
    assert!(page.contains(&format!("<button>delete version {v3}</button>")));
    assert!(!page.contains(&format!("<button>delete version {}</button>", t.v1)));

    // A form from elsewhere is refused.
    let res = a
        .send(
            Request::post(&path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", "https://evil.example"),
            Body::from("confirm=yes"),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert!(version_exists(&t.db, v3).await);

    let res = post(&mut a, &path, &[("confirm", "yes")]).await;
    assert!(
        res.body.contains(&format!("Deleted version {v3}.")),
        "{}",
        res.body
    );
    assert!(!version_exists(&t.db, v3).await);
    assert!(version_exists(&t.db, t.v1).await && version_exists(&t.db, t.v2).await);
    for table in ["site_files", "site_notes", "site_uploads"] {
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE version_id = {v3}"
        )))
        .fetch_one(&t.db)
        .await
        .unwrap();
        assert_eq!(n, 0, "{table} went with the version");
    }
    let queued: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_gone WHERE store_key = 'up-1'")
        .fetch_one(&t.db)
        .await
        .unwrap();
    assert_eq!(queued, 1, "the upload's object is queued for the sweep");

    // The sweep frees the blob only v3 named, and keeps the one live v1 shares.
    sqlx::query("UPDATE site_blobs SET created_at = 0 WHERE site_id = ?")
        .bind(t.shop)
        .execute(&t.db)
        .await
        .unwrap();
    n3xu5_web::purge::sweep_sites(&t.db, &t.state.store().await, &Default::default())
        .await
        .unwrap();
    assert_eq!(blobs_of(&t.db, t.shop).await, blobs_before - 1);
    let mine: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_blobs WHERE sha256 = ?")
        .bind(sha256_hex("mine"))
        .fetch_one(&t.db)
        .await
        .unwrap();
    let shared: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_blobs WHERE sha256 = ?")
        .bind(sha256_hex("one"))
        .fetch_one(&t.db)
        .await
        .unwrap();
    assert_eq!((mine, shared), (0, 1));
}

#[tokio::test]
async fn the_live_version_a_held_site_and_an_editor_cant_delete_a_version() {
    let t = setup().await;
    let mut a = member(&t.state, "alice");
    let mut b = member(&t.state, "bob");

    let res = post(
        &mut a,
        &format!("/sites/{}/versions/{}/delete", t.shop, t.v1),
        &[("confirm", "yes")],
    )
    .await;
    assert!(res.body.contains("The live version can't be deleted."));
    assert!(version_exists(&t.db, t.v1).await);

    let res = post(
        &mut b,
        &format!("/sites/{}/versions/{}/delete", t.shop, t.v2),
        &[("confirm", "yes")],
    )
    .await;
    assert!(res.body.contains("Only an owner can do that."));
    assert!(version_exists(&t.db, t.v2).await);

    // Another site's version number finds nothing.
    let other = site(&t.db, t.alice, "blog").await;
    let theirs = draft(&t.db, other, &[("index.html", "b")]).await;
    let res = post(
        &mut a,
        &format!("/sites/{}/versions/{theirs}/delete", t.shop),
        &[("confirm", "yes")],
    )
    .await;
    assert!(res.body.contains("There's no such version."));
    assert!(version_exists(&t.db, theirs).await);

    // A held site keeps every version, and its page offers no button.
    let event: i64 = sqlx::query_scalar(
        "INSERT INTO safety_events (category) VALUES ('csam-report') RETURNING id",
    )
    .fetch_one(&t.db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO content_holds (user_id, slug, event_id) VALUES (?, ?, ?)")
        .bind(t.alice)
        .bind(n3xu5_web::apps::safety::site_hold_slug(t.shop))
        .bind(event)
        .execute(&t.db)
        .await
        .unwrap();
    let res = post(
        &mut a,
        &format!("/sites/{}/versions/{}/delete", t.shop, t.v2),
        &[("confirm", "yes")],
    )
    .await;
    assert!(
        res.body
            .contains("A held site's versions can't be deleted.")
    );
    assert!(version_exists(&t.db, t.v2).await);
    assert!(
        !a.get(&format!("/sites/{}", t.shop))
            .await
            .body
            .contains("<button>delete version")
    );
}
