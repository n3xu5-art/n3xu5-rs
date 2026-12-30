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

#[tokio::test]
async fn the_archive_shows_and_serves_the_files_of_the_repository() {
    let s = state(&canary_toml(&fixture("good.asc"), 3650)).await;
    let mut c = Client::on(&s);
    c.host = COOP.into();
    let r = c.get("/canary/archive").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains(">Canary of 2026-12-30</h2>"), "{}", r.body);
    assert!(
        r.body.contains(">Canary of 2026-11-01</h2>"),
        "the live one too: {}",
        r.body
    );
    assert!(
        r.body
            .contains(">No canary from 2026-12-04 to 2026-12-30</h2>"),
        "{}",
        r.body
    );
    assert!(
        r.body
            .contains("The words are the same as in the canary of 2026-11-04."),
        "{}",
        r.body
    );
    assert!(
        r.body
            .contains("We signed a note about this gap on 2026-12-30"),
        "{}",
        r.body
    );
    assert!(!r.body.contains("<script"), "it works without scripts");
    for (link, starts) in [
        (
            "/canary/archive/2026-12-30T184654Z.asc",
            "-----BEGIN PGP SIGNED MESSAGE-----",
        ),
        (
            "/canary/archive/keys/A4BEA877ADB2D1D4A4EED46B8445E40CDA72A613.asc",
            "-----BEGIN PGP PUBLIC KEY BLOCK-----",
        ),
    ] {
        assert!(r.body.contains(&format!("href=\"{link}\"")), "{link}");
        assert!(c.get(link).await.body.starts_with(starts), "{link}");
    }
    for no in [
        "/canary/archive/nothing.asc",
        "/canary/archive/README.md",
        "/canary/archive/2026-11-04.lost",
        "/canary/archive/server/2026-12-30T184654Z.asc",
        "/canary/archive/notes/2026-12-30.txt",
        "/canary/archive/keys",
        "/canary/archive/..%2fMANIFEST.json",
        "/canary/archive/keys%2fA4BEA877ADB2D1D4A4EED46B8445E40CDA72A613.asc",
        "/canary/archive/keys/..%2f2026-12-30T184654Z.asc",
    ] {
        assert_eq!(c.get(no).await.status, StatusCode::NOT_FOUND, "{no}");
    }
    let mut idp = Client::on(&s);
    assert_eq!(
        idp.get("/canary/archive").await.status,
        StatusCode::OK,
        "on the IdP too"
    );
    let none = state("").await;
    let mut c = Client::on(&none);
    c.host = COOP.into();
    for path in ["/canary/archive", "/canary/archive/2026-12-30T184654Z.asc"] {
        assert_eq!(c.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
}

/// `static/canary/`: only signed canaries with a good signature by a key that is there, and days with a lost file.
#[test]
fn every_canary_in_the_repository_is_good() {
    let dir = std::path::PathBuf::from(format!("{ROOT}/static/canary"));
    let read = |dir: &std::path::Path| {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().unwrap().is_file())
            .map(|e| {
                let name = e.file_name().into_string().unwrap();
                (name, std::fs::read_to_string(e.path()).unwrap())
            })
            .collect::<Vec<_>>()
    };
    let keys: Vec<_> = read(&dir.join("keys"))
        .into_iter()
        .map(|(name, key)| {
            assert!(!key.contains("PRIVATE"), "{name}");
            let cert = n3xu5_pgp::Cert::from_armored(&key).unwrap();
            assert_eq!(name, format!("{}.asc", cert.fingerprint()));
            cert
        })
        .collect();
    let mut canaries = 0;
    for (name, text) in read(&dir) {
        if name.ends_with(".asc") {
            assert!(
                keys.iter()
                    .any(|k| k.verify_when_signed(&text, i64::MAX).is_ok()),
                "{name}"
            );
            assert!(!text.contains("canary note"), "{name} is a note");
            canaries += 1;
        } else {
            assert!(name == "README.md" || name.ends_with(".lost"), "{name}");
        }
    }
    assert!(canaries > 0);
    // A signed note has exactly the text beside it.
    let notes = read(&dir.join("notes"));
    for (name, text) in &notes {
        let (day, kind) = name.rsplit_once('.').unwrap();
        assert!(["asc", "txt"].contains(&kind), "{name}");
        assert!(
            text.contains(&format!("n3xu5 canary note, {day}\n")),
            "{name}"
        );
        if kind == "asc" {
            let signed = keys
                .iter()
                .find_map(|k| k.verify_when_signed(text, i64::MAX).ok())
                .unwrap_or_else(|| panic!("{name}"));
            let plain = notes.iter().find(|(n, _)| *n == format!("{day}.txt"));
            assert_eq!(
                signed.text.trim_end(),
                plain.unwrap().1.trim_end(),
                "{name}"
            );
        }
    }
}
