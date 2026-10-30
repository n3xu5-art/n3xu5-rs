//! RS-22e through the real router (test mode: mail lands in the in-memory outbox, nothing is
//! sent), plus the relay's HTTP requests against a local stand-in for Resend and Brevo.

mod common;

use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use common::*;
use n3xu5_web::config::{MailConfig, Relay};
use n3xu5_web::mailer::{Mailer, Message};
use n3xu5_web::state::AppState;
use regex::Regex;

const ADDR: &str = "carol.outside@example.org";

/// The code in the newest mail to `to`.
fn last_code(state: &AppState, to: &str) -> String {
    let mail = state
        .0
        .mailer
        .outbox()
        .into_iter()
        .rev()
        .find(|m| m.to == to)
        .expect("a mail");
    Regex::new(r"Your code is (\d{6})\.")
        .unwrap()
        .captures(&mail.text)
        .unwrap()[1]
        .to_string()
}

async fn rewind_cooldown(state: &AppState) {
    sqlx::query("UPDATE email_codes SET sent_at = sent_at - 120")
        .execute(&state.db().await)
        .await
        .unwrap();
}

impl Client {
    /// Add `ADDR` as an email factor; returns the confirm page's factor id.
    async fn start_email(&mut self) -> String {
        let page = self.get("/factors/email/new").await;
        assert!(
            page.body.contains("one piece of personal information"),
            "{}",
            page.body
        );
        let r = self
            .post(
                "/factors/email/new",
                &[("address", ADDR), ("label", "home")],
            )
            .await;
        assert!(r.body.contains("c***@example.org"), "{}", r.body);
        cap(&r.body, r#"name="factor_id" value="(\d+)""#)
    }
}

#[tokio::test]
async fn add_an_address_then_sign_in_with_a_code() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let factor_id = c.start_email().await;
    let mail = state.0.mailer.outbox().pop().unwrap();
    assert_eq!(mail.to, ADDR);
    assert_eq!(mail.subject, "Confirm this address for n3xu5 sign-in");

    let wrong = c
        .post(
            "/factors/email/confirm",
            &[("factor_id", &factor_id), ("code", "000000")],
        )
        .await;
    assert!(wrong.body.contains("didn't work"));
    let code = last_code(&state, ADDR);
    let ok = c
        .post(
            "/factors/email/confirm",
            &[("factor_id", &factor_id), ("code", &code)],
        )
        .await;
    assert!(ok.body.contains("Save your recovery codes"), "{}", ok.body);

    // At rest the address is sealed: nothing in the factor row reads as it.
    let (sealed, label, public_key): (Vec<u8>, String, Option<String>) = sqlx::query_as(
        "SELECT secret_sealed, label, public_key FROM user_factors WHERE method = 'email_code'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert!(!sealed.windows(7).any(|w| w == b"example"));
    assert!(!label.contains("example") && public_key.is_none());

    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    let v = c.get("/verify").await;
    assert!(v.body.contains("Email me a code"), "{}", v.body);
    let sent = c.post("/verify/email/send", &[]).await;
    assert!(sent.body.contains("c***@example.org"));
    let mail = state.0.mailer.outbox().pop().unwrap();
    assert_eq!(mail.subject, "Your n3xu5 sign-in code");
    let code = last_code(&state, ADDR);
    let done = c.post("/verify/email", &[("code", &code)]).await;
    assert_eq!(done.next().as_deref(), Some("/"), "{}", done.body);

    // Single use.
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    let again = c.post("/verify/email", &[("code", &code)]).await;
    assert!(again.body.contains("didn't work"));
}

#[tokio::test]
async fn resends_are_rate_limited_and_codes_expire_and_run_out_of_tries() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let factor_id = c.start_email().await;
    let mails = state.0.mailer.outbox().len();
    let r = c.post("/factors/email/new", &[("address", ADDR)]).await;
    assert_eq!(
        state.0.mailer.outbox().len(),
        mails + 1,
        "a new pending address, a new mail"
    );
    let factor_id2 = cap(&r.body, r#"name="factor_id" value="(\d+)""#);
    assert_ne!(
        factor_id, factor_id2,
        "the earlier pending address is replaced"
    );

    // Five wrong tries use the code up: even the right one fails after.
    let code = last_code(&state, ADDR);
    for _ in 0..5 {
        c.post(
            "/factors/email/confirm",
            &[("factor_id", &factor_id2), ("code", "000000")],
        )
        .await;
    }
    let r = c
        .post(
            "/factors/email/confirm",
            &[("factor_id", &factor_id2), ("code", &code)],
        )
        .await;
    assert!(r.body.contains("didn't work"), "{}", r.body);

    // Expired codes fail.
    rewind_cooldown(&state).await;
    let r = c.post("/factors/email/new", &[("address", ADDR)]).await;
    let factor_id3 = cap(&r.body, r#"name="factor_id" value="(\d+)""#);
    let code = last_code(&state, ADDR);
    sqlx::query("UPDATE email_codes SET expires_at = unixepoch() - 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = c
        .post(
            "/factors/email/confirm",
            &[("factor_id", &factor_id3), ("code", &code)],
        )
        .await;
    assert!(r.body.contains("didn't work"));

    // Confirm one for real, then sign in: a second send inside a minute sends nothing.
    rewind_cooldown(&state).await;
    let r = c.post("/factors/email/new", &[("address", ADDR)]).await;
    let id = cap(&r.body, r#"name="factor_id" value="(\d+)""#);
    let code = last_code(&state, ADDR);
    c.post(
        "/factors/email/confirm",
        &[("factor_id", &id), ("code", &code)],
    )
    .await;
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    rewind_cooldown(&state).await;
    c.post("/verify/email/send", &[]).await;
    let before = state.0.mailer.outbox().len();
    let r = c.post("/verify/email/send", &[]).await;
    assert!(r.body.contains("less than a minute ago"), "{}", r.body);
    assert_eq!(state.0.mailer.outbox().len(), before);
}

#[tokio::test]
async fn enrolment_and_sign_in_codes_dont_cross() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let id = c.start_email().await;
    let code = last_code(&state, ADDR);
    c.post(
        "/factors/email/confirm",
        &[("factor_id", &id), ("code", &code)],
    )
    .await;

    // A pending second address's enrolment code can't sign in.
    // As removing the last factor does: the factor and its recovery codes go.
    for q in [
        "DELETE FROM user_factors WHERE method = 'email_code'",
        "DELETE FROM recovery_codes",
    ] {
        sqlx::query(q).execute(&state.db().await).await.unwrap();
    }
    c.enrol_totp().await; // keep a factor so login asks for one
    c.start_email().await;
    let enrol_code = last_code(&state, ADDR);
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    // (Only one address per member, so a pending one is never confirmed alongside: the
    // enrolment code meets no sign-in factor at all and goes nowhere.)
    let r = c.post("/verify/email", &[("code", &enrol_code)]).await;
    assert_eq!(r.next().as_deref(), Some("/verify"), "{}", r.body);
    assert!(!c.get("/").await.body.contains("Signed in as"));
}

#[tokio::test]
async fn addresses_behind_this_login_are_refused() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    for addr in ["carol@n3xu5.art", "carol@savug.n3xu5.art", "not an address"] {
        let r = c.post("/factors/email/new", &[("address", addr)]).await;
        assert!(!r.body.contains("Check your email"), "{addr}: {}", r.body);
    }
    assert!(state.0.mailer.outbox().is_empty(), "nothing sent");
}

/// What a stand-in relay received.
#[derive(Default, Clone)]
struct Seen(Arc<Mutex<Vec<(HeaderMap, serde_json::Value)>>>);

async fn stand_in(status: StatusCode) -> (String, Seen) {
    let seen = Seen::default();
    let s2 = seen.clone();
    let app = axum::Router::new().route(
        "/send",
        axum::routing::post(move |headers: HeaderMap, body: axum::body::Bytes| {
            let s2 = s2.clone();
            async move {
                s2.0.lock()
                    .unwrap()
                    .push((headers, serde_json::from_slice(&body).unwrap()));
                (status, "relay says hi")
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/send"), seen)
}

fn relay(kind: Relay, endpoint: &str, key_file: &std::path::Path) -> Mailer {
    Mailer::from_config(
        Some(&MailConfig {
            relay: kind,
            api_key_file: key_file.to_path_buf(),
            from: "noreply@n3xu5.art".into(),
            from_name: "n3xu5".into(),
            endpoint: Some(endpoint.into()),
        }),
        false,
    )
    .unwrap()
}

#[tokio::test]
async fn the_relay_requests_match_the_reference() {
    let key_file = std::env::temp_dir().join(format!("n3xu5-relay-key-{}", std::process::id()));
    std::fs::write(&key_file, "test-relay-key\n").unwrap();
    let msg = Message {
        to: ADDR.into(),
        subject: "s".into(),
        text: "t".into(),
        ..Message::default()
    };

    let (url, seen) = stand_in(StatusCode::OK).await;
    relay(Relay::Resend, &url, &key_file)
        .send(msg.clone())
        .await
        .unwrap();
    let (h, body) = seen.0.lock().unwrap()[0].clone();
    assert_eq!(h["authorization"], "Bearer test-relay-key");
    assert_eq!(
        body,
        serde_json::json!({ "from": "\"n3xu5\" <noreply@n3xu5.art>", "to": ADDR, "subject": "s", "text": "t" })
    );

    let (url, seen) = stand_in(StatusCode::CREATED).await;
    relay(Relay::Brevo, &url, &key_file)
        .send(msg.clone())
        .await
        .unwrap();
    let (h, body) = seen.0.lock().unwrap()[0].clone();
    assert_eq!(h["api-key"], "test-relay-key");
    assert_eq!(
        body,
        serde_json::json!({ "sender": { "email": "noreply@n3xu5.art", "name": "n3xu5" }, "to": [{ "email": ADDR }], "subject": "s", "textContent": "t" })
    );

    let (url, _) = stand_in(StatusCode::UNPROCESSABLE_ENTITY).await;
    let err = relay(Relay::Resend, &url, &key_file)
        .send(msg)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("422"), "{err}");
    assert!(
        !err.to_string().contains("test-relay-key"),
        "the key never shows in errors"
    );

    assert!(
        !Mailer::from_config(None, false).unwrap().is_on(),
        "no [mail]: nothing sends"
    );
    std::fs::write(&key_file, "\n").unwrap();
    assert!(
        Mailer::from_config(
            Some(&MailConfig {
                relay: Relay::Resend,
                api_key_file: key_file.clone(),
                from: "a@b.c".into(),
                from_name: "x".into(),
                endpoint: None
            }),
            false
        )
        .is_err(),
        "an empty key file stops startup"
    );
    let _ = std::fs::remove_file(&key_file);
}
