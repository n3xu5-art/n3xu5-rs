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

const GIB: i64 = 1_073_741_824;

async fn sql(state: &AppState, statement: &'static str) {
    sqlx::query(statement)
        .execute(&state.db().await)
        .await
        .unwrap();
}

async fn give(state: &AppState, handle: &str, kind: &str, storage: &str) {
    let form = [
        ("handle", handle),
        ("kind", kind),
        ("storage_gib", storage),
        ("project_pages", "3"),
    ];
    on_coop(state, "root").post("/admin/upgrades", &form).await;
}

/// `(handle, month's bytes, days)` of everyone measured.
async fn rows(state: &AppState) -> Vec<(String, i64, i64)> {
    sqlx::query_as(
        "SELECT handle, bytes, days FROM storage_usage JOIN users ON users.id = user_id
          ORDER BY handle, month",
    )
    .fetch_all(&state.db().await)
    .await
    .unwrap()
}

/// `bytes` more for bob, as one file.
async fn stores(state: &AppState, bytes: i64) {
    sqlx::query(
        "INSERT INTO user_files (user_id, r2_key, name_ct, size)
         SELECT id, 'u/' || hex(randomblob(8)), 'n', ? FROM users WHERE handle = 'bob'",
    )
    .bind(bytes)
    .execute(&state.db().await)
    .await
    .unwrap();
}

async fn measure(state: &AppState) -> usize {
    n3xu5_web::apps::files::measure(&state.db().await)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
}

#[tokio::test]
async fn only_a_member_who_pays_is_measured_and_once_a_day() {
    let (_, state) = Client::new().await;
    sql(&state, "DELETE FROM user_files").await;
    stores(&state, 30 * GIB).await;
    assert_eq!(measure(&state).await, 0, "nobody pays");

    // A gift isn't a payment, and neither is a donation that gave only pages.
    give(&state, "alice", "gift", "50").await;
    give(&state, "carol", "donation", "").await;
    assert_eq!(measure(&state).await, 0);

    give(&state, "bob", "donation", "100").await;
    assert_eq!(measure(&state).await, 1);
    for _ in 0..3 {
        stores(&state, GIB).await;
        assert_eq!(measure(&state).await, 0, "one look a day");
    }
    assert_eq!(rows(&state).await, [("bob".into(), 30 * GIB, 1)]);

    // Two more days, with 33 and then 63 GiB: (30 + 33 + 63) / 3 = 42.
    for more in [0, 30 * GIB] {
        stores(&state, more).await;
        sql(
            &state,
            "UPDATE storage_usage SET day = date('now', '-1 day')",
        )
        .await;
        assert_eq!(measure(&state).await, 1);
    }
    assert_eq!(rows(&state).await, [("bob".into(), 126 * GIB, 3)]);

    // The member and the admin read the same number. Nobody else has one.
    let line = "42.0 GiB over 3 days";
    let mine = on_coop(&state, "bob").get("/account").await.body;
    assert!(
        mine.contains("your storage") && mine.contains(line),
        "{mine}"
    );
    let list = on_coop(&state, "root").get("/admin/upgrades").await.body;
    assert_eq!(list.matches(" over ").count(), 1, "{list}");
    assert!(list.contains(line), "{list}");
    let other = on_coop(&state, "alice").get("/account").await.body;
    assert!(!other.contains("your storage"), "{other}");

    // An extra gift doesn't end the payment. Back at the default does, and the month stays.
    sql(
        &state,
        "UPDATE storage_usage SET day = date('now', '-1 day')",
    )
    .await;
    give(&state, "bob", "gift", "200").await;
    assert_eq!(measure(&state).await, 1);
    sql(
        &state,
        "UPDATE storage_usage SET day = date('now', '-1 day')",
    )
    .await;
    give(&state, "bob", "gift", "0").await;
    assert_eq!(measure(&state).await, 0);
    assert_eq!(rows(&state).await, [("bob".into(), 189 * GIB, 4)]);
}

#[tokio::test]
async fn a_new_month_starts_at_nothing_and_old_months_go() {
    let (_, state) = Client::new().await;
    sql(&state, "DELETE FROM user_files").await;
    stores(&state, 10 * GIB).await;
    give(&state, "bob", "donation", "100").await;
    measure(&state).await;
    // That was last month, and there's one before it.
    sql(
        &state,
        "UPDATE storage_usage SET day = date('now', 'start of month', '-1 day'),
                month = strftime('%Y-%m', 'now', 'start of month', '-1 month')",
    )
    .await;
    sql(
        &state,
        "INSERT INTO storage_usage SELECT user_id,
                strftime('%Y-%m', 'now', 'start of month', '-2 months'), 7, 7, '' FROM storage_usage",
    )
    .await;
    stores(&state, 10 * GIB).await;
    assert_eq!(measure(&state).await, 1);
    let all = rows(&state).await;
    assert_eq!(all.len(), 3);
    assert_eq!(
        all[1..],
        [("bob".into(), 10 * GIB, 1), ("bob".into(), 20 * GIB, 1)]
    );

    let keep = n3xu5_web::limits::Retention::default();
    let db = state.db().await;
    n3xu5_web::purge::keep_less(&db, &keep).await.unwrap();
    assert_eq!(rows(&state).await, all[1..], "last month and this one");
    let page = on_coop(&state, "bob").get("/account").await.body;
    let at = |s: &str| page.find(s).unwrap_or_else(|| panic!("{s}: {page}"));
    assert!(
        at("20.0 GiB over 1 day<") < at("10.0 GiB over 1 day<"),
        "the latest first"
    );

    // Two TB for a whole month is far from what the column holds.
    sql(
        &state,
        "UPDATE storage_usage SET bytes = 31 * 2000000000000, days = 31",
    )
    .await;
    let page = on_coop(&state, "bob").get("/account").await.body;
    assert!(page.contains("1862.6 GiB over 31 days"), "{page}");

    sql(&state, "DELETE FROM users WHERE handle = 'bob'").await;
    assert_eq!(rows(&state).await, [], "they go with the member");
}
