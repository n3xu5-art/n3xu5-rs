//! RS-24's deliberate differences from the reference's account page: no password is typed here.
//! Changing the handle or rotating the PGP key needs a sign-in proven at the IdP in the last 10
//! minutes (checked on the POST, not just in the form), and the password form is a link to the
//! IdP. Everything else on the page is pinned byte for byte by `scenarios/pages/account.toml`.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_pgp::{SecretCert, decrypt_text};
use n3xu5_web::state::AppState;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

const PASS: &str = "key passphrase";

/// A seeded member on the co-op site, whose sign-in was proven `age` seconds ago (None: never).
async fn member(state: &AppState, handle: &str, age: Option<i64>) -> Client {
    sqlx::query("UPDATE sessions SET auth_time = CASE WHEN ? IS NULL THEN NULL ELSE unixepoch() - ? END WHERE user_id = (SELECT id FROM users WHERE handle = ?)")
        .bind(age)
        .bind(age)
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn handle_of(state: &AppState, id_handle: &str) -> Option<String> {
    sqlx::query_scalar("SELECT handle FROM users WHERE handle = ?")
        .bind(id_handle)
        .fetch_optional(&state.db().await)
        .await
        .unwrap()
}

fn new_key() -> (SecretCert, String) {
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("alice <alice@example.invalid>".into())
        .passphrase(Some(PASS.into()))
        .subkeys(vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .passphrase(Some(PASS.into()))
                .build()
                .unwrap(),
        ])
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    let secret =
        SecretCert::from_armored(&sk.to_armored_string(ArmorOptions::default()).unwrap()).unwrap();
    let public = SignedPublicKey::from(sk)
        .to_armored_string(ArmorOptions::default())
        .unwrap();
    (secret, public)
}

#[tokio::test]
async fn without_a_recent_sign_in_handle_and_key_changes_are_refused() {
    let (_, state) = Client::new().await;
    for age in [None, Some(601)] {
        let mut c = member(&state, "alice", age).await;
        let page = c.get("/account").await;
        assert!(
            page.body.contains("/account/login?fresh=1"),
            "{}",
            page.body
        );
        assert!(
            !page.body.contains("name=\"new_handle\""),
            "no form while stale"
        );
        assert!(
            !page.body.contains("type=\"password\""),
            "never a password field"
        );

        let r = c.post("/account/handle", &[("new_handle", "alicia")]).await;
        assert!(
            r.body.contains("confirm it&#39;s you first")
                || r.body.contains("confirm it's you first"),
            "{}",
            r.body
        );
        assert_eq!(
            handle_of(&state, "alice").await.as_deref(),
            Some("alice"),
            "unchanged"
        );

        let (_, public) = new_key();
        let r = c.post("/account/key", &[("new_pubkey", &public)]).await;
        assert!(r.body.contains("confirm it"), "{}", r.body);
        assert!(!r.body.contains("BEGIN PGP MESSAGE"), "no challenge issued");
    }
}

#[tokio::test]
async fn a_fresh_sign_in_allows_a_handle_change_that_moves_matching_addresses() {
    let (_, state) = Client::new().await;
    let mut c = member(&state, "alice", Some(30)).await;
    let page = c.get("/account").await;
    assert!(page.body.contains("name=\"new_handle\""));
    assert!(!page.body.contains("type=\"password\""));

    for (bad, why) in [
        ("x", "2-32 chars"),
        ("bob", "handle taken"),
        ("ALICE", "already your handle"),
    ] {
        let r = c.post("/account/handle", &[("new_handle", bad)]).await;
        assert!(r.body.contains(why), "{bad}: {}", r.body);
    }
    let r = c.post("/account/handle", &[("new_handle", "alicia")]).await;
    assert!(
        r.body.contains("handle changed: alice → alicia"),
        "{}",
        r.body
    );
    assert!(r.body.contains("account — alicia"));
    let address: String = sqlx::query_scalar(
        "SELECT address FROM crew_emails WHERE forward_to = 'alice@example.net'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(address, "alicia@n3xu5.art");
}

#[tokio::test]
async fn crew_rotate_their_key_by_decrypting_a_challenge_to_it() {
    let (_, state) = Client::new().await;
    let mut c = member(&state, "alice", Some(30)).await;
    let (secret, public) = new_key();
    let challenge = c.post("/account/key", &[("new_pubkey", &public)]).await;
    assert_eq!(challenge.status, StatusCode::OK);
    let armored = cap(
        &challenge.body,
        r"(-----BEGIN PGP MESSAGE-----[\s\S]*?-----END PGP MESSAGE-----)",
    );
    let fpr = cap(
        &challenge.body,
        r"new fingerprint: <code>([0-9A-F]{40})</code>",
    );

    let wrong = c.post("/account/key/verify", &[("nonce", "not-it")]).await;
    assert!(wrong.body.contains("wrong nonce"), "{}", wrong.body);

    let nonce = decrypt_text(armored.as_bytes(), &secret, PASS).unwrap();
    let done = c.post("/account/key/verify", &[("nonce", &nonce)]).await;
    assert!(done.body.contains("new key active"), "{}", done.body);
    let stored: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT pgp_fpr, pgp_pubkey FROM users WHERE handle = 'alice'")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(stored.0.as_deref(), Some(fpr.as_str()));
    assert!(
        stored
            .1
            .is_some_and(|k| k.contains("BEGIN PGP PUBLIC KEY BLOCK"))
    );

    // Members without crew rights have no key to rotate; private keys are refused outright.
    let mut bob = member(&state, "bob", Some(30)).await;
    let r = bob.post("/account/key", &[("new_pubkey", &public)]).await;
    assert!(r.body.contains("no PGP key to rotate"), "{}", r.body);
    let r = c
        .post(
            "/account/key",
            &[(
                "new_pubkey",
                "-----BEGIN PGP PRIVATE KEY BLOCK-----\nx\n-----END PGP PRIVATE KEY BLOCK-----",
            )],
        )
        .await;
    assert!(r.body.contains("unreadable pgp key"));
}

#[tokio::test]
async fn the_password_lives_at_the_idp() {
    let (_, state) = Client::new().await;
    let mut c = member(&state, "bob", Some(30)).await;
    let page = c.get("/account").await;
    assert!(
        page.body
            .contains("href=\"https://sso.n3xu5.art/password\"")
    );
    let r = c
        .post(
            "/account/password",
            &[("current", "x"), ("next", "y"), ("confirm", "y")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(
        r.location.as_deref(),
        Some("https://sso.n3xu5.art/password")
    );

    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    let r = nobody.get("/account").await;
    assert!(
        r.body.contains("href=\"/account/login\""),
        "signed out: sign in at the IdP"
    );
}
