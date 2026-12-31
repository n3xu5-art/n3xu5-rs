//! Reports of an intimate image that the person in it did not permit (`apps::intimate`,
//! docs/design/INTIMATE-IMAGES.md): what the page asks, what is hidden at once, the 48 hours, the copies,
//! the decision, and that no name goes where it does not belong.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use bytes::Bytes;
use common::*;
use n3xu5_store::{Namespace, keys};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use sha2::Digest as _;
use tower::ServiceExt as _;

const NAME: &str = "Signature-Of-The-Reporter";
const CONTACT: &str = "contact-of-the-reporter";
const WORDS: &str = "words-of-the-reporter";
const GONE: StatusCode = StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS;
const HOUR: i64 = 3600;

async fn instance_with(limits: &str) -> AppState {
    let mut seed: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    seed["rate_limits"]["RL_MSG"]["limit"] = 1000.into();
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "n3xu5-intimate-seed-{}-{n}.json",
        std::process::id()
    ));
    std::fs::write(&path, seed.to_string()).unwrap();
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{seed}"
        {limits}
        [alerts]
        ntfy_url = "https://ntfy.invalid/topic"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        email_domain = "{COOP}"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        user_pages = true
        "#,
        seed = path.display()
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    std::fs::remove_file(path).unwrap();
    state
}

async fn instance() -> AppState {
    instance_with("").await
}

fn on_coop(state: &AppState, session: Option<&str>) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    if let Some(s) = session {
        c.jar.insert("n3xu5_session".into(), s.into());
    }
    c
}

async fn page(state: &AppState, member: &str, slug: &str, html: &str, public: bool) {
    let json =
        serde_json::json!({ "slug": slug, "format": "html", "content": html, "publish": public });
    let r = on_coop(state, Some(member))
        .send(
            Request::post("/api/account/page").header("content-type", "application/json"),
            Body::from(json.to_string()),
        )
        .await;
    assert!(r.body.contains("\"ok\":true"), "{}", r.body);
}

async fn visit(state: &AppState, host: &str, path: &str) -> StatusCode {
    let mut c = Client::on(state);
    c.host = format!("{host}.{COOP}");
    c.get(path).await.status
}

/// A live site of a member with these files. Answers its id.
async fn site(state: &AppState, member: &str, name: &str, files: &[(&str, &[u8])]) -> i64 {
    let db = state.db().await;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO sites (host_user, name) SELECT id, ? FROM users WHERE handle = ? RETURNING id",
    )
    .bind(name)
    .bind(member)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO site_people (site_id, user_id, role, accepted_at)
         SELECT id, host_user, 'owner', 1 FROM sites WHERE id = ?",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO site_versions (site_id, state, files) VALUES (?, 'draft', ?) RETURNING id",
    )
    .bind(id)
    .bind(files.len() as i64)
    .fetch_one(&db)
    .await
    .unwrap();
    for (path, bytes) in files {
        let sha = sha(bytes);
        let key = keys::site_blob(id, &sha).unwrap();
        let store = state.store().await;
        store
            .put(Namespace::Sites, &key, Bytes::copy_from_slice(bytes))
            .await
            .unwrap();
        sqlx::query("INSERT INTO site_files (version_id, layer, path, sha256, size) VALUES (?, 'live', ?, ?, ?)")
            .bind(version).bind(path).bind(&sha).bind(bytes.len() as i64)
            .execute(&db).await.unwrap();
        sqlx::query("INSERT OR IGNORE INTO site_blobs (site_id, sha256, size, store_key) VALUES (?, ?, ?, ?)")
            .bind(id).bind(&sha).bind(bytes.len() as i64).bind(key.as_str())
            .execute(&db).await.unwrap();
    }
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(version)
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    id
}

fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Bytes that start as a GIF does (and that `Client` can read as text).
fn photo(fill: u8) -> Vec<u8> {
    let mut b = b"GIF89a".to_vec();
    b.resize(3000, fill);
    b
}

fn inside(image: &[u8]) -> String {
    let b = base64::engine::general_purpose::STANDARD.encode(image);
    format!("<p>me</p><img src=\"data:image/png;base64,{b}\">")
}

fn answers(where_: &str) -> Vec<(&str, &str)> {
    vec![
        ("where", where_),
        ("who", "me"),
        ("about", WORDS),
        ("contact", CONTACT),
        ("statement", "yes"),
        ("signature", NAME),
    ]
}

async fn report(state: &AppState, where_: &str) -> Res {
    let r = on_coop(state, None)
        .post("/report/intimate", &answers(where_))
        .await;
    assert!(r.body.contains("we have your report"), "{}", r.body);
    r
}

async fn decide(state: &AppState, id: i64, what: &str, why: &str) -> Res {
    on_coop(state, Some("root"))
        .post(
            &format!("/admin/intimate/{id}"),
            &[("do", what), ("why", why)],
        )
        .await
}

/// Make every report this much older.
async fn later(state: &AppState, hours: i64) {
    sqlx::query("UPDATE intimate_reports SET at = at - ?1, hide_at = hide_at - ?1, copies_at = copies_at - ?1")
        .bind(hours * HOUR)
        .execute(&state.db().await)
        .await
        .unwrap();
}

fn alarms(state: &AppState) -> Vec<String> {
    state.0.alerts_sent.lock().unwrap().clone()
}

async fn count(state: &AppState, table: &'static str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_page_is_easy_to_find_and_asks_only_what_it_needs() {
    let state = instance().await;
    let mut guest = on_coop(&state, None);
    for path in ["/", "/report"] {
        let r = guest.get(path).await;
        assert!(r.body.contains("href=\"/report/intimate\""), "{path}");
    }
    page(&state, "bob", "", "<p>hi</p>", true).await;
    let mut bob = Client::on(&state);
    bob.host = format!("bob.{COOP}");
    assert!(
        bob.get("/")
            .await
            .body
            .contains("/report\">report a problem")
    );

    let r = guest.get("/report/intimate").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        !r.body.contains("type=\"file\"") && !r.body.contains("<script"),
        "{}",
        r.body
    );
    assert!(r.body.contains("Do not send us the image"));
    assert!(!r.body.contains(" checked"), "nothing is ticked for them");
    let names: std::collections::BTreeSet<String> =
        regex::Regex::new(r#"<(?:input|select|textarea)[^>]* name="([a-z]+)""#)
            .unwrap()
            .captures_iter(&r.body)
            .map(|c| c[1].to_string())
            .collect();
    let asked = [
        "about",
        "child",
        "contact",
        "danger",
        "signature",
        "statement",
        "where",
        "who",
    ];
    assert!(names.iter().map(String::as_str).eq(asked), "{names:?}");
}

#[tokio::test]
async fn an_incomplete_report_is_not_lost_and_not_sent() {
    let state = instance().await;
    let mut guest = on_coop(&state, None);
    for left_out in ["where", "who", "contact", "statement", "signature"] {
        let all = answers("https://bob.n3xu5.art/<b>");
        let some: Vec<_> = all.into_iter().filter(|(k, _)| *k != left_out).collect();
        let r = guest.post("/report/intimate", &some).await;
        assert!(r.body.contains("not sent yet"), "{left_out}: {}", r.body);
        assert!(
            r.body.contains(WORDS),
            "{left_out}: what they wrote is still there"
        );
    }
    let six = "a.example/1 a.example/2 a.example/3 a.example/4 a.example/5 a.example";
    let r = guest.post("/report/intimate", &answers(six)).await;
    assert!(r.body.contains("give 5 addresses at most"), "{}", r.body);
    let long = "x".repeat(10_001);
    let r = guest.post("/report/intimate", &answers(&long)).await;
    assert!(r.body.contains("too long"), "{}", r.body);

    // The usual page brings them here with what they wrote.
    let r = guest
        .post(
            "/report",
            &[
                ("kind", "intimate-image"),
                ("where", "bob.n3xu5.art"),
                ("details", WORDS),
                ("contact", CONTACT),
            ],
        )
        .await;
    for kept in [
        "not sent yet",
        "bob.n3xu5.art</textarea>",
        WORDS,
        CONTACT,
        "/report/intimate\">",
    ] {
        assert!(r.body.contains(kept), "{kept}: {}", r.body);
    }
    // What they wrote comes back as words, not as markup. (`Client` reads entities, so not with it.)
    let raw = n3xu5_web::router(state.clone())
        .oneshot(
            Request::post("/report/intimate")
                .header("host", COOP)
                .header("origin", format!("https://{COOP}"))
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "where=%3Cb%3E1&about=%3Cb%3E2&contact=%22%3E%3Cb%3E3&signature=%22%3E%3Cb%3E4&who=%3Cb%3E5",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let raw = axum::body::to_bytes(raw.into_body(), 1 << 20)
        .await
        .unwrap();
    let raw = String::from_utf8_lossy(&raw);
    assert!(
        raw.contains("&lt;b&gt;1") && raw.contains("&quot;&gt;&lt;b&gt;4"),
        "{raw}"
    );
    assert!(!raw.contains("<b>"), "{raw}");
    // Another site's form cannot send one.
    let r = guest
        .send(
            Request::post("/report/intimate")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", "https://evil.example"),
            Body::from("where=bob.n3xu5.art&who=me&contact=x&statement=yes&signature=x"),
        )
        .await;
    assert!(r.body.contains("not sent yet"), "{}", r.body);
    assert_eq!(count(&state, "tickets").await, 0);
    assert!(alarms(&state).is_empty());
}

#[tokio::test]
async fn a_page_is_hidden_at_once_and_an_admin_can_show_it_again() {
    let state = instance().await;
    page(&state, "bob", "", "<p>front</p>", true).await;
    page(&state, "bob", "zine", "<p>zine</p>", true).await;
    let r = report(&state, &format!("https://bob.{COOP}/p/zine")).await;
    let link = cap(&r.body, r#"href="(/support/t/[^"]+)""#);
    assert!(
        r.body.contains("report number <strong>1</strong>"),
        "{}",
        r.body
    );
    assert_eq!(visit(&state, "bob", "/p/zine").await, GONE);
    assert_eq!(
        visit(&state, "bob", "/").await,
        StatusCode::OK,
        "only what the address serves"
    );

    // The owner sees it, and can still change it. That does not bring it back.
    let account = on_coop(&state, Some("bob")).get("/account").await.body;
    assert!(account.contains("it is hidden after a report"), "{account}");
    page(&state, "bob", "zine", "<p>other</p>", true).await;
    assert_eq!(visit(&state, "bob", "/p/zine").await, GONE);

    let mut guest = on_coop(&state, None);
    assert!(guest.get(&link).await.body.contains("has not decided yet"));
    let mut root = on_coop(&state, Some("root"));
    let queue = root.get("/admin").await.body;
    assert!(
        queue.contains("limit of 48 hours: <strong>48 hours left")
            || queue.contains("<strong>47 hours left"),
        "{queue}"
    );
    let ticket = root.get("/admin/ticket/1").await.body;
    for says in [
        " hours left",
        "Pages: 1. Sites: 0. Images: 0.",
        "hidden until you decide",
        "bob",
    ] {
        assert!(ticket.contains(says), "{says}: {ticket}");
    }

    // Only an admin decides, from this site, and says why.
    for (who, status) in [
        (None, StatusCode::OK),
        (Some("alice"), StatusCode::FORBIDDEN),
    ] {
        let r = on_coop(&state, who)
            .post(
                "/admin/intimate/1",
                &[("do", "kept"), ("why", "not-intimate")],
            )
            .await;
        assert_eq!(r.status, status, "{who:?}");
    }
    let r = root
        .send(
            Request::post("/admin/intimate/1")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", "https://evil.example"),
            Body::from("do=kept&why=not-intimate"),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    for (what, why) in [("kept", ""), ("kept", "my own words"), ("burn", "")] {
        assert_eq!(
            decide(&state, 1, what, why).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        decide(&state, 9, "removed", "").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(visit(&state, "bob", "/p/zine").await, GONE);

    let r = decide(&state, 1, "kept", "not-intimate").await;
    assert_eq!(r.location.as_deref(), Some("/admin/ticket/1"));
    assert_eq!(visit(&state, "bob", "/p/zine").await, StatusCode::OK);
    let answer = guest.get(&link).await.body;
    assert!(
        answer.contains("we did not remove it")
            && answer.contains("we do not think that it is an intimate image"),
        "{answer}"
    );
    // A decision can change.
    decide(&state, 1, "removed", "").await;
    assert_eq!(visit(&state, "bob", "/p/zine").await, GONE);
    assert!(guest.get(&link).await.body.contains("we removed the image"));
    let log: Vec<String> = sqlx::query_scalar("SELECT did FROM admin_log ORDER BY id")
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    assert_eq!(
        log,
        [
            "show again what report 1 names",
            "remove what report 1 names"
        ]
    );
}

#[tokio::test]
async fn the_address_of_an_image_hides_that_image_and_nothing_else() {
    let state = instance().await;
    let (nude, cat) = (photo(7), photo(8));
    let files: &[(&str, &[u8])] = &[
        ("index.html", b"<h1>shop</h1>"),
        ("img/my photo.jpg", &nude),
        ("img/again.png", &nude),
        ("img/cat.jpg", &cat),
    ];
    let shop = site(&state, "bob", "shop", files).await;
    site(
        &state,
        "alice",
        "copy",
        &[("index.html", b"<h1>x</h1>"), ("a.jpg", &nude)],
    )
    .await;
    page(&state, "alice", "", &inside(&nude), true).await;
    page(&state, "alice", "cat", &inside(&cat), true).await;

    // The address of the page around it does not make it wider.
    report(
        &state,
        &format!("https://shop.bob.{COOP}/img/my%20photo.jpg, https://shop.bob.{COOP}/"),
    )
    .await;
    let shop_host = "shop.bob";
    assert_eq!(visit(&state, shop_host, "/img/my%20photo.jpg").await, GONE);
    assert_eq!(
        visit(&state, shop_host, "/img/again.png").await,
        GONE,
        "the same image, a different name"
    );
    assert_eq!(
        visit(&state, shop_host, "/img/cat.jpg").await,
        StatusCode::OK
    );
    assert_eq!(visit(&state, shop_host, "/").await, StatusCode::OK);
    let own = on_coop(&state, Some("bob"))
        .get(&format!("/sites/{shop}"))
        .await
        .body;
    assert!(
        own.contains("Images of this site that are hidden after a report: 1."),
        "{own}"
    );
    let ticket = on_coop(&state, Some("root"))
        .get("/admin/ticket/1")
        .await
        .body;
    assert!(
        ticket.contains("Pages: 0. Sites: 0. Images: 1."),
        "{ticket}"
    );

    // Copies of other members wait for the decision: one report must not reach them by itself.
    assert_eq!(visit(&state, "copy.alice", "/a.jpg").await, StatusCode::OK);
    assert_eq!(visit(&state, "alice", "/").await, StatusCode::OK);
    decide(&state, 1, "removed", "").await;
    assert_eq!(visit(&state, "copy.alice", "/a.jpg").await, GONE);
    assert_eq!(visit(&state, "alice", "/").await, GONE);
    assert_eq!(visit(&state, "copy.alice", "/").await, StatusCode::OK);
    assert_eq!(visit(&state, "alice", "/p/cat").await, StatusCode::OK);
    // Nor can a new copy come.
    site(&state, "carol", "new", &[("b.gif", &nude)]).await;
    assert_eq!(visit(&state, "new.carol", "/b.gif").await, GONE);

    decide(&state, 1, "kept", "permitted").await;
    for (host, path) in [
        (shop_host, "/img/my%20photo.jpg"),
        ("copy.alice", "/a.jpg"),
        ("alice", "/"),
        ("new.carol", "/b.gif"),
    ] {
        assert_eq!(
            visit(&state, host, path).await,
            StatusCode::OK,
            "{host}{path}"
        );
    }
}

#[tokio::test]
async fn the_image_inside_a_reported_page_does_not_come_back_elsewhere() {
    let state = instance().await;
    let nude = photo(9);
    page(&state, "bob", "", &inside(&nude), true).await;
    report(&state, &format!("bob.{COOP}")).await;
    let ticket = on_coop(&state, Some("root"))
        .get("/admin/ticket/1")
        .await
        .body;
    assert!(
        ticket.contains("Pages: 1. Sites: 0. Images: 0."),
        "{ticket}"
    );
    decide(&state, 1, "removed", "").await;
    page(&state, "bob", "again", &inside(&nude), true).await;
    assert_eq!(visit(&state, "bob", "/p/again").await, GONE);
    // Not even when the account goes, and its number of rows with it.
    sqlx::query("DELETE FROM users WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    page(&state, "alice", "", &inside(&nude), true).await;
    assert_eq!(visit(&state, "alice", "/").await, GONE);
}

#[tokio::test]
async fn a_page_address_on_a_site_hides_the_site_and_the_next_site_starts_clean() {
    let state = instance().await;
    site(&state, "bob", "blog", &[("index.html", b"<h1>blog</h1>")]).await;
    let shop = site(&state, "bob", "shop", &[("index.html", b"<h1>shop</h1>")]).await;
    report(&state, &format!("https://shop.bob.{COOP}/gallery")).await;
    assert_eq!(visit(&state, "shop.bob", "/").await, GONE);
    assert_eq!(visit(&state, "blog.bob", "/").await, StatusCode::OK);
    let own = on_coop(&state, Some("bob"))
        .get(&format!("/sites/{shop}"))
        .await
        .body;
    assert!(own.contains("This site is hidden after a report"), "{own}");
    let db = state.db().await;
    sqlx::query("DELETE FROM sites WHERE id = ?")
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    let ticket = on_coop(&state, Some("root"))
        .get("/admin/ticket/1")
        .await
        .body;
    assert!(
        ticket.contains("or its owner deleted it") && ticket.contains("I removed it by hand"),
        "{ticket}"
    );
    // The number goes to somebody else's site, which is not hidden.
    let next = site(&state, "alice", "other", &[("index.html", b"<h1>x</h1>")]).await;
    assert_eq!(next, shop);
    assert_eq!(visit(&state, "other.alice", "/").await, StatusCode::OK);
    // The same name at the same member is the same address: still hidden.
    site(&state, "bob", "shop", &[("index.html", b"<h1>shop</h1>")]).await;
    assert_eq!(visit(&state, "shop.bob", "/").await, GONE);
}

/// Somebody who only guesses an address hides nothing, and an admin does not learn that the page exists.
#[tokio::test]
async fn a_name_or_a_private_page_hides_nothing() {
    let state = instance().await;
    page(&state, "bob", "", "<p>front</p>", true).await;
    page(&state, "bob", "secret-plans", "<p>private</p>", false).await;
    for where_ in [
        "@bob".to_string(),
        "bob".into(),
        format!("bob@{COOP}"),
        format!("https://bob.{COOP}/p/secret-plans"),
        "https://elsewhere.example/x".into(),
    ] {
        report(&state, &where_).await;
    }
    assert_eq!(count(&state, "intimate_items").await, 0);
    assert_eq!(visit(&state, "bob", "/").await, StatusCode::OK);
    let mut root = on_coop(&state, Some("root"));
    for path in ["/admin/ticket/4", "/admin/safety"] {
        let body = root.get(path).await.body;
        assert!(!body.contains("secret-plans"), "{path}: {body}");
        assert!(
            body.contains("The machine found nothing here"),
            "{path}: {body}"
        );
    }
    assert!(
        alarms(&state)
            .iter()
            .all(|a| a.contains("Only a person can do it"))
    );
}

#[tokio::test]
async fn the_alarms_come_in_time_and_stop_with_a_decision() {
    let state = instance().await;
    page(&state, "bob", "", "<p>front</p>", true).await;
    report(&state, &format!("https://bob.{COOP}/")).await;
    let first = alarms(&state);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(
        first[0].contains("Report #1: 47 hours left")
            || first[0].contains("Report #1: 48 hours left"),
        "{first:?}"
    );
    assert!(first[0].contains("What it names is hidden"), "{first:?}");
    let remind = || n3xu5_web::apps::intimate::remind(&state);
    assert_eq!(remind().await.unwrap(), 0);
    let mut sent = 1;
    for hours in [12, 24, 36, 44] {
        later(&state, if hours == 44 { 8 } else { 12 }).await;
        assert_eq!(remind().await.unwrap(), 1, "at {hours} hours");
        assert_eq!(remind().await.unwrap(), 0, "one time only");
        sent += 1;
    }
    let all = alarms(&state);
    assert_eq!(all.len(), sent);
    assert!(
        all[4].contains("3 hours left") || all[4].contains("4 hours left"),
        "{all:?}"
    );
    for leak in [
        "bob", COOP, NAME, CONTACT, WORDS, "intimate", "image", "sexual",
    ] {
        assert!(
            all.iter().all(|a| !a.contains(leak)),
            "an alarm says {leak:?}: {all:?}"
        );
    }
    // A server that was off for two days sends one alarm, not four.
    report(&state, "https://elsewhere.example/x").await;
    later(&state, 50).await;
    assert_eq!(remind().await.unwrap(), 1);
    let queue = on_coop(&state, Some("root")).get("/admin").await.body;
    assert!(queue.contains("the 48 hours ended 2 hours ago"), "{queue}");

    page(&state, "alice", "", "<p>front</p>", true).await;
    report(&state, &format!("https://alice.{COOP}/")).await;
    decide(&state, 3, "removed", "").await;
    later(&state, 30).await;
    assert_eq!(remind().await.unwrap(), 0, "decided");
}

/// Nobody is there: at 36 hours the copies go too, with no job that must run.
#[tokio::test]
async fn without_a_decision_the_machine_keeps_the_promise() {
    let state = instance().await;
    let nude = photo(5);
    site(&state, "bob", "shop", &[("a.jpg", &nude)]).await;
    site(&state, "alice", "copy", &[("b.jpg", &nude)]).await;
    report(&state, &format!("https://shop.bob.{COOP}/a.jpg")).await;
    later(&state, 35).await;
    assert_eq!(visit(&state, "copy.alice", "/b.jpg").await, StatusCode::OK);
    later(&state, 2).await;
    assert_eq!(visit(&state, "copy.alice", "/b.jpg").await, GONE);
    let safety = on_coop(&state, Some("root"))
        .get("/admin/safety")
        .await
        .body;
    assert!(
        safety.contains("They wait for you: 1."),
        "still a person's to decide: {safety}"
    );
}

/// One liar cannot hide all of n3xu5 in a minute. What is over the limit waits 36 hours at most.
#[tokio::test]
async fn many_hidden_things_make_new_reports_wait() {
    let state = instance_with("[limits.abuse]\nmax_hidden_waiting = 2").await;
    for member in ["bob", "alice", "root"] {
        page(&state, member, "", "<p>front</p>", true).await;
        report(&state, &format!("https://{member}.{COOP}/")).await;
        report(&state, &format!("https://{member}.{COOP}/")).await;
    }
    assert_eq!(visit(&state, "alice", "/").await, GONE);
    assert_eq!(visit(&state, "root", "/").await, StatusCode::OK);
    assert!(
        alarms(&state)[4].contains("It is NOT hidden"),
        "{:?}",
        alarms(&state)
    );
    let ticket = on_coop(&state, Some("root"))
        .get("/admin/ticket/5")
        .await
        .body;
    assert!(ticket.contains("<strong>not hidden</strong>"), "{ticket}");
    later(&state, 36).await;
    assert_eq!(visit(&state, "root", "/").await, GONE);
    later(&state, -36).await;
    decide(&state, 5, "removed", "").await;
    assert_eq!(
        visit(&state, "root", "/").await,
        GONE,
        "a decision is at once"
    );
    // Showing one again does not undo another report of the same page.
    decide(&state, 1, "kept", "not-intimate").await;
    assert_eq!(visit(&state, "bob", "/").await, GONE);
    decide(&state, 2, "kept", "not-intimate").await;
    assert_eq!(visit(&state, "bob", "/").await, StatusCode::OK);
}

/// A child in the image: the page is held and kept too, as any report of child abuse, and a decision
/// here does not end that.
#[tokio::test]
async fn an_image_of_a_child_is_also_held() {
    let state = instance().await;
    page(&state, "bob", "", "<p>front</p>", true).await;
    let where_ = format!("https://bob.{COOP}/");
    let mut a = answers(&where_);
    a.push(("child", "yes"));
    on_coop(&state, None).post("/report/intimate", &a).await;
    assert_eq!(count(&state, "content_holds").await, 1);
    assert_eq!(alarms(&state).len(), 2, "{:?}", alarms(&state));
    decide(&state, 1, "kept", "not-found").await;
    assert_eq!(visit(&state, "bob", "/").await, GONE);
}

/// Who reported it stays with the ticket: no account on it, and no name where an admin has not opened it.
#[tokio::test]
async fn a_member_who_reports_is_not_named() {
    let state = instance().await;
    page(&state, "bob", "", "<p>front</p>", true).await;
    let where_ = format!("https://bob.{COOP}/");
    on_coop(&state, Some("alice"))
        .post("/report/intimate", &answers(&where_))
        .await;
    let db = state.db().await;
    let from: (Option<i64>, String) = sqlx::query_as(
        "SELECT t.user_id, m.author FROM tickets t JOIN ticket_messages m ON m.ticket_id = t.id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(from, (None, "guest".into()));
    assert_eq!(count(&state, "report_targets").await, 0);
    let mut root = on_coop(&state, Some("root"));
    for path in [
        "/admin",
        "/admin/ticket/1",
        "/admin/safety",
        "/admin/log",
        "/admin/members",
    ] {
        let body = root.get(path).await.body;
        for leak in [NAME, CONTACT, WORDS] {
            assert!(!body.contains(leak), "{path} says {leak}");
        }
    }
    let safety = root.get("/admin/safety").await.body;
    assert!(!safety.contains("bob"), "the count has no names: {safety}");
    let opened = root.post("/admin/ticket/1/open", &[]).await.body;
    for says in [
        NAME,
        CONTACT,
        WORDS,
        "I believe in good faith",
        "the person who reports",
    ] {
        assert!(opened.contains(says), "{says}: {opened}");
    }
}

#[tokio::test]
async fn the_count_stays_and_the_words_go() {
    let state = instance().await;
    let nude = photo(4);
    site(&state, "bob", "shop", &[("a.jpg", &nude), ("b.html", b"x")]).await;
    page(&state, "alice", "", "<p>front</p>", true).await;
    report(&state, &format!("https://shop.bob.{COOP}/a.jpg")).await;
    report(&state, &format!("https://alice.{COOP}/")).await;
    report(&state, &format!("https://alice.{COOP}/")).await;
    later(&state, 5).await;
    decide(&state, 1, "removed", "").await;
    decide(&state, 2, "kept", "not-intimate").await;
    let safety = on_coop(&state, Some("root"))
        .get("/admin/safety")
        .await
        .body;
    assert!(
        safety.contains("All: 3. Removed: 1. Shown again: 1. They wait for you: 1. Time to a decision: 5 hours in the middle, 5 hours at most."),
        "{safety}"
    );
    let db = state.db().await;
    sqlx::query("UPDATE tickets SET status = 'closed', updated_at = 0")
        .execute(&db)
        .await
        .unwrap();
    n3xu5_web::purge::keep_less(&db, &n3xu5_web::limits::Retention::default())
        .await
        .unwrap();
    let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM tickets")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(
        left,
        [3],
        "one that nobody has decided on stays, though it is closed"
    );
    assert_eq!(count(&state, "intimate_reports").await, 3);
    let named: Vec<i64> = sqlx::query_scalar("SELECT ticket_id FROM intimate_items ORDER BY 1")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(named, [1, 3], "what led to nothing is forgotten");
    assert_eq!(
        visit(&state, "shop.bob", "/a.jpg").await,
        GONE,
        "removed is removed"
    );
    // It can still be shown again, from the page with the count.
    let r = decide(&state, 1, "kept", "permitted").await;
    assert_eq!(r.location.as_deref(), Some("/admin/safety"));
    assert_eq!(visit(&state, "shop.bob", "/a.jpg").await, StatusCode::OK);
}

/// A file that says it is an image, but is a copy of somebody's page, must not take that page down.
#[tokio::test]
async fn a_false_image_blocks_nobody() {
    let state = instance().await;
    let html = format!("<h1>news</h1>{}", "x".repeat(3000));
    let css = "a{}".repeat(1000);
    let theirs: &[(&str, &[u8])] = &[("index.html", html.as_bytes()), ("s.css", css.as_bytes())];
    site(&state, "alice", "news", theirs).await;
    page(
        &state,
        "bob",
        "",
        &(inside(html.as_bytes()) + &inside(css.as_bytes())),
        true,
    )
    .await;
    site(
        &state,
        "bob",
        "trick",
        &[("a.png", html.as_bytes()), ("index.html", b"x")],
    )
    .await;
    report(
        &state,
        &format!("https://bob.{COOP}/ https://trick.bob.{COOP}/a.png"),
    )
    .await;
    assert_eq!(visit(&state, "bob", "/").await, GONE);
    assert_eq!(visit(&state, "trick.bob", "/").await, GONE);
    decide(&state, 1, "removed", "").await;
    for path in ["/", "/s.css"] {
        assert_eq!(
            visit(&state, "news.alice", path).await,
            StatusCode::OK,
            "{path}"
        );
    }
}

/// Many images in a page: with no decision, only the page goes. An admin sees who else has them.
#[tokio::test]
async fn copies_of_many_images_wait_for_a_person() {
    let state = instance().await;
    let (theirs, other) = (photo(1), photo(2));
    site(&state, "alice", "zine", &[("cover.jpg", &theirs)]).await;
    page(&state, "alice", "", &inside(&other), true).await;
    page(
        &state,
        "bob",
        "",
        &(inside(&theirs) + &inside(&other)),
        true,
    )
    .await;
    report(&state, &format!("https://bob.{COOP}/")).await;
    later(&state, 40).await;
    assert_eq!(visit(&state, "bob", "/").await, GONE);
    assert_eq!(
        visit(&state, "zine.alice", "/cover.jpg").await,
        StatusCode::OK
    );
    let ticket = on_coop(&state, Some("root"))
        .get("/admin/ticket/1")
        .await
        .body;
    assert!(
        ticket.contains("Images inside the page: 2. Other sites that have the same images: 1."),
        "{ticket}"
    );
    decide(&state, 1, "removed", "").await;
    assert_eq!(visit(&state, "zine.alice", "/cover.jpg").await, GONE);
    // The owner of a page with a copy is told.
    assert_eq!(visit(&state, "alice", "/").await, GONE);
    let account = on_coop(&state, Some("alice")).get("/account").await.body;
    assert!(account.contains("it is hidden after a report"), "{account}");
}

/// Dots that the address hides (`%2E`) do not make room for more than the page permits.
#[tokio::test]
async fn more_than_five_things_are_not_hidden_by_machine() {
    let state = instance().await;
    let mut where_ = String::new();
    for n in 0..6 {
        site(&state, "bob", &format!("s{n}"), &[("index.html", b"x")]).await;
        where_ += &format!("https://s{n}%2Ebob%2En3xu5%2Eart/x\n");
    }
    let r = report(&state, &where_).await;
    assert!(
        r.body.contains("did not hide the address now"),
        "{}",
        r.body
    );
    assert!(alarms(&state)[0].contains("It is NOT hidden"));
    later(&state, 47).await;
    assert_eq!(visit(&state, "s0.bob", "/").await, StatusCode::OK);
    decide(&state, 1, "removed", "").await;
    assert_eq!(visit(&state, "s5.bob", "/").await, GONE);
}

/// A new file at the address of a hidden image is hidden too, and so is each other address in the report.
#[tokio::test]
async fn each_address_in_the_report_stays_hidden() {
    let state = instance().await;
    let shop = site(
        &state,
        "bob",
        "shop",
        &[("a.jpg", &photo(1)), ("ok.html", b"ok")],
    )
    .await;
    report(&state, &format!("It is at https://shop.bob.{COOP}/a.jpg.")).await;
    assert_eq!(
        visit(&state, "shop.bob", "/a.jpg").await,
        GONE,
        "the full stop is not in the address"
    );
    assert_eq!(visit(&state, "shop.bob", "/ok.html").await, StatusCode::OK);
    let db = state.db().await;
    let sha = sha(b"ok");
    sqlx::query("UPDATE site_files SET sha256 = ? WHERE path = 'a.jpg'")
        .bind(&sha)
        .execute(&db)
        .await
        .unwrap();
    // As a new version does, so that the server does not use its list from before.
    sqlx::query("UPDATE site_versions SET live_from = 5 WHERE site_id = ?")
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(visit(&state, "shop.bob", "/a.jpg").await, GONE);
    report(
        &state,
        &format!("https://shop.bob.{COOP}/a.jpg https://shop.bob.{COOP}/gallery"),
    )
    .await;
    assert_eq!(
        visit(&state, "shop.bob", "/ok.html").await,
        GONE,
        "the gallery is on the site"
    );
}

/// A guess at the name of a site that is not published shows nothing.
#[tokio::test]
async fn a_report_does_not_show_that_a_site_exists() {
    let state = instance().await;
    let id = site(&state, "bob", "plans", &[("index.html", b"x")]).await;
    let db = state.db().await;
    sqlx::query("UPDATE sites SET live_version = NULL WHERE id = ?")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    report(&state, &format!("https://plans.bob.{COOP}/")).await;
    assert_eq!(visit(&state, "plans.bob", "/").await, StatusCode::NOT_FOUND);
    assert_eq!(count(&state, "intimate_items").await, 0);
}

/// A page that its owner shares with members only: a member who can read it can report it.
#[tokio::test]
async fn a_page_for_members_is_hidden_for_a_reader_and_not_for_a_guess() {
    let state = instance().await;
    page(&state, "bob", "club", "<p>club</p>", false).await;
    let where_ = format!("https://{COOP}/share/read/bob/club");
    let db = state.db().await;
    report(&state, &where_).await;
    on_coop(&state, Some("alice"))
        .post("/report/intimate", &answers(&where_))
        .await;
    assert_eq!(
        count(&state, "intimate_items").await,
        0,
        "neither of them can read it"
    );
    sqlx::query(
        "INSERT INTO shares (object_kind, object_id, grantee, role)
         SELECT 'page', id || ':club', 'members', 'read' FROM users WHERE handle = 'bob'",
    )
    .execute(&db)
    .await
    .unwrap();
    let mut alice = on_coop(&state, Some("alice"));
    assert_eq!(
        alice.get("/share/read/bob/club").await.status,
        StatusCode::OK
    );
    alice.post("/report/intimate", &answers(&where_)).await;
    assert_eq!(alice.get("/share/read/bob/club").await.status, GONE);
}

/// The sender can be signed in when they answer on their link. The ticket still names no account.
#[tokio::test]
async fn an_answer_on_the_link_names_no_account() {
    let state = instance().await;
    let r = report(&state, "https://elsewhere.example/x").await;
    let link = cap(&r.body, r#"href="(/support/t/[^"]+)""#);
    let r = on_coop(&state, Some("alice"))
        .post(&format!("{link}/reply"), &[("body", "one more thing")])
        .await;
    assert!(r.body.contains("one more thing"), "{}", r.body);
    let from: Vec<String> = sqlx::query_scalar("SELECT author FROM ticket_messages")
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    assert_eq!(from, ["guest", "guest"]);
}

/// With a real file and many connections, as on the server: each ticket has its 48 hours and its alarm.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_reports_at_the_same_time_are_all_complete() {
    let state = instance().await;
    let disk = on_disk::on_disk("", "", "").await;
    state.0.live.write().await.db = disk.state.db().await;
    let all: Vec<_> = (0..60)
        .map(|_| {
            let state = state.clone();
            tokio::spawn(async move { report(&state, "https://elsewhere.example/x").await })
        })
        .collect();
    for one in all {
        one.await.unwrap();
    }
    for table in ["tickets", "intimate_reports"] {
        assert_eq!(count(&state, table).await, 60, "{table}");
    }
    assert_eq!(alarms(&state).len(), 60);
}

// ── what the owner hears ─────────────────────────────────────────────────────────────────

/// The notices on a member's account page, the newest first.
async fn notices(state: &AppState, member: &str) -> Vec<String> {
    let body = on_coop(state, Some(member)).get("/account").await.body;
    let Some((_, rest)) = body.split_once("<h2 id=\"notices\">") else {
        return Vec::new();
    };
    let list = rest.split_once("</ul>").unwrap().0;
    list.split("<li>").skip(1).map(str::to_string).collect()
}

fn letters(state: &AppState) -> Vec<n3xu5_web::mailer::Message> {
    state.0.mailer.outbox().clone()
}

#[tokio::test]
async fn the_owner_hears_each_step_once_and_never_who_reported() {
    let state = instance_with(
        "[mail_bridge]\npublic_key = \"11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=\"\nrole_addresses = [\"abuse\"]",
    )
    .await;
    page(&state, "bob", "zine", "<p>mine</p>", true).await;
    let hub = on_coop(&state, Some("bob")).get("/sso").await;
    assert!(!hub.body.contains("notice"), "{}", hub.body);
    report(&state, "https://bob.n3xu5.art/p/zine").await;

    // The start page says that there is one, until they read it.
    let hub = on_coop(&state, Some("bob")).get("/sso").await;
    assert!(hub.body.contains("There is a notice for you"));
    let first = notices(&state, "bob").await;
    assert_eq!(first.len(), 1, "{first:?}");
    for words in [
        "Your page <strong>zine</strong> is hidden",
        "Our machine",
        "did not permit them",
    ] {
        assert!(first[0].contains(words), "{words}: {first:?}");
    }
    let hub = on_coop(&state, Some("bob")).get("/sso").await;
    assert!(!hub.body.contains("There is a notice for you"));

    // The letter names no page, no rule and no link: it goes through the servers of other companies.
    let sent = letters(&state);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].to, "bob@n3xu5.art");
    assert_eq!(sent[0].from, None, "moderation@ receives nothing yet");
    assert!(sent[0].text.contains("Do not answer this letter"));
    for private in ["zine", "://", "image", "hidden", NAME, CONTACT, WORDS] {
        assert!(!sent[0].text.contains(private), "{private}");
    }

    // Nothing changed, so nobody hears it again.
    assert_eq!(n3xu5_web::apps::notices::tell(&state).await.unwrap(), 0);
    decide(&state, 1, "removed", "").await;
    decide(&state, 1, "removed", "").await;
    decide(&state, 1, "kept", "permitted").await;
    let all = notices(&state, "bob").await;
    assert_eq!(all.len(), 3, "{all:?}");
    assert!(all[0].contains("is shown again"), "{all:?}");
    assert!(all[1].contains("is removed") && all[1].contains("An admin decided"));
    for private in [NAME, CONTACT, WORDS, "root"] {
        assert!(!all.concat().contains(private), "{private}");
    }
    assert!(notices(&state, "alice").await.is_empty());
    assert_eq!(letters(&state).len(), 3);
}

#[tokio::test]
async fn an_image_of_a_site_is_named_by_its_address() {
    let state = instance().await;
    let one = photo(1);
    site(
        &state,
        "bob",
        "shop",
        &[("index.html", b"<p>hi</p>"), ("a/1.gif", &one)],
    )
    .await;
    report(&state, "https://shop.bob.n3xu5.art/a/1.gif").await;
    let list = notices(&state, "bob").await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(
        list[0].contains("<strong>a/1.gif</strong> on your site <strong>shop</strong> is hidden"),
        "{list:?}"
    );
    // With no mail set up, the notice stands all the same.
    assert!(letters(&state).is_empty());
}

#[tokio::test]
async fn nobody_is_warned_when_a_child_is_possibly_in_the_image() {
    let state = instance().await;
    page(&state, "bob", "zine", "<p>1</p>", true).await;
    page(&state, "bob", "two", "<p>2</p>", true).await;
    let mut form = answers("https://bob.n3xu5.art/p/zine");
    form.push(("child", "yes"));
    on_coop(&state, None).post("/report/intimate", &form).await;
    assert_eq!(visit(&state, "bob", "/p/zine").await, GONE);
    // The box is ticked for the admin.
    let ticket = on_coop(&state, Some("root")).get("/admin/ticket/1").await;
    assert!(
        ticket.body.contains("value=\"1\" checked"),
        "{}",
        ticket.body
    );
    // An admin who takes the tick away tells the owner, but not while the page is held.
    decide(&state, 1, "removed", "").await;
    assert!(notices(&state, "bob").await.is_empty());

    // An admin finds a child in a different report.
    report(&state, "https://bob.n3xu5.art/p/two").await;
    assert_eq!(notices(&state, "bob").await.len(), 1);
    on_coop(&state, Some("root"))
        .post("/admin/intimate/2", &[("do", "removed"), ("quiet", "1")])
        .await;
    assert_eq!(
        notices(&state, "bob").await.len(),
        1,
        "nothing about the decision"
    );
}

#[tokio::test]
async fn what_the_owner_deleted_needs_no_notice_and_old_notices_go() {
    let state = instance().await;
    page(&state, "bob", "zine", "<p>1</p>", true).await;
    report(&state, "https://bob.n3xu5.art/p/zine").await;
    on_coop(&state, Some("bob"))
        .post("/account/page/delete", &[("slug", "zine")])
        .await;
    decide(&state, 1, "removed", "").await;
    assert_eq!(notices(&state, "bob").await.len(), 1);

    let db = state.db().await;
    let keep = n3xu5_web::limits::Retention::default();
    let old = "UPDATE notices SET at = at - 181 * 86400";
    page(&state, "bob", "two", "<p>1</p>", true).await;
    report(&state, "https://bob.n3xu5.art/p/two").await;
    decide(&state, 2, "removed", "").await;
    sqlx::query(old).execute(&db).await.unwrap();
    n3xu5_web::purge::keep_less(&db, &keep).await.unwrap();
    // The last word about what is hidden still stands, so that nobody hears it again.
    let left = notices(&state, "bob").await;
    assert!(
        left.iter()
            .any(|n| n.contains("two") && n.contains("is removed")),
        "{left:?}"
    );
    assert!(
        !left
            .iter()
            .any(|n| n.contains("two") && n.contains("is hidden")),
        "{left:?}"
    );
    assert_eq!(n3xu5_web::apps::notices::tell(&state).await.unwrap(), 0);
}

#[tokio::test]
async fn the_rules_that_an_admin_can_name_are_the_words_of_the_terms() {
    let state = instance().await;
    page(&state, "bob", "zine", "<p>1</p>", true).await;
    let mut guest = on_coop(&state, None);
    guest
        .post(
            "/report",
            &[("kind", "spam"), ("where", "https://bob.n3xu5.art/p/zine")],
        )
        .await;
    let mut root = on_coop(&state, Some("root"));
    let ticket = root.get("/admin/ticket/1").await.body;
    let terms = guest.get("/terms").await.body.replace('\n', " ");
    let rules: Vec<(String, String)> =
        regex::Regex::new("<option value=\"([a-z]+)\">([^<]+)</option>")
            .unwrap()
            .captures_iter(
                ticket
                    .split_once("name=\"rule\"")
                    .unwrap()
                    .1
                    .split_once("</select>")
                    .unwrap()
                    .0,
            )
            .map(|c| (c[1].to_string(), c[2].to_string()))
            .collect();
    assert_eq!(rules.len(), 8);
    for (k, words) in &rules[1..7] {
        assert!(terms.contains(words.as_str()), "{k}: {words}");
    }

    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let what = format!("{bob}:zine");
    // First it is hidden, and later the admin knows the rule.
    root.post(
        "/admin/ticket/1/hide",
        &[("what", &what), ("rule", "check")],
    )
    .await;
    let list = notices(&state, "bob").await;
    assert!(
        list[0].contains("We did not decide yet") && list[0].contains("An admin did this"),
        "{list:?}"
    );
    let ticket = root.get("/admin/ticket/1").await.body;
    assert!(ticket.contains("send the rule"), "{ticket}");
    root.post("/admin/ticket/1/hide", &[("what", &what), ("rule", "spam")])
        .await;
    let list = notices(&state, "bob").await;
    assert_eq!(list.len(), 2, "{list:?}");
    assert!(list[0].contains("Harassing or threatening"), "{list:?}");
    root.post("/admin/safety", &[("show", &what)]).await;
    assert!(notices(&state, "bob").await[0].contains("is shown again"));

    // A report about a child: no notice, whatever the form says.
    guest
        .post(
            "/report",
            &[
                ("kind", "child-abuse"),
                ("where", "https://bob.n3xu5.art/p/zine"),
            ],
        )
        .await;
    root.post("/admin/ticket/2/hide", &[("what", &what), ("rule", "spam")])
        .await;
    assert_eq!(notices(&state, "bob").await.len(), 3);
}

/// A report with one box more: "child" or "danger".
async fn report_with(state: &AppState, where_: &str, box_: &'static str) -> i64 {
    let mut form = answers(where_);
    form.push((box_, "yes"));
    let r = on_coop(state, None).post("/report/intimate", &form).await;
    assert!(r.body.contains("we have your report"), "{}", r.body);
    sqlx::query_scalar("SELECT MAX(ticket_id) FROM intimate_reports")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn child_report(state: &AppState, where_: &str) -> i64 {
    on_coop(state, None)
        .post("/report", &[("kind", "child-abuse"), ("where", where_)])
        .await;
    sqlx::query_scalar("SELECT MAX(id) FROM tickets")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

async fn sql(state: &AppState, q: &'static str) {
    sqlx::raw_sql(q).execute(&state.db().await).await.unwrap();
    n3xu5_web::apps::notices::tell(state).await.unwrap();
}

async fn close(state: &AppState, ticket: i64, result: &str) {
    let r = on_coop(state, Some("root"))
        .post(
            &format!("/admin/ticket/{ticket}/status"),
            &[("status", "closed"), ("result", result)],
        )
        .await;
    assert!(
        r.status.is_success() || r.status.is_redirection(),
        "{}",
        r.body
    );
    let has: String = sqlx::query_scalar("SELECT result FROM report_results WHERE ticket_id = ?")
        .bind(ticket)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(has, result);
}

#[tokio::test]
async fn a_report_can_ask_for_no_notice_because_of_danger() {
    let state = instance().await;
    for p in ["zine", "two"] {
        page(&state, "bob", p, "<p>1</p>", true).await;
    }
    let form = on_coop(&state, None).get("/report/intimate").await.body;
    assert!(form.contains("can still see that it is hidden."), "{form}");
    let id = report_with(&state, "https://bob.n3xu5.art/p/zine", "danger").await;
    assert_eq!(visit(&state, "bob", "/p/zine").await, GONE);
    // No other report about the same page tells them either, and no decision does.
    report(&state, "https://bob.n3xu5.art/p/zine").await;
    let ticket = on_coop(&state, Some("root"))
        .get(&format!("/admin/ticket/{id}"))
        .await;
    assert!(
        ticket
            .body
            .contains("can put the person in the image in danger. If the owner asks")
    );
    for (what, why) in [("removed", ""), ("kept", "permitted")] {
        on_coop(&state, Some("root"))
            .post(
                &format!("/admin/intimate/{id}"),
                &[("do", what), ("why", why), ("quiet", "1")],
            )
            .await;
    }
    decide(&state, 2, "kept", "permitted").await;
    assert_eq!(visit(&state, "bob", "/p/zine").await, StatusCode::OK);
    // After the ticket is deleted, nothing comes late.
    sql(&state, "DELETE FROM tickets; DELETE FROM intimate_items").await;
    assert!(notices(&state, "bob").await.is_empty());
    assert!(letters(&state).is_empty());
    let sso = on_coop(&state, Some("bob")).get("/sso").await.body;
    assert!(!sso.contains("There is a notice for you"), "{sso}");
    let export = "SELECT COUNT(*) FROM notices WHERE NOT silent";
    let loud: i64 = sqlx::query_scalar(export)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(loud, 0);

    // If an admin takes the tick away, the owner hears how it is now.
    let id = report_with(&state, "https://bob.n3xu5.art/p/two", "danger").await;
    decide(&state, id, "removed", "").await;
    let list = notices(&state, "bob").await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(
        list[0].contains("two") && list[0].contains("is removed"),
        "{list:?}"
    );
}

/// The second review of 2026-12-31, points 2 and 3: a report that names only the member, and a ticket that is deleted.
#[tokio::test]
async fn the_danger_box_holds_without_an_item_and_after_the_ticket() {
    let state = instance().await;
    page(&state, "bob", "zine", "<p>1</p>", true).await;
    page(&state, "alice", "zine", "<p>1</p>", true).await;
    for (who, where_) in [("bob", "bob"), ("alice", "https://alice.n3xu5.art/p/zine")] {
        let id = report_with(&state, where_, "danger").await;
        let quiet = [("do", "kept"), ("why", "permitted"), ("quiet", "1")];
        on_coop(&state, Some("root"))
            .post(&format!("/admin/intimate/{id}"), &quiet)
            .await;
        close(&state, id, "mistake").await;
        sql(
            &state,
            "UPDATE tickets SET updated_at = 0, status = 'closed'",
        )
        .await;
        n3xu5_web::purge::keep_less(&state.db().await, &Default::default())
            .await
            .unwrap();
        assert_eq!(count(&state, "tickets").await, 0);
        let page = format!("https://{who}.n3xu5.art/p/zine");
        report(&state, &page).await;
        assert!(notices(&state, who).await.is_empty(), "{who}");
        // An admin can still take the tick away.
        decide(&state, id, "kept", "permitted").await;
        let list = notices(&state, who).await;
        assert!(list.len() == 1 && list[0].contains("is hidden"), "{list:?}");
        sql(
            &state,
            "UPDATE intimate_reports SET decision = 'kept', why = 'permitted', decided_at = 1",
        )
        .await;
    }
}

/// The third review of 2026-12-31: an admin can end a silence, and nothing else changes.
#[tokio::test]
async fn an_admin_ends_a_silence_and_the_decision_stays() {
    let state = instance().await;
    page(&state, "bob", "zine", "<p>1</p>", true).await;
    let id = report_with(&state, "https://bob.n3xu5.art/p/zine", "danger").await;
    let mut root = on_coop(&state, Some("root"));
    let to = format!("/admin/intimate/{id}");
    root.post(&to, &[("do", "kept"), ("why", "permitted"), ("quiet", "1")])
        .await;
    // Hidden by hand, from this ticket: it is quiet only while the report is.
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    root.post(
        &format!("/admin/ticket/{id}/hide"),
        &[("what", &format!("{bob}:zine"))],
    )
    .await;
    assert_eq!(visit(&state, "bob", "/p/zine").await, GONE);
    assert!(notices(&state, "bob").await.is_empty());
    let ticket = root.get(&format!("/admin/ticket/{id}")).await.body;
    assert!(ticket.contains("value=\"notice\""), "{ticket}");
    root.post(&to, &[("do", "notice")]).await;
    let decision: String = sqlx::query_scalar("SELECT decision FROM intimate_reports")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(decision, "kept");
    let list = notices(&state, "bob").await;
    assert!(list.len() == 1 && list[0].contains("is hidden"), "{list:?}");
}

/// The same review: a page that is not public names its member too, and the silence is about the page only.
#[tokio::test]
async fn a_quiet_report_about_a_page_for_members_is_not_about_all_of_the_member() {
    let state = instance().await;
    for p in ["club", "zine"] {
        page(&state, "bob", p, "<p>1</p>", true).await;
    }
    let id = report_with(&state, "https://bob.n3xu5.art/p/club", "danger").await;
    sqlx::query("INSERT INTO report_names (ticket_id, user_id, slug) SELECT ?, id, '*' FROM users WHERE handle = 'bob'")
        .bind(id)
        .execute(&state.db().await)
        .await
        .unwrap();
    report(&state, "https://bob.n3xu5.art/p/club").await;
    assert!(notices(&state, "bob").await.is_empty());
    report(&state, "https://bob.n3xu5.art/p/zine").await;
    let list = notices(&state, "bob").await;
    assert!(list.len() == 1 && list[0].contains("zine"), "{list:?}");
}

/// The second review, point 4: a usual report that was a mistake does not end the silence of a different one.
#[tokio::test]
async fn a_usual_mistake_does_not_end_a_silence() {
    let state = instance().await;
    page(&state, "bob", "zine", "<p>1</p>", true).await;
    for where_ in ["https://bob.n3xu5.art/p/zine", "bob"] {
        on_coop(&state, None)
            .post("/report", &[("kind", "spam"), ("where", where_)])
            .await;
    }
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let what = format!("{bob}:zine");
    let mut root = on_coop(&state, Some("root"));
    for rule in ["check", "none"] {
        root.post(
            "/admin/ticket/1/hide",
            &[("what", what.as_str()), ("rule", rule)],
        )
        .await;
    }
    root.post("/admin/safety", &[("show", &what)]).await;
    let before = notices(&state, "bob").await;
    close(&state, 2, "mistake").await;
    assert_eq!(notices(&state, "bob").await, before);
}

/// The review of 2026-12-31, point 2: a report about a child that holds nothing, or whose hold is lifted.
#[tokio::test]
async fn a_report_about_a_child_stops_the_notices_of_all_other_reports() {
    let state = instance().await;
    sql(&state, "UPDATE users SET max_project_pages = 20").await;
    for p in ["a", "b", "c", "d", "e", "f", "g"] {
        page(&state, "bob", p, "<p>1</p>", true).await;
        page(&state, "alice", p, "<p>1</p>", true).await;
    }
    // More things than one report can hold.
    let many: String = ["a", "b", "c", "d", "e", "f"]
        .map(|p| format!("https://bob.n3xu5.art/p/{p} "))
        .concat();
    child_report(&state, &many).await;
    assert_eq!(count(&state, "content_holds").await, 0);
    report(&state, "https://bob.n3xu5.art/p/a").await;
    assert_eq!(visit(&state, "bob", "/p/a").await, GONE);
    assert!(notices(&state, "bob").await.is_empty());

    // A hold that an admin lifts. The report stays, until an admin says that it was wrong.
    let child = child_report(&state, "https://alice.n3xu5.art/p/a").await;
    report(&state, "https://alice.n3xu5.art/p/a").await;
    let hold: i64 = sqlx::query_scalar("SELECT MAX(id) FROM content_holds")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    on_coop(&state, Some("root"))
        .post("/admin/safety", &[("lift", &hold.to_string())])
        .await;
    let held = "SELECT COUNT(*) FROM content_holds WHERE lifted_at IS NULL";
    let held: i64 = sqlx::query_scalar(held)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(held, 0);
    assert!(notices(&state, "alice").await.is_empty());
    close(&state, child, "unknown").await;
    assert!(notices(&state, "alice").await.is_empty());
    close(&state, child, "false").await;
    let list = notices(&state, "alice").await;
    assert!(list.len() == 1 && list[0].contains("is hidden"), "{list:?}");

    // A report that names only the member: nothing of theirs.
    child_report(&state, "root").await;
    page(&state, "root", "a", "<p>1</p>", true).await;
    report(&state, "https://root.n3xu5.art/p/a").await;
    assert!(notices(&state, "root").await.is_empty());
}

#[tokio::test]
async fn a_copy_of_the_image_in_a_quiet_report_is_quiet_too() {
    let state = instance().await;
    let same = photo(7);
    site(&state, "bob", "one", &[("x.gif", &same)]).await;
    site(&state, "bob", "two", &[("y.gif", &same)]).await;
    site(&state, "alice", "three", &[("z.gif", &same)]).await;
    report_with(&state, "https://one.bob.n3xu5.art/x.gif", "child").await;
    report(&state, "https://two.bob.n3xu5.art/y.gif").await;
    report(&state, "https://three.alice.n3xu5.art/z.gif").await;
    assert!(notices(&state, "bob").await.is_empty());
    assert!(notices(&state, "alice").await.is_empty());
    // When the reason ends, each owner hears of their own copy.
    decide(&state, 1, "removed", "").await;
    for who in ["bob", "alice"] {
        let list = notices(&state, who).await;
        assert!(!list.is_empty(), "{who}");
    }
}

/// Point 1: the number of a deleted site belongs to the next site, also of a different member.
#[tokio::test]
async fn a_new_site_with_an_old_number_gets_its_own_notices() {
    let state = instance().await;
    let old = site(&state, "bob", "shop", &[("index.html", b"<p>hi</p>")]).await;
    report(&state, "https://shop.bob.n3xu5.art/").await;
    decide(&state, 1, "removed", "").await;
    sql(
        &state,
        "UPDATE sites SET live_version = NULL; DELETE FROM sites",
    )
    .await;
    let new = site(
        &state,
        "alice",
        "secret-draft",
        &[("index.html", b"<p>hi</p>")],
    )
    .await;
    assert_eq!(new, old, "the number is used again");
    assert_eq!(n3xu5_web::apps::notices::tell(&state).await.unwrap(), 0);
    let bob = notices(&state, "bob").await;
    assert_eq!(bob.len(), 2, "{bob:?}");
    assert!(
        bob.iter()
            .all(|n| n.contains("Your site <strong>shop</strong>")),
        "{bob:?}"
    );
    // The old report cannot hide the new site.
    let ticket = on_coop(&state, Some("root"))
        .get("/admin/ticket/1")
        .await
        .body;
    assert!(!ticket.contains(&format!("site #{new}")), "{ticket}");

    report(&state, "https://secret-draft.alice.n3xu5.art/").await;
    let alice = notices(&state, "alice").await;
    assert!(
        alice.len() == 1 && alice[0].contains("is hidden"),
        "{alice:?}"
    );
}

/// Point 4: "shown again" is true, or nobody says it.
#[tokio::test]
async fn nobody_reads_that_a_thing_is_shown_while_it_is_not() {
    let state = instance().await;
    let same = photo(9);
    site(
        &state,
        "bob",
        "shop",
        &[
            ("index.html", b"<p>hi</p>"),
            ("x.gif", &same),
            ("y.gif", &same),
        ],
    )
    .await;
    report(&state, "https://shop.bob.n3xu5.art/x.gif").await;
    report(&state, "https://shop.bob.n3xu5.art/y.gif").await;
    decide(&state, 1, "removed", "").await;
    decide(&state, 2, "kept", "permitted").await;
    assert_eq!(visit(&state, "shop.bob", "/y.gif").await, GONE);
    let said = notices(&state, "bob").await.concat();
    assert!(!said.contains("shown again"), "{said}");
    // When the reason ends, the notice comes.
    decide(&state, 1, "kept", "permitted").await;
    let said = notices(&state, "bob").await.concat();
    assert_eq!(said.matches("shown again").count(), 2, "{said}");

    // A page with a copy of a removed image in it.
    page(&state, "alice", "album", &inside(&same), true).await;
    report(&state, "https://alice.n3xu5.art/p/album").await;
    report(&state, "https://shop.bob.n3xu5.art/x.gif").await;
    decide(&state, 4, "removed", "").await;
    decide(&state, 3, "kept", "permitted").await;
    assert_eq!(visit(&state, "alice", "/p/album").await, GONE);
    let said = notices(&state, "alice").await.concat();
    assert!(!said.contains("shown again"), "{said}");
}

/// Point 3: what an admin did quietly stays so.
#[tokio::test]
async fn the_quiet_choice_of_an_admin_stays() {
    let state = instance().await;
    page(&state, "bob", "zine", "<p>1</p>", true).await;
    for _ in 0..2 {
        on_coop(&state, None)
            .post(
                "/report",
                &[("kind", "spam"), ("where", "https://bob.n3xu5.art/p/zine")],
            )
            .await;
    }
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let what = format!("{bob}:zine");
    let mut root = on_coop(&state, Some("root"));
    for (ticket, rule) in [(1, "check"), (1, "none"), (2, "spam")] {
        root.post(
            &format!("/admin/ticket/{ticket}/hide"),
            &[("what", &what), ("rule", rule)],
        )
        .await;
    }
    root.post("/admin/safety", &[("show", &what)]).await;
    assert_eq!(visit(&state, "bob", "/p/zine").await, StatusCode::OK);
    let list = notices(&state, "bob").await;
    assert!(
        list.len() == 1 && list[0].contains("We did not decide yet"),
        "{list:?}"
    );
}

/// Point 6: a letter goes only to the member it is for, and `moderation@` signs it only if somebody reads the answers.
#[tokio::test]
async fn a_letter_goes_to_its_member_only() {
    let state = instance_with(
        "[mail_bridge]\npublic_key = \"11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=\"\nrole_addresses = [\"*\"]",
    )
    .await;
    for p in ["one", "two", "three"] {
        page(&state, "bob", p, "<p>1</p>", true).await;
    }
    report(&state, "https://bob.n3xu5.art/p/one").await;
    assert_eq!(letters(&state)[0].from, None, "nobody holds that inbox");
    let db = state.db().await;
    n3xu5_web::role_mail::set_holder(&db, "root", "safety", Some(false))
        .await
        .unwrap();
    report(&state, "https://bob.n3xu5.art/p/two").await;
    let two = letters(&state)[1].clone();
    assert_eq!(two.from.as_deref(), Some("moderation@n3xu5.art"));
    assert!(two.text.contains("You can answer this letter"));
    sqlx::query("INSERT INTO crew_emails (address, user_id, forward_to) SELECT 'bob@n3xu5.art', id, 'x@example.org' FROM users WHERE handle = 'alice'")
        .execute(&db)
        .await
        .unwrap();
    report(&state, "https://bob.n3xu5.art/p/three").await;
    assert_eq!(
        letters(&state).len(),
        2,
        "this address is of a different member now"
    );
    assert_eq!(notices(&state, "bob").await.len(), 3);
}
