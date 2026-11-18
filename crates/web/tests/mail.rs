//! RS-33: what `scenarios/pages/mail.toml` can't send. Bulk actions on several ids, and
//! sending: the reference's harness has no relay key, so its sends fail; n3xu5d's test mode
//! hands messages to an in-memory outbox, which is read here.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_pgp::SecretCert;
use n3xu5_web::state::AppState;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

const PASS: &str = "mail test passphrase";

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

fn key() -> (SecretCert, String) {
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

#[tokio::test]
async fn bulk_actions_touch_only_your_own_mail() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    // Ids 1-3 are alice's (3 trashed), 4 is bob's: duplicates collapse, bob's is untouched.
    let r = alice
        .send(
            Request::post("/mail/act").header("content-type", "application/x-www-form-urlencoded"),
            Body::from("action=trash&id=1&id=2&id=1&id=4&id=x"),
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(
        r.location.as_deref(),
        Some("/mail?msg=2%20messages%20moved%20to%20trash&undo=1,2,4")
    );
    let bob_trashed: Option<i64> =
        sqlx::query_scalar("SELECT deleted_at FROM mail_objects WHERE id = 4")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(bob_trashed, None, "another member's id is ignored");
    let page = alice.get("/mail?view=trash").await;
    assert!(page.body.contains("3 messages in trash"), "{}", page.body);
}

#[tokio::test]
async fn sending_encrypts_to_crew_and_styles_plain_markdown() {
    let (_, state) = Client::new().await;
    let (secret, public) = key();
    let db = state.db().await;
    sqlx::query("UPDATE users SET pgp_pubkey = ?, role = 'crew' WHERE handle = 'bob'")
        .bind(&public)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO crew_emails (address, user_id, forward_to) SELECT 'bob@n3xu5.art', id, 'bob@example.net' FROM users WHERE handle = 'bob'")
        .execute(&db)
        .await
        .unwrap();
    let mut alice = member(&state, "alice");

    // To a crew address with a key: encrypted, no HTML part.
    let preview = alice
        .post(
            "/mail/compose",
            &[
                ("to", "bob@n3xu5.art"),
                ("subject", "s"),
                ("body", "**secret**"),
                ("fmt", "md"),
            ],
        )
        .await;
    assert!(
        preview.body.contains("recipient key found"),
        "{}",
        preview.body
    );
    let r = alice
        .post(
            "/mail/send",
            &[
                ("to", "bob@n3xu5.art"),
                ("subject", "s"),
                ("body", "**secret**"),
                ("fmt", "md"),
            ],
        )
        .await;
    assert!(
        r.body.contains("encrypted and delivered to bob@n3xu5.art"),
        "{}",
        r.body
    );
    let sent = state.0.mailer.outbox();
    let m = sent.last().unwrap();
    assert_eq!(m.from.as_deref(), Some("alice@n3xu5.art"));
    assert_eq!(m.from_name.as_deref(), Some("alice"));
    assert_eq!(m.reply_to, None, "sending as the real address");
    assert!(m.html.is_none(), "encrypted mail carries text only");
    assert!(m.text.contains("BEGIN PGP MESSAGE") && !m.text.contains("secret"));
    assert_eq!(
        n3xu5_pgp::decrypt_text(m.text.as_bytes(), &secret, PASS).unwrap(),
        "**secret**"
    );

    // Elsewhere, no key (test mode makes no WKD lookups): plain text plus styled HTML.
    let r = alice
        .post(
            "/mail/send",
            &[
                ("to", "someone@example.org"),
                ("subject", ""),
                ("body", "# Hi\n**b**"),
                ("fmt", "md"),
            ],
        )
        .await;
    assert!(
        r.body.contains("delivered to someone@example.org") && !r.body.contains("encrypted and")
    );
    let m = state.0.mailer.outbox().last().unwrap().clone();
    assert_eq!(m.subject, "(no subject)");
    assert_eq!(m.text, "# Hi\n**b**");
    let html = m.html.unwrap();
    assert!(
        html.contains("<h1 style=\"font-size:22px;margin:0 0 12px;color:#2a1b4a\">Hi</h1>"),
        "{html}"
    );

    // The JSON API, and the GET bounce.
    let r = alice
        .send(
            Request::post("/api/mail/send").header("content-type", "application/json"),
            Body::from(r#"{"to":"bob@n3xu5.art","subject":"api","body":"hello"}"#),
        )
        .await;
    assert_eq!(
        r.body,
        r#"{"ok":true,"encrypted":true,"to":"bob@n3xu5.art"}"#
    );
    assert_eq!(
        alice.get("/mail/send").await.location.as_deref(),
        Some("/mail/compose")
    );
}

#[tokio::test]
async fn the_to_field_is_one_address_and_the_subject_is_bounded() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");

    // The form compose preview refuses anything but a single bare address, before anything
    // else happens to it.
    let r = alice
        .post(
            "/mail/compose",
            &[
                ("to", "a@x.example, b@x.example"),
                ("subject", "s"),
                ("body", "hi"),
            ],
        )
        .await;
    assert!(r.body.contains("one address, please"), "{}", r.body);

    // The form send path: same refusal, then the subject bound.
    let r = alice
        .post(
            "/mail/send",
            &[("to", "a@x.example;b@x.example"), ("body", "hi")],
        )
        .await;
    assert!(r.body.contains("one address, please"), "{}", r.body);
    let long = "x".repeat(301);
    let r = alice
        .post(
            "/mail/send",
            &[
                ("to", "someone@example.org"),
                ("subject", &long),
                ("body", "hi"),
            ],
        )
        .await;
    assert!(
        r.body
            .contains("that subject is too long (300 characters at most)"),
        "{}",
        r.body
    );
    assert_eq!(state.0.mailer.outbox().len(), 0, "nothing was relayed");
    let ok = "x".repeat(300);
    let r = alice
        .post(
            "/mail/send",
            &[
                ("to", "someone@example.org"),
                ("subject", &ok),
                ("body", "hi"),
            ],
        )
        .await;
    assert!(r.body.contains("delivered to"), "{}", r.body);

    // A space either side of a pasted address is still one address, and isn't sent on.
    let r = alice
        .post(
            "/mail/send",
            &[("to", " someone@example.org "), ("body", "hi")],
        )
        .await;
    assert!(r.body.contains("delivered to"), "{}", r.body);
    assert_eq!(
        state
            .0
            .mailer
            .outbox()
            .last()
            .map(|m| m.to.clone())
            .as_deref(),
        Some("someone@example.org")
    );

    // The JSON API: the same `to` rule.
    let r = alice
        .send(
            Request::post("/api/mail/send").header("content-type", "application/json"),
            Body::from(r#"{"to":"a@x.example, b@x.example","body":"hi"}"#),
        )
        .await;
    assert_eq!(r.body, r#"{"error":"one address, please"}"#);
    let long_json = format!(
        r#"{{"to":"someone@example.org","subject":"{}","body":"hi"}}"#,
        "x".repeat(301)
    );
    let r = alice
        .send(
            Request::post("/api/mail/send").header("content-type", "application/json"),
            Body::from(long_json),
        )
        .await;
    assert_eq!(
        r.body,
        r#"{"error":"that subject is too long (300 characters at most)"}"#
    );
    let ok_json = format!(
        r#"{{"to":"someone@example.org","subject":"{}","body":"hi"}}"#,
        "x".repeat(300)
    );
    let r = alice
        .send(
            Request::post("/api/mail/send").header("content-type", "application/json"),
            Body::from(ok_json),
        )
        .await;
    assert_eq!(
        r.body,
        r#"{"ok":true,"encrypted":false,"to":"someone@example.org"}"#
    );
}

/// A compose form as a browser posts it with files chosen.
fn multipart(fields: &[(&str, &str)], files: &[(&str, &[u8])]) -> (String, Vec<u8>) {
    let boundary = "----n3xu5test7MA4YWxkTrZu0gW";
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    for (filename, bytes) in files {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"attach\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    // An empty file input, as browsers send when nothing was chosen in a second picker.
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"attach\"; filename=\"\"\r\nContent-Type: application/octet-stream\r\n\r\n\r\n--{boundary}--\r\n").as_bytes(),
    );
    (format!("multipart/form-data; boundary={boundary}"), body)
}

#[tokio::test]
async fn attachments_go_with_the_message_and_are_encrypted_with_it() {
    let (_, state) = Client::new().await;
    let (secret, public) = key();
    let db = state.db().await;
    sqlx::query("UPDATE users SET pgp_pubkey = ?, role = 'crew' WHERE handle = 'bob'")
        .bind(&public)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO crew_emails (address, user_id, forward_to) SELECT 'bob@n3xu5.art', id, 'bob@example.org' FROM users WHERE handle = 'bob'")
        .execute(&db)
        .await
        .unwrap();
    let mut alice = member(&state, "alice");
    let binary: &[u8] = &[0, 159, 146, 150, 13, 10, 45, 45, 255];

    for (to, encrypted) in [("someone@example.org", false), ("bob@n3xu5.art", true)] {
        let (ct, body) = multipart(
            &[("to", to), ("subject", "files"), ("body", "see attached")],
            &[("../../notes v2.txt", b"plain words"), ("pic.bin", binary)],
        );
        let preview = alice
            .send(
                Request::post("/mail/compose").header("content-type", ct),
                Body::from(body),
            )
            .await;
        assert!(preview.body.contains("notes v2.txt"), "{}", preview.body);
        let att = cap(&preview.body, r#"name="att" value="([^"]+)""#);
        let r = alice
            .post(
                "/mail/send",
                &[
                    ("to", to),
                    ("subject", "files"),
                    ("body", "see attached"),
                    ("att", &att),
                ],
            )
            .await;
        assert!(r.body.contains("delivered to"), "{}", r.body);
        let m = state.0.mailer.outbox().last().unwrap().clone();
        let names: Vec<&str> = m.attachments.iter().map(|a| a.filename.as_str()).collect();
        if encrypted {
            assert_eq!(names, ["notes v2.txt.pgp", "pic.bin.pgp"]);
            let plain = n3xu5_pgp::decrypt_binary(&m.attachments[1].bytes, &secret, PASS).unwrap();
            assert_eq!(plain, binary);
            assert!(!m.attachments[0].bytes.windows(5).any(|w| w == b"plain"));
        } else {
            assert_eq!(names, ["notes v2.txt", "pic.bin"]);
            assert_eq!(m.attachments[1].bytes, binary);
        }
        // Spent: the same stash can't send twice.
        let again = alice
            .post(
                "/mail/send",
                &[
                    ("to", to),
                    ("subject", "files"),
                    ("body", "see attached"),
                    ("att", &att),
                ],
            )
            .await;
        assert!(again.body.contains("add them again"), "{}", again.body);
    }

    // Someone else's stash isn't theirs to send.
    let (ct, body) = multipart(
        &[("to", "someone@example.org"), ("body", "x")],
        &[("a.txt", b"a")],
    );
    let preview = alice
        .send(
            Request::post("/mail/compose").header("content-type", ct),
            Body::from(body),
        )
        .await;
    let att = cap(&preview.body, r#"name="att" value="([^"]+)""#);
    let r = member(&state, "bob")
        .post(
            "/mail/send",
            &[("to", "someone@example.org"), ("body", "x"), ("att", &att)],
        )
        .await;
    assert!(r.body.contains("add them again"), "{}", r.body);
}
