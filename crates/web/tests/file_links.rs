//! Links to files in My Drive (RS-145 step 5, SHARING.md §4.3): what a person with the link gets and what
//! they don't, when a link ends, who can make one, and that a report closes it. The bytes here stand for
//! what a device seals: the server must pass them on unchanged, and can read none of them.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::session::sha256_hex;
use n3xu5_web::state::AppState;
use serde_json::{Value, json};
use sqlx::SqlitePool;

const NAME: &str = "TheNameOfTheFileSealedWithItsOwnKey";
const SECRET: &str = "abcdefghijklmnopqrstuvwx23";

/// A sealed 32-byte key, as far as the server can tell.
fn key(c: char) -> String {
    c.to_string().repeat(80)
}

struct World {
    state: AppState,
    db: SqlitePool,
    bob: Client,
}

async fn world() -> World {
    world_with("").await
}

async fn world_with(tables: &str) -> World {
    let (_, state) = Client::with_tables(tables).await;
    World {
        db: state.db().await,
        bob: member(&state, "bob"),
        state,
    }
}

async fn run(db: &SqlitePool, sql: &str) {
    if let Err(e) = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(db)
        .await
    {
        panic!("{sql}: {e}");
    }
}

async fn upload(c: &mut Client, query: &str, body: &str) -> (StatusCode, Value) {
    let req = Request::post(format!("/api/files?name={NAME}{query}"))
        .header("origin", format!("https://{COOP}"));
    let r = c.send(req, Body::from(body.to_string())).await;
    (
        r.status,
        serde_json::from_str(&r.body).unwrap_or(Value::Null),
    )
}

fn asked(file: i64, secret: &str, item_key: &str) -> Value {
    json!({"file": file, "days": 30, "secret_hash": sha256_hex(secret), "key_wrapped": key('W'),
           "owner_ct": "O".repeat(120), "key_ct": item_key})
}

impl World {
    /// Bob's file with a key of its own (`K…`).
    async fn file(&mut self) -> i64 {
        let (status, v) = upload(
            &mut self.bob,
            &format!("&key={}", key('K')),
            "the sealed body of the file",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["id"].as_i64().unwrap()
    }

    async fn file_with_the_data_key(&mut self) -> i64 {
        let (status, v) = upload(&mut self.bob, "", "sealed with the data key").await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["id"].as_i64().unwrap()
    }

    async fn make(&mut self, body: Value) -> (StatusCode, Value) {
        api_post(&mut self.bob, "/api/drive/links", body).await
    }

    /// Bob's file with a link that works, whose secret is [`SECRET`].
    async fn linked(&mut self) -> i64 {
        let file = self.file().await;
        let (status, v) = self.make(asked(file, SECRET, &key('K'))).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        file
    }

    async fn links(&mut self) -> Vec<Value> {
        let r = self.bob.get("/api/drive/links").await;
        let v: Value = serde_json::from_str(&r.body).unwrap();
        v["links"].as_array().unwrap().clone()
    }

    async fn row(&mut self, file: i64) -> Value {
        let list: Value =
            serde_json::from_str(&self.bob.get("/api/drive/list").await.body).unwrap();
        let rows = list["files"].as_array().unwrap();
        rows.iter().find(|f| f["id"] == file).unwrap().clone()
    }

    fn anyone(&self) -> Client {
        let mut c = Client::on(&self.state);
        c.host = COOP.into();
        c
    }

    /// The three things that a link leads to, for a person with no account.
    async fn opens(&self) -> [StatusCode; 3] {
        let mut c = self.anyone();
        [
            c.get(&format!("/s/{SECRET}")).await.status,
            c.get(&format!("/s/{SECRET}/info")).await.status,
            c.get(&format!("/s/{SECRET}/file")).await.status,
        ]
    }
}

const ALL_OK: [StatusCode; 3] = [StatusCode::OK; 3];
const ALL_GONE: [StatusCode; 3] = [StatusCode::NOT_FOUND; 3];
const ALL_HELD: [StatusCode; 3] = [StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS; 3];

#[tokio::test]
async fn a_person_with_the_link_gets_the_sealed_file_and_nothing_about_its_owner() {
    let mut w = world().await;
    w.linked().await;
    let mut c = w.anyone();

    let page = c.get(&format!("/s/{SECRET}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("src=\"/link.mjs\""), "{}", page.body);
    let info = c.get(&format!("/s/{SECRET}/info")).await;
    let said: Value = serde_json::from_str(&info.body).unwrap();
    let keys: Vec<&String> = said.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["expires_at", "key_wrapped", "name_ct", "size"]);
    assert_eq!(said["name_ct"], NAME);
    assert_eq!(said["key_wrapped"], key('W'));
    assert_eq!(said["size"], "the sealed body of the file".len());
    let file = c.get(&format!("/s/{SECRET}/file")).await;
    assert_eq!(file.body, "the sealed body of the file");
    assert_eq!(file.headers["content-type"], "application/octet-stream");
    assert_eq!(file.headers["content-disposition"], "attachment");

    for r in [&page, &info, &file] {
        assert!(!r.body.contains("bob"), "{}", r.body);
        // What the owner's device keeps for itself.
        assert!(!r.body.contains("OOOO") && !r.body.contains("KKKK"));
        assert_eq!(r.headers["cache-control"], "private, no-store");
        assert_eq!(r.headers["referrer-policy"], "no-referrer");
        assert_eq!(r.headers["x-robots-tag"], "noindex");
    }
    for path in ["/link.mjs", "/link-keys.mjs"] {
        let r = c.get(path).await;
        assert_eq!(r.headers["content-type"], "text/javascript; charset=utf-8");
    }
}

#[tokio::test]
async fn a_wrong_address_opens_nothing() {
    let mut w = world().await;
    let file = w.linked().await;
    let mut c = w.anyone();
    for secret in [
        "abcdefghijklmnopqrstuvwx22".to_string(),
        SECRET.to_uppercase(),
        file.to_string(),
        sha256_hex(SECRET),
    ] {
        for end in ["", "/info", "/file", "/event.ics"] {
            let r = c.get(&format!("/s/{secret}{end}")).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{secret}{end}");
            assert_eq!(r.headers["cache-control"], "private, no-store");
        }
    }
    let r = c.get(&format!("/s/{SECRET}/event.ics")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "a file is no event");
    // Only the link opens it, not the way that its owner takes.
    let r = c.get(&format!("/api/files/dl?id={file}")).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_link_ends_on_its_day() {
    let mut w = world().await;
    let file = w.linked().await;
    let days =
        (w.links().await[0]["expires_at"].as_i64().unwrap() - unix_now() as i64) as f64 / 86_400.0;
    assert!((29.9..=30.0).contains(&days), "{days}");
    run(
        &w.db,
        "UPDATE shares SET expires_at = unixepoch() WHERE grantee = 'link'",
    )
    .await;
    assert_eq!(w.opens().await, ALL_GONE);
    assert!(w.links().await.is_empty());
    assert_eq!(w.row(file).await["linked"], false);
}

#[tokio::test]
async fn a_stopped_link_is_dead_at_once_and_the_others_still_work() {
    let mut w = world().await;
    let file = w.linked().await;
    let other = "zzzzzzzzzzzzzzzzzzzzzzzzzz";
    let (status, _) = w.make(asked(file, other, &key('K'))).await;
    assert_eq!(status, StatusCode::OK);
    let links = w.links().await;
    assert_eq!(links.len(), 2);
    assert_eq!(links[0]["owner_ct"], "O".repeat(120));
    let stop = json!({"file": file, "token": links[0]["token"]});
    for _ in 0..2 {
        // The second time it is gone already, and that is good too.
        let (status, _) = api_post(&mut w.bob, "/api/drive/links/stop", stop.clone()).await;
        assert_eq!(status, StatusCode::OK);
    }
    assert_eq!(w.opens().await, ALL_GONE);
    let r = w.anyone().get(&format!("/s/{other}/file")).await;
    assert_eq!(r.status, StatusCode::OK);
    // The address of a stopped link can't come back with another thing behind it by chance, but the same
    // secret can't be used two times either while it works.
    let (status, _) = w.make(asked(file, other, &key('K'))).await;
    assert!(!status.is_success());
}

#[tokio::test]
async fn in_the_trash_a_file_opens_for_nobody_and_forever_deleted_its_links_go() {
    let mut w = world().await;
    let file = w.linked().await;
    api_post(&mut w.bob, "/api/files/del", json!({"id": file})).await;
    assert_eq!(w.opens().await, ALL_GONE);
    let (status, _) = w
        .make(asked(file, "yyyyyyyyyyyyyyyyyyyyyyyyyy", &key('K')))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "no new link to it there");

    let back = json!({"kind": "file", "id": file});
    api_post(&mut w.bob, "/api/drive/restore", back).await;
    assert_eq!(w.opens().await, ALL_OK, "undo brings all of it back");

    api_post(&mut w.bob, "/api/files/del", json!({"id": file})).await;
    api_post(&mut w.bob, "/api/files/purge", json!({"id": file})).await;
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shares WHERE grantee = 'link'")
        .fetch_one(&w.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    // SQLite gives the number out again: the next file there is not behind the old link.
    let next = w.file().await;
    assert_eq!(next, file);
    assert_eq!(w.opens().await, ALL_GONE);
}

#[tokio::test]
async fn the_links_of_a_closed_account_open_nothing() {
    let mut w = world().await;
    w.linked().await;
    run(&w.db, "UPDATE users SET disabled = 1 WHERE handle = 'bob'").await;
    assert_eq!(w.opens().await, ALL_GONE);
}

#[tokio::test]
async fn nobody_else_makes_sees_or_stops_them_not_even_an_admin() {
    let mut w = world().await;
    let file = w.linked().await;
    let token = w.links().await[0]["token"].clone();
    for handle in ["alice", "root"] {
        let mut c = member(&w.state, handle);
        let new = asked(file, "yyyyyyyyyyyyyyyyyyyyyyyyyy", &key('K'));
        let (status, _) = api_post(&mut c, "/api/drive/links", new).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{handle}");
        let stop = json!({"file": file, "token": token});
        let (status, _) = api_post(&mut c, "/api/drive/links/stop", stop).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{handle}");
        let r = c.get("/api/drive/links").await;
        assert_eq!(r.body, "{\"links\":[],\"no\":null}", "{handle}");
        let sheet = format!("/share/file/{file}");
        assert_eq!(c.get(&sheet).await.status, StatusCode::NOT_FOUND);
        let r = c.post(&sheet, &[("do", "stop-all")]).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{handle}");
    }
    assert_eq!(w.opens().await, ALL_OK);
    let mut c = w.anyone();
    assert_eq!(
        c.get("/api/drive/links").await.status,
        StatusCode::UNAUTHORIZED
    );
    let (status, _) = api_post(&mut c, "/api/drive/links", asked(file, SECRET, &key('K'))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A form on another site can't send JSON with the member's cookie.
    let req = Request::post("/api/drive/links").header("content-type", "text/plain");
    let r = w.bob.send(req, Body::from("{}")).await;
    assert_eq!(r.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

/// A link carries the key that the file has now. With any other key it would open nothing, so it ends.
#[tokio::test]
async fn a_save_with_the_same_key_keeps_the_links_and_any_other_save_ends_them() {
    let mut w = world().await;
    let file = w.linked().await;
    let version = w.row(file).await["version"].as_str().unwrap().to_string();
    let save = |q: String| format!("&replace={file}{q}");

    // An own key without the version that it is for: two devices could each give it one.
    let (status, _) = upload(&mut w.bob, &save(format!("&key={}", key('K'))), &key('b')).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let q = save(format!("&key={}&if={version}", key('K')));
    let (status, v) = upload(&mut w.bob, &q, "the second version, sealed").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let r = w.anyone().get(&format!("/s/{SECRET}/file")).await;
    assert_eq!(r.body, "the second version, sealed");
    let (status, _) = upload(&mut w.bob, &q, "from an old tab, sealed").await;
    assert_eq!(status, StatusCode::CONFLICT);

    // An app that knows nothing of such keys seals with the data key, and says no key.
    let (status, _) = upload(&mut w.bob, &save(String::new()), "sealed the old way").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(w.row(file).await["key_ct"], Value::Null);
    assert_eq!(w.opens().await, ALL_GONE);

    // A link for the key that it had is refused, and so is one to a file with no key.
    let (status, v) = w.make(asked(file, SECRET, &key('K'))).await;
    assert_eq!(
        (status, &v["error"]),
        (StatusCode::CONFLICT, &json!("stale key"))
    );

    let version = w.row(file).await["version"].as_str().unwrap().to_string();
    let q = save(format!("&key={}&if={version}", key('L')));
    assert_eq!(
        upload(&mut w.bob, &q, "sealed with a new key").await.0,
        StatusCode::OK
    );
    assert_eq!(
        w.make(asked(file, SECRET, &key('L'))).await.0,
        StatusCode::OK
    );
    assert_eq!(w.opens().await, ALL_OK);
}

#[tokio::test]
async fn a_new_name_keeps_the_link() {
    let mut w = world().await;
    let file = w.linked().await;
    let new = "AnotherNameSealedWithTheSameKey";
    // An app that does not know of the file's own key seals the name with the data key: nothing opens it.
    for (key_ct, said) in [
        (json!(null), StatusCode::CONFLICT),
        (json!(key('L')), StatusCode::CONFLICT),
        (json!(key('K')), StatusCode::OK),
    ] {
        let body = json!({"kind": "file", "id": file, "name_ct": new, "key_ct": key_ct});
        assert_eq!(
            api_post(&mut w.bob, "/api/drive/rename", body).await.0,
            said
        );
        let info = w.anyone().get(&format!("/s/{SECRET}/info")).await;
        assert_eq!(info.body.contains(new), said == StatusCode::OK);
    }
}

#[tokio::test]
async fn a_file_without_its_own_key_gets_no_name_sealed_with_one() {
    let mut w = world().await;
    let file = w.file_with_the_data_key().await;
    for (key_ct, said) in [
        (json!(key('K')), StatusCode::CONFLICT),
        (json!(null), StatusCode::OK),
    ] {
        let body = json!({"kind": "file", "id": file, "name_ct": "ANameSealedWithSomeKey", "key_ct": key_ct});
        assert_eq!(
            api_post(&mut w.bob, "/api/drive/rename", body).await.0,
            said
        );
    }
}

#[tokio::test]
async fn what_is_not_as_a_device_makes_it_is_refused() {
    let mut w = world().await;
    let file = w.file().await;
    let good = asked(file, SECRET, &key('K'));
    for (field, wrong) in [
        ("secret_hash", json!("abc")),
        ("secret_hash", json!(sha256_hex(SECRET).to_uppercase())),
        ("secret_hash", json!(null)),
        ("key_wrapped", json!("W".repeat(79))),
        ("key_wrapped", json!("<".repeat(80))),
        // A longer seal could have the data key itself in it by mistake, so only one key fits.
        ("key_wrapped", json!("W".repeat(84))),
        ("owner_ct", json!("")),
        ("owner_ct", json!("O".repeat(4000))),
        ("key_ct", json!("")),
        ("days", json!(0)),
        ("days", json!(36500)),
        ("days", json!(-1)),
        ("days", json!(null)),
    ] {
        let mut body = good.clone();
        body[field] = wrong.clone();
        let (status, v) = w.make(body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field} {wrong}: {v}");
    }
    for q in ["&key=short", "&key="] {
        assert_eq!(
            upload(&mut w.bob, q, "sixteen bytes or more").await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert!(w.links().await.is_empty());
    assert_eq!(w.make(good).await.0, StatusCode::OK);
}

#[tokio::test]
async fn there_is_an_end_to_the_number_of_links() {
    let mut w = world_with("[limits.shares]\nlinks_per_object = 2\nlinks_per_member = 3\n").await;
    let (one, two) = (w.file().await, w.file().await);
    let secret = |n: i32| format!("{n}").repeat(26);
    for (n, file, good) in [
        (1, one, true),
        (2, one, true),
        (3, one, false),
        (4, two, true),
        (5, two, false),
    ] {
        let (status, v) = w.make(asked(file, &secret(n), &key('K'))).await;
        assert_eq!(status.is_success(), good, "link {n}: {v}");
        if !good {
            assert!(v["error"].as_str().unwrap().contains("too many links"));
        }
    }
}

#[tokio::test]
async fn an_account_without_an_invite_cannot_make_one_yet() {
    let mut w = world().await;
    let file = w.file().await;
    run(
        &w.db,
        "UPDATE users SET joined_open = 1 WHERE handle = 'bob'",
    )
    .await;
    let (status, v) = w.make(asked(file, SECRET, &key('K'))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(v["error"].as_str().unwrap().contains("support"));
}

/// The pages that work with scripts off: they say that there are links, and stop them.
#[tokio::test]
async fn the_sheet_and_the_list_of_shares_show_it_and_stop_it() {
    let mut w = world().await;
    let file = w.linked().await;
    let sheet = format!("/share/file/{file}");
    let all = w.bob.get("/share").await;
    assert!(all.body.contains(&format!("href=\"{sheet}\"")));
    assert!(all.body.contains("a file in your drive"));
    let r = w.bob.get(&sheet).await;
    assert!(
        r.body.contains("anyone with the link</strong>"),
        "{}",
        r.body
    );
    assert!(!r.body.contains("new link instead") && !r.body.contains("make it public"));

    // No other way opens it: nobody but a device can make a link, and it goes to no person by name.
    for form in [
        vec![("do", "link"), ("days", "30"), ("confirm", "yes")],
        vec![("do", "public"), ("confirm", "yes")],
        vec![("do", "members"), ("confirm", "yes")],
        vec![("do", "people"), ("handles", "alice")],
    ] {
        w.bob.post(&sheet, &form).await;
    }
    let shares: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM shares WHERE object_kind = 'drive_file'")
            .fetch_one(&w.db)
            .await
            .unwrap();
    assert_eq!(shares, 1);

    let token = cap(&r.body, r#"name="share" value="([0-9.]+)""#);
    let r = w
        .bob
        .post(&sheet, &[("do", "stop"), ("share", &token)])
        .await;
    assert!(r.body.contains("That link doesn't work any more."));
    assert_eq!(w.opens().await, ALL_GONE);
    assert!(!w.bob.get("/share").await.body.contains(&sheet));
}

/// The plain list keeps the reference's shape, and has the key only where there is one.
#[tokio::test]
async fn the_plain_list_has_the_key_of_a_file_that_has_one() {
    let mut w = world().await;
    let keyed = w.file().await;
    let plain = upload(&mut w.bob, "", "sealed with the data key").await.1["id"].clone();
    let list: Value = serde_json::from_str(&w.bob.get("/api/files").await.body).unwrap();
    for f in list["files"].as_array().unwrap() {
        if f["id"] == keyed {
            assert_eq!(f["key_ct"], key('K'));
        } else {
            assert_eq!(f["id"], plain);
            assert!(f.get("key_ct").is_none());
        }
    }
    api_post(&mut w.bob, "/api/files/del", json!({"id": keyed})).await;
    assert!(w.bob.get("/api/files/trash").await.body.contains(&key('K')));
}

/// A config with these in the seed's `rate_limits`.
async fn with_rates(rates: Value) -> World {
    let mut seed: Value =
        serde_json::from_str(&std::fs::read_to_string(relaxed_seed(1000)).unwrap()).unwrap();
    for (k, v) in rates.as_object().unwrap() {
        seed["rate_limits"][k] = v.clone();
    }
    let path = std::env::temp_dir().join(format!("n3xu5-file-links-{}.json", std::process::id()));
    std::fs::write(&path, seed.to_string()).unwrap();
    let config = n3xu5_web::config::Config::from_toml(&format!(
        "listen = \"127.0.0.1:0\"\nstatic_dir = \"{ROOT}/static\"\ntest_mode = true\nseed = \"{}\"
         [[tenant]]\ndomain = \"{HOST}\"\nkind = \"idp\"
         [[tenant]]\ndomain = \"{COOP}\"\nkind = \"coop\"\nidp = \"{HOST}\"\nsso_client = \"n3xu5-apex\"\n",
        path.display()
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    World {
        db: state.db().await,
        bob: member(&state, "bob"),
        state,
    }
}

/// Anyone can have a link, and the operator pays for what goes out. A part of a MiB counts as one.
#[tokio::test]
async fn links_send_only_so_much_in_a_day() {
    let mut w = with_rates(json!({"RL_LINK_MIB": {"limit": 2, "period": 86_400},
                                  "RL_LINKS_MIB": {"limit": 3, "period": 86_400}}))
    .await;
    let body = "x".repeat(1 << 20);
    let mut alice = member(&w.state, "alice");
    let hers = "zzzzzzzzzzzzzzzzzzzzzzzzzz";
    let mut file = 0;
    for (who, secret) in [(&mut alice, hers), (&mut w.bob, SECRET)] {
        let (_, v) = upload(who, &format!("&key={}", key('K')), &body).await;
        file = v["id"].as_i64().unwrap();
        let (status, _) = api_post(who, "/api/drive/links", asked(file, secret, &key('K'))).await;
        assert_eq!(status, StatusCode::OK);
    }
    let mut c = w.anyone();
    // A request that takes nothing uses up nothing, so nobody can close the links of other people with it.
    for _ in 0..9 {
        let head = Request::head(format!("/s/{SECRET}/file"));
        assert_eq!(c.send(head, Body::empty()).await.status, StatusCode::OK);
    }
    let mut get = async |secret: &str| c.get(&format!("/s/{secret}/file")).await;
    assert_eq!(get(SECRET).await.status, StatusCode::OK);
    assert_eq!(get(SECRET).await.status, StatusCode::OK);
    let r = get(SECRET).await;
    assert_eq!(
        r.status,
        StatusCode::TOO_MANY_REQUESTS,
        "the links of one member"
    );
    assert!(r.body.contains("Try again tomorrow"));
    assert_eq!(get(hers).await.status, StatusCode::OK);
    let r = get(hers).await;
    assert_eq!(
        r.status,
        StatusCode::TOO_MANY_REQUESTS,
        "all links together"
    );
    // The page still says what it is, and its owner is not stopped.
    let page = w.anyone().get(&format!("/s/{SECRET}")).await;
    assert_eq!(page.status, StatusCode::OK);
    let r = w.bob.get(&format!("/api/files/dl?id={file}")).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn one_address_asks_only_so_often() {
    let mut w = with_rates(json!({"RL_SITE_READ": {"limit": 3, "period": 60}})).await;
    w.linked().await;
    assert_eq!(w.opens().await, ALL_OK);
    assert_eq!(w.opens().await, [StatusCode::TOO_MANY_REQUESTS; 3]);
}

// ── reports ──────────────────────────────────────────────────────────────────────────────

/// The address as a person copies it, with the key that the server never had.
fn full() -> String {
    format!("https://{COOP}/s/{SECRET}#k={}", "k".repeat(43))
}

#[tokio::test]
async fn a_report_about_a_child_holds_the_file_and_keeps_it_unchanged() {
    let mut w = world().await;
    let file = w.linked().await;
    let version = w.row(file).await["version"].as_str().unwrap().to_string();
    let where_ = full();
    let form = [
        ("kind", "child-abuse"),
        ("where", where_.as_str()),
        ("details", "x"),
        ("contact", "a@example.org"),
    ];
    let r = w.anyone().post("/report", &form).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(w.opens().await, ALL_HELD);
    let page = w.anyone().get(&format!("/s/{SECRET}")).await;
    assert!(page.body.contains("because of a report") && !page.body.contains("link.mjs"));

    // Its owner can read it, and can change nothing.
    let r = w.bob.get(&format!("/api/files/dl?id={file}")).await;
    assert_eq!(r.status, StatusCode::OK);
    let legal = StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS;
    let q = format!("&replace={file}&key={}&if={version}", key('K'));
    assert_eq!(upload(&mut w.bob, &q, "something else").await.0, legal);
    let new = asked(file, "yyyyyyyyyyyyyyyyyyyyyyyyyy", &key('K'));
    assert_eq!(w.make(new).await.0, legal);
    api_post(&mut w.bob, "/api/files/del", json!({"id": file})).await;
    let (status, _) = api_post(&mut w.bob, "/api/files/purge", json!({"id": file})).await;
    assert_eq!(status, legal);
    api_post(&mut w.bob, "/api/files/purge", json!({"all": true})).await;
    run(&w.db, "UPDATE user_files SET deleted_at = 1").await;
    w.bob.get("/api/drive/list").await; // It empties the old trash.
    assert_eq!(w.row(file).await["id"], file, "it is still there");

    // The admin reads what it is, without its name, and can end the hold.
    run(&w.db, "UPDATE user_files SET deleted_at = NULL").await;
    let mut root = member(&w.state, "root");
    let r = root.get("/admin/safety").await;
    assert!(
        r.body
            .contains(&format!("held: a file in their drive, #{file}")),
        "{}",
        r.body
    );
    let hold = cap(&r.body, r#"name="lift" value="(\d+)""#);
    root.post("/admin/safety", &[("lift", &hold)]).await;
    assert_eq!(w.opens().await, ALL_OK);
}

#[tokio::test]
async fn a_report_of_an_intimate_image_hides_the_link_at_once_and_tells_the_owner() {
    let mut w = world().await;
    let file = w.linked().await;
    let where_ = full();
    let form = [
        ("where", where_.as_str()),
        ("who", "me"),
        ("contact", "a@example.org"),
        ("statement", "yes"),
        ("signature", "A Person"),
    ];
    let r = w.anyone().post("/report/intimate", &form).await;
    assert!(r.body.contains("we have your report"), "{}", r.body);
    assert_eq!(w.opens().await, ALL_HELD);
    let id = cap(&r.body, r"report number <strong>(\d+)");
    let ticket = member(&w.state, "root")
        .get(&format!("/admin/ticket/{id}"))
        .await;
    assert!(
        ticket.body.contains("Files with a link: 1."),
        "{}",
        ticket.body
    );
    let account = w.bob.get("/account").await;
    assert!(
        account.body.contains(&format!(
            "A link to <a href=\"/share/file/{file}\">a file in your drive</a> is hidden"
        )),
        "{}",
        account.body
    );
    assert!(
        w.bob
            .get(&format!("/share/file/{file}"))
            .await
            .body
            .contains("hidden after a report")
    );
}

#[tokio::test]
async fn a_hold_stands_against_a_save_that_was_under_way() {
    let mut w = world().await;
    let file = w.linked().await;
    let before = w.row(file).await;
    let version = before["version"].as_str().unwrap().to_string();
    let (more, rx) = tokio::sync::mpsc::channel::<Result<&str, std::io::Error>>(1);
    let slow = futures_util::stream::unfold(rx, async |mut rx| rx.recv().await.map(|b| (b, rx)));
    let save = Request::post(format!(
        "/api/files?name={NAME}&replace={file}&key={}&if={version}",
        key('K')
    ))
    .header("origin", format!("https://{COOP}"))
    .header("content-length", "32");
    let mut bob = member(&w.state, "bob");
    let saving = tokio::spawn(async move { bob.send(save, Body::from_stream(slow)).await.status });
    more.send(Ok("sixteen bytes 1!")).await.unwrap();
    // Taken, so the save is past its first look at the holds.
    more.send(Ok("sixteen ")).await.unwrap();
    while more.capacity() == 0 {
        tokio::task::yield_now().await;
    }
    let where_ = full();
    let form = [
        ("kind", "child-abuse"),
        ("where", where_.as_str()),
        ("details", "x"),
    ];
    w.anyone().post("/report", &form).await;
    assert_eq!(w.opens().await, ALL_HELD);
    more.send(Ok("bytes 2!")).await.unwrap();
    drop(more);
    assert_eq!(
        saving.await.unwrap(),
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
    );
    assert_eq!(w.row(file).await["version"], before["version"]);
    let r = w.bob.get(&format!("/api/files/dl?id={file}")).await;
    assert_eq!(r.body, "the sealed body of the file");
}

#[tokio::test]
async fn an_admin_hides_one_file_after_a_usual_report() {
    let mut w = world().await;
    let file = w.linked().await;
    let where_ = full();
    let form = [
        ("kind", "malware"),
        ("where", where_.as_str()),
        ("details", where_.as_str()),
    ];
    w.anyone().post("/report", &form).await;
    assert_eq!(w.opens().await, ALL_OK);
    let id: i64 = sqlx::query_scalar("SELECT MAX(id) FROM tickets")
        .fetch_one(&w.db)
        .await
        .unwrap();
    let said: String = sqlx::query_scalar("SELECT body FROM ticket_messages")
        .fetch_one(&w.db)
        .await
        .unwrap();
    assert!(said.contains(SECRET), "{said}");
    assert!(
        !said.contains("#k") && !said.contains("kkk"),
        "the server must not have the key of the link: {said}"
    );
    let mut root = member(&w.state, "root");
    let ticket = root.get(&format!("/admin/ticket/{id}")).await.body;
    let what = cap(&ticket, r#"name="what" value="(\d+:file:\d+)""#);
    assert!(what.ends_with(&format!(":file:{file}")));
    let form = [("what", what.as_str()), ("rule", "check")];
    root.post(&format!("/admin/ticket/{id}/hide"), &form).await;
    assert_eq!(w.opens().await, ALL_HELD);

    // The next file with the same number is a different one.
    for path in ["/api/files/del", "/api/files/purge"] {
        assert!(
            api_post(&mut w.bob, path, json!({"id": file}))
                .await
                .0
                .is_success()
        );
    }
    assert_eq!(w.linked().await, file, "the number is used again");
    assert_eq!(w.opens().await, ALL_OK);
    let ticket = root.get(&format!("/admin/ticket/{id}")).await.body;
    assert!(ticket.contains(&format!(
        "a file in their drive, #{file}, which they deleted"
    )));
}

#[tokio::test]
async fn a_member_who_cannot_make_a_link_hears_it_before_anything_changes() {
    let mut w = world_with("[limits.shares]\nlinks_per_member = 1").await;
    let no = async |c: &mut Client| {
        let r = c.get("/api/drive/links").await.body;
        serde_json::from_str::<Value>(&r).unwrap()["no"].clone()
    };
    assert_eq!(no(&mut w.bob).await, Value::Null);
    w.linked().await;
    assert_eq!(
        no(&mut w.bob).await,
        "One member can have 1 links at most. Stop one first."
    );
    run(
        &w.db,
        "DELETE FROM shares; UPDATE users SET joined_open = 1",
    )
    .await;
    let why = no(&mut w.bob).await;
    assert!(why.as_str().unwrap().contains("without an invite"));
}
