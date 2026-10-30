//! Member-chosen password recovery (Nova, 2026-10-30; `crates/web/src/recover.rs`): each way
//! back in, end to end, plus the member's choices and a project's limits.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_pgp::SecretCert;
use n3xu5_web::state::AppState;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

const CAROL_PW: &str = "correct-horse-battery";
const NEW_PW: &str = "a brand new password";
const KEY_PASS: &str = "recovery key passphrase";

async fn uid(state: &AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn reset_form(state: &AppState, path: &str, fields: &[(&str, &str)]) -> Res {
    Client::on(state).post(path, fields).await
}

fn changed(r: &Res) -> bool {
    r.body.contains("Your password is changed")
}

/// Carol signed in at the IdP with an authenticator app; returns her client and recovery codes.
async fn carol_with_codes(state: &AppState) -> (Client, Vec<String>) {
    let mut c = Client::on(state);
    let r = c.login("carol", CAROL_PW).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let (_, _, codes) = c.enrol_totp().await;
    (c, codes)
}

#[tokio::test]
async fn a_recovery_code_sets_a_new_password_and_signs_out_everywhere() {
    let (_, state) = Client::new().await;
    let (mut carol, codes) = carol_with_codes(&state).await;
    let settings = carol.get("/recovery").await;
    assert!(
        settings.body.contains("A recovery code"),
        "{}",
        settings.body
    );
    assert!(settings.body.contains("On."), "codes are on by default");

    let r = reset_form(
        &state,
        "/recover/code",
        &[
            ("handle", "carol"),
            ("code", &codes[0]),
            ("next", "short"),
            ("confirm", "short"),
        ],
    )
    .await;
    assert!(
        r.body.contains("12+ chars"),
        "a typo doesn't spend the code"
    );
    let r = reset_form(
        &state,
        "/recover/code",
        &[
            ("handle", "carol"),
            ("code", &codes[0]),
            ("next", NEW_PW),
            ("confirm", NEW_PW),
        ],
    )
    .await;
    assert!(changed(&r), "{}", r.body);

    assert_eq!(
        carol.get("/").await.location.as_deref(),
        Some("/login"),
        "signed out"
    );
    let old = Client::on(&state).login("carol", CAROL_PW).await;
    assert_ne!(
        old.status,
        StatusCode::SEE_OTHER,
        "the old password is gone"
    );
    let new = Client::on(&state).login("carol", NEW_PW).await;
    assert_eq!(
        new.location.as_deref(),
        Some("/verify"),
        "the second factor still applies"
    );

    let again = reset_form(
        &state,
        "/recover/code",
        &[
            ("handle", "carol"),
            ("code", &codes[0]),
            ("next", NEW_PW),
            ("confirm", NEW_PW),
        ],
    )
    .await;
    assert!(again.body.contains("That didn't work"), "a code works once");
}

#[tokio::test]
async fn a_project_can_switch_a_method_off_without_losing_the_members_choice() {
    let (_, state) = Client::new().await;
    let (mut carol, codes) = carol_with_codes(&state).await;
    let db = state.db().await;
    sqlx::query("INSERT INTO grants (user_id, scope, level) VALUES (?, 'vault:read', 'read')")
        .bind(uid(&state, "carol").await)
        .execute(&db)
        .await
        .unwrap();

    // An admin limits the scope to PGP recovery through the policy page.
    sqlx::query("UPDATE users SET role = 'admin' WHERE handle = 'carol'")
        .execute(&db)
        .await
        .unwrap();
    let r = carol
        .post(
            "/security/recovery",
            &[("scope", "vault:read"), ("pgp", "on")],
        )
        .await;
    assert!(r.body.contains("Saved."), "{}", r.body);
    let stored: Option<String> = sqlx::query_scalar(
        "SELECT recovery_allowed FROM security_policies WHERE scope = 'vault:read'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(stored.as_deref(), Some("pgp"));

    let page = carol.get("/recovery").await;
    assert!(
        page.body
            .contains("Switched off by the security requirements of: vault:read."),
        "{}",
        page.body
    );
    let r = reset_form(
        &state,
        "/recover/code",
        &[
            ("handle", "carol"),
            ("code", &codes[0]),
            ("next", NEW_PW),
            ("confirm", NEW_PW),
        ],
    )
    .await;
    assert!(
        r.body.contains("That didn't work"),
        "blocked by the project"
    );

    // Saving her own choices keeps codes chosen for when she leaves the project.
    carol.post("/recovery", &[("email", "on")]).await;
    sqlx::query("DELETE FROM grants WHERE scope = 'vault:read'")
        .execute(&db)
        .await
        .unwrap();
    let r = reset_form(
        &state,
        "/recover/code",
        &[
            ("handle", "carol"),
            ("code", &codes[0]),
            ("next", NEW_PW),
            ("confirm", NEW_PW),
        ],
    )
    .await;
    assert!(changed(&r), "{}", r.body);
}

#[tokio::test]
async fn an_emailed_code_works_once_its_switched_on() {
    let (_, state) = Client::new().await;
    let (mut carol, _) = carol_with_codes(&state).await;
    let carol_id = uid(&state, "carol").await;
    let db = state.db().await;
    let fid: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method, confirmed) VALUES (?, 'email_code', 1) RETURNING id",
    )
    .bind(carol_id)
    .fetch_one(&db)
    .await
    .unwrap();
    let sealed = state.0.seal.seal(
        b"carol@example.org",
        format!("email:{carol_id}:{fid}").as_bytes(),
    );
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(sealed)
        .bind(fid)
        .execute(&db)
        .await
        .unwrap();

    // Off by default: nothing is sent.
    let before = state.0.mailer.outbox().len();
    let r = reset_form(&state, "/recover/email", &[("handle", "carol")]).await;
    assert!(
        r.body.contains("a code is on its way"),
        "the same answer either way"
    );
    assert_eq!(state.0.mailer.outbox().len(), before);

    carol
        .post(
            "/recovery",
            &[("codes", "on"), ("pgp", "on"), ("email", "on")],
        )
        .await;
    reset_form(&state, "/recover/email", &[("handle", "carol")]).await;
    let mail = state.0.mailer.outbox().last().unwrap().clone();
    assert_eq!(mail.to, "carol@example.org");
    let code = cap(&mail.text, r"Your code is (\d{6})");

    let wrong = reset_form(
        &state,
        "/recover/email/finish",
        &[
            ("handle", "carol"),
            ("code", "000000"),
            ("next", NEW_PW),
            ("confirm", NEW_PW),
        ],
    )
    .await;
    assert!(wrong.body.contains("That didn't work"));
    let r = reset_form(
        &state,
        "/recover/email/finish",
        &[
            ("handle", "carol"),
            ("code", &code),
            ("next", NEW_PW),
            ("confirm", NEW_PW),
        ],
    )
    .await;
    assert!(changed(&r), "{}", r.body);
    let notice = state.0.mailer.outbox().last().unwrap().clone();
    assert_eq!(notice.subject, "Your n3xu5 password was changed");
}

#[tokio::test]
async fn an_admin_link_only_for_members_who_allow_it() {
    let (_, state) = Client::new().await;
    let (mut carol, _) = carol_with_codes(&state).await;
    let carol_id = uid(&state, "carol").await.to_string();
    let mut root = Client::on(&state);
    root.host = COOP.into();
    root.jar.insert("n3xu5_session".into(), "root".into());

    let r = root
        .post(
            "/admin/members/act",
            &[("id", &carol_id), ("action", "resetlink")],
        )
        .await;
    assert!(
        r.location.unwrap().contains("allowed%20admin%20recovery"),
        "off by default"
    );

    carol
        .post("/recovery", &[("codes", "on"), ("admin", "on")])
        .await;
    let page = root
        .post(
            "/admin/members/act",
            &[("id", &carol_id), ("action", "resetlink")],
        )
        .await;
    let link = cap(
        &page.body,
        r"(https://sso\.n3xu5\.art/recover/link\?t=[0-9]+\.[A-Za-z0-9_-]+)",
    );
    let token = link.split("t=").nth(1).unwrap().to_string();
    let form = Client::on(&state)
        .get(&format!("/recover/link?t={token}"))
        .await;
    assert!(form.body.contains("An admin made this link for you"));
    let r = reset_form(
        &state,
        "/recover/link",
        &[("code", &token), ("next", NEW_PW), ("confirm", NEW_PW)],
    )
    .await;
    assert!(changed(&r), "{}", r.body);
    let again = reset_form(
        &state,
        "/recover/link",
        &[("code", &token), ("next", NEW_PW), ("confirm", NEW_PW)],
    )
    .await;
    assert!(again.body.contains("That didn't work"), "single use");
}

#[tokio::test]
async fn crew_recover_by_decrypting_a_challenge_to_their_key() {
    let (_, state) = Client::new().await;
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("dana <dana@example.invalid>".into())
        .passphrase(Some(KEY_PASS.into()))
        .subkeys(vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .passphrase(Some(KEY_PASS.into()))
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
    sqlx::query("UPDATE users SET pgp_pubkey = ? WHERE handle = 'dana'")
        .bind(&public)
        .execute(&state.db().await)
        .await
        .unwrap();

    let r = reset_form(&state, "/recover/pgp", &[("handle", "dana")]).await;
    let armored = cap(
        &r.body,
        r"(-----BEGIN PGP MESSAGE-----[\s\S]*?-----END PGP MESSAGE-----)",
    );
    let nonce = n3xu5_pgp::decrypt_text(armored.as_bytes(), &secret, KEY_PASS).unwrap();
    let r = reset_form(
        &state,
        "/recover/pgp/finish",
        &[
            ("handle", "dana"),
            ("code", &nonce),
            ("next", NEW_PW),
            ("confirm", NEW_PW),
        ],
    )
    .await;
    assert!(changed(&r), "{}", r.body);

    // A member without a key gets no challenge.
    let r = reset_form(&state, "/recover/pgp", &[("handle", "carol")]).await;
    assert!(!r.body.contains("BEGIN PGP MESSAGE"));
}
