//! Upstream sign-in's ground (RS-125, `docs/design/UPSTREAM-SIGNIN.md` §2 and §4): the
//! `[[upstream]]` entries are checked at start, and an account with no password can't be
//! signed in to with any password.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

const SECRET: &str = "upstream-client-secret-that-must-never-print";

fn dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("upstream-config");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn secret_file(name: &str, contents: &str) -> String {
    let p = dir().join(name);
    std::fs::write(&p, contents).unwrap();
    p.display().to_string()
}

fn config(upstreams: &str) -> Config {
    Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        {upstreams}
        "#
    ))
    .unwrap()
}

async fn start(upstreams: &str) -> Result<AppState, String> {
    AppState::build(config(upstreams))
        .await
        .map_err(|e| e.to_string())
}

fn entry(id: &str, kind: &str, issuer: Option<&str>, secret: &str, extra: &str) -> String {
    format!(
        r#"
        [[upstream]]
        id = "{id}"
        label = "Label {id}"
        kind = "{kind}"
        {issuer}
        client_id = "client-{id}"
        client_secret_file = "{secret}"
        {extra}
        "#,
        issuer = issuer
            .map(|i| format!("issuer = \"{i}\""))
            .unwrap_or_default(),
    )
}

#[tokio::test]
async fn good_entries_load_and_never_print_their_secret() {
    let s = secret_file("good", &format!("{SECRET}\n"));
    let state = start(&format!(
        "{}{}",
        entry("gitlab", "oidc", Some("https://gitlab.com"), &s, ""),
        entry("github", "github", None, &s, "")
    ))
    .await
    .unwrap();
    let ups = &state.0.upstreams;
    assert_eq!(ups.len(), 2);
    assert_eq!(
        (ups[0].issuer.as_str(), ups[0].scopes.as_str()),
        ("https://gitlab.com", "openid")
    );
    assert_eq!(
        (ups[1].issuer.as_str(), ups[1].scopes.as_str()),
        ("https://github.com", ""),
        "github: a fixed issuer and no scope (§8)"
    );
    assert_eq!(ups[0].client_secret(), SECRET, "read and trimmed");
    assert!(!format!("{ups:?}").contains(SECRET));
}

#[tokio::test]
async fn none_configured_is_the_default() {
    assert!(start("").await.unwrap().0.upstreams.is_empty());
}

#[tokio::test]
async fn each_bad_entry_stops_the_server_without_printing_a_secret() {
    let s = secret_file("bad", SECRET);
    let empty = secret_file("empty", " \n");
    let missing = dir().join("no-such-file").display().to_string();
    let gl = Some("https://gitlab.com");
    let cases: Vec<(String, &str)> = vec![
        (entry("Git_Lab", "oidc", gl, &s, ""), "id must be"),
        (entry("-gl", "oidc", gl, &s, ""), "id must be"),
        (
            format!(
                "{}{}",
                entry("gl", "oidc", gl, &s, ""),
                entry("gl", "github", None, &s, "")
            ),
            "listed twice",
        ),
        (
            format!(
                "{}{}",
                entry("a", "oidc", gl, &s, ""),
                entry("b", "oidc", gl, &s, "")
            ),
            "already another entry's",
        ),
        (
            format!(
                "{}{}",
                entry("gh", "github", None, &s, ""),
                entry("gh2", "github", None, &s, "")
            ),
            "already another entry's",
        ),
        (
            format!(
                "{}{}",
                entry("gh", "github", None, &s, ""),
                entry("fake", "oidc", Some("https://github.com"), &s, "")
            ),
            "already another entry's",
        ),
        (entry("gl", "oidc", None, &s, ""), "needs an issuer"),
        (
            entry("gh", "github", Some("https://github.com"), &s, ""),
            "takes no issuer",
        ),
        (
            entry("gl", "oidc", Some("http://gitlab.com"), &s, ""),
            "issuer must be",
        ),
        (
            entry("gl", "oidc", Some("https://gitlab.com/?a=b"), &s, ""),
            "issuer must be",
        ),
        (entry("gl", "oidc", gl, &missing, ""), "unreadable"),
        (entry("gl", "oidc", gl, &empty, ""), "is empty"),
        (
            entry("gl", "oidc", gl, &s, r#"scopes = "profile""#),
            "must include openid",
        ),
        (
            entry("gl", "oidc", gl, &s, "").replace("client-gl", " "),
            "client_id is empty",
        ),
        (
            entry("gl", "oidc", gl, &s, "").replace("Label gl", " "),
            "label is empty",
        ),
    ];
    for (toml, want) in cases {
        let err = start(&toml)
            .await
            .err()
            .unwrap_or_else(|| panic!("started: {toml}"));
        assert!(err.contains(want), "{want:?} not in {err:?}");
        assert!(!err.contains(SECRET), "{err}");
    }
}

#[tokio::test]
async fn loopback_and_test_issuers_only_in_test_mode() {
    let s = secret_file("local", SECRET);
    for issuer in [
        "http://127.0.0.1:9000",
        "http://[::1]:9000",
        "http://idp.test",
    ] {
        start(&entry("local", "oidc", Some(issuer), &s, ""))
            .await
            .unwrap();
    }
    // Outside test mode the same entry is refused (checked without starting a server).
    let entries = config(&entry(
        "local",
        "oidc",
        Some("http://127.0.0.1:9000"),
        &s,
        "",
    ))
    .upstreams;
    let err = n3xu5_web::upstream::load(&entries, false).unwrap_err();
    assert!(err.contains("issuer must be"), "{err}");
}

/// §4: an account made through a provider has `pass_hash = '!'`. No password opens it, with
/// the split on or off.
#[tokio::test]
async fn an_account_with_no_password_never_signs_in_with_one() {
    for split in [false, true] {
        let (mut c, state) = if split {
            Client::split().await
        } else {
            Client::new().await
        };
        sqlx::query(
            "UPDATE users SET pass_hash = '!', auth_v = 1, auth_salt = NULL WHERE handle = 'carol'",
        )
        .execute(&state.db().await)
        .await
        .unwrap();
        for attempt in ["!", "", "correct-horse-battery", "n3xu5-auth-v1:00"] {
            let r = c.login("carol", attempt).await;
            assert_ne!(
                r.status,
                StatusCode::SEE_OTHER,
                "split {split}: {attempt:?} signed in"
            );
        }
    }
}
