//! RS-24's IdP pieces: changing the password (only ever at the IdP), and a fresh sign-in on
//! request (`prompt=login`, `max_age`, and an app's `/<app>/login?fresh=1`) that records when
//! the member last proved who they are on the app session.

mod common;

use axum::http::StatusCode;
use base64::Engine as _;
use common::*;
use n3xu5_web::state::AppState;
use sha2::{Digest, Sha256};

const MAIL_CB: &str = "https://n3xu5.art/mail/callback";

fn authorize(extra: &str) -> String {
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(
        b"a-verifier-that-is-long-enough-for-pkce-0123456789",
    ));
    format!(
        "/oidc/authorize?response_type=code&client_id=mail&redirect_uri=https%3A%2F%2Fn3xu5.art%2Fmail%2Fcallback&scope=openid&code_challenge={challenge}&code_challenge_method=S256{extra}"
    )
}

fn got_code(r: &Res) -> bool {
    r.location
        .as_deref()
        .is_some_and(|l| l.starts_with(&format!("{MAIL_CB}?code=")))
}

async fn idp_sessions(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM idp_sessions")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_password_changes_only_at_the_idp_and_ends_other_sign_ins() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let mut other = Client::on(&state);
    other.login("carol", "correct-horse-battery").await;
    assert_eq!(idp_sessions(&state).await, 2);
    // A site session (or a native client's token) minted under the old password.
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, expires_at)
         SELECT 'minted-under-the-old-password', id, unixepoch() + 86400
           FROM users WHERE handle = 'carol'",
    )
    .execute(&state.db().await)
    .await
    .unwrap();

    let page = c.get("/password").await;
    assert!(page.body.contains("Check the address bar"), "{}", page.body);
    for (current, next, confirm, msg) in [
        (
            "wrong-password",
            "a-new-long-password",
            "a-new-long-password",
            "current password is wrong",
        ),
        ("correct-horse-battery", "short", "short", "12+ chars"),
        (
            "correct-horse-battery",
            "a-new-long-password",
            "different-long-pw",
            "do not match",
        ),
        ("", "a-new-long-password", "a-new-long-password", "required"),
    ] {
        let r = c
            .post(
                "/password",
                &[("current", current), ("next", next), ("confirm", confirm)],
            )
            .await;
        assert!(r.body.contains(msg), "{msg}: {}", r.body);
    }
    let ok = c
        .post(
            "/password",
            &[
                ("current", "correct-horse-battery"),
                ("next", "a-new-long-password"),
                ("confirm", "a-new-long-password"),
            ],
        )
        .await;
    assert!(ok.body.contains("Password changed"), "{}", ok.body);
    assert_eq!(idp_sessions(&state).await, 1, "the other sign-in is gone");
    let left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sessions WHERE token_hash = 'minted-under-the-old-password'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(left, 0, "site sessions from the old password are gone too");
    assert!(
        c.get("/").await.body.contains("Signed in as"),
        "this one stays"
    );

    let mut fresh = Client::on(&state);
    let old = fresh.login("carol", "correct-horse-battery").await;
    assert!(old.body.contains("bad credentials"));
    let new = fresh.login("carol", "a-new-long-password").await;
    assert_eq!(new.location.as_deref(), Some("/"));

    // Signed out (or half signed in), there's no password page.
    let mut nobody = Client::on(&state);
    assert_eq!(
        nobody.get("/password").await.location.as_deref(),
        Some("/login")
    );
}

#[tokio::test]
async fn prompt_login_forces_a_fresh_sign_in_without_looping() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    assert!(
        got_code(&c.get(&authorize("")).await),
        "signed in: straight through"
    );

    let r = c.get(&authorize("&prompt=login")).await;
    let login = r.location.unwrap();
    assert!(login.starts_with("/login?return_to="), "{login}");
    assert!(!login.contains("prompt"), "the return_to doesn't ask again");
    assert_eq!(
        idp_sessions(&state).await,
        0,
        "the old IdP session is ended"
    );

    let return_to = cap(
        &c.get(&login).await.body,
        r#"name="return_to" value="([^"]+)""#,
    );
    let signed = c
        .post(
            "/login",
            &[
                ("handle", "carol"),
                ("password", "correct-horse-battery"),
                ("return_to", &return_to),
            ],
        )
        .await;
    assert!(
        got_code(&c.get(&signed.next().unwrap()).await),
        "then a code, once"
    );
}

#[tokio::test]
async fn max_age_asks_again_only_when_the_sign_in_is_older() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    sqlx::query("UPDATE idp_sessions SET auth_time = unixepoch() - 1000")
        .execute(&state.db().await)
        .await
        .unwrap();
    assert!(
        got_code(&c.get(&authorize("&max_age=5000")).await),
        "recent enough"
    );
    let r = c.get(&authorize("&max_age=60")).await;
    assert!(
        r.location
            .as_deref()
            .is_some_and(|l| l.starts_with("/login?return_to=")),
        "{:?}",
        r.location
    );
    assert!(!r.location.unwrap().contains("max_age"));
    // A max_age that isn't a number is ignored rather than refused.
    c.login("carol", "correct-horse-battery").await;
    assert!(got_code(&c.get(&authorize("&max_age=soon")).await));
}

#[tokio::test]
async fn an_app_can_ask_for_a_fresh_sign_in_and_records_when() {
    let (mut c, state) = Client::new().await;
    c.host = COOP.into();
    let plain = c.get("/account/login").await.location.unwrap();
    assert!(!plain.contains("prompt="), "{plain}");
    let fresh = c.get("/account/login?fresh=1").await.location.unwrap();
    let asks = url::Url::parse(&fresh)
        .unwrap()
        .query_pairs()
        .any(|(k, v)| k == "prompt" && v == "login");
    assert!(asks, "{fresh}");

    // Through the IdP and back: the app session records the sign-in time.
    let (host, path) = {
        let u = url::Url::parse(&fresh).unwrap();
        (
            u.host_str().unwrap().to_string(),
            format!("{}?{}", u.path(), u.query().unwrap()),
        )
    };
    c.host = host;
    let login = c.get(&path).await.location.unwrap();
    let return_to = cap(
        &c.get(&login).await.body,
        r#"name="return_to" value="([^"]+)""#,
    );
    let signed = c
        .post(
            "/login",
            &[
                ("handle", "carol"),
                ("password", "correct-horse-battery"),
                ("return_to", &return_to),
            ],
        )
        .await;
    let back = c.get(&signed.next().unwrap()).await.location.unwrap();
    let u = url::Url::parse(&back).unwrap();
    c.host = COOP.into();
    let done = c.get(&format!("{}?{}", u.path(), u.query().unwrap())).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let auth_time: Option<i64> = sqlx::query_scalar(
        "SELECT s.auth_time FROM sessions s JOIN users u ON u.id = s.user_id WHERE u.handle = 'carol'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert!(
        auth_time.is_some_and(|t| (now - t).abs() < 30),
        "{auth_time:?}"
    );
}
