//! Terms, privacy and abuse reports (Nova, 2026-11-04), and the content policy's "duties before
//! live" for open sign-up: members who joined without an invite can't publish public pages
//! until `[pages] open_signup_publish` says so.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::state::AppState;

fn on_coop(state: &AppState, session: Option<&str>) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    if let Some(s) = session {
        c.jar.insert("n3xu5_session".into(), s.into());
    }
    c
}

#[tokio::test]
async fn the_policies_are_readable_signed_out() {
    let (_, state) = Client::new().await;
    let mut guest = on_coop(&state, None);
    let terms = guest.get("/terms").await;
    assert_eq!(terms.status, StatusCode::OK);
    assert!(terms.body.contains("<h1>terms</h1>") && terms.body.contains("be 16 or older"));
    let privacy = guest.get("/privacy").await;
    assert_eq!(privacy.status, StatusCode::OK);
    assert!(
        privacy
            .body
            .contains("keep no access logs, and do not record")
    );
    // The promise of 48 hours, and what we keep after such a report (Nova, 2026-12-30).
    assert!(terms.body.contains(
        r#"<a href="/report/intimate">Report them here</a>. We remove them in 48 hours"#
    ));
    assert!(
        privacy
            .body
            .contains("We keep a fingerprint of a removed image")
    );
    // Nova approved the page on 2026-12-31: a change to its words needs a new yes.
    let words = privacy
        .body
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for kept in [
        "If a report asks us to send no notice, we also keep the address or the member that it names, and the fingerprint of the image. We do not keep its words.",
        "Our chat web app (Element) and our git server can have the IP addresses of visitors in their logs. The proxy in front of our servers notes the IP address of a connection that fails.",
        "could give the members a false key, and then read what they add or change after that.",
    ] {
        assert!(words.contains(kept), "{kept}");
    }
    assert_eq!(guest.get("/report/intimate").await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_report_becomes_a_ticket_and_the_worst_are_marked_urgent() {
    let (_, state) = Client::new().await;
    let mut guest = on_coop(&state, None);
    let form = guest.get("/report").await;
    assert!(form.body.contains("Never attach or copy abusive images"));
    assert!(
        form.body
            .contains("<option value=\"\" selected disabled>choose one</option>"),
        "nothing preselected, above all not the urgent kinds"
    );

    let r = guest
        .post(
            "/report",
            &[("kind", "spam"), ("where", ""), ("details", "x")],
        )
        .await;
    assert!(r.body.contains("say where it is"), "{}", r.body);
    let r = guest
        .post("/report", &[("kind", "nonsense"), ("where", "bob")])
        .await;
    assert!(r.body.contains("choose what it is"), "{}", r.body);

    let r = guest
        .post(
            "/report",
            &[
                ("kind", "child-abuse"),
                ("where", "https://bob.n3xu5.art/p/x"),
                ("details", "seen today"),
                ("contact", "signal: me"),
            ],
        )
        .await;
    assert!(r.body.contains("report sent"), "{}", r.body);
    let link = cap(&r.body, r#"href="(/support/t/[A-Za-z0-9_-]+)""#);
    // No [alerts] in this config: nothing is sent or recorded.
    assert!(state.0.alerts_sent.lock().unwrap().is_empty());
    let (subject, contact): (String, String) =
        sqlx::query_as("SELECT subject, contact FROM tickets ORDER BY id DESC LIMIT 1")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(
        subject,
        "abuse report (URGENT): sexual material involving a child"
    );
    assert_eq!(contact, "signal: me");
    let thread = guest.get(&link).await;
    assert!(
        thread.body.contains("where: https://bob.n3xu5.art/p/x"),
        "{}",
        thread.body
    );
}

#[tokio::test]
async fn members_from_open_sign_up_cannot_publish_pages_yet() {
    let (_, state) = Client::new().await;
    sqlx::query("UPDATE users SET joined_open = 1 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = on_coop(&state, Some("bob"));
    let r = bob
        .post(
            "/account/page",
            &[
                ("slug", ""),
                ("title", "hi"),
                ("format", "md"),
                ("content", "# hi"),
            ],
        )
        .await;
    assert!(
        r.body.contains("public pages aren't open yet"),
        "{}",
        r.body
    );
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_pages")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // An invited member (alice) still can.
    let mut alice = on_coop(&state, Some("alice"));
    let r = alice
        .post(
            "/account/page",
            &[
                ("slug", ""),
                ("title", "hi"),
                ("format", "md"),
                ("content", "# hi"),
            ],
        )
        .await;
    assert!(
        !r.body.contains("public pages aren't open yet"),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn a_support_message_is_capped() {
    let (_, state) = Client::new().await;
    let mut guest = on_coop(&state, None);
    let too_long = "x".repeat(n3xu5_core::policy::GUEST_MESSAGE_MAX + 1);
    let r = guest
        .post("/support", &[("subject", "hi"), ("body", &too_long)])
        .await;
    assert!(
        r.body
            .contains("that message is too long (10,000 characters at most)"),
        "{}",
        r.body
    );
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tickets")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 0, "nothing was stored");

    let at_max = "x".repeat(n3xu5_core::policy::GUEST_MESSAGE_MAX);
    let r = guest
        .post("/support", &[("subject", "hi"), ("body", &at_max)])
        .await;
    assert!(r.body.contains("submitted"), "{}", r.body);
}

#[tokio::test]
async fn a_ticket_reply_is_capped_and_rate_limited() {
    let (_, state) = Client::new().await;
    let mut guest = on_coop(&state, None);
    let r = guest
        .post("/support", &[("subject", "hi"), ("body", "hello")])
        .await;
    assert!(r.body.contains("submitted"), "{}", r.body);
    let link = cap(&r.body, r#"href="(/support/t/[A-Za-z0-9_-]+)""#);
    let reply = format!("{link}/reply");

    let too_long = "x".repeat(n3xu5_core::policy::GUEST_MESSAGE_MAX + 1);
    let r = guest.post(&reply, &[("body", &too_long)]).await;
    assert!(
        r.body
            .contains("that message is too long (10,000 characters at most)"),
        "{}",
        r.body
    );
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ticket_messages")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 1, "only the opening message is stored");

    // Replies spend `RL_MSG` too (3 a minute in the seed).
    let r = guest.post(&reply, &[("body", "one more")]).await;
    assert!(r.body.contains("one more"), "{}", r.body);
    let r = guest.post(&reply, &[("body", "too many")]).await;
    assert!(r.body.contains("slow down."), "{}", r.body);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ticket_messages")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 2, "the refused reply isn't stored");
}

#[tokio::test]
async fn a_report_is_capped() {
    let (_, state) = Client::new().await;
    let mut guest = on_coop(&state, None);
    let too_long = "x".repeat(n3xu5_core::policy::GUEST_MESSAGE_MAX + 1);
    let r = guest
        .post(
            "/report",
            &[
                ("kind", "spam"),
                ("where", "https://spam.example/x"),
                ("details", &too_long),
            ],
        )
        .await;
    assert!(
        r.body
            .contains("that message is too long (10,000 characters at most)"),
        "{}",
        r.body
    );
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tickets")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 0, "nothing was stored");

    let at_max = "x".repeat(n3xu5_core::policy::GUEST_MESSAGE_MAX);
    let r = guest
        .post(
            "/report",
            &[
                ("kind", "spam"),
                ("where", "https://spam.example/x"),
                ("details", &at_max),
            ],
        )
        .await;
    assert!(r.body.contains("report sent"), "{}", r.body);
}

#[tokio::test]
async fn the_idp_serves_the_policies_too() {
    let (mut idp, _) = Client::new().await;
    for path in ["/terms", "/privacy"] {
        let r = idp.get(path).await;
        assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.body);
        assert!(
            r.body.contains("href=\"https://n3xu5.art/support\""),
            "co-op links point at the co-op site: {}",
            r.body
        );
    }
}

#[tokio::test]
async fn an_urgent_report_alerts_without_its_content() {
    let config = n3xu5_web::config::Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [alerts]
        ntfy_url = "https://ntfy.invalid/topic"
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
    let state = n3xu5_web::state::AppState::build(config).await.unwrap();
    let mut guest = on_coop(&state, None);
    guest
        .post(
            "/report",
            &[("kind", "spam"), ("where", "https://spam.example/x")],
        )
        .await;
    assert!(
        state.0.alerts_sent.lock().unwrap().is_empty(),
        "only urgent kinds alert"
    );
    guest
        .post(
            "/report",
            &[
                ("kind", "trafficking"),
                ("where", "https://evil.example/secret-path"),
            ],
        )
        .await;
    let sent = state.0.alerts_sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("urgent abuse report") && sent[0].contains("human trafficking"));
    assert!(
        !sent[0].contains("evil.example"),
        "never the reported content: {sent:?}"
    );
}
