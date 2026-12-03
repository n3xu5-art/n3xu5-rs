//! RS-41: the hybrid mail bridge. Done when the `email-gate` Worker as deployed
//! (`workers/email-gate`) delivers into a running `n3xu5d`; the stored blob
//! decrypts with the recipient's key; and a bad signature, a stale timestamp and a replayed
//! nonce are all refused. Also: duplicates, key shapes, plaintext bodies and unknown users.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use common::*;
use ed25519_dalek::{Signer as _, SigningKey};
use n3xu5_pgp::SecretCert;
use n3xu5_store::{Key, Namespace};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

const PASS: &str = "bridge test passphrase";

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// An instance with the bridge on: (state, its signing key, the JWK `email-gate` would hold).
async fn bridged() -> (AppState, SigningKey, String) {
    bridged_with(&[]).await
}

/// `bridged()` with the seed's `rate_limits` keys overridden (a temp copy of the shared seed).
async fn bridged_with(limits: &[(&str, serde_json::Value)]) -> (AppState, SigningKey, String) {
    let seed_path = if limits.is_empty() {
        format!("{ROOT}/scenarios/seed.json")
    } else {
        let mut seed: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
        )
        .unwrap();
        for (k, v) in limits {
            seed["rate_limits"][*k] = v.clone();
        }
        let p = std::env::temp_dir().join(format!(
            "n3xu5-send-seed-{}-{}.json",
            std::process::id(),
            limits
                .iter()
                .map(|(k, v)| format!("{k}{v}"))
                .collect::<String>()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
        ));
        std::fs::write(&p, seed.to_string()).unwrap();
        p.to_string_lossy().into_owned()
    };
    let (jwk, public) = n3xu5_web::admin::new_mail_bridge_key();
    let v: serde_json::Value = serde_json::from_str(&jwk).unwrap();
    let seed: [u8; 32] = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(v["d"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{seed_path}"
        [alerts]
        ntfy_url = "https://ntfy.invalid/topic"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        email_domain = "n3xu5.art"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        [mail_bridge]
        public_key = "{public}"
        "#
    ))
    .unwrap();
    (
        AppState::build(config).await.unwrap(),
        SigningKey::from_bytes(&seed),
        jwk,
    )
}

fn recipient() -> (SecretCert, String) {
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("bob <bob@n3xu5.art>".into())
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

async fn user_id(state: &AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

/// POST `body` to the bridge, signed by `key` at `ts` with `nonce`.
async fn post(state: &AppState, key: &SigningKey, ts: i64, nonce: &str, body: &str) -> Res {
    post_to(state, key, "/internal/mail", ts, nonce, body).await
}

async fn post_to(
    state: &AppState,
    key: &SigningKey,
    path: &str,
    ts: i64,
    nonce: &str,
    body: &str,
) -> Res {
    let msg = n3xu5_auth::signed::SignedRequest {
        method: "POST",
        path,
        timestamp: ts,
        nonce,
        body: body.as_bytes(),
    }
    .message();
    let sig = b64().encode(key.sign(&msg).to_bytes());
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.send(
        Request::post(path)
            .header("content-type", "application/json")
            .header("x-n3xu5-timestamp", ts.to_string())
            .header("x-n3xu5-nonce", nonce)
            .header("x-n3xu5-signature", sig),
        Body::from(body.to_string()),
    )
    .await
}

#[tokio::test]
async fn an_address_is_a_mailbox_or_a_members_handle() {
    let (state, key, _) = bridged().await;
    let bob = user_id(&state, "bob").await;
    let db = state.db().await;
    sqlx::query("UPDATE users SET data_pubkey = 'bobs-data-key' WHERE id = ?")
        .bind(bob)
        .execute(&db)
        .await
        .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let path = "/internal/mail/rcpt";
    let ask = |n: &'static str, a: &'static str| {
        let (state, key) = (state.clone(), key.clone());
        let body = serde_json::json!({ "address": a }).to_string();
        async move { post_to(&state, &key, path, now, n, &body).await }
    };

    let r = ask("nonce-rcpt-aaaaaaaaaaaa", "BOB@n3xu5.art").await;
    assert_eq!(r.status, 200, "{}", r.body);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["user_id"], bob);
    assert_eq!(v["data_pubkey"], "bobs-data-key");

    assert_eq!(
        ask("nonce-rcpt-bbbbbbbbbbbb", "nobody@n3xu5.art")
            .await
            .status,
        404
    );
    assert_eq!(
        ask("nonce-rcpt-cccccccccccc", "bob@example.org")
            .await
            .status,
        404
    );
    sqlx::query("UPDATE users SET disabled = 1 WHERE id = ?")
        .bind(bob)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        ask("nonce-rcpt-dddddddddddd", "bob@n3xu5.art").await.status,
        404,
        "disabled"
    );

    // Signed by the wrong key.
    let (other, _, _) = bridged().await;
    let forged = post_to(
        &other,
        &key,
        path,
        now,
        "nonce-rcpt-eeeeeeeeeeee",
        "{\"address\":\"bob@n3xu5.art\"}",
    )
    .await;
    assert_eq!(forged.status, 401);
}

fn delivery(user_id: i64, uuid: &str, body: &[u8]) -> String {
    serde_json::json!({
        "user_id": user_id,
        "key": format!("{user_id}/{uuid}"),
        "enc_meta": "-----BEGIN PGP MESSAGE-----\n\nxx\n-----END PGP MESSAGE-----",
        "body": b64().encode(body),
    })
    .to_string()
}

const UUID: &str = "2b1e8f0c-6a4d-4c1e-9b7a-0f3d5e6a7b8c";

#[tokio::test]
async fn forged_stale_and_replayed_requests_are_refused() {
    let (state, key, _) = bridged().await;
    let bob = user_id(&state, "bob").await;
    let now = unix_now() as i64;
    let body = delivery(bob, UUID, &[0xC1, 1, 2, 3]);

    let r = post(&state, &key, now, "nonce-aaaaaaaaaaaaaaaa", &body).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, r#"{"ok":true}"#);
    let k = Key::parse(&format!("{bob}/{UUID}")).unwrap();
    let stored = state
        .store()
        .await
        .get(Namespace::Mail, &k)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&stored[..], &[0xC1, 1, 2, 3]);
    let size: i64 = sqlx::query_scalar("SELECT size FROM mail_objects WHERE r2_key = ?")
        .bind(k.as_str())
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(size, 4);

    // Replayed (same nonce), stale, from the future, and forged: one answer for all.
    let forger = SigningKey::from_bytes(&[7; 32]);
    for (k, ts, nonce) in [
        (&key, now, "nonce-aaaaaaaaaaaaaaaa"),
        (&key, now - 360, "nonce-bbbbbbbbbbbbbbbb"),
        (&key, now + 360, "nonce-cccccccccccccccc"),
        (&forger, now, "nonce-dddddddddddddddd"),
        (&key, now, "short"),
    ] {
        let r = post(&state, k, ts, nonce, &body).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{ts} {nonce}");
    }
    // A signature over different bytes doesn't carry over to a changed body.
    let msg = n3xu5_auth::signed::SignedRequest {
        method: "POST",
        path: "/internal/mail",
        timestamp: now,
        nonce: "nonce-eeeeeeeeeeeeeeee",
        body: body.as_bytes(),
    }
    .message();
    let mut c = Client::on(&state);
    c.host = COOP.into();
    let r = c
        .send(
            Request::post("/internal/mail")
                .header("x-n3xu5-timestamp", now.to_string())
                .header("x-n3xu5-nonce", "nonce-eeeeeeeeeeeeeeee")
                .header("x-n3xu5-signature", b64().encode(key.sign(&msg).to_bytes())),
            Body::from(delivery(bob, UUID, &[0xC1, 9])),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // A fresh nonce for an already-stored key is a duplicate, not a second copy.
    let r = post(&state, &key, now, "nonce-ffffffffffffffff", &body).await;
    assert_eq!(r.body, r#"{"ok":true,"duplicate":true}"#);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM mail_objects WHERE r2_key = ?")
        .bind(format!("{bob}/{UUID}"))
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn only_ciphertext_for_a_real_member_under_its_own_key() {
    let (state, key, _) = bridged().await;
    let bob = user_id(&state, "bob").await;
    let now = unix_now() as i64;
    let mut n = 0;
    let mut send = async |body: String| {
        n += 1;
        post(&state, &key, now, &format!("nonce-{n:016}"), &body).await
    };
    for (body, status) in [
        (delivery(bob, UUID, b"plain text"), StatusCode::BAD_REQUEST),
        (delivery(bob, "not-a-uuid", &[0xC1]), StatusCode::BAD_REQUEST),
        (
            serde_json::json!({"user_id": bob, "key": format!("{}/{UUID}", bob + 1), "enc_meta": "-----BEGIN PGP MESSAGE-----", "body": "wQ=="}).to_string(),
            StatusCode::BAD_REQUEST,
        ),
        (delivery(9999, UUID, &[0xC1]), StatusCode::NOT_FOUND),
        ("{}".to_string(), StatusCode::BAD_REQUEST),
    ] {
        let r = send(body).await;
        assert_eq!(r.status, status, "{}", r.body);
    }

    // Off unless configured, and only on a co-op tenant.
    let (_, plain) = Client::new().await;
    let mut c = Client::on(&plain);
    c.host = COOP.into();
    assert_eq!(
        c.post("/internal/mail", &[]).await.status,
        StatusCode::NOT_FOUND
    );
    let mut idp = Client::on(&state);
    idp.host = HOST.into();
    assert_eq!(
        idp.post("/internal/mail", &[]).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn the_patched_reference_email_gate_delivers_end_to_end() {
    let (state, _, jwk) = bridged().await;
    let (secret, public) = recipient();
    let bob = user_id(&state, "bob").await;
    // A member with only the key their browser made, and no mailbox row.
    sqlx::query("UPDATE users SET pgp_pubkey = NULL, pgp_fpr = NULL, data_pubkey = ? WHERE id = ?")
        .bind(&public)
        .bind(bob)
        .execute(&state.db().await)
        .await
        .unwrap();

    // A live n3xu5d on a port.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = n3xu5_web::router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    // The Worker as deployed (`workers/email-gate`), in a scratch copy beside the reference's
    // pinned packages.
    let root = std::path::Path::new(ROOT);
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("email-gate-{port}"));
    let src = work.join("workers/email-gate/src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(
        root.join("workers/email-gate/src/index.js"),
        src.join("index.js"),
    )
    .unwrap();
    let modules = work.join("workers/email-gate/node_modules");
    if !modules.exists() {
        std::os::unix::fs::symlink(
            root.join("reference/workers/email-gate/node_modules"),
            &modules,
        )
        .unwrap();
    }

    let args = work.join("args.json");
    std::fs::write(
        &args,
        serde_json::json!({
            "url": format!("http://127.0.0.1:{port}/internal/mail"),
            "host": COOP,
            "jwk": jwk,
            "address": "bob@n3xu5.art",
        })
        .to_string(),
    )
    .unwrap();
    // On a blocking thread: the server above runs on this test's runtime.
    let (script, driver_args) = (src.join("index.js"), args.clone());
    let out = tokio::task::spawn_blocking(move || {
        std::process::Command::new("node")
            .args([
                "--disable-warning=ExperimentalWarning",
                "scripts/mail-bridge-drive.mjs",
            ])
            .arg(script)
            .arg(driver_args)
            .current_dir(ROOT)
            .output()
            .expect("node runs the reference email-gate")
    })
    .await
    .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(result["reject"].is_null(), "{result}");
    assert_eq!(
        result["logged"],
        serde_json::json!([]),
        "the POST succeeded"
    );
    let r2key = result["r2key"].as_str().unwrap();

    // n3xu5d holds the same object email-gate wrote, and only the recipient can read it.
    let k = Key::parse(r2key).unwrap();
    let blob = state
        .store()
        .await
        .get(Namespace::Mail, &k)
        .await
        .unwrap()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&blob).contains("Hello bridge"),
        "ciphertext at rest"
    );
    let plain = n3xu5_pgp::decrypt_text(&blob, &secret, PASS).unwrap();
    assert!(
        plain.starts_with("Subject: Hello bridge\nFrom: someone@example.org\n"),
        "{plain}"
    );
    assert!(plain.contains("The body, only ever plaintext inside email-gate."));
    let meta: String = sqlx::query_scalar("SELECT enc_meta FROM mail_objects WHERE r2_key = ?")
        .bind(r2key)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let meta = n3xu5_pgp::decrypt_text(meta.as_bytes(), &secret, PASS).unwrap();
    assert!(meta.contains("\"subject\":\"Hello bridge\""), "{meta}");

    // The attachment: its own encrypted object under the message, kept out of the list, and its
    // bytes and name decrypt with the recipient's key.
    let att = result["attachments"][0]
        .as_str()
        .expect("one attachment sent");
    let (parent, att_meta): (i64, String) =
        sqlx::query_as("SELECT parent_id, enc_meta FROM mail_objects WHERE r2_key = ?")
            .bind(att)
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    let message_id: i64 = sqlx::query_scalar("SELECT id FROM mail_objects WHERE r2_key = ?")
        .bind(r2key)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(parent, message_id);
    let blob = state
        .store()
        .await
        .get(Namespace::Mail, &Key::parse(att).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        n3xu5_pgp::decrypt_binary(&blob, &secret, PASS).unwrap(),
        [0, 1, 2, 250, 251, 252, 13, 10]
    );
    let name = n3xu5_pgp::decrypt_text(att_meta.as_bytes(), &secret, PASS).unwrap();
    assert!(name.contains("\"name\":\"data.bin\""), "{name}");

    let mut c = Client::on(&state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), "bob".into());
    let list = c.get("/api/mail/list").await;
    assert!(!list.body.contains(att), "attachments stay out of the list");
    let atts = c
        .get(&format!("/api/mail/attachments?id={message_id}"))
        .await;
    let atts: serde_json::Value = serde_json::from_str(&atts.body).unwrap();
    assert_eq!(atts.as_array().unwrap().len(), 1);
    let mut alice = Client::on(&state);
    alice.host = COOP.into();
    alice.jar.insert("n3xu5_session".into(), "alice".into());
    let theirs = alice
        .get(&format!("/api/mail/attachments?id={message_id}"))
        .await;
    assert_eq!(theirs.body, "[]", "nobody else sees them");
}

#[tokio::test]
async fn a_member_s_mail_is_not_capped() {
    let (state, _, _) = bridged().await;
    let db = state.db().await;
    sqlx::query(
        "DELETE FROM crew_emails WHERE user_id = (SELECT id FROM users WHERE handle = 'bob')",
    )
    .execute(&db)
    .await
    .unwrap();
    let mut bob = Client::on(&state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    // D-52: the old per-member cap was 30 a day; the 31st and later go too.
    for _ in 0..=35 {
        let r = bob
            .send(
                Request::post("/api/mail/send").header("content-type", "application/json"),
                Body::from(r#"{"to":"someone@example.org","subject":"s","body":"hello"}"#),
            )
            .await;
        assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    }
    assert_eq!(state.0.mailer.outbox().len(), 36);
    let m = state.0.mailer.outbox().last().unwrap().clone();
    assert!(m.from.unwrap().starts_with("bob@"), "their own address");
}

const SEND_BODY: &str = r#"{"to":"someone@example.org","subject":"s","body":"hello"}"#;

async fn send_as(state: &AppState, who: &str) -> Res {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), who.into());
    c.send(
        Request::post("/api/mail/send").header("content-type", "application/json"),
        Body::from(SEND_BODY),
    )
    .await
}

async fn drop_crew_address(state: &AppState, handle: &str) {
    sqlx::query("DELETE FROM crew_emails WHERE user_id = (SELECT id FROM users WHERE handle = ?)")
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_account_sends_at_once_and_the_retired_limits_are_ignored() {
    // D-52: a config that still sets the old wait and per-member cap starts, and neither applies.
    let (state, _, _) = bridged_with(&[
        ("SEND_MIN_AGE", 86_400.into()),
        ("RL_SEND", serde_json::json!({"limit": 1, "period": 86400})),
    ])
    .await;
    drop_crew_address(&state, "bob").await;
    sqlx::query("UPDATE users SET created_at = unixepoch() WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    for _ in 0..2 {
        let r = send_as(&state, "bob").await;
        assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    }
    assert_eq!(state.0.mailer.outbox().len(), 2);
    let mut c = Client::on(&state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), "bob".into());
    let page = c.get("/mail/compose").await;
    assert!(!page.body.contains("new accounts"), "{}", page.body);
}

#[tokio::test]
async fn the_site_cap_stops_members_but_not_admins() {
    let (state, _, _) = bridged_with(&[(
        "RL_SEND_SITE",
        serde_json::json!({"limit": 2, "period": 86400}),
    )])
    .await;
    drop_crew_address(&state, "bob").await;
    // Crew sends count against the cap too.
    for who in ["alice", "bob"] {
        let r = send_as(&state, who).await;
        assert!(r.body.contains("\"ok\":true"), "{who}: {}", r.body);
    }
    let r = send_as(&state, "bob").await;
    assert!(
        r.body.contains("daily limit for outgoing mail"),
        "{}",
        r.body
    );
    let r = send_as(&state, "alice").await;
    assert!(
        r.body.contains("daily limit for outgoing mail"),
        "{}",
        r.body
    );
    // The operator is never blocked.
    let r = send_as(&state, "root").await;
    assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    assert_eq!(state.0.mailer.outbox().len(), 3);
}

#[tokio::test]
async fn system_mail_ignores_the_site_cap() {
    let (state, _, _) = bridged_with(&[(
        "RL_SEND_SITE",
        serde_json::json!({"limit": 1, "period": 86400}),
    )])
    .await;
    // Fill the cap, then send system mail straight through the mailer, as sign-in codes do.
    assert!(send_as(&state, "root").await.body.contains("\"ok\":true"));
    assert!(
        state
            .0
            .mailer
            .send(n3xu5_web::mailer::Message {
                to: "bob@example.org".into(),
                subject: "code".into(),
                text: "123456".into(),
                from: None,
                from_name: None,
                reply_to: None,
                attachments: Vec::new(),
                html: None,
            })
            .await
            .is_ok()
    );
}

/// D-54: no member is limited until the day's site-wide count passes half of `RL_SEND_SITE`;
/// then each may send 10 more. Admins are never refused.
#[tokio::test]
async fn the_fair_share_applies_only_past_half_and_never_to_admins() {
    let (state, _, _) = bridged_with(&[(
        "RL_SEND_SITE",
        serde_json::json!({"limit": 30, "period": 86400}),
    )])
    .await;
    drop_crew_address(&state, "bob").await;
    // Up to half, bob is free to send more than 10 (and so is anyone).
    for i in 0..15 {
        let r = send_as(&state, "bob").await;
        assert!(r.body.contains("\"ok\":true"), "send {i}: {}", r.body);
    }
    // One more tips the day past half. From then on bob has 10 of his own.
    for i in 0..11 {
        let r = send_as(&state, "bob").await;
        assert!(r.body.contains("\"ok\":true"), "share send {i}: {}", r.body);
    }
    let r = send_as(&state, "bob").await;
    assert!(r.body.contains("running low today"), "{}", r.body);
    assert!(r.body.contains("try again tomorrow"), "{}", r.body);
    // Another member's share is their own; the admin is not limited.
    let r = send_as(&state, "alice").await;
    assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    let r = send_as(&state, "root").await;
    assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    // Past her own ten, the admin is still let through.
    for _ in 0..12 {
        let r = send_as(&state, "root").await;
        assert!(r.body.contains("\"ok\":true"), "admin refused: {}", r.body);
    }
}

/// D-54: when the share has come into force on 3 of the last 7 days, the operator gets one
/// alert; a fourth day the same week doesn't send another.
#[tokio::test]
async fn the_alert_comes_on_the_third_short_day_and_not_again_that_week() {
    let (state, _, _) = bridged_with(&[(
        "RL_SEND_SITE",
        serde_json::json!({"limit": 2, "period": 86400}),
    )])
    .await;
    let alerts = || state.0.alerts_sent.lock().unwrap().clone();
    // Three sends make a day short (more than half of 2).
    for day in [20_000, 20_001] {
        for _ in 0..3 {
            n3xu5_web::apps::mail_send::note_send(&state, 2, false, day).await;
        }
        assert!(alerts().is_empty(), "day {day}: {:?}", alerts());
    }
    // A day that isn't short doesn't count.
    n3xu5_web::apps::mail_send::note_send(&state, 2, false, 20_002).await;
    assert!(alerts().is_empty());
    for _ in 0..3 {
        n3xu5_web::apps::mail_send::note_send(&state, 2, false, 20_003).await;
    }
    let sent = alerts();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains("short on 3 of the last 7 days") && sent[0].contains("relay plan"),
        "{sent:?}"
    );
    // A fourth short day inside the week sends nothing more.
    for _ in 0..3 {
        n3xu5_web::apps::mail_send::note_send(&state, 2, false, 20_004).await;
    }
    assert_eq!(alerts().len(), 1, "{:?}", alerts());
}

/// RS-140: the short-day record is never written in test mode.
#[tokio::test]
async fn test_mode_never_writes_the_short_day_record() {
    let dir = std::env::temp_dir().join(format!(
        "n3xu5-short-testmode-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        data_dir = "{dir}"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        email_domain = "n3xu5.art"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        "#,
        dir = dir.display()
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    // Enough sends to tip the day past half of the default `RL_SEND_SITE` (80).
    let day = n3xu5_web::ratelimit::utc_day();
    for _ in 0..50 {
        n3xu5_web::apps::mail_send::note_send(&state, 2, false, day).await;
    }
    assert!(
        !dir.join("mail-short-days.json").exists(),
        "test mode must not write the record"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
