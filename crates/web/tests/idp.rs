//! RS-22a behaviour the scenarios can't reach: a member imported with a legacy PBKDF2 hash
//! (from the reference's own hashPassword) signs in at the IdP and is rehashed to Argon2id.
//! RS-102: `/theme.css` at the IdP follows the signed-in member, then the look cookie.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use tower::ServiceExt;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

#[tokio::test]
async fn a_legacy_pbkdf2_hash_is_upgraded_on_successful_login_only() {
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "sso.n3xu5.art"
        kind = "idp"
        "#
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    let app = n3xu5_web::router(state.clone());
    let db = state.db().await;

    // A real PBKDF2 hash produced by the reference's own code (RS-14 fixture).
    let vectors: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!(
            "{ROOT}/crates/auth/tests/fixtures/pbkdf2-vectors.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let case = vectors["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "ascii:correct")
        .unwrap();
    let (password, legacy) = (
        case["password"].as_str().unwrap(),
        case["stored"].as_str().unwrap(),
    );
    sqlx::query("UPDATE users SET pass_hash = ? WHERE handle = 'carol'")
        .bind(legacy)
        .execute(&db)
        .await
        .unwrap();

    let post = |pw: &str| {
        Request::post("/login")
            .header("host", "sso.n3xu5.art")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(format!(
                "handle=carol&password={}",
                urlencode(pw)
            )))
            .unwrap()
    };
    let stored = || async {
        sqlx::query_scalar::<_, String>("SELECT pass_hash FROM users WHERE handle = 'carol'")
            .fetch_one(&db)
            .await
            .unwrap()
    };

    let res = app.clone().oneshot(post("not the password")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        stored().await,
        legacy,
        "a failed login never touches the stored hash"
    );

    let res = app.clone().oneshot(post(password)).await.unwrap();
    assert_eq!(
        res.status(),
        StatusCode::SEE_OTHER,
        "the legacy hash verifies"
    );
    let upgraded = stored().await;
    assert!(
        upgraded.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "rehashed: {upgraded}"
    );
    assert!(
        n3xu5_auth::password::verify(password, &upgraded),
        "and the new hash works"
    );

    let res = app.oneshot(post(password)).await.unwrap();
    assert_eq!(
        res.status(),
        StatusCode::SEE_OTHER,
        "signs in again on the new hash"
    );
    assert_eq!(stored().await, upgraded, "no rehash once it's current");
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

async fn set_theme(state: &AppState, handle: &str, theme: &str) {
    sqlx::query("UPDATE users SET theme = ? WHERE handle = ?")
        .bind(theme)
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
}

#[tokio::test]
async fn theme_css_on_the_idp_follows_the_member_and_the_look_cookie() {
    use n3xu5_web::theme::Theme;
    let (mut idp, state) = common::Client::new().await;

    // Signed out: the default, private, and nothing remembered yet.
    let r = idp.get("/theme.css").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, Theme::Default.css());
    assert_eq!(
        r.headers.get("cache-control").unwrap().to_str().unwrap(),
        "private, no-store"
    );
    assert_eq!(r.headers.get("vary").unwrap().to_str().unwrap(), "Cookie");
    assert!(
        r.headers.get("set-cookie").is_none(),
        "signed out, nothing to remember"
    );

    // carol is a plain member: a password sign-in reaches stage `full`.
    set_theme(&state, "carol", "light").await;
    let r = idp
        .post(
            "/login",
            &[("handle", "carol"), ("password", "correct-horse-battery")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);

    let r = idp.get("/theme.css").await;
    assert_eq!(r.body, Theme::Light.css());
    let set = r
        .headers
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set.starts_with("n3xu5_look=light;"), "{set}");
    assert!(set.contains("Max-Age=31536000"), "{set}");
    assert!(set.contains("HttpOnly"), "{set}");
    assert!(set.contains("SameSite=Lax"), "{set}");

    // With only the cookie (no session) the same look comes back.
    let mut cookie_only = common::Client::on(&state);
    cookie_only
        .jar
        .insert(n3xu5_web::cookies::look().into(), "light".into());
    let r = cookie_only.get("/theme.css").await;
    assert_eq!(r.body, Theme::Light.css());

    // A forged value can only pick another preset or the default.
    let mut forged = common::Client::on(&state);
    forged
        .jar
        .insert(n3xu5_web::cookies::look().into(), "\"><script>".into());
    let r = forged.get("/theme.css").await;
    assert_eq!(r.body, Theme::Default.css());

    // Going back to the default clears the remembered look.
    set_theme(&state, "carol", "").await;
    let r = idp.get("/theme.css").await;
    assert_eq!(r.body, Theme::Default.css());
    let set = r
        .headers
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set.starts_with("n3xu5_look=;"), "{set}");
    assert!(set.contains("Max-Age=0"), "{set}");
}

#[tokio::test]
async fn text_size_travels_with_the_look_at_the_idp() {
    use n3xu5_web::theme::{TextSize, Theme};
    let (mut idp, state) = common::Client::new().await;
    sqlx::query("UPDATE users SET theme = 'light', text_size = 'l' WHERE handle = 'carol'")
        .execute(&state.db().await)
        .await
        .unwrap();

    let r = idp
        .post(
            "/login",
            &[("handle", "carol"), ("password", "correct-horse-battery")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);

    let r = idp.get("/theme.css").await;
    assert_eq!(
        r.body,
        format!("{}{}", Theme::Light.css(), TextSize::Large.css())
    );
    let set = r
        .headers
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set.starts_with("n3xu5_look=light.l;"), "{set}");

    // Only the cookie (no session) still carries both halves.
    let mut cookie_only = common::Client::on(&state);
    cookie_only
        .jar
        .insert(n3xu5_web::cookies::look().into(), "contrast.xl".into());
    let r = cookie_only.get("/theme.css").await;
    assert_eq!(
        r.body,
        format!("{}{}", Theme::Contrast.css(), TextSize::Larger.css())
    );

    // A forged look half can only pick another preset; a valid size still applies.
    let mut forged = common::Client::on(&state);
    forged
        .jar
        .insert(n3xu5_web::cookies::look().into(), "\"><script>.l".into());
    let r = forged.get("/theme.css").await;
    assert_eq!(
        r.body,
        format!("{}{}", Theme::Default.css(), TextSize::Large.css())
    );
    assert!(!r.body.contains("script"), "{}", r.body);
}

#[tokio::test]
async fn a_half_signed_in_idp_session_does_not_pick_a_look() {
    use n3xu5_web::theme::Theme;
    let (mut idp, state) = common::Client::new().await;
    set_theme(&state, "carol", "light").await;
    let r = idp
        .post(
            "/login",
            &[("handle", "carol"), ("password", "correct-horse-battery")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    // `second_factor` is the IdP's half-signed-in stage (the site's `pgp` stage is elsewhere).
    sqlx::query(
        "UPDATE idp_sessions SET stage = 'second_factor'
          WHERE user_id = (SELECT id FROM users WHERE handle = 'carol')",
    )
    .execute(&state.db().await)
    .await
    .unwrap();

    let r = idp.get("/theme.css").await;
    assert_eq!(
        r.body,
        Theme::Default.css(),
        "only a completed sign-in counts"
    );
}

#[tokio::test]
async fn the_idp_login_page_links_the_personal_theme_once() {
    let (mut idp, _state) = common::Client::new().await;
    let r = idp.get("/login").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body
            .matches("<link rel=\"stylesheet\" href=\"/theme.css\">")
            .count(),
        1,
        "{}",
        r.body
    );
}
