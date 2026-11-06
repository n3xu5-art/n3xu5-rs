//! Hand-given upgrades (`/admin/upgrades`), personal calendars, and the way in from the IdP.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::state::AppState;

fn on_coop(state: &AppState, session: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), session.into());
    c
}

async fn limits(state: &AppState, handle: &str) -> (Option<i64>, Option<i64>) {
    sqlx::query_as("SELECT files_quota, max_project_pages FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn count(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM upgrades")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_admin_gives_upgrades_and_every_one_is_recorded() {
    let (_, state) = Client::new().await;
    let mut bob = on_coop(&state, "bob");
    let refused = bob
        .post(
            "/admin/upgrades",
            &[("handle", "bob"), ("kind", "gift"), ("storage_gib", "99")],
        )
        .await;
    assert_ne!(refused.status, StatusCode::SEE_OTHER, "{}", refused.body);
    assert!(
        !bob.get("/admin/upgrades")
            .await
            .body
            .contains("give upgrade")
    );
    assert_eq!(limits(&state, "bob").await, (None, None));

    let mut root = on_coop(&state, "root");
    for form in [
        vec![("handle", "bob"), ("kind", "gift")],
        vec![("handle", "nobody"), ("kind", "gift"), ("storage_gib", "2")],
        vec![("handle", "bob"), ("kind", "bribe"), ("storage_gib", "2")],
        vec![("handle", "bob"), ("kind", "gift"), ("storage_gib", "-1")],
        vec![
            ("handle", "bob"),
            ("kind", "gift"),
            ("project_pages", "1.5"),
        ],
    ] {
        root.post("/admin/upgrades", &form).await;
        assert_eq!(limits(&state, "bob").await, (None, None), "{form:?}");
        assert_eq!(count(&state).await, 0, "{form:?}");
    }

    root.post(
        "/admin/upgrades",
        &[
            ("handle", "bob"),
            ("kind", "donation"),
            ("storage_gib", "20"),
            ("project_pages", "7"),
            ("amount", "0.05 XMR"),
            ("reference", "abc<def"),
        ],
    )
    .await;
    assert_eq!(
        limits(&state, "bob").await,
        (Some(20 * 1_073_741_824), Some(7))
    );
    let page = root.get("/admin/upgrades").await.body;
    assert!(
        page.contains("0.05 XMR") && page.contains("abc<def"),
        "{page}"
    );
    assert!(page.contains("20.0 GiB"), "{page}");
    assert!(
        on_coop(&state, "bob")
            .get("/account")
            .await
            .body
            .contains("up to 7 project pages")
    );

    // A blank field leaves its limit alone, and 0 puts it back.
    root.post(
        "/admin/upgrades",
        &[("handle", "bob"), ("kind", "gift"), ("project_pages", "0")],
    )
    .await;
    assert_eq!(
        limits(&state, "bob").await,
        (Some(20 * 1_073_741_824), None)
    );
    root.post(
        "/admin/upgrades",
        &[("handle", "bob"), ("kind", "gift"), ("storage_gib", "0")],
    )
    .await;
    assert_eq!(limits(&state, "bob").await, (None, None));
    assert_eq!(count(&state).await, 3);
}

#[tokio::test]
async fn every_member_has_a_calendar_of_their_own() {
    let (_, state) = Client::new().await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let mine = format!("me:{id}");
    let mut bob = on_coop(&state, "bob");
    assert!(bob.get("/cal").await.body.contains("+ new event"));
    let list = bob.get("/cal/?view=list").await.body;
    assert!(list.contains(">just me</option>"), "{list}");

    let made = bob
        .post(
            "/cal/event",
            &[
                ("project", &mine),
                ("title", "dentist"),
                ("starts_at", "2030-01-02T09:00"),
                ("visibility", "crew"),
            ],
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    let list = bob.get("/cal/?view=list").await.body;
    assert!(list.contains("dentist"), "{list}");
    assert!(
        !list.contains(&format!("{mine}.ics")),
        "no public feed for it"
    );

    // Nobody else sees it or can add to it, admins included.
    let ev: i64 = sqlx::query_scalar("SELECT id FROM events WHERE title = 'dentist'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    for other in ["alice", "root"] {
        let mut c = on_coop(&state, other);
        assert!(
            !c.get("/cal/?view=list").await.body.contains("dentist"),
            "{other}"
        );
        let open = c.get(&format!("/cal/event/{ev}.ics")).await;
        assert_ne!(open.status, StatusCode::OK, "{other}");
        assert!(!open.body.contains("dentist"), "{other}");
        let tried = c
            .post(
                "/cal/event",
                &[
                    ("project", &mine),
                    ("title", "not yours"),
                    ("starts_at", "2030-01-02T09:00"),
                ],
            )
            .await;
        assert_eq!(tried.status, StatusCode::FORBIDDEN, "{other}");
    }
    let projects = on_coop(&state, "root").get("/project").await.body;
    assert!(!projects.contains(&mine), "{projects}");
}

#[tokio::test]
async fn signing_in_at_the_idp_leads_into_the_site() {
    let (mut c, _state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let home = c.get("/").await.body;
    assert!(home.contains("enter n3xu5"), "{home}");
    assert!(
        home.contains(&format!("{COOP}/sso/login").replace('/', "&#47;"))
            || home.contains(&format!("{COOP}/sso/login")),
        "{home}"
    );
    assert!(home.contains("class=\"quiet\""), "{home}");
}
