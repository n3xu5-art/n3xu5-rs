//! RS-22c through the real router: enrol a PGP key by decrypting a challenge, sign in with it,
//! and the guards (single use, expiry, the attempt limit, enrolment challenges can't sign in,
//! private keys refused and never echoed). Keys are generated here with rPGP; challenges are
//! decrypted with the member's secret key, as their own machine would.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_pgp::{Cert, SecretCert, decrypt_text};
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

const PASS: &str = "test passphrase";

struct Key {
    secret: SecretCert,
    secret_armored: String,
    public_armored: String,
}

/// ed25519 primary with a cv25519 encryption subkey, or none when `encrypt` is false.
fn make_key(encrypt: bool) -> Key {
    let subkeys = if encrypt {
        vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .passphrase(Some(PASS.into()))
                .build()
                .unwrap(),
        ]
    } else {
        vec![]
    };
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("carol <carol@example.invalid>".into())
        .passphrase(Some(PASS.into()))
        .subkeys(subkeys)
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    let secret_armored = sk.to_armored_string(ArmorOptions::default()).unwrap();
    let public_armored = SignedPublicKey::from(sk)
        .to_armored_string(ArmorOptions::default())
        .unwrap();
    Key {
        secret: SecretCert::from_armored(&secret_armored).unwrap(),
        secret_armored,
        public_armored,
    }
}

/// Decrypt the challenge shown on a page, as `gpg --decrypt` would.
fn answer(body: &str, key: &Key) -> String {
    let msg = cap(
        body,
        r"(-----BEGIN PGP MESSAGE-----[\s\S]*?-----END PGP MESSAGE-----)",
    );
    decrypt_text(msg.as_bytes(), &key.secret, PASS).expect("challenge decrypts with our key")
}

impl Client {
    /// Enrol `key`; returns the recovery codes page (or redirect) after confirming.
    async fn enrol_pgp(&mut self, key: &Key) -> Res {
        let page = self.get("/factors/pgp/new").await;
        assert_eq!(page.status, StatusCode::OK);
        let challenge = self
            .post(
                "/factors/pgp/new",
                &[("public_key", &key.public_armored), ("label", "laptop")],
            )
            .await;
        assert!(
            challenge.body.contains("gpg --decrypt"),
            "{}",
            challenge.body
        );
        let fpr = Cert::from_armored(&key.public_armored)
            .unwrap()
            .fingerprint();
        assert!(challenge.body.contains(&fpr), "names the key it's for");
        let factor_id = cap(&challenge.body, r#"name="factor_id" value="(\d+)""#);
        // gpg prints a trailing newline; that's fine.
        let nonce = format!("{}\n", answer(&challenge.body, key));
        self.post(
            "/factors/pgp/confirm",
            &[("factor_id", &factor_id), ("nonce", &nonce)],
        )
        .await
    }

    /// From a fresh password login with a PGP factor: ask for a challenge, return its page.
    async fn pgp_challenge(&mut self) -> Res {
        let v = self.get("/verify").await;
        assert!(v.body.contains("Use your PGP key"), "{}", v.body);
        self.post("/verify/pgp/challenge", &[]).await
    }
}

fn codes_on(body: &str) -> usize {
    regex::Regex::new(r"<code>[0-9a-z]{4}-[0-9a-z]{4}-[0-9a-z]{4}-[0-9a-z]{4}</code>")
        .unwrap()
        .find_iter(body)
        .count()
}

#[tokio::test]
async fn enrol_a_key_then_sign_in_by_decrypting_a_challenge() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let key = make_key(true);

    let done = c.enrol_pgp(&key).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(
        codes_on(&done.body),
        10,
        "first factor: recovery codes shown"
    );
    let home = c.get("/").await;
    assert!(home.body.contains("PGP key"), "{}", home.body);
    assert!(home.body.contains("laptop"));

    let stored: String = sqlx::query_scalar(
        "SELECT public_key FROM user_factors f JOIN users u ON u.id = f.user_id
          WHERE u.handle = 'carol' AND f.method = 'pgp_challenge' AND f.confirmed = 1",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert!(stored.contains("BEGIN PGP PUBLIC KEY BLOCK"));

    c.post("/logout", &[]).await;
    let l = c.login("carol", "correct-horse-battery").await;
    assert_eq!(l.location.as_deref(), Some("/verify"));
    let ch = c.pgp_challenge().await;
    let nonce = answer(&ch.body, &key);
    let ok = c.post("/verify/pgp", &[("nonce", &nonce)]).await;
    assert_eq!(ok.location.as_deref(), Some("/"), "{}", ok.body);
    assert!(c.get("/").await.body.contains("Signed in as"));

    // Single use: the same answer doesn't sign in again.
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    let again = c.post("/verify/pgp", &[("nonce", &nonce)]).await;
    assert!(again.body.contains("didn't match"), "{}", again.body);
    assert!(c.get("/").await.body.contains("Confirm it's you"));
}

#[tokio::test]
async fn a_wrong_answer_at_enrolment_gets_a_fresh_challenge() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let key = make_key(true);
    let first = c
        .post("/factors/pgp/new", &[("public_key", &key.public_armored)])
        .await;
    let factor_id = cap(&first.body, r#"name="factor_id" value="(\d+)""#);
    let first_nonce = answer(&first.body, &key);
    let retry = c
        .post(
            "/factors/pgp/confirm",
            &[("factor_id", &factor_id), ("nonce", "not-it")],
        )
        .await;
    assert!(retry.body.contains("Here's a new one"), "{}", retry.body);
    let stale = c
        .post(
            "/factors/pgp/confirm",
            &[("factor_id", &factor_id), ("nonce", &first_nonce)],
        )
        .await;
    assert!(
        stale.body.contains("Here's a new one"),
        "the replaced challenge no longer works"
    );
    let nonce = answer(&stale.body, &key);
    let ok = c
        .post(
            "/factors/pgp/confirm",
            &[("factor_id", &factor_id), ("nonce", &nonce)],
        )
        .await;
    assert_eq!(codes_on(&ok.body), 10, "{}", ok.body);
}

#[tokio::test]
async fn a_pasted_private_key_is_refused_and_never_echoed() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let key = make_key(true);
    let r = c
        .post("/factors/pgp/new", &[("public_key", &key.secret_armored)])
        .await;
    assert!(r.body.contains("PRIVATE key"), "{}", r.body);
    assert!(
        !r.body.contains("BEGIN PGP PRIVATE KEY BLOCK"),
        "the private key is not put back into the page"
    );
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_factors")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(rows, 0, "nothing stored");
}

#[tokio::test]
async fn keys_that_cannot_be_encrypted_to_or_read_are_refused() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let sign_only = make_key(false);
    let r = c
        .post(
            "/factors/pgp/new",
            &[("public_key", &sign_only.public_armored)],
        )
        .await;
    assert!(r.body.contains("no usable encryption key"), "{}", r.body);
    let r = c.post("/factors/pgp/new", &[("public_key", "hello")]).await;
    assert!(r.body.contains("isn't a readable PGP public key"));
    let huge = "x".repeat(65 * 1024);
    let r = c.post("/factors/pgp/new", &[("public_key", &huge)]).await;
    assert!(r.body.contains("too large"));
}

#[tokio::test]
async fn an_expired_challenge_does_not_sign_in() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let key = make_key(true);
    c.enrol_pgp(&key).await;
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    let ch = c.pgp_challenge().await;
    let nonce = answer(&ch.body, &key);
    sqlx::query("UPDATE pgp_challenges SET expires_at = unixepoch() - 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = c.post("/verify/pgp", &[("nonce", &nonce)]).await;
    assert!(r.body.contains("expired"), "{}", r.body);
    assert_eq!(r.location, None);
}

#[tokio::test]
async fn an_enrolment_challenge_cannot_be_used_to_sign_in() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let first = make_key(true);
    c.enrol_pgp(&first).await;
    // Start adding a second key, but don't finish.
    let second = make_key(true);
    let pending = c
        .post(
            "/factors/pgp/new",
            &[("public_key", &second.public_armored)],
        )
        .await;
    let pending_nonce = answer(&pending.body, &second);
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    let r = c.post("/verify/pgp", &[("nonce", &pending_nonce)]).await;
    assert!(r.body.contains("didn't match"), "{}", r.body);
    assert_eq!(r.location, None);
}

#[tokio::test]
async fn five_wrong_answers_end_the_half_finished_session() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let key = make_key(true);
    c.enrol_pgp(&key).await;
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    c.pgp_challenge().await;
    for _ in 0..4 {
        let r = c.post("/verify/pgp", &[("nonce", "guess")]).await;
        assert!(r.body.contains("didn't match"));
    }
    let r = c.post("/verify/pgp", &[("nonce", "guess")]).await;
    assert!(r.body.contains("Too many tries"), "{}", r.body);
    assert_eq!(c.get("/").await.location.as_deref(), Some("/login"));
}

#[tokio::test]
async fn crew_can_enrol_out_of_the_floor_with_a_pgp_key() {
    let (mut c, _) = Client::new().await;
    c.login("dana", "dana-crew-passphrase").await;
    assert!(c.get("/").await.body.contains("One more step"));
    let key = make_key(true);
    let done = c.enrol_pgp(&key).await;
    assert_eq!(codes_on(&done.body), 10, "{}", done.body);
    assert!(c.get("/").await.body.contains("Signed in as"));
}
