//! What an admin can't see (Nova, 2026-12-24: "I want user data to be as inaccessible as possible
//! to me"; docs/design/OPERATOR-BLIND.md). One mark is planted in every place members' own words
//! and secrets are kept, then an admin walks every page and API this server has, with every small
//! number and name in its address. A new admin page that shows any of it fails here.

mod common;

use axum::body::to_bytes;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;
use tower::ServiceExt;

const MESSAGE_MAX: usize = n3xu5_core::policy::GUEST_MESSAGE_MAX;

/// Planted as `mark-<where>`.
const MARK: &str = "mark-";

fn on_coop(state: &AppState, session: Option<&str>) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    if let Some(s) = session {
        c.jar.insert("n3xu5_session".into(), s.into());
    }
    c
}

/// Everything here is bob's or alice's; `root`, the admin, is on none of it.
async fn plant(state: &AppState) {
    sqlx::raw_sql(
        "UPDATE users SET time_zone = 'mark-zone', udk_wrapped = 'mark-udk', udk_pass_wrapped = 'mark-udk-pass',
                data_privkey_wrapped = 'mark-mail-key', webauthn_id = 'mark-webauthn' WHERE handle = 'bob';
         INSERT INTO projects (id, name) SELECT 'me:' || id, 'bob' FROM users WHERE handle = 'bob';
         INSERT INTO events (id, project, title, descr, location, starts_at, uid, created_by, visibility)
           SELECT 1, 'me:' || id, 'mark-event', 'mark-event-words', 'mark-place', unixepoch() + 3600, 'u1', id, 'crew'
             FROM users WHERE handle = 'bob';
         INSERT INTO calendar_shares (event_id, shared_by, shared_with)
           SELECT 1, b.id, a.id FROM users a, users b WHERE a.handle = 'alice' AND b.handle = 'bob';
         INSERT INTO sealed_events (user_id, body) SELECT id, 'mark-sealed-event' FROM users WHERE handle = 'bob';
         INSERT INTO sealed_records (user_id, name, key_no, body) SELECT id, 'podcasts-library', 1, 'mark-podcasts' FROM users WHERE handle = 'bob';
         INSERT INTO mail_objects (id, user_id, r2_key, enc_meta, received_at)
           SELECT 7000, id, 'x/5', 'mark-mail', 1793000000 FROM users WHERE handle = 'bob';
         INSERT INTO user_files (id, user_id, r2_key, name_ct, size)
           SELECT 1, id, 'x/1', 'mark-file', 1 FROM users WHERE handle = 'bob';
         INSERT INTO user_files (id, user_id, r2_key, name_ct, size, deleted_at)
           SELECT 2, id, 'x/2', 'mark-binned-file', 1, unixepoch() FROM users WHERE handle = 'bob';
         INSERT INTO drive_folders (id, user_id, name_ct) SELECT 1, id, 'mark-folder' FROM users WHERE handle = 'bob';
         INSERT INTO groups (id, kind, owner_id, name_ct)
           SELECT 1, 'shared', id, 'mark-shared' FROM users WHERE handle = 'bob';
         INSERT INTO groups (id, kind, owner_id, name_ct)
           SELECT 2, 'board', id, 'mark-board' FROM users WHERE handle = 'bob';
         INSERT INTO key_group_members (group_id, user_id, role)
           SELECT g.id, u.id, 'owner' FROM users u, groups g WHERE u.handle = 'bob';
         INSERT INTO group_keys (group_id, version, user_id, wrapped)
           SELECT g.id, 1, u.id, 'mark-group-key' FROM users u, groups g WHERE u.handle = 'bob';
         INSERT INTO group_files (id, group_id, key_version, r2_key, name_ct, size) VALUES (1, 1, 1, 'x/3', 'mark-group-file', 1);
         INSERT INTO group_posts (id, group_id, key_version, body_ct) VALUES (1, 2, 1, 'mark-post');
         INSERT INTO user_pages (user_id, slug, title, r2_key, published)
           SELECT id, 'unpublished', 'mark-page', 'x/4', 0 FROM users WHERE handle = 'bob';
         INSERT INTO sites (id, host_user, name) SELECT 1, id, 'mark-site' FROM users WHERE handle = 'bob';
         INSERT INTO site_people (site_id, user_id, role, accepted_at) SELECT 1, id, 'owner', 1 FROM users WHERE handle = 'bob';
         INSERT INTO site_versions (id, site_id, label, state) VALUES (1, 1, 'mark-draft', 'draft');
         INSERT INTO site_notes (id, site_id, version_id, body) VALUES (1, 1, 1, '{\"general\":\"mark-note\"}');
         INSERT INTO site_uploads (id, site_id, version_id, note_id, key, name, size, store_key)
           VALUES (1, 1, 1, 1, 'mark-upload-key', 'mark-upload', 1, 'x/6');
         INSERT INTO user_factors (user_id, method, label, secret_sealed, confirmed)
           SELECT id, 'totp', 'mark-factor', CAST('mark-sealed' AS BLOB), 1 FROM users WHERE handle = 'bob';
         INSERT INTO role_mail (id, msg_key, address, sender, subject, received_at, body)
           VALUES (1, 'mark-role-key', 'abuse@n3xu5.art', 'mark-role-sender', 'mark-role-subject', unixepoch(), 'mark-role-words');
         INSERT INTO tickets (id, token, user_id, contact, subject)
           SELECT 1, 'mark-link', id, 'mark-contact', 'mark-subject' FROM users WHERE handle = 'bob';
         INSERT INTO ticket_messages (ticket_id, author, body) VALUES (1, 'bob', 'mark-words');
         INSERT INTO tickets (id, token, user_id, contact, subject)
           SELECT 2, 'mark-link-2', id, 'mark-contact', 'abuse report: spam' FROM users WHERE handle = 'alice';
         INSERT INTO ticket_messages (ticket_id, author, body)
           VALUES (2, 'alice', 'kind: spam' || char(10) || 'where: @bob' || char(10) || char(10) || 'mark-report');
         INSERT INTO report_targets (ticket_id, user_id, reporter_id)
           SELECT 2, b.id, a.id FROM users a, users b WHERE a.handle = 'alice' AND b.handle = 'bob';
         INSERT INTO report_names (ticket_id, user_id, slug)
           SELECT 2, id, '*' FROM users WHERE handle = 'bob';
         INSERT INTO sneakernet_mailboxes (mailbox, user_id, added_at)
           SELECT 'markmarkmarkmarkmarkmailbx', id, 0 FROM users WHERE handle = 'bob';",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
}

/// Every address to try: each GET route in `docs/ROUTES-RS.md` (which CI holds to the code), its
/// parameters filled with every value that could mean something.
fn addresses() -> Vec<String> {
    let routes = std::fs::read_to_string(format!("{ROOT}/docs/ROUTES-RS.md")).unwrap();
    let row = regex::Regex::new(r"(?m)^\| (?:GET|ANY) \| `([^`]+)` .*\| site \|$").unwrap();
    let param = regex::Regex::new(r"\{[^}]*\}").unwrap();
    let ids = ["1", "2", "7000"];
    let mut out = Vec::new();
    for c in row.captures_iter(&routes) {
        let path = &c[1];
        if path.ends_with("/logout") {
            continue; // ends the session the walk needs
        }
        if let Some(base) = path.strip_suffix("{*rest}") {
            for id in ids {
                for form in [
                    "", "m/", "e/", "t/", "p/", "f/", "s/", "event/", "edit/", "me/", "me:",
                ] {
                    out.push(format!("{base}{form}{id}"));
                    out.push(format!("{base}{form}{id}/edit"));
                }
            }
            for tail in [
                "bob", "trash", "keys", "compose", "new", "me", "radial", "month",
            ] {
                out.push(format!("{base}{tail}"));
            }
        } else if param.is_match(path) {
            for v in ids.iter().chain(&["bob", "me:2", "mark-upload-key"]) {
                out.push(param.replace_all(path, *v).into_owned());
            }
        } else {
            for q in [
                "",
                "?id=1",
                "?id=2",
                "?id=7000",
                "?handle=bob",
                "?user=bob",
                "?project=me:2",
                "?view=list",
                "?view=month",
                "?view=trash",
                "?folder=1",
                "?group=1",
                "?from=0&to=9999999999",
                "?event=1",
            ] {
                out.push(format!("{path}{q}"));
            }
        }
    }
    out
}

/// Which marks a member's walk over every address meets, each with the address that showed it.
async fn walk(state: &AppState, who: &str) -> std::collections::BTreeMap<String, String> {
    let app = n3xu5_web::router(state.clone());
    let mark = regex::Regex::new(r"mark-[a-z0-9-]+|markmark[a-z]+").unwrap();
    let mut seen = std::collections::BTreeMap::new();
    let mut answered = 0;
    for path in addresses() {
        let req = Request::get(&path)
            .header("host", COOP)
            .header("cookie", format!("n3xu5_session={who}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        answered += usize::from(res.status().is_success());
        let headers = format!("{:?}", res.headers());
        let body = to_bytes(res.into_body(), 1 << 26).await.unwrap();
        // An address repeated back isn't a leak of what it names.
        let text =
            (String::from_utf8_lossy(&body) + headers.as_str()).replace("mark-upload-key", "");
        for m in mark.find_iter(&text) {
            seen.entry(m.as_str().to_string()).or_insert(path.clone());
        }
    }
    assert!(answered > 200, "the walk gets in ({answered} answers)");
    seen
}

#[tokio::test]
async fn an_admin_meets_none_of_it() {
    let (_, state) = Client::new().await;
    plant(&state).await;

    // The walk finds things: bob, whose they are, meets them.
    let bob = walk(&state, "bob").await;
    for m in [
        "event",
        "event-words",
        "place",
        "mail",
        "file",
        "binned-file",
        "folder",
        "shared",
        "board",
        "group-key",
        "group-file",
        "post",
        "page",
        "site",
        "draft",
        "note",
        "zone",
    ] {
        assert!(
            bob.contains_key(&format!("{MARK}{m}")),
            "bob doesn't meet {m}: {bob:#?}"
        );
    }
    // A Sneakernet mailbox is 26 letters, with no room for a dash.
    assert!(bob.contains_key("markmarkmarkmarkmarkmailbx"));

    let root = walk(&state, "root").await;
    assert!(root.is_empty(), "an admin sees {root:#?}");
}

#[tokio::test]
async fn a_ticket_stays_covered_until_it_is_opened_and_the_opening_is_written_down() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    let mut root = on_coop(&state, Some("root"));

    let queue = root.get("/admin").await;
    assert!(queue.body.contains("#1 support request"), "{}", queue.body);
    assert!(queue.body.contains("#2 abuse report: spam"));
    // A report says what it names without anyone reading it.
    let covered = root.get("/admin/ticket/2").await;
    assert!(
        covered.body.contains("<strong>bob</strong>: the member"),
        "{}",
        covered.body
    );
    assert!(!covered.body.contains(MARK));

    let theirs = on_coop(&state, None).get("/support/t/mark-link").await;
    assert!(
        theirs.body.contains("mark-words")
            && theirs
                .body
                .contains("The days an admin opens this will show here")
    );

    let open = root.post("/admin/ticket/1/open", &[]).await;
    for m in [
        "mark-subject",
        "mark-words",
        "mark-contact",
        "<strong>bob</strong>",
    ] {
        assert!(open.body.contains(m), "{m}: {}", open.body);
    }
    assert!(!open.body.contains("mark-link"), "never the private link");
    let log: Vec<(String, String)> = sqlx::query_as("SELECT admin, did FROM admin_log")
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    assert_eq!(log, [("root".to_string(), "open ticket 1".to_string())]);
    assert!(root.get("/admin/log").await.body.contains("open ticket 1"));

    // Whoever wrote it is told, and it is covered again.
    let theirs = on_coop(&state, None).get("/support/t/mark-link").await;
    assert!(
        theirs.body.contains("An admin opened this on 20"),
        "{}",
        theirs.body
    );
    assert!(!root.get("/admin/ticket/1").await.body.contains(MARK));
}

#[tokio::test]
async fn a_ticket_is_answered_and_closed_covered() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    let mut root = on_coop(&state, Some("root"));
    for (path, field, value, says) in [
        ("reply", "body", "on it", "reply sent"),
        ("reply", "body", "", "reply required"),
        ("reply", "body", "  \n ", "reply required"),
        ("reply", "body", &"x".repeat(MESSAGE_MAX + 1), "too long"),
        ("status", "status", "sideways", "invalid status"),
        ("status", "status", "resolved", "status set"),
        (
            "reply",
            "body",
            "one more thing",
            "Status: <strong>open</strong>",
        ),
        (
            "status",
            "status",
            "closed",
            "Status: <strong>closed</strong>",
        ),
    ] {
        let r = root
            .post(&format!("/admin/ticket/1/{path}"), &[(field, value)])
            .await;
        assert!(r.body.contains(says), "{path} {value}: {}", r.body);
        assert!(!r.body.contains(MARK), "{path} {value}");
    }
    let theirs = on_coop(&state, None).get("/support/t/mark-link").await;
    assert!(theirs.body.contains("<strong>admin</strong>") && theirs.body.contains("on it"));
    assert_eq!(
        root.get("/admin/ticket/99").await.status,
        StatusCode::NOT_FOUND
    );

    // The panel's API: the same, by number.
    let list = root.get("/api/admin/tickets").await;
    assert!(
        list.body
            .contains("\"token\":\"2\",\"subject\":\"abuse report: spam\""),
        "{}",
        list.body
    );
    let r = root
        .send(
            Request::post("/api/admin/ticket/status").header("content-type", "application/json"),
            axum::body::Body::from(r#"{"token":"2","status":"closed"}"#),
        )
        .await;
    assert_eq!(r.body, "{\"ok\":true}");
}

#[tokio::test]
async fn only_an_admin_opens_a_ticket_and_only_from_the_site() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    for who in [None, Some("alice"), Some("bob")] {
        let mut c = on_coop(&state, who);
        for (path, post) in [
            ("/admin/ticket/1", false),
            ("/admin/ticket/1/open", true),
            ("/admin/ticket/1/reply", true),
            ("/admin/ticket/1/status", true),
            ("/admin/log", false),
        ] {
            let r = if post {
                c.post(path, &[("body", "x"), ("status", "closed")]).await
            } else {
                c.get(path).await
            };
            assert!(
                !r.body.contains(MARK) && !r.body.contains("ticket #1"),
                "{who:?} {path}: {}",
                r.body
            );
        }
    }
    let from_elsewhere = on_coop(&state, Some("root"))
        .send(
            Request::post("/admin/ticket/1/open").header("origin", "https://evil.example"),
            axum::body::Body::empty(),
        )
        .await;
    assert_eq!(from_elsewhere.status, StatusCode::FORBIDDEN);
    let left: (i64, String) =
        sqlx::query_as("SELECT (SELECT COUNT(*) FROM admin_log), status FROM tickets WHERE id = 1")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(left, (0, "open".to_string()));
}

#[tokio::test]
async fn the_log_is_not_edited_and_nothing_is_shown_when_it_cannot_be_written() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    let db = state.db().await;
    let mut root = on_coop(&state, Some("root"));
    root.post("/admin/ticket/1/open", &[]).await;
    for sql in [
        "UPDATE admin_log SET did = 'nothing'",
        "UPDATE admin_log SET at = 0",
        "DELETE FROM admin_log",
    ] {
        assert!(
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&db)
                .await
                .is_err(),
            "{sql}"
        );
    }

    // A year on, the sweep takes it.
    sqlx::query(
        "INSERT INTO admin_log (admin, did, at) VALUES ('root', 'old', unixepoch() - 31536001)",
    )
    .execute(&db)
    .await
    .unwrap();
    n3xu5_web::purge::keep_less(&db, &n3xu5_web::limits::Retention::default())
        .await
        .unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT did FROM admin_log")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(left, ["open ticket 1"]);

    sqlx::query(
        "CREATE TRIGGER full BEFORE INSERT ON admin_log BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .execute(&db)
    .await
    .unwrap();
    let r = root.post("/admin/ticket/1/open", &[]).await;
    assert_eq!(r.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!r.body.contains(MARK), "{}", r.body);
}

#[tokio::test]
async fn acts_on_members_are_written_down_by_number() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    let mut root = on_coop(&state, Some("root"));
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let id = bob.to_string();
    // Refused, with no key on file: no row.
    let crew = [("id", id.as_str()), ("action", "role"), ("role", "crew")];
    root.post("/admin/members/act", &crew).await;
    sqlx::query("UPDATE users SET pgp_pubkey = 'a key' WHERE id = ?")
        .bind(bob)
        .execute(&state.db().await)
        .await
        .unwrap();
    for (action, role) in [
        ("signout", ""),
        ("role", "crew"),
        ("disable", ""),
        ("enable", ""),
        ("nonsense", ""),
    ] {
        root.post(
            "/admin/members/act",
            &[("id", &id), ("action", action), ("role", role)],
        )
        .await;
    }
    let did: Vec<String> = sqlx::query_scalar("SELECT did FROM admin_log ORDER BY id")
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    assert_eq!(
        did,
        [
            format!("sign out member {bob}"),
            format!("make crew: member {bob}"),
            format!("disable member {bob}"),
            format!("enable member {bob}"),
        ]
    );
}

/// An old mail to the admins can hold a ticket's private link. Signed in, it leads to the covered page.
#[tokio::test]
async fn a_private_link_does_not_let_an_admin_round_the_record() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    let mut root = on_coop(&state, Some("root"));
    for r in [
        root.get("/support/t/mark-link").await,
        root.post("/support/t/mark-link/reply", &[("body", "hello")])
            .await,
    ] {
        assert_eq!(r.location.as_deref(), Some("/admin/ticket/1"));
        assert!(!r.body.contains("mark-words"), "{}", r.body);
    }
    let said: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ticket_messages WHERE ticket_id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(said, 1);
    // Whoever wrote it, signed in or not, still has it, and so does an admin with their own.
    for who in [Some("bob"), None] {
        let r = on_coop(&state, who).get("/support/t/mark-link").await;
        assert!(r.body.contains("mark-words"), "{who:?}");
    }
    sqlx::query(
        "UPDATE tickets SET user_id = (SELECT id FROM users WHERE handle = 'root') WHERE id = 1",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    assert!(
        root.get("/support/t/mark-link")
            .await
            .body
            .contains("mark-words")
    );
}

/// The log goes after a year. What a ticket's writer is told lasts as long as the ticket.
#[tokio::test]
async fn openings_stay_with_the_ticket_and_go_with_it() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    let db = state.db().await;
    let mut root = on_coop(&state, Some("root"));
    root.post("/admin/ticket/1/open", &[]).await;
    root.post("/admin/ticket/1/open", &[]).await;
    let days = async || -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM ticket_openings")
            .fetch_one(&db)
            .await
            .unwrap()
    };
    assert_eq!(days().await, 1, "one line a day");
    sqlx::query("DELETE FROM tickets WHERE id = 1")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(days().await, 0);
}

/// The older admin forms write their row too, and a refused one writes none.
#[tokio::test]
async fn the_operations_desk_is_written_down_too() {
    let (_, state) = Client::new().await;
    plant(&state).await;
    let db = state.db().await;
    sqlx::raw_sql(
        "UPDATE users SET pgp_pubkey = 'a key' WHERE handle = 'bob';
         UPDATE users SET pgp_pubkey = NULL, role = 'user' WHERE handle = 'alice';
         INSERT INTO mail_groups (name) VALUES ('zines');",
    )
    .execute(&db)
    .await
    .unwrap();
    let id = async |who: &str| -> i64 {
        sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
            .bind(who.to_string())
            .fetch_one(&db)
            .await
            .unwrap()
    };
    let (bob, root_id) = (id("bob").await, id("root").await.to_string());
    let mut root = on_coop(&state, Some("root"));
    let mut act = async |path: &str, f: &[(&str, &str)]| root.post(path, f).await;

    // Refused: nobody by that name, no key, nothing given, an admin on themselves.
    act("/auth/elevate", &[("handle", "nobody")]).await;
    act("/auth/elevate", &[("handle", "alice")]).await;
    act("/auth/grant", &[("handle", "nobody"), ("scope", "x")]).await;
    act("/auth/grant/revoke", &[("handle", "bob")]).await;
    act(
        "/auth/group/member",
        &[("handle", "alice"), ("group", "zines")],
    )
    .await;
    act("/admin/upgrades", &[("handle", "bob"), ("kind", "gift")]).await;
    act(
        "/admin/members/act",
        &[("id", &root_id), ("action", "disable")],
    )
    .await;

    act("/auth/elevate", &[("handle", "bob")]).await;
    act("/auth/grant", &[("handle", "bob"), ("scope", "x")]).await;
    act("/auth/grant/revoke", &[("handle", "bob"), ("scope", "x")]).await;
    act(
        "/auth/group/member",
        &[("handle", "bob"), ("group", "zines")],
    )
    .await;
    act(
        "/auth/email",
        &[
            ("handle", "bob"),
            ("address", "b@n3xu5.art"),
            ("forward_to", "b@example.com"),
        ],
    )
    .await;
    act(
        "/admin/upgrades",
        &[("handle", "bob"), ("kind", "gift"), ("storage_gib", "2")],
    )
    .await;

    let did: Vec<String> = sqlx::query_scalar("SELECT did FROM admin_log ORDER BY id")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(
        did,
        [
            format!("make crew: member {bob}"),
            format!("grant a scope to member {bob}"),
            format!("take a scope from member {bob}"),
            format!("add to a mail group: member {bob}"),
            format!("give an address to member {bob}"),
            format!("change the limits of member {bob}"),
        ]
    );
}

/// Anyone can read how often admins looked, a month at a time and never which.
#[tokio::test]
async fn whole_months_are_counted_in_public_and_name_nothing() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let mut guest = on_coop(&state, None);
    let r = guest.get("/moderation").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("first whole month"), "{}", r.body);

    // The log began three months ago. Written by the pages themselves, then dated by hand.
    plant(&state).await;
    let mut root = on_coop(&state, Some("root"));
    sqlx::raw_sql(
        "UPDATE _sqlx_migrations SET installed_on = datetime('now', 'start of month', '-3 months', '+9 days') WHERE version = 47;
         DELETE FROM report_names;
         INSERT INTO user_pages (user_id, slug, title, r2_key, published)
           SELECT id, '', 'front', 'x/9', 1 FROM users WHERE handle = 'bob';
         INSERT INTO report_names (ticket_id, user_id, slug) SELECT 2, id, '' FROM users WHERE handle = 'bob';
         DROP TRIGGER admin_log_stays;",
    )
    .execute(&db)
    .await
    .unwrap();
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&db)
        .await
        .unwrap();
    root.post("/admin/ticket/1/open", &[]).await;
    root.post("/admin/ticket/1/open", &[]).await;
    root.post("/admin/ticket/2/open", &[]).await;
    root.post("/admin/ticket/2/hide", &[("what", &format!("{bob}:"))])
        .await;
    root.post(
        "/admin/members/act",
        &[("id", &bob.to_string()), ("action", "signout")],
    )
    .await;
    assert!(
        !guest.get("/moderation").await.body.contains("<td>2</td>"),
        "not before the month is over"
    );
    sqlx::query("UPDATE admin_log SET at = unixepoch('now', 'start of month', '-1 second')")
        .execute(&db)
        .await
        .unwrap();
    let r = guest.get("/moderation").await;
    let rows: Vec<String> = regex::Regex::new(r"<tr><td>\d{4}-\d\d(.*?)</tr>")
        .unwrap()
        .captures_iter(&r.body)
        .map(|c| c[1].to_string())
        .collect();
    let none = "</td><td>0</td><td>0</td>";
    assert_eq!(
        rows,
        ["</td><td>2</td><td>1</td>", none, none],
        "{}",
        r.body
    );
    for told in ["ticket 1", "ticket 2", "member 2", "sign out", MARK] {
        assert!(!r.body.contains(told), "{told}: {}", r.body);
    }

    // The oldest month the log still holds only part of is left out.
    sqlx::query("UPDATE _sqlx_migrations SET installed_on = '2020-01-01' WHERE version = 47")
        .execute(&db)
        .await
        .unwrap();
    let r = guest.get("/moderation").await;
    assert_eq!(r.body.matches("<tr><td>").count(), 11);
}

/// A project's calendar is its crew's. An admin decides who that is, themselves too, and it's
/// written down when they do.
#[tokio::test]
async fn an_admin_sees_a_project_calendar_once_on_its_crew() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    sqlx::raw_sql(
        "INSERT INTO events (id, project, title, starts_at, uid, created_by, visibility)
           SELECT 1, 'savannah-underground', 'mark-meeting', unixepoch() + 3600, 'u1', id, 'crew'
             FROM users WHERE handle = 'bob';",
    )
    .execute(&db)
    .await
    .unwrap();
    let seen = walk(&state, "root").await;
    assert!(!seen.contains_key("mark-meeting"), "{seen:#?}");

    let mut root = on_coop(&state, Some("root"));
    let add = [("handle", "root"), ("level", "write")];
    root.post("/project/savannah-underground/member", &add)
        .await;
    assert!(
        root.get("/cal?view=list")
            .await
            .body
            .contains("mark-meeting")
    );
    root.post(
        "/project/savannah-underground/member/remove",
        &[("handle", "root")],
    )
    .await;
    assert!(
        !root
            .get("/cal?view=list")
            .await
            .body
            .contains("mark-meeting")
    );

    let did: Vec<String> = sqlx::query_scalar("SELECT did FROM admin_log ORDER BY id")
        .fetch_all(&db)
        .await
        .unwrap();
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'root'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(
        did,
        [
            format!("add to a project: member {id}"),
            format!("take off a project: member {id}")
        ]
    );
}
