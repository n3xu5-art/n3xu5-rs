//! The disk guard and the open-sign-up quota (PLAN-2026-11, before launch): with less free
//! space than `[files] min_free_bytes`, uploads and page saves are refused and nothing is
//! stored; accounts from open sign-up get `open_signup_quota`.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

async fn state(files: &str) -> AppState {
    let dir = env!("CARGO_TARGET_TMPDIR");
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        data_dir = "{dir}"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [join]
        open = true
        [files]
        {files}
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        "#
    ))
    .unwrap();
    AppState::build(config).await.unwrap()
}

fn bob(state: &AppState) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), "bob".into());
    c
}

async fn upload(c: &mut Client) -> Res {
    c.send(
        Request::post("/api/files?name=AAAAAAAAAAAAAAAAAAAAAAAA")
            .header("origin", "https://n3xu5.art"),
        Body::from(vec![5u8; 64]),
    )
    .await
}

#[tokio::test]
async fn a_nearly_full_disk_refuses_uploads_and_pages() {
    // A floor no disk can meet.
    let s = state("min_free_bytes = 9223372036854775807").await;
    let mut b = bob(&s);
    let r = upload(&mut b).await;
    assert_eq!(r.status, StatusCode::INSUFFICIENT_STORAGE, "{}", r.body);
    assert!(r.body.contains("nearly full"));
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_files")
        .fetch_one(&s.db().await)
        .await
        .unwrap();
    assert_eq!(n, 0, "nothing stored");
    let r = b
        .post(
            "/account/page",
            &[
                ("slug", ""),
                ("title", "t"),
                ("format", "md"),
                ("content", "# x"),
            ],
        )
        .await;
    assert!(r.body.contains("saving pages is paused"), "{}", r.body);

    // 0 turns the guard off.
    let s = state("min_free_bytes = 0").await;
    assert_eq!(upload(&mut bob(&s)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn open_sign_ups_get_the_smaller_quota() {
    let s = state("open_signup_quota = 268435456").await;
    let mut idp = Client::on(&s);
    let r = idp
        .post(
            "/join",
            &[
                ("invite", ""),
                ("handle", "newbie"),
                ("password", "a long new password"),
            ],
        )
        .await;
    assert!(r.body.contains("You're in"), "{}", r.body);
    let q: Option<i64> =
        sqlx::query_scalar("SELECT files_quota FROM users WHERE handle = 'newbie'")
            .fetch_one(&s.db().await)
            .await
            .unwrap();
    assert_eq!(q, Some(268_435_456));
    let seeded: Option<i64> =
        sqlx::query_scalar("SELECT files_quota FROM users WHERE handle = 'bob'")
            .fetch_one(&s.db().await)
            .await
            .unwrap();
    assert_eq!(seeded, None, "existing members keep the default");
}

/// A Sneakernet post the disk refuses doesn't spend the member's hourly allowance (the
/// allowance came in #105; the disk was checked after it, so a refusal blocked the member for
/// up to an hour).
#[tokio::test]
async fn a_drop_post_the_disk_refuses_leaves_the_hours_allowance_whole() {
    let s = state("min_free_bytes = 9223372036854775807").await;
    let mut alice = member(&s, "alice");
    let (ct, body) = multipart(
        &[],
        "bundle",
        &[("big.bundle", &vec![7u8; 60 * 1024 * 1024])],
    );
    let r = alice
        .send(
            Request::post("/sneakernet/drop").header("content-type", ct),
            Body::from(body),
        )
        .await;
    assert_eq!(r.status, StatusCode::INSUFFICIENT_STORAGE, "{}", r.body);
    // Alice is member 1 in the seed; the whole hour's 64 MiB is still hers.
    assert!(s.limiters().await.allow_drop_bytes(1, 64 * 1024 * 1024));
}
