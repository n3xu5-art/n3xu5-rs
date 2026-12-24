//! Content policy CP-11 (Vault `standards/content-policy.md` 0.2.0): a report of suspected child
//! sexual abuse material holds the item at once, keeps it unchanged, alerts and logs, and nobody
//! sees the content: not the alert, not the log, not the admin page.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

const SECRET_CONTENT: &str = "page-body-that-must-never-be-shown";
const REPORTER_WORDS: &str = "reporter-details-that-must-never-be-logged";

async fn instance() -> AppState {
    let config = Config::from_toml(&format!(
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
        user_pages = true
        "#
    ))
    .unwrap();
    AppState::build(config).await.unwrap()
}

fn as_member(state: &AppState, session: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), session.into());
    c
}

async fn save_page(state: &AppState, json: &str) -> Res {
    as_member(state, "bob")
        .send(
            Request::post("/api/account/page").header("content-type", "application/json"),
            Body::from(json.to_string()),
        )
        .await
}

async fn visit(state: &AppState, path: &str) -> Res {
    let mut v = Client::on(state);
    v.host = format!("bob.{COOP}");
    v.get(path).await
}

async fn report(state: &AppState, kind: &str, where_: &str) -> Res {
    let mut g = Client::on(state);
    g.host = COOP.into();
    g.post(
        "/report",
        &[
            ("kind", kind),
            ("where", where_),
            ("details", REPORTER_WORDS),
        ],
    )
    .await
}

async fn published(state: &AppState) {
    let r = save_page(
        state,
        &format!(r#"{{"publish":true,"content":"{SECRET_CONTENT}"}}"#),
    )
    .await;
    assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    assert_eq!(visit(state, "/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_csam_report_holds_the_page_at_once_and_keeps_it_unchanged() {
    let state = instance().await;
    published(&state).await;
    let r = report(&state, "child-abuse", &format!("https://bob.{COOP}/")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    let v = visit(&state, "/").await;
    assert_eq!(v.status, StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS);
    assert!(!v.body.contains(SECRET_CONTENT));

    // Kept unchanged: the member can't edit or delete it, or delete the account.
    let edit = save_page(&state, r#"{"content":"replaced"}"#).await;
    assert!(
        edit.body.contains("can't be changed right now"),
        "{}",
        edit.body
    );
    let stored: i64 = sqlx::query_scalar("SELECT bytes FROM user_pages WHERE slug = ''")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(stored, SECRET_CONTENT.len() as i64);
}

#[tokio::test]
async fn the_alert_and_the_log_name_no_one_and_carry_no_content() {
    let state = instance().await;
    published(&state).await;
    report(&state, "child-abuse", &format!("bob.{COOP}")).await;

    let sent = state.0.alerts_sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains("Safety event #1") && sent[0].contains("1 item(s) held"),
        "{sent:?}"
    );
    for leak in ["bob", SECRET_CONTENT, REPORTER_WORDS, COOP] {
        assert!(!sent[0].contains(leak), "alert leaks {leak:?}: {sent:?}");
    }

    let (category, items): (String, String) =
        sqlx::query_as("SELECT category, items FROM safety_events")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(category, "csam-report");
    assert!(
        items.starts_with("page:") && !items.contains("bob"),
        "{items}"
    );
    assert!(!items.contains(REPORTER_WORDS));
}

#[tokio::test]
async fn the_admin_page_shows_the_draft_without_content_and_can_lift_the_hold() {
    let state = instance().await;
    published(&state).await;
    // A bare handle (Nova, 12-01): listed for the admin, not held, so nobody can freeze anyone.
    report(&state, "child-abuse", "@bob").await;
    assert_eq!(visit(&state, "/").await.status, StatusCode::OK);
    let sent = state.0.alerts_sent.lock().unwrap().clone();
    assert!(
        sent[0].contains("0 item(s) held") && sent[0].contains("1 member(s) named only"),
        "{sent:?}"
    );
    assert!(!sent[0].contains("bob"), "{sent:?}");

    // Not for members.
    assert_eq!(
        as_member(&state, "bob").get("/admin/safety").await.status,
        StatusCode::NOT_FOUND
    );

    let mut root = as_member(&state, "root");
    let page = root.get("/admin/safety").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(
        page.body.contains("event #1") && page.body.contains("bob"),
        "{}",
        page.body
    );
    assert!(
        page.body.contains("named by handle or address only"),
        "{}",
        page.body
    );
    assert!(!page.body.contains(SECRET_CONTENT) && !page.body.contains(REPORTER_WORDS));
    assert!(
        !page.body.contains("href=\"https://bob."),
        "never a link to the reported page"
    );
    // The admin holds them.
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let placed = root
        .send(
            Request::post("/admin/safety")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", format!("https://{COOP}")),
            Body::from(format!("hold=1:{bob}")),
        )
        .await;
    assert!(
        placed.body.contains("everything of theirs"),
        "{}",
        placed.body
    );
    assert_eq!(
        visit(&state, "/").await.status,
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
    );
    // Only someone an event named: another member can't be held through this form.
    let root_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'root'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    root.send(
        Request::post("/admin/safety")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("origin", format!("https://{COOP}")),
        Body::from(format!("hold=1:{root_id}")),
    )
    .await;
    let holds_on_root: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM content_holds WHERE user_id = ?")
            .bind(root_id)
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(holds_on_root, 0);

    let hold: i64 = sqlx::query_scalar("SELECT id FROM content_holds")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let lifted = root
        .send(
            Request::post("/admin/safety")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", format!("https://{COOP}")),
            Body::from(format!("lift={hold}")),
        )
        .await;
    assert!(lifted.body.contains("hold lifted"), "{}", lifted.body);
    assert_eq!(visit(&state, "/").await.status, StatusCode::OK);
    let logged: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM safety_events WHERE category = 'hold-lifted'")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(logged, 1);
}

#[tokio::test]
async fn other_kinds_and_unresolvable_places_hold_nothing() {
    let state = instance().await;
    published(&state).await;
    report(&state, "spam", &format!("https://bob.{COOP}/")).await;
    report(&state, "trafficking", &format!("https://bob.{COOP}/")).await;
    assert_eq!(visit(&state, "/").await.status, StatusCode::OK);

    // A CSAM report pointing elsewhere is logged and alerted, with nothing held here.
    report(&state, "child-abuse", "https://elsewhere.example/x").await;
    assert_eq!(visit(&state, "/").await.status, StatusCode::OK);
    let (n, items): (i64, String) = sqlx::query_as(
        "SELECT COUNT(*), MAX(items) FROM safety_events WHERE category = 'csam-report'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!((n, items.as_str()), (1, ""));
    let sent = state.0.alerts_sent.lock().unwrap().clone();
    assert!(
        sent.iter().any(|s| s.contains("0 item(s) held")),
        "{sent:?}"
    );
}

#[tokio::test]
async fn a_report_giving_a_site_or_draft_address_holds_that_site() {
    let state = instance().await;
    let db = state.db().await;
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&db)
        .await
        .unwrap();
    let site = |name: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO sites (host_user, name) VALUES (?, ?) RETURNING id",
            )
            .bind(bob)
            .bind(name)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    let shop = site("shop").await;
    let blog = site("blog").await;
    let other = site("other").await;
    let secret = "abcdefghijklmnopqrstuvwxyz";
    sqlx::query(
        // An expired draft link: its address still names the site. (A closed draft has no secret
        // left: closing clears it.)
        "INSERT INTO site_versions (site_id, state, secret_hash, expires_at) VALUES (?, 'draft', ?, 0)",
    )
    .bind(blog)
    .bind(n3xu5_web::session::sha256_hex(secret))
    .execute(&db)
    .await
    .unwrap();
    let held = |id: i64| {
        let db = db.clone();
        async move { n3xu5_web::apps::safety::site_held(&db, id).await.unwrap() }
    };

    report(
        &state,
        "child-abuse",
        &format!("https://shop.bob.{COOP}/menu.html and {secret}.drafts.{COOP}"),
    )
    .await;
    assert!(held(shop).await, "the live site's address");
    assert!(held(blog).await, "a draft's address, even an expired one");
    assert!(!held(other).await, "nothing else of bob's");
    let sent = state.0.alerts_sent.lock().unwrap().clone();
    assert!(sent[0].contains("2 item(s) held"), "{sent:?}");
}

async fn holds(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM content_holds WHERE lifted_at IS NULL")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn bob_id(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_address_that_serves_no_page_holds_nothing_and_lists_the_member() {
    // D-55: `bob.<domain>/x` used to hold everything of bob's.
    let state = instance().await;
    published(&state).await;
    let bob = bob_id(&state).await;
    for place in [
        format!("https://bob.{COOP}/x"),
        format!("https://bob.{COOP}/p/no-such-page"),
    ] {
        report(&state, "child-abuse", &place).await;
        assert_eq!(visit(&state, "/").await.status, StatusCode::OK, "{place}");
    }
    assert_eq!(holds(&state).await, 0);
    let items: Vec<String> =
        sqlx::query_scalar("SELECT items FROM safety_events WHERE category = 'csam-report'")
            .fetch_all(&state.db().await)
            .await
            .unwrap();
    assert!(
        items.iter().all(|i| i == &format!("named:{bob}")),
        "{items:?}"
    );
}

#[tokio::test]
async fn more_than_five_things_in_one_report_holds_none_and_lists_them() {
    let state = instance().await;
    let db = state.db().await;
    let bob = bob_id(&state).await;
    let mut places = Vec::new();
    for n in 0..6 {
        let name = format!("s{n}");
        sqlx::query("INSERT INTO sites (host_user, name) VALUES (?, ?)")
            .bind(bob)
            .bind(&name)
            .execute(&db)
            .await
            .unwrap();
        places.push(format!("https://{name}.bob.{COOP}/"));
    }
    report(&state, "child-abuse", &places.join(" ")).await;
    assert_eq!(holds(&state).await, 0, "six names: none held");
    let items: String = sqlx::query_scalar(
        "SELECT items FROM safety_events WHERE category = 'csam-report' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(items, format!("named:{bob}"));
    let sent = state.0.alerts_sent.lock().unwrap().clone();
    assert!(sent[0].contains("more than 5 things"), "{sent:?}");

    // Five is still held at once.
    report(&state, "child-abuse", &places[..5].join(" ")).await;
    assert_eq!(holds(&state).await, 5);
}

#[tokio::test]
async fn a_second_report_of_something_held_adds_to_the_record_not_a_second_hold() {
    let state = instance().await;
    published(&state).await;
    let bob = bob_id(&state).await;
    for _ in 0..2 {
        report(&state, "child-abuse", &format!("https://bob.{COOP}/")).await;
    }
    assert_eq!(holds(&state).await, 1);
    let items: Vec<String> = sqlx::query_scalar(
        "SELECT items FROM safety_events WHERE category = 'csam-report' ORDER BY id",
    )
    .fetch_all(&state.db().await)
    .await
    .unwrap();
    assert_eq!(items, vec![format!("page:{bob}:"), format!("page:{bob}:")]);
}

/// A report that isn't about child abuse holds nothing by itself. An admin can take down exactly
/// what it gives the address of, and nothing of it is shown to them on the way.
#[tokio::test]
async fn a_reported_page_is_hidden_without_anyone_looking() {
    let state = instance().await;
    published(&state).await;
    let r = save_page(
        &state,
        r#"{"publish":true,"slug":"zine","content":"a zine"}"#,
    )
    .await;
    assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    report(&state, "harassment", &format!("https://bob.{COOP}/ @alice")).await;
    assert_eq!(
        visit(&state, "/").await.status,
        StatusCode::OK,
        "a report alone hides nothing"
    );

    let mut root = as_member(&state, "root");
    let ticket = root.get("/admin/ticket/1").await.body;
    assert!(
        ticket.contains("<strong>bob</strong>: their front page")
            && ticket.contains("<strong>alice</strong>: the member, not one page"),
        "{ticket}"
    );
    let bob = cap(&ticket, r#"value="(\d+):">hide it, without looking"#);
    // Only what the report names, and a member as a whole can't be hidden from here.
    for what in [format!("{bob}:zine"), "1:*".into(), String::new()] {
        let r = root.post("/admin/ticket/1/hide", &[("what", &what)]).await;
        assert!(
            r.body.contains("this report doesn't name that"),
            "{what}: {}",
            r.body
        );
    }
    let r = as_member(&state, "alice")
        .post("/admin/ticket/1/hide", &[("what", &format!("{bob}:"))])
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(visit(&state, "/").await.status, StatusCode::OK);

    let r = root
        .post("/admin/ticket/1/hide", &[("what", &format!("{bob}:"))])
        .await;
    assert!(r.body.contains("Hidden: nobody sees it"), "{}", r.body);
    for leak in [SECRET_CONTENT, REPORTER_WORDS] {
        assert!(!r.body.contains(leak), "{}", r.body);
    }
    let v = visit(&state, "/").await;
    assert_eq!(v.status, StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS);
    assert!(!v.body.contains(SECRET_CONTENT));
    assert_eq!(
        visit(&state, "/p/zine").await.status,
        StatusCode::OK,
        "nothing else of theirs"
    );

    // Its owner is told, and unlike a held page it is still theirs to change. That doesn't bring
    // it back.
    let account = as_member(&state, "bob").get("/account").await;
    assert!(account.body.contains("an admin hid it after a report"));
    let edit = save_page(&state, r#"{"publish":true,"content":"changed"}"#).await;
    assert!(edit.body.contains("\"ok\":true"), "{}", edit.body);
    assert_eq!(
        visit(&state, "/").await.status,
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
    );

    let safety = root.get("/admin/safety").await;
    assert!(
        safety.body.contains("hidden after a report") && !safety.body.contains("changed"),
        "{}",
        safety.body
    );
    root.post("/admin/safety", &[("show", &format!("{bob}:"))])
        .await;
    assert!(visit(&state, "/").await.body.contains("changed"));

    let did: Vec<String> = sqlx::query_scalar("SELECT did FROM admin_log ORDER BY id")
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    assert_eq!(
        did,
        [
            format!("hide a page of member {bob}, ticket 1"),
            format!("show a page of member {bob} again")
        ]
    );
}

/// What `/support` is sent can look like a report. It is still nobody's to read uninvited, and
/// hides nothing by itself.
#[tokio::test]
async fn a_ticket_dressed_as_a_report_shows_no_words() {
    let state = instance().await;
    published(&state).await;
    let mut g = Client::on(&state);
    g.host = COOP.into();
    for subject in ["abuse report: spam", "abuse report: spam dressed-up"] {
        g.post(
            "/support",
            &[
                ("subject", subject),
                (
                    "body",
                    &format!("where: bob.{COOP} <b>sneaked</b>\n\n{REPORTER_WORDS}"),
                ),
            ],
        )
        .await;
    }
    let mut root = as_member(&state, "root");
    for id in [1, 2] {
        let t = root.get(&format!("/admin/ticket/{id}")).await;
        for leak in ["sneaked", "dressed-up", REPORTER_WORDS] {
            assert!(!t.body.contains(leak), "{id} {leak}: {}", t.body);
        }
    }
    assert_eq!(visit(&state, "/").await.status, StatusCode::OK);
}

/// What a report names is settled when it's sent: a new handle doesn't lose it, and a page the
/// reporter couldn't have read isn't told to an admin.
#[tokio::test]
async fn a_report_survives_a_new_handle_and_tells_no_unpublished_page() {
    let state = instance().await;
    published(&state).await;
    let r = save_page(&state, r#"{"publish":false,"slug":"diary","content":"x"}"#).await;
    assert!(r.body.contains("\"ok\":true"), "{}", r.body);
    // Nor one that only some may read (0038).
    sqlx::query(
        "INSERT INTO shares (object_kind, object_id, grantee, grantee_id)
           SELECT 'page', b.id || ':diary', 'person', a.id FROM users a, users b
            WHERE a.handle = 'alice' AND b.handle = 'bob'",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    report(
        &state,
        "harassment",
        &format!("https://bob.{COOP}/ https://bob.{COOP}/p/diary"),
    )
    .await;
    sqlx::query("UPDATE users SET handle = 'robert' WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();

    let mut root = as_member(&state, "root");
    let ticket = root.get("/admin/ticket/1").await.body;
    assert!(
        ticket.contains("<strong>robert</strong>: their front page")
            && ticket.contains("<strong>robert</strong>: the member, not one page")
            && !ticket.contains("diary"),
        "{ticket}"
    );
    let bob = cap(&ticket, r#"value="(\d+):">hide it, without looking"#);
    root.post("/admin/ticket/1/hide", &[("what", &format!("{bob}:"))])
        .await;
    let mut v = Client::on(&state);
    v.host = format!("robert.{COOP}");
    assert_eq!(
        v.get("/").await.status,
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
    );
}
