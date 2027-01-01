//! RS-145 step 4: the share sheet (`apps::share`, SHARING.md §2.3, §4.1). What is private, a draft or
//! stopped stays closed to everyone else on every way in; opening a thing to people its owner can't
//! list asks first; stopping counts at once; and the old columns stay in step, so going back to the
//! build before this one opens nothing.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::*;
use n3xu5_web::access::{self, ObjectRef};
use n3xu5_web::session::sha256_hex;
use n3xu5_web::state::AppState;
use sqlx::SqlitePool;

const LINK: &str = r"https?://[a-z0-9.:]*/s/([a-z2-7]{26})";

struct World {
    state: AppState,
    db: SqlitePool,
    alice: i64,
    bob: i64,
}

async fn uid(db: &SqlitePool, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(db)
        .await
        .unwrap()
}

/// A page without the frame around it, which names whoever is signed in.
fn main(body: &str) -> &str {
    let at = body.find("<main").expect("a page");
    &body[at..]
}

async fn run(db: &SqlitePool, sql: &str) {
    if let Err(e) = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(db)
        .await
    {
        panic!("{sql}: {e}");
    }
}

/// The seed gives sessions to alice, bob and root (an admin); carol gets one here.
async fn world_with(tables: &str) -> World {
    let config = n3xu5_web::config::Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        user_pages = true
        {tables}
        "#
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    let db = state.db().await;
    for handle in ["carol", "root"] {
        sqlx::query(
            "INSERT OR IGNORE INTO sessions (token_hash, user_id, stage, expires_at)
             SELECT ?, id, 'full', unixepoch() + 3600 FROM users WHERE handle = ?",
        )
        .bind(sha256_hex(handle))
        .bind(handle)
        .execute(&db)
        .await
        .unwrap();
    }
    let (alice, bob) = (uid(&db, "alice").await, uid(&db, "bob").await);
    World {
        state,
        db,
        alice,
        bob,
    }
}

async fn world() -> World {
    world_with("").await
}

impl World {
    fn as_(&self, handle: &str) -> Client {
        member(&self.state, handle)
    }

    fn anon(&self, host: &str) -> Client {
        let mut c = Client::on(&self.state);
        c.host = host.into();
        c
    }

    /// An event of alice's own, tomorrow, made on the page as she would make it.
    async fn event(&self, title: &str) -> i64 {
        let r = self
            .as_("alice")
            .post(
                "/cal/event",
                &[
                    ("project", &format!("me:{}", self.alice)),
                    ("title", title),
                    ("starts_at", "2099-11-03T18:00"),
                    ("location", "the shop"),
                ],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
        sqlx::query_scalar("SELECT MAX(id) FROM events")
            .fetch_one(&self.db)
            .await
            .unwrap()
    }

    /// A page of alice's, saved and nothing more.
    async fn page(&self, slug: &str, format: &str, content: &str) {
        let form = [
            ("slug", slug),
            ("title", "Zines"),
            ("format", format),
            ("content", content),
        ];
        let r = self.as_("alice").post("/account/page", &form).await;
        assert!(r.body.contains("page saved"), "{}", r.body);
    }

    /// alice's site `shop` with bob as an editor, a version live and a finished draft.
    async fn site(&self) -> (i64, i64, i64) {
        let site: i64 = sqlx::query_scalar(
            "INSERT INTO sites (host_user, name) VALUES (?, 'shop') RETURNING id",
        )
        .bind(self.alice)
        .fetch_one(&self.db)
        .await
        .unwrap();
        run(
            &self.db,
            &format!(
                "INSERT INTO site_people (site_id, user_id, role, accepted_at) VALUES
                   ({site}, {}, 'owner', 1), ({site}, {}, 'editor', 1);
                 INSERT INTO site_versions (site_id, state) VALUES ({site}, 'draft'), ({site}, 'draft');
                 UPDATE sites SET live_version = (SELECT MIN(id) FROM site_versions WHERE site_id = {site})
                  WHERE id = {site};",
                self.alice, self.bob
            ),
        )
        .await;
        let (live, draft) = sqlx::query_as("SELECT MIN(id), MAX(id) FROM site_versions")
            .fetch_one(&self.db)
            .await
            .unwrap();
        (site, live, draft)
    }

    /// How the thing's sheet names each of its shares: `(grantee, token)`.
    async fn shares(&self, obj: &ObjectRef) -> Vec<(String, String)> {
        access::shares_on(&self.db, obj)
            .await
            .unwrap()
            .into_iter()
            .map(|s| (s.grantee.clone(), s.token()))
            .collect()
    }

    async fn stop(&self, who: &str, thing: &str, token: &str) -> Res {
        self.as_(who)
            .post(
                &format!("/share/{thing}"),
                &[("do", "stop"), ("share", token)],
            )
            .await
    }

    /// Every way `who` could come to see event `id`, each saying the same.
    async fn sees_event(&self, who: &str, id: i64, title: &str) -> bool {
        let mut c = self.as_(who);
        let list = c.get("/cal/?view=list").await.body.contains(title);
        let ics = c.get(&format!("/cal/event/{id}.ics")).await.status == StatusCode::OK;
        let json = c.get(&format!("/api/cal/event?id={id}")).await.status == StatusCode::OK;
        let all = c.get("/api/cal/events").await.body.contains(title);
        let rsvp = c
            .send(
                Request::post("/api/cal/action").header("content-type", "application/json"),
                Body::from(format!(r#"{{"event_id":{id},"rsvp":"going"}}"#)),
            )
            .await
            .status
            == StatusCode::OK;
        assert_eq!(
            [ics, json, all, rsvp],
            [list; 4],
            "{who} and event {id}: list {list}, ics {ics}, json {json}, all {all}, rsvp {rsvp}"
        );
        list
    }
}

/// What a signed-in stranger, an admin and a signed-out visitor get from a sheet, GET and POST.
#[tokio::test]
async fn a_sheet_opens_only_for_its_owner_and_says_nothing_to_anyone_else() {
    let w = world().await;
    let ev = w.event("Supper").await;
    w.page("zines", "md", "hi").await;
    let (site, _, draft) = w.site().await;
    let things = [
        format!("event/{ev}"),
        format!("site/{site}"),
        format!("draft/{draft}"),
    ];
    let nothing = w.as_("carol").get("/share/event/999999").await;
    assert_eq!(nothing.status, StatusCode::NOT_FOUND);
    for thing in &things {
        let path = format!("/share/{thing}");
        assert_eq!(w.as_("alice").get(&path).await.status, StatusCode::OK);
        for who in ["carol", "root"] {
            let mut c = w.as_(who);
            let r = c.get(&path).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{who} {thing}");
            assert!(
                main(&r.body) == main(&nothing.body),
                "the same answer as for nothing at all"
            );
            for act in ["public", "members", "people", "link", "stop-all", "stop"] {
                let r = share(&mut c, thing, &[("do", act), ("handles", who)]).await;
                assert_eq!(r.status, StatusCode::NOT_FOUND, "{who} {thing} {act}");
            }
        }
        let r = w.anon(COOP).get(&path).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
        assert!(r.location.unwrap().starts_with("/share/login?return="));
    }
    // A page's sheet is found by slug among one's own, so carol's `zines` isn't alice's.
    assert_eq!(
        w.as_("alice").get("/share/page/zines").await.status,
        StatusCode::OK
    );
    assert_eq!(
        w.as_("carol").get("/share/page/zines").await.status,
        StatusCode::NOT_FOUND
    );
    // Nothing was opened by any of it.
    let open: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM shares WHERE object_kind != 'site' AND object_kind != 'calendar'",
    )
    .fetch_one(&w.db)
    .await
    .unwrap();
    assert_eq!(open, 0);
}

#[tokio::test]
async fn a_new_event_is_private_and_a_stopped_share_closes_every_way_in() {
    let w = world().await;
    let ev = w.event("Supper").await;
    let thing = format!("event/{ev}");
    assert!(w.sees_event("alice", ev, "Supper").await);
    for who in ["bob", "carol", "root"] {
        assert!(!w.sees_event(who, ev, "Supper").await, "{who}");
    }

    // Sharing with a person needs no second question, and says who it doesn't know.
    let r = w
        .as_("alice")
        .post(
            &format!("/share/{thing}"),
            &[("do", "people"), ("handles", "@bob, nobody")],
        )
        .await;
    assert!(r.body.contains("Shared with bob."), "{}", r.body);
    assert!(r.body.contains("No member is called nobody."));
    assert!(r.body.contains("Now: <strong>1 person</strong>"));
    assert!(w.sees_event("bob", ev, "Supper").await);
    assert!(!w.sees_event("carol", ev, "Supper").await);
    // Seeing isn't choosing who else sees.
    assert_eq!(
        w.as_("bob").get(&format!("/share/{thing}")).await.status,
        StatusCode::NOT_FOUND
    );

    let token = w.shares(&ObjectRef::Event(ev)).await[0].1.clone();
    let r = w.stop("alice", &thing, &token).await;
    assert!(
        r.body.contains("You stopped sharing it with bob."),
        "{}",
        r.body
    );
    assert!(r.body.contains("Now: <strong>only you</strong>"));
    assert!(!w.sees_event("bob", ev, "Supper").await);
    // Again, from a page left open.
    let r = w.stop("alice", &thing, &token).await;
    assert!(r.body.contains("That was stopped already."), "{}", r.body);
}

#[tokio::test]
async fn opening_to_people_nobody_can_list_asks_first() {
    let w = world().await;
    let ev = w.event("Supper").await;
    w.page("zines", "md", "hi").await;
    for (thing, act, ask) in [
        (format!("event/{ev}"), "public", "Anyone on the internet"),
        (format!("event/{ev}"), "members", "Every member of n3xu5"),
        (format!("event/{ev}"), "link", "anyone they send it to"),
        ("page/zines".into(), "public", "Anyone on the internet"),
        ("page/zines".into(), "members", "Every member of n3xu5"),
        ("page/zines".into(), "link", "anyone they send it to"),
    ] {
        let mut a = w.as_("alice");
        let path = format!("/share/{thing}");
        let form = [("do", act), ("label", "for \"Bo\" <b>")];
        let r = a.post(&path, &form).await;
        assert!(r.body.contains(ask), "{thing} {act}: {}", r.body);
        assert!(r.body.contains("name=\"confirm\" value=\"yes\""));
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM shares WHERE object_kind IN ('event', 'page')",
        )
        .fetch_one(&w.db)
        .await
        .unwrap();
        assert_eq!(n, 0, "{thing} {act}: asked, not done");
        // Yes does it, and "stop all of it" undoes it without a question.
        let r = share(&mut a, &thing, &form).await;
        assert!(!r.body.contains("Now: <strong>only you"), "{}", r.body);
        let r = a.post(&path, &[("do", "stop-all")]).await;
        assert!(r.body.contains("Now: <strong>only you"), "{}", r.body);
    }
}

#[tokio::test]
async fn public_and_every_member_and_back() {
    let w = world().await;
    let ev = w.event("Fair").await;
    let thing = format!("event/{ev}");
    let ics = format!("/cal/event/{ev}.ics");
    let mut anon = w.anon(COOP);

    share(&mut w.as_("alice"), &thing, &[("do", "members")]).await;
    assert!(w.sees_event("carol", ev, "Fair").await);
    assert_eq!(anon.get(&ics).await.status, StatusCode::FORBIDDEN);

    let r = share(&mut w.as_("alice"), &thing, &[("do", "public")]).await;
    assert!(
        r.body.contains("Now: <strong>public</strong>"),
        "{}",
        r.body
    );
    assert_eq!(anon.get(&ics).await.status, StatusCode::OK);
    assert!(
        w.as_("alice")
            .get("/cal/?view=list")
            .await
            .body
            .contains("<span class=\"badge public\">public</span>")
    );

    // Stopping "public" leaves the members' share as it was.
    let shares = w.shares(&ObjectRef::Event(ev)).await;
    let public = &shares.iter().find(|s| s.0 == "anyone").unwrap().1;
    w.stop("alice", &thing, public).await;
    assert_eq!(anon.get(&ics).await.status, StatusCode::FORBIDDEN);
    assert!(w.sees_event("carol", ev, "Fair").await);
    w.as_("alice")
        .post(&format!("/share/{thing}"), &[("do", "stop-all")])
        .await;
    assert!(!w.sees_event("carol", ev, "Fair").await);
}

#[tokio::test]
async fn a_group_share_follows_the_group_and_only_ones_own_group() {
    let w = world().await;
    let ev = w.event("Practice").await;
    let thing = format!("event/{ev}");
    let carol = uid(&w.db, "carol").await;
    run(
        &w.db,
        &format!(
            "INSERT INTO groups (id, kind, owner_id, name_ct) VALUES (60, 'shared', {0}, 'n'), (61, 'shared', {1}, 'n');
             INSERT INTO key_group_members (group_id, user_id) VALUES (60, {0}), (60, {1}), (61, {1}), (61, {carol});",
            w.alice, w.bob
        ),
    )
    .await;
    let sheet = w.as_("alice").get(&format!("/share/{thing}")).await;
    assert!(sheet.body.contains("your group with bob"), "{}", sheet.body);
    let mut a = w.as_("alice");
    let path = format!("/share/{thing}");
    let r = a.post(&path, &[("do", "group"), ("group", "61")]).await;
    assert!(r.body.contains("That isn't one of your groups."));
    a.post(&path, &[("do", "group"), ("group", "60")]).await;
    assert!(w.sees_event("bob", ev, "Practice").await);
    assert!(!w.sees_event("carol", ev, "Practice").await);
    run(
        &w.db,
        "DELETE FROM key_group_members WHERE group_id = 60 AND user_id != (SELECT owner_id FROM groups WHERE id = 60)",
    )
    .await;
    assert!(!w.sees_event("bob", ev, "Practice").await, "bob left");
}

#[tokio::test]
async fn an_event_link_works_until_it_ends_or_is_stopped() {
    let w = world().await;
    let ev = w.event("Party <b>").await;
    let other = w.event("Secret").await;
    let thing = format!("event/{ev}");
    let mut a = w.as_("alice");
    let r = share(
        &mut a,
        &thing,
        &[("do", "link"), ("label", "for Bo"), ("days", "7")],
    )
    .await;
    assert_eq!(r.headers[header::CACHE_CONTROL], "no-store");
    let secret = cap(&r.body, LINK);
    let left: i64 = sqlx::query_scalar(
        "SELECT expires_at - unixepoch() FROM shares WHERE label = 'for Bo' AND secret_hash = ?",
    )
    .bind(sha256_hex(&secret))
    .fetch_one(&w.db)
    .await
    .unwrap();
    assert!((7 * 86_400 - 60..=7 * 86_400).contains(&left), "{left}");
    // Never shown again.
    let sheet = a.get(&format!("/share/{thing}")).await;
    assert!(sheet.body.contains("for Bo") && !sheet.body.contains(&secret));

    let mut anon = w.anon(COOP);
    let page = anon.get(&format!("/s/{secret}")).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("the shop"));
    assert!(!page.body.contains("Secret"));
    assert!(!page.body.contains("alice"), "not whose it is");
    let ics = anon.get(&format!("/s/{secret}/event.ics")).await;
    assert!(ics.body.contains("SUMMARY:Party"), "{}", ics.body);
    let gone = anon.get("/s/aaaaaaaaaaaaaaaaaaaaaaaaaa").await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    for r in [&page, &ics, &gone] {
        assert_eq!(r.headers[header::CACHE_CONTROL], "private, no-store");
        assert_eq!(r.headers["x-robots-tag"], "noindex");
        assert_eq!(r.headers[header::REFERRER_POLICY], "no-referrer");
    }
    // It opens that event by that address and nothing else.
    assert_eq!(
        anon.get(&format!("/cal/event/{ev}.ics")).await.status,
        StatusCode::FORBIDDEN
    );
    for path in [
        format!("/cal/me/{secret}.ics"),
        format!("/s/{}", sha256_hex(&secret)),
    ] {
        assert_eq!(anon.get(&path).await.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        w.anon(&format!("alice.{COOP}"))
            .get(&format!("/s/{secret}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let _ = other;

    // A closed account's links are closed, and an ended link is.
    let status = async || w.anon(COOP).get(&format!("/s/{secret}")).await.status;
    run(
        &w.db,
        "UPDATE users SET disabled = 1 WHERE handle = 'alice'",
    )
    .await;
    assert_eq!(status().await, StatusCode::NOT_FOUND);
    run(
        &w.db,
        "UPDATE users SET disabled = 0 WHERE handle = 'alice'",
    )
    .await;
    assert_eq!(status().await, StatusCode::OK);
    run(
        &w.db,
        "UPDATE shares SET expires_at = unixepoch() WHERE label = 'for Bo'",
    )
    .await;
    assert_eq!(status().await, StatusCode::NOT_FOUND);
    let sheet = a.get(&format!("/share/{thing}")).await;
    assert!(sheet.body.contains("Now: <strong>only you</strong>"));
    assert!(sheet.body.contains("ended "), "{}", sheet.body);

    // Stopped, and gone with the event.
    for how in ["stop", "delete"] {
        let r = share(&mut a, &thing, &[("do", "link"), ("label", how)]).await;
        let secret = cap(&r.body, LINK);
        let path = format!("/s/{secret}");
        assert_eq!(anon.get(&path).await.status, StatusCode::OK);
        if how == "stop" {
            let r = a
                .post(&format!("/share/{thing}"), &[("do", "stop-all")])
                .await;
            assert!(r.body.contains("Now: <strong>only you"));
        } else {
            run(&w.db, &format!("DELETE FROM events WHERE id = {ev}")).await;
        }
        assert_eq!(anon.get(&path).await.status, StatusCode::NOT_FOUND, "{how}");
    }
}

#[tokio::test]
async fn a_private_page_is_read_only_by_whom_it_was_shared_with() {
    let w = world().await;
    let trick = "<p>secret plan</p></iframe><script>steal()</script>\"><form action=/x>";
    w.page("plan", "html", trick).await;
    let read = "/share/read/alice/plan";
    let own = format!("alice.{COOP}");
    let status = async |who: &str| w.as_(who).get(read).await.status;

    assert_eq!(status("alice").await, StatusCode::OK, "its owner looks");
    for who in ["bob", "carol", "root"] {
        assert_eq!(status(who).await, StatusCode::NOT_FOUND, "{who}");
    }
    assert_eq!(
        w.anon(&own).get("/p/plan").await.status,
        StatusCode::NOT_FOUND
    );
    let r = w.anon(COOP).get(read).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "sign in first");

    w.as_("alice")
        .post("/share/page/plan", &[("do", "people"), ("handles", "bob")])
        .await;
    assert_eq!(status("carol").await, StatusCode::NOT_FOUND);
    assert_eq!(
        w.anon(&own).get("/p/plan").await.status,
        StatusCode::NOT_FOUND,
        "a share with a member isn't publishing"
    );
    // Someone else's HTML on the co-op's origin stays in a frame that can do nothing.
    let (code, headers, raw) = w.as_("bob").get_bytes(read).await;
    assert_eq!(code, StatusCode::OK);
    let raw = String::from_utf8(raw).unwrap();
    assert!(
        raw.contains("<iframe class=\"shared-page\" sandbox=\"\""),
        "{raw}"
    );
    assert!(raw.contains("&lt;script&gt;steal()"), "escaped: {raw}");
    assert!(!raw.contains("<script>steal") && !raw.contains("<form action=/x>"));
    assert_eq!(raw.matches("</iframe>").count(), 1);
    let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.contains("script-src 'self'"), "{csp}");

    // It's on bob's list, and he can take it off without asking alice.
    let list = w.as_("bob").get("/share").await;
    assert!(list.body.contains(read), "{}", list.body);
    let token = cap(&list.body, r#"name="share" value="([0-9.]+)""#);
    let r = w
        .as_("carol")
        .post("/share/leave", &[("share", &token)])
        .await;
    assert!(r.body.contains("That was gone already."));
    assert_eq!(status("bob").await, StatusCode::OK, "not carol's to end");
    w.as_("bob")
        .post("/share/leave", &[("share", &token)])
        .await;
    assert_eq!(status("bob").await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_page_link_opens_that_page_on_its_owners_address() {
    let w = world().await;
    w.page("plan", "html", "<p>secret plan</p><script>play()</script>")
        .await;
    w.page("", "md", "my homepage").await;
    let own = format!("alice.{COOP}");
    let r = share(&mut w.as_("alice"), "page/plan", &[("do", "link")]).await;
    let secret = cap(&r.body, LINK);
    assert!(r.body.contains(&format!("https://{own}/s/{secret}")));
    let path = format!("/s/{secret}");

    let page = w.anon(&own).get(&path).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("secret plan"));
    assert!(
        page.headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .starts_with("sandbox ")
    );
    assert_eq!(page.headers[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(page.headers[header::REFERRER_POLICY], "no-referrer");
    for (host, path) in [
        (own.clone(), "/p/plan".to_string()),
        (own.clone(), "/".into()),
        (format!("bob.{COOP}"), path.clone()),
        (COOP.to_string(), path.clone()),
    ] {
        assert_eq!(
            w.anon(&host).get(&path).await.status,
            StatusCode::NOT_FOUND,
            "{host}{path}"
        );
    }

    // A report that gives the link holds that page: closed to everyone, and kept as it is.
    let named =
        n3xu5_web::apps::safety::named(&w.state, &w.db, &format!("see (https://{own}{path})"))
            .await
            .unwrap();
    assert!(
        named.contains(&(w.alice, "plan".to_string(), true)),
        "{named:?}"
    );
    run(
        &w.db,
        &format!(
            "INSERT INTO safety_events (id, category) VALUES (1, 'csam-report');
             INSERT INTO content_holds (user_id, slug, event_id) VALUES ({}, 'plan', 1);",
            w.alice
        ),
    )
    .await;
    let held = StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS;
    assert_eq!(w.anon(&own).get(&path).await.status, held);
    assert_eq!(
        w.as_("alice").get("/share/read/alice/plan").await.status,
        held
    );
    let r = share(&mut w.as_("alice"), "page/plan", &[("do", "public")]).await;
    assert!(r.body.contains("can't be changed right now"), "{}", r.body);
    assert!(r.body.contains("anyone with the link"), "{}", r.body);
    run(&w.db, "UPDATE content_holds SET lifted_at = 1").await;
    assert_eq!(w.anon(&own).get(&path).await.status, StatusCode::OK);

    // Deleting the page ends its link, and a new page of that name doesn't bring it back.
    w.as_("alice")
        .post("/account/page/delete", &[("slug", "plan")])
        .await;
    w.page("plan", "md", "a new plan").await;
    assert_eq!(w.anon(&own).get(&path).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_draft_opens_by_link_only_and_a_closed_one_not_at_all() {
    let w = world().await;
    let (site, live, draft) = w.site().await;
    let thing = format!("draft/{draft}");
    // An editor makes links too; both kinds, each doing what it says.
    let mut hosts = Vec::new();
    for role in ["comment", "read"] {
        let r = share(
            &mut w.as_("bob"),
            &thing,
            &[("do", "link"), ("role", role), ("label", role)],
        )
        .await;
        hosts.push(format!(
            "{}.drafts.{COOP}",
            cap(&r.body, r"https://([a-z2-7]{26})\.drafts")
        ));
    }
    let note = |host: &str| {
        let mut c = w.anon(host);
        let origin = format!("https://{host}");
        async move {
            c.send(
                Request::post("/_n3xu5/notes")
                    .header("content-type", "application/json")
                    .header("origin", origin),
                Body::from("{}"),
            )
            .await
            .status
        }
    };
    assert_ne!(note(&hosts[0]).await, StatusCode::FORBIDDEN);
    assert_eq!(note(&hosts[1]).await, StatusCode::FORBIDDEN, "only looking");
    // No other way of sharing exists for a draft, and its links aren't the site's.
    for act in ["public", "members", "people", "group"] {
        let r = share(
            &mut w.as_("alice"),
            &thing,
            &[("do", act), ("handles", "carol")],
        )
        .await;
        assert!(r.body.contains("You can't do that here."), "{act}");
    }
    assert_eq!(w.shares(&ObjectRef::SiteVersion(draft)).await.len(), 2);

    // Stopping one leaves the other; closing the draft ends both, and no link opens it again.
    let shares = access::shares_on(&w.db, &ObjectRef::SiteVersion(draft))
        .await
        .unwrap();
    let read = shares.iter().find(|s| s.label == "read").unwrap();
    w.stop("alice", &thing, &read.token()).await;
    let hash = |h: &str| sha256_hex(&h[..26]);
    let opens = async |h: &str| {
        access::link_target(&w.db, access::Kind::SiteVersion, &hash(h), access::now())
            .await
            .unwrap()
            .is_some()
    };
    assert!(opens(&hosts[0]).await && !opens(&hosts[1]).await);
    run(
        &w.db,
        &format!(
            "UPDATE site_versions SET state = 'closed', secret_hash = NULL WHERE id = {draft}"
        ),
    )
    .await;
    assert!(!opens(&hosts[0]).await);
    let r = share(&mut w.as_("alice"), &thing, &[("do", "link")]).await;
    assert!(r.body.contains("Only a finished draft"), "{}", r.body);

    // An editor sees the site's sheet and can leave, and change nothing else.
    let s = format!("site/{site}");
    for form in [
        vec![("do", "people"), ("handles", "carol"), ("role", "owner")],
        vec![("do", "link")],
        vec![("do", "public")],
        vec![("do", "stop-all")],
    ] {
        let r = share(&mut w.as_("bob"), &s, &form).await;
        assert!(r.body.contains("You can't do that here."), "{form:?}");
    }
    for (grantee, token) in w.shares(&ObjectRef::Site(site)).await {
        if grantee == "anyone" {
            let r = w.stop("bob", &s, &token).await;
            assert!(r.body.contains("Only an owner can do that."), "{}", r.body);
        }
    }
    let at: Option<i64> = sqlx::query_scalar("SELECT live_version FROM sites")
        .fetch_one(&w.db)
        .await
        .unwrap();
    assert_eq!(at, Some(live));
}

#[tokio::test]
async fn an_owner_takes_a_live_site_offline_and_its_version_is_kept() {
    let w = world().await;
    let (site, live, _) = w.site().await;
    let s = format!("site/{site}");
    let sheet = w.as_("alice").get(&format!("/share/{s}")).await;
    assert!(sheet.body.contains("take it offline"), "{}", sheet.body);
    assert!(sheet.body.contains("Now: <strong>public</strong>"));
    let shares = w.shares(&ObjectRef::Site(site)).await;
    let public = &shares.iter().find(|x| x.0 == "anyone").unwrap().1;

    // Not while a report about it is dealt with.
    run(
        &w.db,
        &format!(
            "INSERT INTO safety_events (id, category) VALUES (1, 'csam-report');
             INSERT INTO content_holds (user_id, slug, event_id) VALUES ({}, 'site:{site}', 1);",
            w.alice
        ),
    )
    .await;
    w.stop("alice", &s, public).await;
    assert!(
        w.shares(&ObjectRef::Site(site))
            .await
            .iter()
            .any(|x| x.0 == "anyone")
    );
    run(&w.db, "UPDATE content_holds SET lifted_at = 1").await;

    let r = w.stop("alice", &s, public).await;
    assert!(r.body.contains("The site is offline."), "{}", r.body);
    assert!(
        r.body.contains("Now: <strong>1 person</strong>"),
        "bob: {}",
        r.body
    );
    let (at, until): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT s.live_version, v.live_until FROM sites s JOIN site_versions v ON v.id = ?",
    )
    .bind(live)
    .fetch_one(&w.db)
    .await
    .unwrap();
    assert!(at.is_none() && until.is_some());
    assert_eq!(
        w.anon(&format!("shop.alice.{COOP}")).get("/").await.status,
        StatusCode::NOT_FOUND
    );
    // An invitation opens nothing until it's accepted, and says so.
    let r = w
        .as_("alice")
        .post(
            &format!("/share/{s}"),
            &[("do", "people"), ("handles", "carol"), ("role", "owner")],
        )
        .await;
    assert!(r.body.contains("invited, hasn't answered"), "{}", r.body);
    assert!(r.body.contains("Now: <strong>1 person</strong>"));
    assert_eq!(
        w.as_("carol").get(&format!("/share/{s}")).await.status,
        StatusCode::NOT_FOUND
    );
}

/// On a calendar with others, its people choose public or not, as they always could. Whom an event is
/// shared with, and its links, are its maker's.
#[tokio::test]
async fn a_calendars_people_choose_public_and_nothing_more() {
    let w = world().await;
    run(
        &w.db,
        &format!(
            "INSERT OR IGNORE INTO projects (id, name) VALUES ('bakery', 'Bakery');
             INSERT INTO grants (user_id, scope, level) VALUES ({0}, 'crew:bakery', 'write'), ({1}, 'crew:bakery', 'read');
             INSERT INTO events (id, project, title, starts_at, uid, created_by) VALUES (900, 'bakery', 'Proofing', unixepoch() + 9999, 'u900', {0});",
            w.alice, w.bob
        ),
    )
    .await;
    let r = w.as_("alice").get("/share/event/900").await;
    assert!(r.body.contains("only the people on bakery"), "{}", r.body);
    for form in [
        vec![("do", "people"), ("handles", "carol")],
        vec![("do", "link")],
        vec![("do", "members")],
        vec![("do", "stop-all")],
    ] {
        let r = share(&mut w.as_("bob"), "event/900", &form).await;
        assert!(r.body.contains("You can't do that here."), "{form:?}");
    }
    assert!(w.shares(&ObjectRef::Event(900)).await.is_empty());
    w.as_("alice")
        .post(
            "/share/event/900",
            &[("do", "people"), ("handles", "carol")],
        )
        .await;
    let person = w.shares(&ObjectRef::Event(900)).await[0].1.clone();
    let r = w.stop("bob", "event/900", &person).await;
    assert!(r.body.contains("Only an owner can do that."), "{}", r.body);
    share(&mut w.as_("bob"), "event/900", &[("do", "public")]).await;
    assert!(w.sees_event("root", 900, "Proofing").await);

    // Who it's shared with is for those who may change it; a reader learns only of themself.
    let shares = async |who: &str| {
        let body = w.as_(who).get("/api/cal/event?id=900").await.body;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        v["shares"].as_array().unwrap().len()
    };
    assert_eq!(shares("alice").await, 1);
    assert_eq!(shares("carol").await, 1);
    assert_eq!(shares("bob").await, 0, "its crew, who didn't share it");
    assert_eq!(shares("root").await, 0, "a stranger reading a public event");
}

#[tokio::test]
async fn links_stop_at_the_operators_limit_and_a_foreign_form_does_nothing() {
    let w = world_with("[limits.shares]\nlinks_per_object = 1\nlinks_per_member = 2").await;
    let (one, two, three) = (
        w.event("One").await,
        w.event("Two").await,
        w.event("Three").await,
    );
    let mut a = w.as_("alice");
    let link = [("do", "link")];
    for (ev, made) in [(one, true), (one, false), (two, true), (three, false)] {
        let r = share(&mut a, &format!("event/{ev}"), &link).await;
        assert_eq!(r.body.contains("shown only this once"), made, "{}", r.body);
        assert_eq!(r.body.contains("as many links as there can be"), !made);
    }
    // Swapping one for a new one fits.
    let old = w.shares(&ObjectRef::Event(one)).await[0].1.clone();
    let r = share(
        &mut a,
        &format!("event/{one}"),
        &[("do", "link"), ("instead", &old)],
    )
    .await;
    assert!(r.body.contains("shown only this once"), "{}", r.body);
    assert_eq!(w.shares(&ObjectRef::Event(one)).await.len(), 1);

    let r = a
        .send(
            Request::post(format!("/share/event/{three}"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", format!("https://evil.{COOP}")),
            Body::from("do=public&confirm=yes"),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(w.shares(&ObjectRef::Event(three)).await.is_empty());
}

/// A member who seals their calendar keeps what they had shared, in the open. Stopping the last share
/// always works, and says that the event still has to be sealed.
#[tokio::test]
async fn stopping_works_on_a_sealed_calendar_and_says_what_is_left_to_do() {
    let w = world().await;
    let ev = w.event("Supper").await;
    let thing = format!("event/{ev}");
    let form = [("do", "people"), ("handles", "bob")];
    share(&mut w.as_("alice"), &thing, &form).await;
    share(&mut w.as_("alice"), &thing, &[("do", "public")]).await;
    run(
        &w.db,
        &format!(
            "INSERT INTO sealed_calendars (user_id) VALUES ({})",
            w.alice
        ),
    )
    .await;
    let mut last = String::new();
    for (_, token) in w.shares(&ObjectRef::Event(ev)).await {
        assert!(!last.contains("not sealed"), "{last}");
        last = w.stop("alice", &thing, &token).await.body;
    }
    assert!(last.contains("It's private now, but not sealed"), "{last}");
    assert!(!w.sees_event("bob", ev, "Supper").await);
}

/// What a member typed is text on every page of this, not markup.
#[tokio::test]
async fn titles_and_labels_are_escaped() {
    let w = world().await;
    let ev = w.event("<img src=x onerror=1>").await;
    let path = format!("/share/event/{ev}");
    let mut a = w.as_("alice");
    let form = "do=link&label=%3Cimg+src%3Dx%3E&confirm=yes";
    for body in [form, "do=public", "do=link&label=%3Cimg+src%3Dx%3E"] {
        let mut req = Request::post(&path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("host", COOP)
            .header("cookie", "n3xu5_session=alice");
        req = req.header("origin", format!("https://{COOP}"));
        let res = tower::ServiceExt::oneshot(
            n3xu5_web::router(w.state.clone()),
            req.body(Body::from(body)).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let raw = axum::body::to_bytes(res.into_body(), 1 << 22)
            .await
            .unwrap();
        let raw = String::from_utf8(raw.to_vec()).unwrap();
        assert!(!raw.contains("<img"), "{raw}");
    }
    let r = share(&mut a, &format!("event/{ev}"), &[("do", "link")]).await;
    let link = cap(&r.body, LINK);
    for (host, path) in [
        ("alice", path),
        ("alice", "/share".into()),
        ("", format!("/s/{link}")),
    ] {
        let mut c = if host.is_empty() {
            w.anon(COOP)
        } else {
            w.as_(host)
        };
        let raw = String::from_utf8(c.get_bytes(&path).await.2).unwrap();
        assert!(raw.contains("&lt;img src=x onerror=1&gt;"), "{path}: {raw}");
        assert!(!raw.contains("<img"), "{path}: {raw}");
    }
}

/// `/share` lists what is open, and only that.
#[tokio::test]
async fn the_overview_lists_everything_open_and_nothing_private() {
    let w = world().await;
    let ev = w.event("Open supper").await;
    w.event("Quiet supper").await;
    w.page("zines", "md", "hi").await;
    w.page("diary", "md", "hi").await;
    let (_, _, draft) = w.site().await;
    let mut a = w.as_("alice");
    a.post(
        &format!("/share/event/{ev}"),
        &[("do", "people"), ("handles", "bob")],
    )
    .await;
    share(&mut a, "page/zines", &[("do", "members")]).await;
    share(&mut a, &format!("draft/{draft}"), &[("do", "link")]).await;
    feed_link(&mut a).await;
    let r = a.get("/share").await;
    for (href, who) in [
        (format!("/share/event/{ev}"), "1 person"),
        ("/share/page/zines".into(), "every member"),
        (
            format!("/share/draft/{draft}"),
            "anyone with the link and the site's people",
        ),
        ("/share/feed/me".into(), "anyone with the link"),
        ("/share/site/".into(), "public"),
    ] {
        let row = r
            .body
            .split("<tr>")
            .find(|row| row.contains(&href))
            .unwrap_or_else(|| panic!("{href} isn't listed: {}", r.body));
        assert!(row.contains(&format!("<td>{who}</td>")), "{row}");
    }
    assert!(!r.body.contains("Quiet supper") && !r.body.contains("diary"));
    assert!(
        w.as_("bob")
            .get("/share")
            .await
            .body
            .contains("Open supper")
    );
    let c = w.as_("carol").get("/share").await;
    assert!(c.body.contains("Nothing of yours is open to anyone else."));
    assert!(!c.body.contains("Open supper") && !c.body.contains("Zines"));
}

/// While the old columns exist (until RS-145 step 6), what they can say agrees with `shares` after
/// every kind of change, so the build before this one, which writes and shows them, neither opens a
/// thing nor hides that it's open.
#[tokio::test]
async fn the_old_columns_stay_in_step() {
    let w = world().await;
    let ev = w.event("Supper").await;
    let thing = format!("event/{ev}");
    w.page("zines", "md", "hi").await;
    let (site, _, _) = w.site().await;
    let s = format!("site/{site}");
    let mut a = w.as_("alice");
    let agree = async |step: &str| {
        let wrong: Vec<String> = sqlx::query_scalar(
            "SELECT 'event ' || e.id FROM events e WHERE (e.visibility = 'public') != EXISTS (
                 SELECT 1 FROM shares WHERE object_kind = 'event' AND object_id = CAST(e.id AS TEXT) AND grantee = 'anyone')
             UNION ALL SELECT 'page ' || p.slug FROM user_pages p WHERE (p.published = 1) != EXISTS (
                 SELECT 1 FROM shares WHERE object_kind = 'page' AND object_id = p.user_id || ':' || p.slug AND grantee = 'anyone')
             UNION ALL SELECT 'site ' || t.id FROM sites t WHERE (t.live_version IS NOT NULL) != EXISTS (
                 SELECT 1 FROM shares WHERE object_kind = 'site' AND object_id = CAST(t.id AS TEXT) AND grantee = 'anyone')
             UNION ALL SELECT 'event person ' || event_id FROM calendar_shares c WHERE NOT EXISTS (
                 SELECT 1 FROM shares WHERE object_kind = 'event' AND object_id = CAST(c.event_id AS TEXT) AND grantee_id = c.shared_with)
             UNION ALL SELECT 'person event ' || object_id FROM shares WHERE object_kind = 'event' AND grantee = 'person' AND NOT EXISTS (
                 SELECT 1 FROM calendar_shares c WHERE CAST(c.event_id AS TEXT) = object_id AND c.shared_with = grantee_id)
             UNION ALL SELECT 'site person ' || site_id FROM site_people c WHERE NOT EXISTS (
                 SELECT 1 FROM shares WHERE object_kind = 'site' AND object_id = CAST(c.site_id AS TEXT) AND grantee_id = c.user_id)
             UNION ALL SELECT 'person site ' || object_id FROM shares WHERE object_kind = 'site' AND grantee = 'person' AND NOT EXISTS (
                 SELECT 1 FROM site_people c WHERE CAST(c.site_id AS TEXT) = object_id AND c.user_id = grantee_id)",
        )
        .fetch_all(&w.db)
        .await
        .unwrap();
        assert!(wrong.is_empty(), "after {step}: {wrong:?}");
    };
    agree("nothing").await;
    let people = [("do", "people"), ("handles", "bob carol")];
    for (thing, form) in [
        (&thing, &people[..]),
        (&thing, &[("do", "members")]),
        (&thing, &[("do", "link")]),
        (&thing, &[("do", "public")]),
        (&"page/zines".to_string(), &people[..]),
        (&"page/zines".to_string(), &[("do", "public")]),
        (&s, &people[..]),
    ] {
        share(&mut a, thing, form).await;
        agree(&format!("{form:?} on {thing}")).await;
    }
    for (what, obj) in [
        (&thing, ObjectRef::Event(ev)),
        (&s, ObjectRef::Site(site)),
        (
            &"page/zines".to_string(),
            ObjectRef::Page {
                user: w.alice,
                slug: "zines".into(),
            },
        ),
    ] {
        for (grantee, token) in w.shares(&obj).await {
            w.stop("alice", what, &token).await;
            agree(&format!("stopping {grantee} on {what}")).await;
        }
        // All of it went, a site's host aside.
        let left = w.shares(&obj).await.len();
        assert_eq!(left, usize::from(*what == s), "{what}");
    }
}

/// Two people at once: a thing deleted or closed after its sheet was opened takes no new share, because
/// SQLite can give a deleted row's id to someone else's next thing.
#[tokio::test]
async fn a_thing_that_is_gone_or_closed_takes_no_new_share() {
    let w = world().await;
    let (_, _, draft) = w.site().await;
    let limits = &w.state.0.config.limits.shares;
    let mut conn = w.db.acquire().await.unwrap();
    let link = |hash: &'static str| access::NewLink {
        hash,
        label: "",
        role: access::Role::Comment,
        expires_at: access::now() + 100,
        by: w.alice,
        sealed: None,
    };
    let (one, two) = (sha256_hex("one").leak(), sha256_hex("two").leak());
    let open = ObjectRef::SiteVersion(draft);
    let made = access::add_link(&mut conn, &open, &link(one), limits, access::now()).await;
    assert!(made.unwrap());
    let gone = [
        ObjectRef::SiteVersion(9999),
        ObjectRef::Event(9999),
        ObjectRef::Page {
            user: w.alice,
            slug: "gone".into(),
        },
        ObjectRef::Feed(9999),
    ];
    sqlx::query("UPDATE site_versions SET state = 'closed' WHERE id = ?")
        .bind(draft)
        .execute(&mut *conn)
        .await
        .unwrap();
    for obj in gone.iter().chain([&open]) {
        let made = access::add_link(&mut conn, obj, &link(two), limits, access::now()).await;
        assert!(!made.unwrap(), "{obj:?}");
        for to in [access::Grantee::Members, access::Grantee::Group(9999)] {
            let made = access::grant(&mut conn, obj, to, access::Role::Read, w.alice).await;
            assert!(!made.unwrap(), "{obj:?} {to:?}");
        }
    }
    let left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM shares WHERE object_id IN ('9999', ?1 || ':gone', ?2)",
    )
    .bind(w.alice)
    .bind(draft.to_string())
    .fetch_one(&mut *conn)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// Even a link row left behind opens nothing on a draft that isn't open to links.
#[tokio::test]
async fn a_closed_draft_answers_no_link_at_all() {
    let w = world().await;
    let (_, _, draft) = w.site().await;
    run(
        &w.db,
        &format!("UPDATE site_versions SET state = 'closed' WHERE id = {draft}"),
    )
    .await;
    let secret = "a".repeat(26);
    run(
        &w.db,
        &format!(
            "INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, expires_at)
             VALUES ('site_version', '{draft}', 'link', 'comment', '{}', unixepoch() + 100)",
            sha256_hex(&secret)
        ),
    )
    .await;
    let r = w.anon(&format!("{secret}.drafts.{COOP}")).get("/").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

/// A link that ended leaves an event private, so it must be sealed, and the page must not say it is.
#[tokio::test]
async fn an_ended_link_doesnt_keep_an_event_out_of_the_sealed_calendar() {
    let w = world().await;
    let ev = w.event("Supper").await;
    let sealed = format!(
        "INSERT INTO sealed_calendars (user_id) VALUES ({})",
        w.alice
    );
    run(&w.db, &sealed).await;
    share(
        &mut w.as_("alice"),
        &format!("event/{ev}"),
        &[("do", "link")],
    )
    .await;
    let list = w.as_("alice").get("/cal/?view=list").await.body;
    assert!(!list.contains("Not every private event"), "{list}");
    run(
        &w.db,
        "UPDATE shares SET expires_at = unixepoch() - 1 WHERE object_kind = 'event'",
    )
    .await;
    let list = w.as_("alice").get("/cal/?view=list").await.body;
    assert!(list.contains("Not every private event"), "{list}");
}

/// The people on a project's calendar always see its events, so the sheet always says so; and its crew
/// learn how many others see one, not who or by which link.
#[tokio::test]
async fn a_project_events_sheet_counts_its_crew_and_keeps_the_makers_list() {
    let w = world().await;
    run(
        &w.db,
        &format!(
            "INSERT OR IGNORE INTO projects (id, name) VALUES ('bakery', 'Bakery');
             INSERT INTO grants (user_id, scope, level) VALUES ({0}, 'crew:bakery', 'write'),
                                                               ({1}, 'crew:bakery', 'write');
             INSERT INTO events (id, project, title, starts_at, uid, created_by)
             VALUES (900, 'bakery', 'Proofing', unixepoch() + 9999, 'u900', {0});",
            w.alice, w.bob
        ),
    )
    .await;
    let mut a = w.as_("alice");
    share(
        &mut a,
        "event/900",
        &[("do", "people"), ("handles", "carol")],
    )
    .await;
    share(
        &mut a,
        "event/900",
        &[("do", "link"), ("label", "my lawyer")],
    )
    .await;
    let who = "anyone with the link, 1 person and the people on bakery";
    for (name, sees) in [("alice", true), ("bob", false)] {
        let body = w.as_(name).get("/share/event/900").await.body;
        assert_eq!(cap(&body, "Now: <strong>([^<]*)"), who, "{name}");
        assert_eq!(body.contains("my lawyer"), sees, "{name}");
        assert_eq!(main(&body).contains("carol"), sees, "{name}");
    }
    assert!(a.get("/share").await.body.contains(who));
}

/// A held page is no different from no page to someone it isn't shared with.
#[tokio::test]
async fn a_hold_on_a_private_page_shows_only_to_who_could_read_it() {
    let w = world().await;
    w.page("plan", "md", "x").await;
    share(
        &mut w.as_("alice"),
        "page/plan",
        &[("do", "people"), ("handles", "bob")],
    )
    .await;
    run(
        &w.db,
        &format!(
            "INSERT INTO safety_events (id, category) VALUES (1, 'csam-report');
             INSERT INTO content_holds (user_id, slug, event_id) VALUES ({}, 'plan', 1);",
            w.alice
        ),
    )
    .await;
    let held = StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS;
    for (who, status) in [("bob", held), ("carol", StatusCode::NOT_FOUND)] {
        let r = w.as_(who).get("/share/read/alice/plan").await;
        assert_eq!(r.status, status, "{who}");
    }
}

/// Someone taken off a site keeps no way in: the draft links they made end with it, others' don't.
#[tokio::test]
async fn leaving_a_site_ends_the_draft_links_you_made() {
    let w = world().await;
    let (site, _, draft) = w.site().await;
    let thing = format!("draft/{draft}");
    let mut hosts = Vec::new();
    for who in ["bob", "alice"] {
        let r = share(&mut w.as_(who), &thing, &[("do", "link")]).await;
        let secret = cap(&r.body, r"https?://([a-z2-7]{26})\.drafts");
        hosts.push(format!("{secret}.drafts.{COOP}"));
    }
    let overview = w.as_("bob").get("/share").await.body;
    assert!(overview.contains(&format!("/share/{thing}")), "{overview}");
    let people = access::shares_on(&w.db, &ObjectRef::Site(site))
        .await
        .unwrap();
    let bob = people.iter().find(|s| s.grantee_id == Some(w.bob)).unwrap();
    w.stop("alice", &format!("site/{site}"), &bob.token()).await;
    let mut open = Vec::new();
    for host in &hosts {
        let note = Request::post("/_n3xu5/notes")
            .header("content-type", "application/json")
            .header("origin", format!("https://{host}"));
        open.push(w.anon(host).send(note, Body::from("{}")).await.status != StatusCode::NOT_FOUND);
    }
    assert_eq!(open, [false, true]);
}

/// A calendar feed is served through a link, so nothing keeps a copy of it on the way.
#[tokio::test]
async fn a_feed_carries_the_headers_of_a_link() {
    let w = world().await;
    let feed = feed_link(&mut w.as_("alice")).await;
    let r = w.anon(COOP).get(&format!("/cal/me/{feed}.ics")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(r.headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(r.headers["x-robots-tag"], "noindex");
}
