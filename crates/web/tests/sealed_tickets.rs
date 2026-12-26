//! Tickets and reports sealed to the admins (`ticket_seal.rs`, docs/design/OPERATOR-BLIND.md §3),
//! end to end: the admin's side runs the module their browser gets, under node.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;
use serde_json::{Value, json};

const SUBJECT: &str = "sub-ject-words";
const WORDS: &str = "help, my-own-words\n\u{1f512} two";
const CONTACT: &str = "con-tact@example.org";

fn on_coop(state: &AppState, session: Option<&str>) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    if let Some(s) = session {
        c.jar.insert("n3xu5_session".into(), s.into());
    }
    c
}

/// Run `script` against `/tickets.mjs` as served, with `args` as `a`. What it returns.
fn browser(script: &str, args: &Value) -> Value {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "n3xu5-tickets-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, from) in [
        ("tickets.mjs", "crates/web/static-pages/tickets.mjs"),
        ("udk.mjs", "static/js/udk.mjs"),
        ("openpgp.min.mjs", "static/vendor/openpgp.min.mjs"),
        ("argon2id.min.mjs", "static/vendor/argon2id.min.mjs"),
        ("eff-wordlist.mjs", "static/vendor/eff-wordlist.mjs"),
    ] {
        let text = std::fs::read_to_string(format!("{ROOT}/{from}")).unwrap();
        std::fs::write(dir.join(name), text.replace("from '/", "from './")).unwrap();
    }
    let run = dir.join("run.mjs");
    std::fs::write(
        &run,
        format!(
            "import * as t from './tickets.mjs';
             import {{ readPrivateKey }} from './openpgp.min.mjs';
             const a = JSON.parse(process.argv[2]);
             const mine = a.mine && await readPrivateKey({{ armoredKey: a.mine }});
             const out = await (async () => {{ {script} }})();
             process.stdout.write(JSON.stringify(out));"
        ),
    )
    .unwrap();
    let out = std::process::Command::new("node")
        .arg(&run)
        .arg(args.to_string())
        .output()
        .expect("node");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

async fn post_json(c: &mut Client, path: &str, body: &Value) -> Res {
    c.send(
        Request::post(path).header("content-type", "application/json"),
        Body::from(body.to_string()),
    )
    .await
}

async fn signed_in_just_now(state: &AppState) {
    sqlx::query("UPDATE sessions SET auth_time = unixepoch()")
        .execute(&state.db().await)
        .await
        .unwrap();
}

/// An instance where a spare key has been made and tried, as an admin does it. Returns the
/// admin's own private key, and the spare key's file and phrase.
async fn sealing() -> (AppState, String, Value) {
    let (_, state) = Client::new().await;
    signed_in_just_now(&state).await;
    let own = test_key("root", None, true);
    sqlx::query("UPDATE users SET data_pubkey = ? WHERE handle = 'root'")
        .bind(&own.public_armored)
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut root = on_coop(&state, Some("root"));
    let spare = browser("return t.makeSpare()", &json!({}));
    let r = post_json(
        &mut root,
        "/admin/spare-key",
        &json!({ "pubkey": spare["pubkey"] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = try_spare(&mut root, &spare).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    (state, own.secret_armored, spare)
}

async fn try_spare(root: &mut Client, spare: &Value) -> Res {
    let c = post_json(root, "/admin/spare-key/challenge", &json!({})).await;
    let c: Value = serde_json::from_str(&c.body).unwrap();
    let answer = browser(
        "return t.readChallenge(a.challenge, await t.openSpare(a.spare.file, a.spare.phrase))",
        &json!({ "challenge": c["challenge"], "spare": spare }),
    );
    post_json(root, "/admin/spare-key/try", &json!({ "answer": answer })).await
}

/// Send a ticket and return its private link.
async fn send(c: &mut Client) -> String {
    let r = c
        .post(
            "/support",
            &[("subject", SUBJECT), ("body", WORDS), ("contact", CONTACT)],
        )
        .await;
    let link = cap(&r.body, r#"href="(/support/t/[^"]+)""#);
    let sealed = c.get(&link).await.body.contains("Sealed: only this link");
    assert_eq!(
        r.body.contains("nobody can give it to you again"),
        sealed,
        "{}",
        r.body
    );
    link
}

/// Everything the database holds, as one text.
async fn everything(state: &AppState) -> String {
    let db = state.db().await;
    let mut all = String::new();
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(&db)
            .await
            .unwrap();
    for t in tables {
        let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
            .bind(&t)
            .fetch_all(&db)
            .await
            .unwrap();
        for c in columns {
            let sql = format!("SELECT COALESCE(CAST(\"{c}\" AS BLOB), x'') FROM \"{t}\"");
            let cells: Vec<Vec<u8>> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_all(&db)
                .await
                .unwrap();
            for cell in cells {
                all.push_str(&String::from_utf8_lossy(&cell));
                all.push('\n');
            }
        }
    }
    all
}

fn says_it(text: &str) -> bool {
    [SUBJECT, "my-own-words", CONTACT]
        .iter()
        .any(|w| text.contains(w))
}

/// What an admin's browser is given for a ticket, once opened.
fn handed_over(page: &str) -> Value {
    let unesc = |s: String| s.replace("&#39;", "'").replace("&quot;", "\"");
    let messages: Vec<String> = regex::Regex::new(r#"data-sealed="([^"]+)""#)
        .unwrap()
        .captures_iter(page)
        .map(|c| c[1].to_string())
        .collect();
    json!({
        "key": unesc(cap(page, r#"data-key="([^"]+)""#)),
        "head": cap(page, r#"data-head="([^"]+)""#),
        "messages": messages,
    })
}

const READ: &str = "
    const k = await t.ticketKey(a.t.key, a.spare ? await t.openSpare(a.spare.file, a.spare.phrase) : mine);
    const head = await t.openHead(k, a.t.head);
    return { ...head, words: await Promise.all(a.t.messages.map(m => t.openMessage(k, m))),
             reply: await t.sealMessage(k, 'on it <b>') };";

#[tokio::test]
async fn nothing_is_sealed_until_a_spare_key_has_been_tried() {
    let (_, state) = Client::new().await;
    let mut root = on_coop(&state, Some("root"));
    let warns =
        async |root: &mut Client| root.get("/admin").await.body.contains("aren't sealed yet");
    assert!(warns(&mut root).await);

    // A session left open can't set one, nor can anyone who isn't an admin, nor another site.
    let spare = browser("return t.makeSpare()", &json!({}));
    let body = json!({ "pubkey": spare["pubkey"] });
    sqlx::query("UPDATE sessions SET auth_time = unixepoch() - 86400")
        .execute(&state.db().await)
        .await
        .unwrap();
    let stale = post_json(&mut root, "/admin/spare-key", &body).await;
    assert!(stale.body.contains("sign in again first"), "{}", stale.body);
    let page = root.get("/admin/spare-key").await.body;
    assert!(page.contains("/account/login?fresh=1") && !page.contains("spare-go"));
    signed_in_just_now(&state).await;
    for path in [
        "/admin/spare-key",
        "/admin/spare-key/challenge",
        "/admin/spare-key/try",
    ] {
        let bob = post_json(&mut on_coop(&state, Some("bob")), path, &body).await;
        assert_eq!(bob.status, StatusCode::FORBIDDEN, "{path}");
        let guest = post_json(&mut on_coop(&state, None), path, &body).await;
        assert_eq!(guest.status, StatusCode::UNAUTHORIZED, "{path}");
        let elsewhere = root
            .send(
                Request::post(path)
                    .header("content-type", "application/json")
                    .header("origin", "https://evil.example"),
                Body::from(body.to_string()),
            )
            .await;
        assert_eq!(elsewhere.status, StatusCode::FORBIDDEN, "{path}");
    }
    for not_a_key in ["", "-----BEGIN PGP PUBLIC KEY BLOCK-----", "x"] {
        let r = post_json(
            &mut root,
            "/admin/spare-key",
            &json!({ "pubkey": not_a_key }),
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{not_a_key}");
    }

    // Made and not tried: still not.
    let r = post_json(&mut root, "/admin/spare-key", &body).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(warns(&mut root).await);
    let link = send(&mut on_coop(&state, None)).await;
    assert!(says_it(&everything(&state).await), "as before");
    for wrong in ["", "x"] {
        let r = post_json(
            &mut root,
            "/admin/spare-key/try",
            &json!({ "answer": wrong }),
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
    assert!(warns(&mut root).await);

    let r = try_spare(&mut root, &spare).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let admin = root.get("/admin").await;
    assert!(
        admin.body.contains("sealed to 0 admins") && admin.body.contains("One admin can't open"),
        "{}",
        admin.body
    );

    // One from before stays as it was, for both sides.
    let r = on_coop(&state, None).get(&link).await;
    assert!(says_it(&r.body) && !r.body.contains("Sealed:"));
    assert!(says_it(&root.post("/admin/ticket/1/open", &[]).await.body));
}

#[tokio::test]
async fn a_sealed_ticket_is_read_by_its_link_and_an_admins_key_and_nothing_stored_says_a_word() {
    let (state, own, spare) = sealing().await;
    let mut guest = on_coop(&state, None);
    let link = send(&mut guest).await;
    let token = link.rsplit('/').next().unwrap();
    let stored = everything(&state).await;
    assert!(!says_it(&stored));
    assert!(!stored.contains(token), "the link would open it");

    // With the link, as ever, without JavaScript.
    let r = guest.get(&link).await;
    assert!(
        r.body.contains(SUBJECT) && r.body.contains("my-own-words<br>\u{1f512} two"),
        "{}",
        r.body
    );
    let r = guest
        .post(&format!("{link}/reply"), &[("body", "one more <i>")])
        .await;
    assert!(r.body.contains("one more <i>"), "{}", r.body);
    // The test client undoes escaping, so look at the page itself too.
    let raw = tower::ServiceExt::oneshot(
        n3xu5_web::router(state.clone()),
        Request::get(&link)
            .header("host", COOP)
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    let raw = axum::body::to_bytes(raw.into_body(), 1 << 20)
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("one more &lt;i&gt;"));
    assert!(!everything(&state).await.contains("one more"));

    // What the database has of the link opens nothing.
    let name: String = sqlx::query_scalar("SELECT token FROM tickets")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    for wrong in [name.as_str(), &token[1..], "x"] {
        let r = guest.get(&format!("/support/t/{wrong}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{wrong}");
    }

    // An admin: covered, then handed over sealed, with the opening written down.
    let mut root = on_coop(&state, Some("root"));
    let covered = root.get("/admin/ticket/1").await.body;
    assert!(covered.contains("support request") && covered.contains("Sealed:"));
    assert!(!covered.contains("data-sealed") && !covered.contains("data-key"));
    let opened = root.post("/admin/ticket/1/open", &[]).await.body;
    assert!(!says_it(&opened), "{opened}");
    let t = handed_over(&opened);
    let read = browser(READ, &json!({ "t": t, "mine": own }));
    assert_eq!(read["subject"], SUBJECT);
    assert_eq!(read["contact"], CONTACT);
    assert_eq!(read["words"], json!([WORDS, "one more <i>"]));
    let by_spare = browser(READ, &json!({ "t": t, "spare": spare }));
    assert_eq!(by_spare["words"], read["words"]);
    let log: Vec<String> = sqlx::query_scalar("SELECT did FROM admin_log ORDER BY id")
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    assert_eq!(
        log,
        [
            "make a spare key for tickets",
            "try the spare key for tickets",
            "open ticket 1"
        ]
    );

    // The answer is sealed in the browser. Words in the open are refused, here and from the panel.
    for (field, value) in [
        ("body", "in the open"),
        ("sealed", "in the open"),
        ("sealed", ""),
    ] {
        let r = root.post("/admin/ticket/1/reply", &[(field, value)]).await;
        assert!(
            r.body.contains("open it, and answer it there"),
            "{}",
            r.body
        );
    }
    let r = post_json(
        &mut root,
        "/api/admin/ticket/reply",
        &json!({ "token": "1", "body": "in the open" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r = root
        .post(
            "/admin/ticket/1/reply",
            &[("sealed", read["reply"].as_str().unwrap())],
        )
        .await;
    assert!(r.body.contains("reply sent"), "{}", r.body);
    let stored = everything(&state).await;
    assert!(!stored.contains("on it <b>") && !stored.contains("in the open"));
    let r = guest.get(&link).await;
    assert!(r.body.contains("on it <b>"), "{}", r.body);
    assert!(r.body.contains("An admin opened this on 20"));

    // One damaged message, or one an older build stored after a rollback, takes no other with it.
    sqlx::query("INSERT INTO ticket_messages (ticket_id, author, body) VALUES (1, 'admin', 'stored in the open')")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = guest.get(&link).await;
    assert!(
        r.body.contains("on it <b>") && r.body.contains("[this message can't be opened]"),
        "{}",
        r.body
    );

    // Closing it needs no key.
    let r = post_json(
        &mut root,
        "/api/admin/ticket/status",
        &json!({ "token": "1", "status": "closed" }),
    )
    .await;
    assert_eq!(r.body, "{\"ok\":true}");
}

#[tokio::test]
async fn a_sealed_report_still_says_what_it_points_at_and_holds_what_it_must() {
    let (state, own, _) = sealing().await;
    let mut alice = on_coop(&state, Some("alice"));
    for kind in ["harassment", "child-abuse"] {
        let r = alice
            .post(
                "/report",
                &[
                    ("kind", kind),
                    ("where", "@bob"),
                    ("details", WORDS),
                    ("contact", CONTACT),
                ],
            )
            .await;
        assert!(
            r.body.contains("nobody can give it to you again"),
            "{}",
            r.body
        );
    }
    assert!(!says_it(&everything(&state).await));
    let mut root = on_coop(&state, Some("root"));
    let queue = root.get("/admin").await.body;
    assert!(queue.contains("#1 abuse report: harassment"), "{queue}");
    let covered = root.get("/admin/ticket/1").await.body;
    assert!(
        covered.contains("<strong>bob</strong>: the member"),
        "{covered}"
    );
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM safety_events WHERE ticket_id = 2")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(events, 1);
    let opened = root.post("/admin/ticket/1/open", &[]).await.body;
    let read = browser(READ, &json!({ "t": handed_over(&opened), "mine": own }));
    let words = read["words"][0].as_str().unwrap();
    assert!(
        words.contains("where: @bob") && words.contains("my-own-words"),
        "{words}"
    );
}

/// A new spare key counts only once tried, and until then the old one goes on.
#[tokio::test]
async fn a_spare_key_is_replaced_without_a_gap() {
    let (state, _, old) = sealing().await;
    let mut root = on_coop(&state, Some("root"));
    let new = browser("return t.makeSpare()", &json!({}));
    assert_ne!(new["phrase"], old["phrase"]);
    let set = json!({ "pubkey": new["pubkey"] });
    assert_eq!(
        post_json(&mut root, "/admin/spare-key", &set).await.status,
        StatusCode::OK
    );
    let mut guest = on_coop(&state, None);
    send(&mut guest).await;
    assert!(!says_it(&everything(&state).await), "no gap");
    assert_eq!(try_spare(&mut root, &new).await.status, StatusCode::OK);
    send(&mut guest).await;

    for (id, opens, doesnt) in [(1, &old, &new), (2, &new, &old)] {
        let t = handed_over(
            &root
                .post(&format!("/admin/ticket/{id}/open"), &[])
                .await
                .body,
        );
        let read = browser(READ, &json!({ "t": t, "spare": opens }));
        assert_eq!(read["subject"], SUBJECT);
        let refused = browser(
            "return t.ticketKey(a.t.key, await t.openSpare(a.spare.file, a.spare.phrase)).then(() => 'opened', () => 'refused')",
            &json!({ "t": t, "spare": doesnt }),
        );
        assert_eq!(refused, "refused");
    }
    // The wrong words for the file say so.
    let said = browser(
        "return t.openSpare(a.new.file, a.old.phrase).then(() => 'opened', e => e.message)",
        &json!({ "new": new, "old": old }),
    );
    assert_eq!(said, "those words don't open that file");
}

/// Admins read what comes after they get a key. One disabled, or no longer an admin, isn't
/// written to.
#[tokio::test]
async fn tickets_are_sealed_to_whoever_is_an_admin_with_a_key_then() {
    let (state, own, _) = sealing().await;
    let db = state.db().await;
    let bobs = test_key("bob", None, true);
    sqlx::query("UPDATE users SET data_pubkey = ? WHERE handle = 'bob'")
        .bind(&bobs.public_armored)
        .execute(&db)
        .await
        .unwrap();
    let mut root = on_coop(&state, Some("root"));
    let another = async || {
        let new = n3xu5_web::ticket_seal::New {
            subject: SUBJECT,
            ours: false,
            contact: "",
            body: WORDS,
        };
        n3xu5_web::ticket_seal::create(&db, None, new)
            .await
            .unwrap();
    };
    let opens = async |root: &mut Client, id: i64, key: &str| {
        let t = handed_over(
            &root
                .post(&format!("/admin/ticket/{id}/open"), &[])
                .await
                .body,
        );
        browser(
            "return t.ticketKey(a.t.key, mine).then(() => true, () => false)",
            &json!({ "t": t, "mine": key }),
        ) == json!(true)
    };
    another().await;
    for (role, disabled) in [("admin", 0), ("admin", 1), ("crew", 0)] {
        sqlx::query("UPDATE users SET role = ?, disabled = ? WHERE handle = 'bob'")
            .bind(role)
            .bind(disabled)
            .execute(&db)
            .await
            .unwrap();
        another().await;
    }
    for (id, bob) in [(1, false), (2, true), (3, false), (4, false)] {
        assert_eq!(
            opens(&mut root, id, &bobs.secret_armored).await,
            bob,
            "{id}"
        );
        assert!(opens(&mut root, id, &own).await, "{id}");
    }
}
