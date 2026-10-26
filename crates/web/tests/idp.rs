//! RS-22a behaviour the scenarios can't reach: a member imported with a legacy PBKDF2 hash
//! (from the reference's own hashPassword) signs in at the IdP and is rehashed to Argon2id.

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
