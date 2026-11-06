//! D-27, keys without pasting (docs/design/KEYS.md): the data key is set up behind a passphrase
//! and a recovery phrase with no PGP key; once a verifier is on file, its wrappers only change
//! with proof of holding the key; "unlock once per session" keeps its server half on the session
//! row; and the paste-a-private-key flows are gone.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

/// The test public key the keyless parity scenarios use, so there's one copy.
fn data_pubkey() -> String {
    let toml = std::fs::read_to_string(format!("{ROOT}/scenarios/pages/account-api.toml")).unwrap();
    let start = toml.find("\"data_pubkey\":\"").unwrap() + "\"data_pubkey\":\"".len();
    let end = start
        + toml[start..]
            .find("-----END PGP PUBLIC KEY BLOCK-----")
            .unwrap();
    format!("{}-----END PGP PUBLIC KEY BLOCK-----\n", &toml[start..end]).replace("\\n", "\n")
}

const KDF: &str = r#"{"alg":"argon2id","t":3,"m":65536,"p":1,"salt":"c2FsdHNhbHRzYWx0c2FsdA=="}"#;
const BLOB: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const VERIFIER: &str = "dmVyaWZpZXJ2ZXJpZmllcnZlcmlmaWVydmVyaWZpZXI=";

fn keyless_body(extra: &str) -> String {
    format!(
        r#"{{"kdf":{KDF},"udk_pass_wrapped":"{BLOB}","data_pubkey":{},"data_privkey_wrapped":"{BLOB}"{extra}}}"#,
        serde_json::to_string(&data_pubkey()).unwrap()
    )
}

async fn post_json(c: &mut Client, path: &str, body: &str) -> Res {
    c.send(
        Request::post(path)
            .header("content-type", "application/json")
            .header("origin", "https://n3xu5.art"),
        Body::from(body.to_string()),
    )
    .await
}

#[tokio::test]
async fn setup_needs_no_pgp_key_and_keeps_a_recovery_wrapper() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let before = bob.get("/api/account/keyless").await;
    assert!(
        !before.body.contains("recovery"),
        "listed only once set: {}",
        before.body
    );

    let r = post_json(
        &mut bob,
        "/api/account/keyless",
        &keyless_body(&format!(
            r#","recovery_kdf":{KDF},"udk_recovery_wrapped":"{BLOB}","verifier":"{VERIFIER}""#
        )),
    )
    .await;
    assert_eq!(r.body, r#"{"ok":true}"#);
    let info = bob.get("/api/account/keyless").await;
    assert!(
        info.body
            .contains(&format!(r#""udk_recovery_wrapped":"{BLOB}""#)),
        "{}",
        info.body
    );
    let held: String = sqlx::query_scalar("SELECT udk_verifier FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_ne!(held, VERIFIER, "only a hash of the verifier is kept");

    // A half-given recovery wrapper is refused.
    let r = post_json(
        &mut bob,
        "/api/account/keyless",
        &keyless_body(&format!(r#","recovery_kdf":{KDF},"verifier":"{VERIFIER}""#)),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn once_set_up_the_wrappers_change_only_with_the_verifier() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let first = keyless_body(&format!(r#","verifier":"{VERIFIER}""#));
    assert_eq!(
        post_json(&mut bob, "/api/account/keyless", &first)
            .await
            .status,
        StatusCode::OK
    );

    // A stolen session without the key: refused, with no verifier and with a wrong one.
    let none = post_json(&mut bob, "/api/account/keyless", &keyless_body("")).await;
    assert_eq!(none.status, StatusCode::FORBIDDEN);
    let wrong = keyless_body(r#","verifier":"d3Jvbmd3cm9uZ3dyb25nd3Jvbmd3cm9uZ3dyb25nd3I=""#);
    assert_eq!(
        post_json(&mut bob, "/api/account/keyless", &wrong)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // With it: a new passphrase wrapper is accepted.
    assert_eq!(
        post_json(&mut bob, "/api/account/keyless", &first)
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn the_session_key_belongs_to_one_session_and_can_be_forgotten() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let mut alice = member(&state, "alice");

    let a = bob.get("/api/account/session-key").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.headers["cache-control"], "no-store");
    let key = cap(&a.body, r#""key":"([A-Za-z0-9_-]{43})""#);
    assert_eq!(
        cap(
            &bob.get("/api/account/session-key").await.body,
            r#""key":"([^"]+)""#
        ),
        key,
        "stable for the session"
    );
    assert_ne!(
        cap(
            &alice.get("/api/account/session-key").await.body,
            r#""key":"([^"]+)""#
        ),
        key,
        "another session gets its own"
    );

    // "Lock now" forgets it; the next request makes a new one.
    assert_eq!(
        post_json(&mut bob, "/api/account/session-key/forget", "{}")
            .await
            .status,
        StatusCode::OK
    );
    assert_ne!(
        cap(
            &bob.get("/api/account/session-key").await.body,
            r#""key":"([^"]+)""#
        ),
        key
    );

    // Signed out (the session row is gone): no key at all.
    sqlx::query("DELETE FROM sessions WHERE user_id = (SELECT id FROM users WHERE handle = 'bob')")
        .execute(&state.db().await)
        .await
        .unwrap();
    assert_eq!(
        bob.get("/api/account/session-key").await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn no_page_asks_for_a_private_key() {
    let (_, state) = Client::new().await;
    sqlx::query("UPDATE users SET js_enabled = 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = member(&state, "bob");
    for path in ["/files", "/mail", "/mail/keys", "/account"] {
        let page = bob.get(path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(
            !page.body.contains("PRIVATE KEY"),
            "{path} asks for a private key"
        );
    }
    assert!(bob.get("/files").await.body.contains("id=\"unlock\""));
    // Nothing to set up: the page starts the silent setup and offers no form.
    let page = bob.get("/mail/keys").await.body;
    assert!(page.contains("data-state=\"setup\""), "{page}");
    assert!(page.contains("/unlock.mjs"), "{page}");
    assert!(!page.contains("kk-setup"), "{page}");
    for gone in ["/api/account/udk", "/login.mjs", "/rewrap.mjs"] {
        assert_eq!(bob.get(gone).await.status, StatusCode::NOT_FOUND, "{gone}");
    }
    let module = bob.get("/unlock.mjs").await;
    assert_eq!(module.status, StatusCode::OK);
    assert!(module.body.contains("whenUnlocked"));
}

#[tokio::test]
async fn the_password_can_open_the_keys_and_only_the_right_one_is_stored() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let pass = "a Mixed-Case password";
    let set_hash = async |p: &str| {
        sqlx::query("UPDATE users SET pass_hash = ? WHERE handle = 'bob'")
            .bind(n3xu5_auth::password::hash(p))
            .execute(&state.db().await)
            .await
            .unwrap();
    };
    set_hash(pass).await;
    let extra = format!(r#","verifier":"{VERIFIER}""#);
    let path = "/api/account/login-wrapper";
    let add = |password: &str, verifier: &str| {
        format!(
            r#"{{"password":"{password}","kdf":{KDF},"udk_login_wrapped":"{BLOB}","verifier":"{verifier}"}}"#
        )
    };

    // Nothing to wrap yet, then proof of the key and the right password are both needed.
    assert_eq!(
        post_json(&mut bob, path, &add(pass, VERIFIER)).await.status,
        StatusCode::FORBIDDEN
    );
    post_json(&mut bob, "/api/account/keyless", &keyless_body(&extra)).await;
    let other = "b3RoZXJvdGhlcm90aGVyb3RoZXJvdGhlcm90aGVyb3Q=";
    assert_eq!(
        post_json(&mut bob, path, &add(pass, other)).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post_json(&mut bob, path, &add("not it", VERIFIER))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert!(
        !bob.get("/api/account/keyless").await.body.contains("login"),
        "a refused wrapper isn't stored"
    );
    assert_eq!(
        post_json(&mut bob, path, &add(pass, VERIFIER)).await.status,
        StatusCode::OK
    );
    let info = bob.get("/api/account/keyless").await.body;
    assert!(
        info.contains(&format!(r#""udk_login_wrapped":"{BLOB}""#)),
        "{info}"
    );
    assert!(info.contains(r#""login_stale":false"#), "{info}");
    assert!(!info.contains(pass), "the password isn't handed back");

    // A new password leaves the wrapper in place, marked as out of date.
    set_hash("a new password").await;
    let info = bob.get("/api/account/keyless").await.body;
    assert!(info.contains(r#""login_stale":true"#), "{info}");

    // It can only be removed with another way in.
    let remove = format!(r#"{{"remove":true,"verifier":"{VERIFIER}"}}"#);
    assert_eq!(
        post_json(&mut bob, path, &remove).await.status,
        StatusCode::CONFLICT
    );
    post_json(
        &mut bob,
        "/api/account/keyless",
        &keyless_body(&format!(
            r#","recovery_kdf":{KDF},"udk_recovery_wrapped":"{BLOB}","verifier":"{VERIFIER}""#
        )),
    )
    .await;
    assert_eq!(
        post_json(&mut bob, path, &remove).await.status,
        StatusCode::OK
    );
    assert!(
        !bob.get("/api/account/keyless")
            .await
            .body
            .contains("udk_login")
    );
}
