//! A member's own calendar sealed in their browser (`apps/sealed_cal.rs`,
//! docs/design/OPERATOR-BLIND.md §3). Their side runs the module their browser gets, under node.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;
use serde_json::{Value, json};

const WORDS: [&str; 3] = ["den-tist", "up-stairs", "bring the x-rays"];

fn on_coop(state: &AppState, session: Option<&str>) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    if let Some(s) = session {
        c.jar.insert("n3xu5_session".into(), s.into());
    }
    c
}

async fn api(c: &mut Client, path: &str, body: &Value) -> Res {
    c.send(
        Request::post(path).header("content-type", "application/json"),
        Body::from(body.to_string()),
    )
    .await
}

async fn add(c: &mut Client, event: &Value) -> i64 {
    let r = api(c, "/api/cal/event", event).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    v["event"]["id"].as_i64().unwrap()
}

async fn update(c: &mut Client, body: &Value) -> Res {
    c.send(
        Request::put("/api/cal/event").header("content-type", "application/json"),
        Body::from(body.to_string()),
    )
    .await
}

/// What the page loads, for June 2030.
async fn load(c: &mut Client) -> Value {
    let r = c.get("/api/cal/sealed?from=1906502400&to=1909094399").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    serde_json::from_str(&r.body).unwrap()
}

/// `script` in the member's browser, their data key `k`.
fn browser(script: &str, args: &Value) -> Value {
    let script = format!(
        "const k = await crypto.subtle.importKey('raw', new Uint8Array(32).fill(7), 'AES-GCM', false, ['encrypt', 'decrypt']); {script}"
    );
    common::node::browser("sealed-cal.mjs", &script, args, "America/New_York")
}

fn seal(event: &Value) -> Value {
    browser("return t.sealEvent(k, t.kept(a))", event)
}

/// Seal every event still in the open, as the page does. How many there were.
async fn seal_all(c: &mut Client) -> usize {
    let open = load(c).await["open"].as_array().unwrap().clone();
    for o in &open {
        let put = json!({ "body": seal(&o["event"]), "was": { "id": o["event"]["id"], "seen": o["seen"] } });
        let r = api(c, "/api/cal/sealed/put", &put).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    }
    open.len()
}

fn dentist() -> Value {
    json!({ "project": "me:2", "title": WORDS[0], "location": WORDS[1], "descr": WORDS[2],
            "starts_at": "2030-06-04T14:30:00Z", "ends_at": "2030-06-04T15:00:00Z", "recurrence": "yearly" })
}

/// bob, member 2, with encryption keys, his dentist, one public event and one shared with alice.
async fn bob() -> (AppState, Client) {
    let (_, state) = Client::new().await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(id, 2);
    let mut bob = on_coop(&state, Some("bob"));
    let r = api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;
    assert!(r.body.contains("no encryption keys"), "{}", r.body);
    sqlx::query("UPDATE users SET data_pubkey = 'a key' WHERE id = 2")
        .execute(&state.db().await)
        .await
        .unwrap();
    add(&mut bob, &dentist()).await;
    let at = "2030-06-05T10:00:00Z";
    add(
        &mut bob,
        &json!({ "project": "me:2", "title": "open-day", "starts_at": at, "visibility": "public" }),
    )
    .await;
    let with_alice = add(
        &mut bob,
        &json!({ "project": "me:2", "title": "with-alice", "starts_at": at }),
    )
    .await;
    let share = json!({ "event_id": with_alice, "handle": "alice" });
    assert_eq!(
        api(&mut bob, "/api/cal/share", &share).await.status,
        StatusCode::OK
    );
    (state, bob)
}

#[tokio::test]
async fn sealed_and_back_with_nothing_lost_or_left() {
    let (state, mut bob) = bob().await;
    let before = everything(&state).await;
    assert!(WORDS.iter().all(|w| before.contains(w)));
    // Not sealed, everything else is listed all the same, for the desktop app's month.
    let off = load(&mut bob).await;
    assert_eq!(off["on"], false);
    assert_eq!(off["others"].as_array().unwrap().len(), 2);
    assert_eq!(off["others"][0]["mine"], true);
    assert_eq!(off["others"][0]["repeats"], "");

    let on = api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;
    assert_eq!(on.status, StatusCode::OK);
    assert_eq!(seal_all(&mut bob).await, 1, "not what others read");
    let after = everything(&state).await;
    for gone in WORDS.iter().chain(&["1906813800", "yearly"]) {
        assert!(!after.contains(gone), "{gone}");
    }
    let alice = on_coop(&state, Some("alice")).get("/cal?view=list").await;
    assert!(alice.body.contains("with-alice") && alice.body.contains("open-day"));

    // On their page it's all there, times and repeats too.
    let got = load(&mut bob).await;
    assert_eq!(got["open"], json!([]));
    let titles: Vec<&str> = got["others"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["open-day", "with-alice"]);
    let opened = browser("return t.openEvent(k, a.sealed[0].body)", &got);
    assert_eq!(opened["title"], WORDS[0]);
    assert_eq!(opened["starts_at"], 1_906_813_800);
    assert_eq!(opened["recurrence"], "yearly");

    // And back, only once it's off.
    let id = &got["sealed"][0]["id"];
    let event = browser("return t.openEvent(k, a.sealed[0].body)", &got);
    let back = json!({ "id": id, "event": event });
    let r = api(&mut bob, "/api/cal/sealed/out", &back).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert_eq!(load(&mut bob).await["sealed"], got["sealed"]);
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": false })).await;
    let r = api(&mut bob, "/api/cal/sealed/out", &back).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let row: (String, String, String, i64, Option<i64>, String, Option<String>) = sqlx::query_as(
        "SELECT title, location, descr, starts_at, ends_at, visibility, recurrence FROM events WHERE title = ?",
    )
    .bind(WORDS[0])
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            WORDS[0].into(),
            WORDS[1].into(),
            WORDS[2].into(),
            1_906_813_800,
            Some(1_906_815_600),
            "crew".into(),
            Some("yearly".into())
        )
    );
    assert_eq!(load(&mut bob).await["sealed"], json!([]));
}

#[tokio::test]
async fn nothing_private_goes_in_the_open_while_it_is_on() {
    let (state, mut bob) = bob().await;
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;
    seal_all(&mut bob).await;

    let r = api(&mut bob, "/api/cal/event", &dentist()).await;
    assert!(
        r.status == StatusCode::CONFLICT && r.body.contains("/cal/sealed"),
        "{}",
        r.body
    );
    let form = [
        ("project", "me:2"),
        ("title", WORDS[0]),
        ("starts_at", "2030-06-04T14:30"),
        ("visibility", "crew"),
    ];
    let r = bob.post("/cal/event", &form).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let public: i64 = sqlx::query_scalar("SELECT id FROM events WHERE title = 'open-day'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let hide = json!({ "id": public, "visibility": "crew" });
    let r = update(&mut bob, &hide).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(!everything(&state).await.contains(WORDS[0]));

    // Public ones, and a project's, as ever.
    let mut public = dentist();
    public["title"] = "party".into();
    public["visibility"] = "public".into();
    add(&mut bob, &public).await;
    sqlx::query("INSERT INTO grants (user_id, scope, level) VALUES (2, 'crew:savannah-underground', 'write')")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut crew = dentist();
    crew["title"] = "tour".into();
    crew["project"] = "savannah-underground".into();
    add(&mut bob, &crew).await;
    // Someone else's own calendar isn't touched by it.
    let mut alices = dentist();
    alices["project"] = "me:1".into();
    alices["title"] = "alices".into();
    add(&mut on_coop(&state, Some("alice")), &alices).await;

    for view in ["", "?view=list", "?view=radial"] {
        let page = bob.get(&format!("/cal/{view}")).await.body;
        assert!(page.contains("they aren't on this page"), "{view}");
        let page = on_coop(&state, Some("alice"))
            .get(&format!("/cal/{view}"))
            .await
            .body;
        assert!(!page.contains("they aren't on this page"), "{view}");
    }
}

#[tokio::test]
async fn an_event_that_changed_or_is_shared_meanwhile_stays_whole() {
    let (state, mut bob) = bob().await;
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;
    let open = load(&mut bob).await["open"][0].clone();
    let put = json!({ "body": seal(&open["event"]), "was": { "id": open["event"]["id"], "seen": open["seen"] } });
    for meanwhile in [
        "UPDATE events SET title = 'moved' WHERE title = 'den-tist'",
        "INSERT INTO calendar_shares (event_id, shared_by, shared_with) SELECT id, 2, 1 FROM events WHERE title = 'moved'",
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(meanwhile))
            .execute(&state.db().await)
            .await
            .unwrap();
        let r = api(&mut bob, "/api/cal/sealed/put", &put).await;
        assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
        assert_eq!(load(&mut bob).await["sealed"], json!([]));
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
        assert_eq!(left, 3);
    }
    // Nor does a sealed one stand in for someone else's event.
    let theirs = json!({ "body": put["body"], "was": { "id": 9999, "seen": open["seen"] } });
    let r = api(&mut bob, "/api/cal/sealed/put", &theirs).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn it_is_the_members_alone() {
    let (state, mut bob) = bob().await;
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;
    seal_all(&mut bob).await;
    let got = load(&mut bob).await;
    let (id, body) = (&got["sealed"][0]["id"], &got["sealed"][0]["body"]);
    for who in ["alice", "root"] {
        let mut c = on_coop(&state, Some(who));
        let page = c.get("/api/cal/sealed?from=0&to=0").await.body;
        assert!(!page.contains(body.as_str().unwrap()), "{page}");
        for (path, b, says) in [
            (
                "put",
                json!({ "id": id, "body": body }),
                StatusCode::CONFLICT,
            ),
            ("out", json!({ "id": id }), StatusCode::NOT_FOUND),
        ] {
            let r = api(&mut c, &format!("/api/cal/sealed/{path}"), &b).await;
            assert_eq!(r.status, says, "{who} {path}");
        }
    }
    for path in ["turn", "put", "out"] {
        let path = format!("/api/cal/sealed/{path}");
        let b = json!({ "id": id, "body": body, "on": false });
        let r = api(&mut on_coop(&state, None), &path, &b).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
        let r = bob
            .send(
                Request::post(&path)
                    .header("content-type", "application/json")
                    .header("origin", "https://evil.example"),
                Body::from(b.to_string()),
            )
            .await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
    }
    for not_sealed in ["", "den-tist", "a b", &"A".repeat(200_000)] {
        let r = api(
            &mut bob,
            "/api/cal/sealed/put",
            &json!({ "body": not_sealed }),
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{not_sealed:.20}");
    }
    assert_eq!(load(&mut bob).await["sealed"], got["sealed"]);

    // It goes with the account.
    sqlx::query("DELETE FROM users WHERE id = 1")
        .execute(&state.db().await)
        .await
        .ok();
    sqlx::raw_sql(
        "DELETE FROM calendar_shares; DELETE FROM events; DELETE FROM users WHERE id = 2",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM sealed_events) + (SELECT COUNT(*) FROM sealed_calendars)",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// Repeats are worked out in the browser. Where clocks don't change, as /cal does it.
#[tokio::test]
async fn repeats_fall_where_the_ordinary_calendar_puts_them() {
    let (state, mut bob) = bob().await;
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;
    seal_all(&mut bob).await;
    sqlx::raw_sql("DELETE FROM calendar_shares; DELETE FROM events")
        .execute(&state.db().await)
        .await
        .unwrap();
    let (from, to) = (1_906_502_400_i64, 1_909_094_399_i64);
    let mut events = Vec::new();
    for (starts, ends) in [
        ("2030-06-10T09:00:00Z", Some("2030-06-10T10:00:00Z")),
        ("2030-01-31T21:00:00Z", None),
        ("2029-08-30T23:00:00Z", Some("2029-09-02T01:00:00Z")),
        ("2028-02-29T00:00:00Z", None),
        ("2030-07-20T09:00:00Z", None),
    ] {
        for rule in ["daily", "weekly", "monthly", "yearly", "full-moon", ""] {
            events.push(
                json!({ "project": "me:2", "title": format!("{starts} {rule}"), "starts_at": starts,
                                "ends_at": ends, "recurrence": rule, "visibility": "public" }),
            );
        }
    }
    for e in &events {
        add(&mut bob, e).await;
    }
    let key = |o: &Value| {
        (
            o["title"].as_str().unwrap().to_string(),
            o["starts_at"].as_i64().unwrap(),
            o["ends_at"]
                .as_i64()
                .unwrap_or(o["starts_at"].as_i64().unwrap()),
        )
    };
    let mut theirs: Vec<_> = load(&mut bob).await["others"]
        .as_array()
        .unwrap()
        .iter()
        .map(key)
        .collect();
    let ours = common::node::browser(
        "sealed-cal.mjs",
        "const s = x => x && Math.floor(new Date(x) / 1000);
         return a.events.flatMap(e => t.occurrences({ ...e, starts_at: s(e.starts_at), ends_at: s(e.ends_at) }, a.from, a.to));",
        &json!({ "events": events, "from": from, "to": to }),
        "UTC",
    );
    let mut ours: Vec<_> = ours.as_array().unwrap().iter().map(key).collect();
    theirs.sort();
    ours.sort();
    assert!(ours.len() > 60, "{}", ours.len());
    let only = |a: &[(String, i64, i64)], b: &[(String, i64, i64)]| -> Vec<(String, i64, i64)> {
        a.iter().filter(|x| !b.contains(x)).cloned().collect()
    };
    assert_eq!(
        (only(&ours, &theirs), only(&theirs, &ours)),
        (vec![], vec![])
    );

    // Where they do change, six in the evening stays six in the evening.
    let hours = browser(
        "const from = Date.UTC(2030, 9, 28) / 1000;
         return t.occurrences({ starts_at: Date.UTC(2030, 0, 7, 23) / 1000, recurrence: 'weekly' }, from, from + 21 * 86400)
           .map(o => new Date(o.starts_at * 1000).getHours());",
        &json!({}),
    );
    assert_eq!(hours, json!([18, 18, 18]));
}

/// The month of `/cal` has them too, put there by the browser, in the zone that the page uses and
/// not the browser's own, and as `n3xu5_core::when` counts them.
#[tokio::test]
async fn the_month_shows_sealed_events_in_the_zone_of_the_page() {
    let (state, mut bob) = bob().await;
    let scripts = async |on: bool| {
        sqlx::query("UPDATE users SET js_enabled = ? WHERE handle = 'bob'")
            .bind(on)
            .execute(&state.db().await)
            .await
            .unwrap();
    };
    scripts(true).await;
    let month = "/cal/?view=month&y=2030&m=6&tz=America/New_York";
    let before = bob.get(month).await.body;
    assert!(!before.contains("cal-sealed"));
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;
    let half = bob.get(month).await.body;
    assert!(half.contains("Not every private event of yours is sealed yet."));
    seal_all(&mut bob).await;
    let page = bob.get(month).await.body;
    for w in WORDS {
        assert!(!page.contains(w), "the server cannot write it");
    }
    assert!(page.contains("id=\"cal-sealed\"") && page.contains("data-zone=\"America/New_York\""));
    assert!(page.contains("<noscript><p class=\"note\"><strong>Your private events are sealed"));
    // A member who turned scripts off gets the line, and no script.
    scripts(false).await;
    let plain = bob.get(month).await.body;
    assert!(plain.contains("aren't on this page") && !plain.contains("/sealed-cal.mjs"));

    let s = |t: &str| t.parse::<jiff::Timestamp>().unwrap().as_second();
    let (mut asked, mut ours) = (Vec::new(), Vec::new());
    for name in [
        "America/New_York",
        "Asia/Kolkata",
        "Australia/Lord_Howe",
        "Pacific/Apia",
    ] {
        let zone = jiff::tz::TimeZone::get(name).unwrap();
        for (from, to) in [
            ("2030-03-01T00:00:00Z", "2030-04-12T00:00:00Z"),
            ("2030-10-01T00:00:00Z", "2030-11-12T00:00:00Z"),
        ] {
            let (from, to) = (s(from), s(to));
            for starts in [
                "2029-11-30T07:30:00Z",
                "2030-01-06T06:45:00Z",
                "2029-12-31T15:10:00Z",
            ] {
                for rule in ["daily", "weekly", "monthly", "yearly", ""] {
                    let ev = json!({ "starts_at": s(starts), "ends_at": s(starts) + 3600, "recurrence": rule });
                    asked.push(json!({ "ev": ev, "from": from, "to": to, "zone": name }));
                    ours.push(n3xu5_core::when::starts(
                        (s(starts), 3600),
                        rule,
                        (from, to),
                        &zone,
                    ));
                }
            }
        }
    }
    let theirs = browser(
        "return a.map(q => t.occurrences(q.ev, q.from, q.to, q.zone).map(o => o.starts_at))",
        &json!(asked),
    );
    for ((q, ours), theirs) in asked.iter().zip(&ours).zip(theirs.as_array().unwrap()) {
        assert_eq!(theirs, &json!(ours), "{q}");
    }
    assert!(ours.iter().map(Vec::len).sum::<usize>() > 1000);
    // Each in its day: ten in the evening in New York is the next day in UTC.
    let days = [
        "2030-06-03T04:00:00Z",
        "2030-06-04T04:00:00Z",
        "2030-06-05T04:00:00Z",
    ]
    .map(s);
    let placed = browser(
        "return t.place([{ title: 'late', starts_at: a.at }, { title: 'before', starts_at: a.days[0] - 60 }], a.days, a.days[2] + 86399, 'America/New_York')",
        &json!({ "at": s("2030-06-05T02:00:00Z"), "days": days }),
    );
    assert_eq!(
        placed,
        json!([{ "title": "late", "at": s("2030-06-05T02:00:00Z"), "day": 1 }])
    );
}

/// What a second review found (12-26).
#[tokio::test]
async fn pressed_twice_unshared_or_with_no_key_left() {
    let (state, mut bob) = bob().await;
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": true })).await;

    // A shared event stays editable, sent back whole; unshared, it's called unsealed until it is.
    let with_alice: i64 = sqlx::query_scalar("SELECT id FROM events WHERE title = 'with-alice'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let edit = json!({ "id": with_alice, "title": "with-alice-2", "visibility": "crew" });
    let r = update(&mut bob, &edit).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    seal_all(&mut bob).await;
    let page = bob.get("/cal/?view=list").await.body;
    assert!(page.contains("they aren't on this page"));
    sqlx::query("DELETE FROM calendar_shares")
        .execute(&state.db().await)
        .await
        .unwrap();
    let page = bob.get("/cal/?view=list").await.body;
    assert!(
        page.contains("Not every private event of yours is sealed yet"),
        "{page}"
    );
    assert_eq!(seal_all(&mut bob).await, 1);

    // Two tabs stop sealing at once: one copy comes back.
    let got = load(&mut bob).await;
    api(&mut bob, "/api/cal/sealed/turn", &json!({ "on": false })).await;
    let mut event = browser("return t.openEvent(k, a.sealed[0].body)", &got);
    event["chat_url"] = "https://meet.example/x".into();
    let back = json!({ "id": got["sealed"][0]["id"], "event": event });
    let mut tab = on_coop(&state, Some("bob"));
    let (a, b) = tokio::join!(
        api(&mut bob, "/api/cal/sealed/out", &back),
        api(&mut tab, "/api/cal/sealed/out", &back)
    );
    let mut codes = [a.status.as_u16(), b.status.as_u16()];
    codes.sort_unstable();
    assert_eq!(codes, [200, 404], "{} {}", a.body, b.body);
    let chats: Vec<String> = sqlx::query_scalar("SELECT chat_url FROM events WHERE title = ?")
        .bind(WORDS[0])
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    assert_eq!(chats, ["https://meet.example/x"]);

    // One the ordinary calendar won't take stays sealed.
    let left = &got["sealed"][1]["id"];
    for refused in [
        json!({ "title": "x".repeat(5000), "starts_at": 1 }),
        json!({ "title": "x" }),
    ] {
        let r = api(
            &mut bob,
            "/api/cal/sealed/out",
            &json!({ "id": left, "event": refused }),
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
        assert_eq!(&load(&mut bob).await["sealed"][0]["id"], left);
    }

    // With the keys gone, it can still be stopped, and only their own goes.
    assert!(bob.get("/cal/sealed").await.body.contains("sc-drop"));
    let alice = on_coop(&state, Some("alice")).get("/cal/sealed").await;
    assert!(!alice.body.contains("sc-drop"));
    let turn = "/api/cal/sealed/turn";
    api(&mut bob, turn, &json!({ "on": true })).await;
    let drop = json!({ "on": false, "drop": true });
    api(&mut on_coop(&state, Some("alice")), turn, &drop).await;
    assert_eq!(load(&mut bob).await["sealed"].as_array().unwrap().len(), 1);
    api(&mut bob, turn, &drop).await;
    let got = load(&mut bob).await;
    assert!(got["sealed"] == json!([]) && got["on"] == false, "{got}");
    add(&mut bob, &dentist()).await;
}
