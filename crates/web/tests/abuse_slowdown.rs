//! D-52, queue row 39 (`docs/design/ABUSE-SLOWDOWN.md`): reports from several different members
//! slow the member named to one message a minute, until an admin clears or upholds them. Only
//! signed-in reporters with week-old accounts count, once each, and never about themselves.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

/// Alerts on, member pages on (`bob.n3xu5.art`), and the mail bridge on so `bob@n3xu5.art` is
/// bob's address.
async fn instance() -> AppState {
    let (_, public) = n3xu5_web::admin::new_mail_bridge_key();
    // The shared seed, with sessions for carol and dana too, and room for a test's reports
    // under the per-IP message limit (every test client has the same address).
    let mut seed: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    for u in seed["users"].as_array_mut().unwrap() {
        let h = u["handle"].as_str().unwrap().to_string();
        u["session"] = h.into();
    }
    seed["rate_limits"]["RL_MSG"] = serde_json::json!({ "limit": 100, "period": 60 });
    let seed_path = std::env::temp_dir().join(format!(
        "n3xu5-abuse-seed-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&seed_path, seed.to_string()).unwrap();
    let seed_path = seed_path.to_string_lossy();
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
        user_pages = true
        [mail_bridge]
        public_key = "{public}"
        "#
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    let db = state.db().await;
    // The seed's accounts are new; reports count from accounts a week old.
    sqlx::query("UPDATE users SET created_at = unixepoch() - 8 * 86400")
        .execute(&db)
        .await
        .unwrap();
    // bob sends as a member (`<handle>@…`), not from a crew address.
    sqlx::query(
        "DELETE FROM crew_emails WHERE user_id = (SELECT id FROM users WHERE handle = 'bob')",
    )
    .execute(&db)
    .await
    .unwrap();
    state
}

fn as_member(state: &AppState, who: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    if !who.is_empty() {
        c.jar.insert("n3xu5_session".into(), who.into());
    }
    c
}

async fn report(state: &AppState, who: &str, where_: &str) {
    let r = as_member(state, who)
        .post("/report", &[("kind", "spam"), ("where", where_)])
        .await;
    assert!(r.body.contains("report sent"), "{}", r.body);
}

async fn send(state: &AppState, who: &str) -> Res {
    as_member(state, who)
        .send(
            Request::post("/api/mail/send").header("content-type", "application/json"),
            Body::from(r#"{"to":"someone@example.org","subject":"s","body":"hello"}"#),
        )
        .await
}

async fn sends_freely(state: &AppState, who: &str) -> bool {
    for _ in 0..3 {
        if !send(state, who).await.body.contains("\"ok\":true") {
            return false;
        }
    }
    true
}

async fn age_reports(state: &AppState, days: i64) {
    sqlx::query("UPDATE report_targets SET created_at = created_at - ? * 86400")
        .bind(days)
        .execute(&state.db().await)
        .await
        .unwrap();
}

#[tokio::test]
async fn three_reporters_slow_a_member_s_sends_and_nothing_else() {
    let state = instance().await;
    report(&state, "alice", "@bob").await;
    report(&state, "carol", "he mails from <bob@n3xu5.art>").await;
    assert!(
        sends_freely(&state, "bob").await,
        "two reporters don't slow"
    );
    assert!(state.0.alerts_sent.lock().unwrap().is_empty());

    report(&state, "dana", "https://bob.n3xu5.art/").await;
    let first = send(&state, "bob").await;
    assert!(
        first.body.contains("\"ok\":true"),
        "slowed, not stopped: {}",
        first.body
    );
    let second = send(&state, "bob").await;
    assert_eq!(
        second.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        second.body
    );
    assert_eq!(second.headers["retry-after"], "60");
    assert!(second.body.contains("waiting for an admin"));
    assert!(
        !second.body.contains("alice") && !second.body.contains("3"),
        "nobody named"
    );

    // Others are untouched, and bob can still read his own mail.
    assert!(sends_freely(&state, "alice").await);
    assert_eq!(
        as_member(&state, "bob").get("/mail").await.status,
        StatusCode::OK
    );

    // One alert, on crossing, naming no one; another report doesn't repeat it.
    report(&state, "root", "@bob").await;
    let alerts = state.0.alerts_sent.lock().unwrap().clone();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    let text = format!("{alerts:?}");
    assert!(
        text.contains("/admin/members") && !text.contains("bob"),
        "{text}"
    );
}

#[tokio::test]
async fn guests_self_reports_new_accounts_and_repeats_dont_count() {
    let state = instance().await;
    report(&state, "", "@bob").await;
    report(&state, "bob", "@bob").await;
    report(&state, "alice", "@bob").await;
    report(&state, "alice", "bob@n3xu5.art").await;
    sqlx::query("UPDATE users SET created_at = unixepoch() - 6 * 86400 WHERE handle = 'carol'")
        .execute(&state.db().await)
        .await
        .unwrap();
    report(&state, "carol", "@bob").await;
    assert!(sends_freely(&state, "bob").await, "only alice counts, once");
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT DISTINCT u.handle FROM report_targets r JOIN users u ON u.id = r.reporter_id",
    )
    .fetch_all(&state.db().await)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![("alice".to_string(),)],
        "only alice's reports are kept; she counts once"
    );
    let tickets: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tickets")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert!(tickets >= 5, "every report is still a ticket");
}

#[tokio::test]
async fn an_admin_clears_or_upholds_and_open_reports_age_out() {
    let state = instance().await;
    for who in ["alice", "carol", "dana"] {
        report(&state, who, "@bob").await;
    }
    let bob_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let mut root = as_member(&state, "root");
    let page = root.get("/admin/members").await;
    assert!(
        page.body.contains("slowed by reports from 3 members"),
        "{}",
        page.body
    );
    assert!(page.body.contains("/admin/ticket/"), "links the tickets");

    // Open reports stop counting after 30 days.
    age_reports(&state, 31).await;
    assert!(sends_freely(&state, "bob").await, "aged out");
    age_reports(&state, -31).await;

    // Upheld ones don't age out.
    let id = bob_id.to_string();
    let r = root
        .post(
            "/admin/members/act",
            &[("id", &id), ("action", "reports-uphold")],
        )
        .await;
    assert!(r.location.unwrap_or_default().contains("upheld"));
    age_reports(&state, 31).await;
    assert!(!sends_freely(&state, "bob").await, "upheld: still slowed");

    // Clearing lifts it.
    let r = root
        .post(
            "/admin/members/act",
            &[("id", &id), ("action", "reports-clear")],
        )
        .await;
    assert!(r.location.unwrap_or_default().contains("cleared"));
    assert!(sends_freely(&state, "bob").await, "cleared");
    let decided: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM report_targets WHERE decision = 'cleared' AND decided_by IS NOT NULL AND decided_at IS NOT NULL",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(decided, 3);

    // A member can't clear their own reports.
    let r = as_member(&state, "bob")
        .post(
            "/admin/members/act",
            &[("id", &id), ("action", "reports-clear")],
        )
        .await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
}
