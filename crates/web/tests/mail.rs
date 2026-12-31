//! RS-33: what `scenarios/pages/mail.toml` can't send. Bulk actions on several ids, and
//! sending: the reference's harness has no relay key, so its sends fail; n3xu5d's test mode
//! hands messages to an in-memory outbox, which is read here.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_pgp::SecretCert;

const PASS: &str = "mail test passphrase";

fn key() -> (SecretCert, String) {
    test_key("bob <bob@n3xu5.art>", Some(PASS), true).pair()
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
async fn the_list_goes_on_past_two_hundred_and_shows_the_trash() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    let mut bob = member(&state, "bob");
    let db = state.db().await;
    // Several come in the same second, so the order needs the id too.
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 449)
         INSERT INTO mail_objects (user_id, r2_key, enc_meta, size, received_at, read)
         SELECT 1, 'more/' || i, '', 1, 2000000000 + i / 7, 0 FROM n",
    )
    .execute(&db)
    .await
    .unwrap();
    let list = |r: Res| serde_json::from_str::<Vec<serde_json::Value>>(&r.body).unwrap();
    let mut seen = Vec::new();
    let mut path = "/api/mail/list".to_string();
    loop {
        let rows = list(alice.get(&path).await);
        let Some(last) = rows.last() else { break };
        path = format!("/api/mail/list?before={}", last["id"]);
        assert!(rows.len() <= 200);
        seen.extend(rows.iter().map(|r| r["id"].as_i64().unwrap()));
    }
    let all: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM mail_objects WHERE user_id = 1 AND deleted_at IS NULL AND parent_id IS NULL
          ORDER BY received_at DESC, id DESC",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(all.len() > 450);
    assert_eq!(seen, all, "each once, and none is missed");

    // Another member's letter is no place to start from.
    assert!(list(bob.get(&path).await).is_empty());

    let trash = list(alice.get("/api/mail/list?view=trash").await);
    assert_eq!(trash.len(), 1);
    assert!(trash[0]["deleted_at"].is_i64());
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
    // Markdown makes a styled page there too, and only for a letter that anybody could read.
    for (to, fmt, styled) in [
        ("someone@example.org", "md", true),
        ("someone@example.org", "txt", false),
        ("bob@n3xu5.art", "md", false),
    ] {
        let letter = serde_json::json!({ "to": to, "body": "**b**", "fmt": fmt });
        let r = alice
            .send(
                Request::post("/api/mail/send").header("content-type", "application/json"),
                Body::from(letter.to_string()),
            )
            .await;
        assert!(r.body.contains(r#""ok":true"#), "{}", r.body);
        let m = state.0.mailer.outbox().last().unwrap().clone();
        let html = m.html.unwrap_or_default();
        assert_eq!(html.contains("<strong"), styled, "{to} {fmt}: {html}");
    }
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
            "attach",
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
        "attach",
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

#[tokio::test]
async fn the_list_gives_times_that_the_browser_can_turn_into_the_members_own() {
    let (_, state) = Client::new().await;
    let mut alice = member(&state, "alice");
    sqlx::query("UPDATE mail_objects SET received_at = 1798658160 WHERE id = 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let page = alice.get("/mail").await.body;
    // Without scripts it stays as it is, and says which zone.
    let time = "<time data-unix=\"1798658160\" data-short>2026-12-30 19:16 UTC</time>";
    assert!(page.contains(time), "{page}");
    assert!(page.contains("<time data-unix=\"1798658160\">2026-12-30 19:16 UTC</time>"));
}

#[test]
fn the_links_in_a_message_are_cut_as_the_app_cuts_them() {
    let body = "See https://a.example/x?y=1&z=2, (https://b.example/p_(q)) and\n\
                <http://c.example>. Again https://a.example/x?y=1&z=2! Not ftp://d.example, \
                javascript:alert(1) or https:// alone; (https://e.example/f).";
    let parts = common::node::browser(
        "shared.mjs",
        "return t.splitLinks(a.body)",
        &serde_json::json!({ "body": body }),
        "UTC",
    );
    let parts: Vec<String> = serde_json::from_value(parts).unwrap();
    assert_eq!(parts.concat(), body, "nothing is lost");
    let links: Vec<&str> = parts
        .iter()
        .skip(1)
        .step_by(2)
        .map(String::as_str)
        .collect();
    assert_eq!(
        links,
        [
            "https://a.example/x?y=1&z=2",
            "https://b.example/p_(q)",
            "http://c.example",
            "https://a.example/x?y=1&z=2",
            "https://e.example/f"
        ]
    );
}

#[tokio::test]
async fn the_app_sends_files_with_a_message_too() {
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
    let mut bob = member(&state, "bob");
    let attach = async |c: &mut Client, origin: &str, files: &[(&str, &[u8])]| {
        let (ct, body) = multipart(&[], "attach", files);
        let post = Request::post("/api/mail/attach")
            .header("content-type", ct)
            .header("origin", origin);
        c.send(post, Body::from(body)).await
    };
    let send = async |c: &mut Client, att: &str| {
        let letter = serde_json::json!({ "to": "bob@n3xu5.art", "body": "see", "att": att });
        let post = Request::post("/api/mail/send").header("content-type", "application/json");
        c.send(post, Body::from(letter.to_string())).await
    };
    let ours = "https://n3xu5.art";
    let r = attach(
        &mut alice,
        ours,
        &[("a.txt", b"plain words"), ("b.bin", &[0, 255])],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let att = cap(&r.body, r#""att":"([^"]+)""#);

    // Nobody else can send them, and they go once.
    assert_eq!(send(&mut bob, &att).await.status, StatusCode::GONE);
    let r = send(&mut alice, &att).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(send(&mut alice, &att).await.status, StatusCode::GONE);
    let sent = state.0.mailer.outbox();
    assert_eq!(sent.len(), 1);
    let files = &sent[0].attachments;
    let encrypted = r.body.contains(r#""encrypted":true"#);
    assert!(encrypted, "{}", r.body);
    assert_eq!(files[0].filename, "a.txt.pgp");
    let plain = n3xu5_pgp::decrypt_binary(&files[1].bytes, &secret, PASS).unwrap();
    assert_eq!(plain, [0, 255]);

    // Another site can't, nor somebody who is not signed in; and there must be a file.
    let evil = attach(&mut alice, "https://evil.example", &[("a", b"a")]).await;
    assert_eq!(evil.status, StatusCode::FORBIDDEN);
    assert_eq!(
        attach(&mut alice, ours, &[]).await.status,
        StatusCode::BAD_REQUEST
    );
    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    let r = attach(&mut nobody, ours, &[("a", b"a")]).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}
