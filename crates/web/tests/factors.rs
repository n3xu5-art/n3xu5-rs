//! RS-22b through the real router: enrol an authenticator app, verify at login, replay and
//! brute-force guards, recovery codes, the crew floor, and that TOTP seeds are sealed at rest.
//! Codes are computed from the secret shown on the enrolment page, as a phone would.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_auth::totp;

#[tokio::test]
async fn enrol_then_sign_in_with_a_code_and_replays_fail() {
    let (mut c, state) = Client::new().await;
    assert_eq!(
        c.login("carol", "correct-horse-battery")
            .await
            .location
            .as_deref(),
        Some("/")
    );
    let (secret, enrol_step, codes) = c.enrol_totp().await;
    assert_eq!(
        codes.len(),
        10,
        "recovery codes shown once, at first enrolment"
    );

    // Sealed at rest: the stored blob doesn't contain the seed and only opens for its own row.
    let db = state.db().await;
    let (id, sealed): (i64, Vec<u8>) =
        sqlx::query_as("SELECT id, secret_sealed FROM user_factors WHERE confirmed = 1")
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(
        !sealed.windows(secret.len()).any(|w| w == secret.as_slice()),
        "seed not in the clear"
    );
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'carol'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(
        state
            .0
            .seal
            .open(&sealed, format!("totp:{uid}:{id}").as_bytes())
            .as_deref(),
        Some(secret.as_slice())
    );
    assert!(
        state
            .0
            .seal
            .open(&sealed, format!("totp:{}:{id}", uid + 1).as_bytes())
            .is_none()
    );

    c.post("/logout", &[]).await;
    let r = c.login("carol", "correct-horse-battery").await;
    assert_eq!(
        r.location.as_deref(),
        Some("/verify"),
        "a member with a factor is asked for it"
    );
    assert_eq!(c.get("/").await.status, StatusCode::OK);
    assert!(
        !c.get("/").await.body.contains("Signed in as"),
        "not signed in yet"
    );

    // The code used to enrol is spent: same step again is a replay.
    let replay = totp::code_at(&secret, enrol_step * totp::STEP_SECS);
    let r = c.post("/verify", &[("code", &replay)]).await;
    assert!(r.body.contains("didn't work"), "replayed code refused");

    // The next step (inside the +1 skew window) is fresh.
    let next = totp::code_at(&secret, (enrol_step + 1) * totp::STEP_SECS);
    let r = c.post("/verify", &[("code", &next)]).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    assert!(c.get("/").await.body.contains("Signed in as"));
    // ...and that code can't be used again either.
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    assert!(
        c.post("/verify", &[("code", &next)])
            .await
            .body
            .contains("didn't work")
    );
}

#[tokio::test]
async fn five_wrong_codes_end_the_half_finished_session() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    c.enrol_totp().await;
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    for i in 1..5 {
        let r = c.post("/verify", &[("code", "000000")]).await;
        assert!(r.body.contains("didn't work"), "attempt {i}");
    }
    let r = c.post("/verify", &[("code", "000000")]).await;
    assert!(r.body.contains("Too many tries"), "5th wrong code");
    assert_eq!(
        c.jar.get("n3xu5_idp").map(String::as_str),
        Some(""),
        "cookie cleared"
    );
    assert_eq!(
        c.get("/verify").await.location.as_deref(),
        Some("/login"),
        "the password is needed again"
    );
}

#[tokio::test]
async fn recovery_codes_work_once_and_are_counted() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let (_, _, codes) = c.enrol_totp().await;
    c.post("/logout", &[]).await;

    c.login("carol", "correct-horse-battery").await;
    let typed = codes[3].to_uppercase().replace('-', " "); // people type them however
    let r = c.post("/verify/recovery", &[("code", &typed)]).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    let home = c.get("/").await.body;
    assert!(
        home.contains("signed in with a recovery code") && home.contains("<b>9</b>"),
        "{home}"
    );

    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    let r = c.post("/verify/recovery", &[("code", &codes[3])]).await;
    assert!(r.body.contains("been used"), "a recovery code works once");
}

#[tokio::test]
async fn crew_enrol_out_of_the_floor_and_cannot_drop_their_only_factor() {
    let (mut c, _) = Client::new().await;
    c.login("dana", "dana-crew-passphrase").await;
    assert!(
        c.get("/").await.body.contains("second factor"),
        "enrol-only"
    );
    c.enrol_totp().await;
    let home = c.get("/").await.body;
    assert!(
        home.contains("Signed in as"),
        "enrolling completes the sign-in"
    );

    let id = cap(&home, r#"action="/factors/(\d+)/delete""#);
    let r = c.post(&format!("/factors/{id}/delete"), &[]).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body.contains("only second factor"));
}

#[tokio::test]
async fn members_can_remove_factors_and_cannot_touch_someone_elses() {
    let (mut dana, state) = Client::new().await;
    dana.login("dana", "dana-crew-passphrase").await;
    let page = dana.get("/factors/totp/new").await;
    let danas_pending = cap(&page.body, r#"name="factor_id" value="(\d+)""#);

    // carol in the same instance (shares state via a second client on the same router)
    let mut carol = Client::on(&state);
    carol.login("carol", "correct-horse-battery").await;
    let r = carol
        .post(
            "/factors/totp/new",
            &[("factor_id", &danas_pending), ("code", "123456")],
        )
        .await;
    assert_eq!(
        r.location.as_deref(),
        Some("/factors/totp/new"),
        "another member's pending factor isn't found"
    );

    carol.enrol_totp().await;
    let home = carol.get("/").await.body;
    let id = cap(&home, r#"action="/factors/(\d+)/delete""#);
    let r = carol
        .post(&format!("/factors/{danas_pending}/delete"), &[])
        .await;
    assert_eq!(
        r.status,
        StatusCode::NOT_FOUND,
        "can't delete someone else's factor"
    );
    let r = carol.post(&format!("/factors/{id}/delete"), &[]).await;
    assert_eq!(
        r.location.as_deref(),
        Some("/"),
        "a plain member may remove their only factor"
    );
    carol.post("/logout", &[]).await;
    assert_eq!(
        carol
            .login("carol", "correct-horse-battery")
            .await
            .location
            .as_deref(),
        Some("/"),
        "no factor, no code asked"
    );
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes rc JOIN users u ON u.id = rc.user_id WHERE u.handle = 'carol'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(left, 0, "recovery codes go with the last factor");
}

#[tokio::test]
async fn code_attempts_share_the_login_rate_limit() {
    let (mut c, _) = Client::with_limit(5).await;
    c.login("carol", "correct-horse-battery").await; // 1
    let page = c.get("/factors/totp/new").await;
    let factor_id = cap(&page.body, r#"name="factor_id" value="(\d+)""#);
    for _ in 0..4 {
        c.post(
            "/factors/totp/new",
            &[("factor_id", &factor_id), ("code", "000000")],
        )
        .await; // 2..=5
    }
    let r = c
        .post(
            "/factors/totp/new",
            &[("factor_id", &factor_id), ("code", "000000")],
        )
        .await;
    assert!(
        r.body.contains("slow down"),
        "the 6th auth attempt in a minute is refused, whichever form"
    );
}
