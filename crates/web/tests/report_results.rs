//! What reports turned out to be (`apps::results`): an admin says it when they close one, and only a
//! count by type and by month stays.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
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

/// A report that arrived in this month (`2026-11`).
async fn report(state: &AppState, from: Option<&str>, subject: &str, month: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO tickets (token, user_id, subject, created_at)
         VALUES (hex(randomblob(8)), (SELECT id FROM users WHERE handle = ?), ?, unixepoch(? || '-15')) RETURNING id",
    )
    .bind(from)
    .bind(subject)
    .bind(month)
    .fetch_one(&state.db().await)
    .await
    .unwrap()
}

const SPAM: &str = "abuse report: spam";
const CHILD: &str = "abuse report (URGENT): sexual material involving a child";

async fn close(root: &mut Client, id: i64, status: &str, result: &str) -> String {
    let form = [("status", status), ("result", result)];
    root.post(&format!("/admin/ticket/{id}/status"), &form)
        .await
        .body
}

async fn safety(root: &mut Client) -> String {
    root.get("/admin/safety").await.body
}

#[tokio::test]
async fn a_report_closes_only_with_a_result_and_the_result_can_change() {
    let (_, state) = Client::new().await;
    let mut root = on_coop(&state, Some("root"));
    let id = report(&state, Some("alice"), SPAM, "2026-11").await;
    let ticket = root.get(&format!("/admin/ticket/{id}")).await.body;
    assert!(ticket.contains("was the report true?"), "{ticket}");
    assert!(ticket.contains("<option value=\"\">choose one</option>"));
    assert!(
        !ticket.contains("<option value=\"unknown\" selected>"),
        "nothing is chosen for them"
    );
    assert!(!safety(&mut root).await.contains("were the reports true?"));

    for (status, result) in [("closed", ""), ("resolved", "a lie, I think")] {
        let r = close(&mut root, id, status, result).await;
        assert!(r.contains("say first if the report was true"), "{r}");
        assert!(r.contains("Status: <strong>open</strong>"), "{r}");
    }
    assert!(
        close(&mut root, id, "in_progress", "")
            .await
            .contains("status set")
    );
    assert!(
        close(&mut root, id, "closed", "false")
            .await
            .contains("status set")
    );
    assert!(
        safety(&mut root)
            .await
            .contains("0 were true, 0 were a mistake, and 1 were false on purpose")
    );
    // A mistake must not stay a lie. It has a result now, so a new status needs no new one.
    let r = close(&mut root, id, "closed", "mistake").await;
    assert!(r.contains("<option value=\"mistake\" selected>"), "{r}");
    assert!(
        close(&mut root, id, "resolved", "")
            .await
            .contains("status set")
    );
    assert!(
        safety(&mut root)
            .await
            .contains("0 were true, 1 were a mistake, and 0 were false on purpose")
    );

    // A support ticket is no report.
    let id = report(&state, None, "my own words", "2026-11").await;
    let ticket = root.get(&format!("/admin/ticket/{id}")).await.body;
    assert!(!ticket.contains("was the report true?"));
    assert!(
        close(&mut root, id, "closed", "true")
            .await
            .contains("status set")
    );
    assert!(safety(&mut root).await.contains("Of 1 reports"));
}

#[tokio::test]
async fn the_count_is_by_type_and_month_and_names_nobody() {
    let (_, state) = Client::new().await;
    let mut root = on_coop(&state, Some("root"));
    for (from, subject, month, result) in [
        (Some("alice"), SPAM, "2026-11", "true"),
        (Some("bob"), SPAM, "2026-12", "false"),
        (None, SPAM, "2026-12", "true"),
        (None, CHILD, "2026-12", "unknown"),
    ] {
        let id = report(&state, from, subject, month).await;
        close(&mut root, id, "closed", result).await;
    }
    let before = safety(&mut root).await;
    for says in [
        "Of 3 reports with a known result, 2 were true, 0 were a mistake, and 1 were false on purpose.",
        "<tr><td>spam</td><td>2</td><td>0</td><td>1</td><td>0</td></tr>",
        "<tr><td>child-abuse</td><td>0</td><td>0</td><td>0</td><td>1</td></tr>",
        "<tr><td><strong>all</strong></td><td>2</td><td>0</td><td>1</td><td>1</td></tr>",
        "<tr><td>2026-12, spam</td><td>1</td><td>0</td><td>1</td><td>0</td></tr>",
        "<tr><td>2026-11, spam</td><td>1</td><td>0</td><td>0</td><td>0</td></tr>",
    ] {
        assert!(before.contains(says), "{says}: {before}");
    }
    assert!(
        !before.contains("alice") && !before.contains("bob"),
        "{before}"
    );

    // The tickets go, and the numbers stay the same, with nothing beside them.
    let db = state.db().await;
    sqlx::query("UPDATE tickets SET updated_at = 0")
        .execute(&db)
        .await
        .unwrap();
    n3xu5_web::purge::keep_less(&db, &n3xu5_web::limits::Retention::default())
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tickets")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(safety(&mut root).await, before);
    let columns: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('report_counts')")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(columns, ["kind", "month", "result", "n"]);
}

/// Nobody looks at what a report of child abuse names, so the form does not ask an admin to judge it.
#[tokio::test]
async fn a_report_of_child_abuse_is_not_known() {
    let (_, state) = Client::new().await;
    let mut root = on_coop(&state, Some("root"));
    let id = report(&state, None, CHILD, "2026-12").await;
    let ticket = root.get(&format!("/admin/ticket/{id}")).await.body;
    assert!(
        ticket.contains("<option value=\"unknown\" selected>"),
        "{ticket}"
    );
    assert!(ticket.contains("unless an authority gives you the answer"));
}

/// The person who sent it does not see a judgment of them, and the panel's API still closes a report.
#[tokio::test]
async fn the_sender_does_not_see_it_and_the_api_needs_none() {
    let (_, state) = Client::new().await;
    let mut root = on_coop(&state, Some("root"));
    let mut alice = on_coop(&state, Some("alice"));
    let form = [("kind", "spam"), ("where", "@bob"), ("details", "x")];
    let r = alice.post("/report", &form).await;
    let link = cap(&r.body, r#"href="(/support/t/[^"]+)""#);
    let r = root
        .send(
            Request::post("/api/admin/ticket/status").header("content-type", "application/json"),
            Body::from(r#"{"token":"1","status":"closed"}"#),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(
        safety(&mut root)
            .await
            .contains("No report has a known result yet.")
    );
    close(&mut root, 1, "closed", "false").await;
    let seen = alice.get(&link).await.body;
    assert!(
        !seen.contains("false") && !seen.contains("purpose"),
        "{seen}"
    );
}
