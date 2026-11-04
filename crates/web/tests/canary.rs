//! The warrant canary page (D-29): verified against the configured key on every view, and loud
//! when it's overdue, tampered with or missing. Fixtures are crates/pgp's gpg-made ones, signed
//! 2026-11-01 with a throwaway test key.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

fn fixture(name: &str) -> String {
    format!("{ROOT}/crates/pgp/tests/interop/canary/{name}")
}

async fn state(canary: &str) -> AppState {
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        {canary}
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

fn canary_toml(signed: &str, days: i64) -> String {
    format!(
        "[canary]\nsigned = \"{signed}\"\nsigner = \"{}\"\nevery_days = {days}",
        fixture("signer.pub.asc")
    )
}

async fn page(state: &AppState) -> Res {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.get("/canary").await
}

#[tokio::test]
async fn a_current_canary_shows_its_text_signer_and_due_date() {
    let s = state(&canary_toml(&fixture("good.asc"), 3650)).await;
    let r = page(&s).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body.contains("Current. The next one is due by"),
        "{}",
        r.body
    );
    assert!(
        r.body.contains(
            "Signed 2026-11-01 by the key <code>621C895D3E5E0F707942007B80AF8CE0785F50BA</code>"
        ),
        "{}",
        r.body
    );
    assert!(r.body.contains("we have received no secret orders"));
    let mut c = Client::on(&s);
    c.host = COOP.into();
    assert!(
        c.get("/canary.asc")
            .await
            .body
            .starts_with("-----BEGIN PGP SIGNED MESSAGE-----")
    );
    assert!(
        c.get("/canary/key.asc")
            .await
            .body
            .starts_with("-----BEGIN PGP PUBLIC KEY BLOCK-----")
    );
    let mut idp = Client::on(&s);
    assert_eq!(
        idp.get("/canary").await.status,
        StatusCode::OK,
        "on the IdP too"
    );
}

#[tokio::test]
async fn an_overdue_tampered_or_missing_canary_says_so() {
    let r = page(&state(&canary_toml(&fixture("good.asc"), 1)).await).await;
    assert!(
        r.body
            .contains("<strong>Overdue.</strong> It was due by 2026-11-02."),
        "{}",
        r.body
    );

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let tampered = dir.join("canary-tampered.asc");
    std::fs::write(
        &tampered,
        std::fs::read_to_string(fixture("good.asc"))
            .unwrap()
            .replace("no secret orders", "no secret ordure"),
    )
    .unwrap();
    let r = page(&state(&canary_toml(tampered.to_str().unwrap(), 30)).await).await;
    assert!(
        r.body.contains("The canary's signature does not verify."),
        "{}",
        r.body
    );

    let r = page(&state(&canary_toml("/nonexistent/canary.asc", 30)).await).await;
    assert!(
        r.body.contains("The canary can't be read right now."),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn no_canary_configured_is_a_404() {
    let s = state("").await;
    assert_eq!(page(&s).await.status, StatusCode::NOT_FOUND);
}
