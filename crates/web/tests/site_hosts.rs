//! RS-122: the hosts member sites are served on (MEMBER-SITES.md §2, §5.2, §6, §8) and
//! `/tls/ask`, through the real router. Sites are made through RS-121's API, as WebCraft does.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::session::sha256_hex;
use n3xu5_web::state::AppState;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

const SEED_LIMITS: &str = "n3xu5-site-hosts-seed";

/// An instance with member pages on, and the intake limiter set to `msg` a minute.
async fn instance(msg: u32) -> AppState {
    instance_with(msg, "").await
}

/// As `instance`, with `extra` appended to the config (a `[files]` table, say).
async fn instance_with(msg: u32, extra: &str) -> AppState {
    instance_limits(msg, extra, &[]).await
}

/// As `instance_with`, with the seed's other `rate_limits` keys set too.
async fn instance_limits(msg: u32, extra: &str, limits: &[(&str, Value)]) -> AppState {
    let mut seed: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    seed["rate_limits"]["RL_AUTH"]["limit"] = 1000.into();
    seed["rate_limits"]["RL_MSG"]["limit"] = msg.into();
    for (k, v) in limits {
        seed["rate_limits"][*k] = v.clone();
    }
    // A file for each call: tests run as threads under `cargo test`, and each removes its own.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("{SEED_LIMITS}-{}-{n}.json", std::process::id()));
    std::fs::write(&path, seed.to_string()).unwrap();
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{seed}"
        {extra}
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        email_domain = "n3xu5.art"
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
    let _ = std::fs::remove_file(path);
    state
}

async fn uid(db: &SqlitePool, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn make_site(db: &SqlitePool, host: i64, name: &str) -> i64 {
    let id: i64 =
        sqlx::query_scalar("INSERT INTO sites (host_user, name) VALUES (?, ?) RETURNING id")
            .bind(host)
            .bind(name)
            .fetch_one(db)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO site_people (site_id, user_id, role, accepted_at)
         VALUES (?, ?, 'owner', unixepoch())",
    )
    .bind(id)
    .bind(host)
    .execute(db)
    .await
    .unwrap();
    id
}

fn sha_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn entry(path: &str, bytes: &[u8]) -> Value {
    serde_json::json!({ "path": path, "sha256": sha_of(bytes), "size": bytes.len() })
}

/// WebCraft: a client on the co-op origin holding a token for one site.
struct Wc {
    c: Client,
    bearer: String,
    site: i64,
}

async fn wc(state: &AppState, user: i64, site: i64) -> Wc {
    let db = state.db().await;
    let known: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sso_clients WHERE rp_id = 'webcraft'")
            .fetch_optional(&db)
            .await
            .unwrap();
    if known.is_none() {
        sqlx::query(
            "INSERT INTO sso_clients (rp_id, secret_hash, redirects, require_scope, label,
                                      oidc, pkce_optional, first_party, public)
             VALUES ('webcraft', '', '[\"http://127.0.0.1/callback\"]', '', 'WebCraft', 1, 0, 1, 1)",
        )
        .execute(&db)
        .await
        .unwrap();
    }
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).unwrap();
    let tok: String = b.iter().map(|x| format!("{x:02x}")).collect();
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (?, 'webcraft', ?, ?, unixepoch() + 3600)",
    )
    .bind(sha256_hex(&tok))
    .bind(user)
    .bind(format!("openid site:{site}"))
    .execute(&db)
    .await
    .unwrap();
    let mut c = Client::on(state);
    c.host = COOP.into();
    Wc {
        c,
        bearer: format!("Bearer {tok}"),
        site,
    }
}

impl Wc {
    async fn send(&mut self, method: &str, path: &str, body: Option<Value>) -> Res {
        let req = Request::builder()
            .method(method)
            .uri(format!("/api/sites/{}{path}", self.site))
            .header("authorization", &self.bearer);
        match body {
            Some(b) => {
                self.c
                    .send(
                        req.header("content-type", "application/json"),
                        Body::from(b.to_string()),
                    )
                    .await
            }
            None => self.c.send(req, Body::empty()).await,
        }
    }

    async fn get(&mut self, path: &str) -> Res {
        self.send("GET", path, None).await
    }

    async fn post(&mut self, path: &str, body: Value) -> Res {
        self.send("POST", path, Some(body)).await
    }

    /// Make a draft of `files` (and `review`), upload what's asked for, finish it. Answers the
    /// version and the draft's host name.
    async fn publish(
        &mut self,
        files: &[(&str, &[u8])],
        review: &[(&str, &[u8])],
    ) -> (i64, String) {
        let list = |l: &[(&str, &[u8])]| l.iter().map(|(p, b)| entry(p, b)).collect::<Vec<_>>();
        let r = self
            .post(
                "/drafts",
                serde_json::json!({ "label": "round one", "files": list(files), "review": list(review) }),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let made: Value = serde_json::from_str(&r.body).unwrap();
        let v = made["version"].as_i64().unwrap();
        for (_, bytes) in files.iter().chain(review) {
            if made["missing"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m == &sha_of(bytes))
            {
                let req = Request::put(format!("/api/sites/{}/blobs/{}", self.site, sha_of(bytes)))
                    .header("authorization", &self.bearer)
                    .header("content-length", bytes.len());
                let r = self.c.send(req, Body::from(bytes.to_vec())).await;
                assert_eq!(r.status, StatusCode::OK, "{}", r.body);
            }
        }
        let r = self.post(&format!("/drafts/{v}/finish"), Value::Null).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let url = serde_json::from_str::<Value>(&r.body).unwrap()["url"]
            .as_str()
            .unwrap()
            .to_string();
        let host = url
            .strip_prefix("https://")
            .unwrap()
            .trim_end_matches('/')
            .to_string();
        assert!(host.ends_with(&format!(".drafts.{COOP}")), "{host}");
        (v, host)
    }
}

async fn go_live(db: &SqlitePool, site: i64, version: i64) {
    // As the approval page will have made it (RS-123): pointing the site at the version.
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(version)
        .bind(site)
        .execute(db)
        .await
        .unwrap();
}

fn on(state: &AppState, host: &str) -> Client {
    let mut c = Client::on(state);
    c.host = host.into();
    c
}

fn origin_of(host: &str) -> String {
    format!("https://{host}")
}

async fn put_upload(c: &mut Client, query: &str, body: &[u8], origin: Option<&str>) -> Res {
    let mut req = Request::put(format!("/_n3xu5/uploads?{query}"))
        .header("content-length", body.len())
        .header("x-review-key", "the gate word");
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    c.send(req, Body::from(body.to_vec())).await
}

async fn post_note(c: &mut Client, body: &str, origin: Option<&str>) -> Res {
    let mut req = Request::post("/_n3xu5/notes").header("content-type", "application/json");
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    c.send(req, Body::from(body.to_string())).await
}

fn note_with(keys: &[&str], words: &str) -> String {
    let uploads: Vec<Value> = keys
        .iter()
        .map(|k| serde_json::json!({ "key": k }))
        .collect();
    serde_json::json!({
        "format": "webcraft-review-notes", "version": 1, "general": words, "uploads": uploads,
    })
    .to_string()
}

fn json_of(r: &Res) -> Value {
    serde_json::from_str(&r.body).unwrap_or(Value::Null)
}

async fn note_count(db: &SqlitePool, site: i64) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM site_notes WHERE site_id = ?")
        .bind(site)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn hold(db: &SqlitePool, user: i64, site: i64) {
    let event: i64 = sqlx::query_scalar(
        "INSERT INTO safety_events (category) VALUES ('csam-report') RETURNING id",
    )
    .fetch_one(db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO content_holds (user_id, slug, event_id) VALUES (?, ?, ?)")
        .bind(user)
        .bind(n3xu5_web::apps::safety::site_hold_slug(site))
        .bind(event)
        .execute(db)
        .await
        .unwrap();
}

const INDEX: &[u8] = b"<h1>live</h1>";
const REVIEW_INDEX: &[u8] = b"<h1>review</h1><script>review()</script>";
const A_INDEX: &[u8] = b"<p>a</p>";
const CSS: &[u8] = b"body{color:red}";

#[tokio::test]
async fn a_three_file_version_is_served_on_both_hosts_and_a_note_with_an_upload_comes_back() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w
        .publish(
            &[
                ("index.html", INDEX),
                ("a/index.html", A_INDEX),
                ("style.css", CSS),
            ],
            &[("index.html", REVIEW_INDEX)],
        )
        .await;
    go_live(&db, shop, v).await;
    let live = format!("shop.carol.{COOP}");

    // The draft host looks in the review layer first; the live host never does.
    let mut d = on(&state, &draft);
    let mut l = on(&state, &live);
    assert_eq!(d.get("/").await.body.as_bytes(), REVIEW_INDEX);
    assert_eq!(l.get("/").await.body.as_bytes(), INDEX);
    for c in [&mut d, &mut l] {
        assert_eq!(c.get("/a/").await.body.as_bytes(), A_INDEX);
        assert_eq!(c.get("/style.css").await.body.as_bytes(), CSS);
        assert_eq!(
            c.get("/style.css").await.headers["content-type"],
            "text/css"
        );
    }

    // The doorbell: carol hears at the outside address of her confirmed email factor.
    let fid: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method, confirmed) VALUES (?, 'email_code', 1) RETURNING id",
    )
    .bind(carol)
    .fetch_one(&db)
    .await
    .unwrap();
    let sealed = state.0.seal.seal(
        b"carol@example.org",
        format!("email:{carol}:{fid}").as_bytes(),
    );
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(sealed)
        .bind(fid)
        .execute(&db)
        .await
        .unwrap();
    let before = state.0.mailer.outbox().len();

    // A reviewer sends a photo, then a note that names it.
    let origin = origin_of(&draft);
    let r = put_upload(
        &mut d,
        "name=slot.jpg&note=for%20the%20hero",
        b"jpeg bytes",
        Some(&origin),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let key = json_of(&r)["key"].as_str().unwrap().to_string();
    assert!(key.len() >= 32, "128 bits at least: {key}");
    let words = "PRIVATE-WORDS-FROM-THE-REVIEWER";
    let r = post_note(&mut d, &note_with(&[&key], words), Some(&origin)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(json_of(&r)["ok"], true);
    assert!(!r.headers.contains_key("set-cookie"));

    // The people read both back through §5.1.
    let r = w.get("/notes").await;
    let notes = json_of(&r);
    assert_eq!(notes["notes"].as_array().unwrap().len(), 1, "{}", r.body);
    assert_eq!(notes["notes"][0]["version"], v);
    assert_eq!(notes["notes"][0]["body"]["general"], words);
    let r = w.get(&format!("/uploads/{key}")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, "jpeg bytes");
    // Never served publicly: not from either host.
    assert_eq!(
        d.get(&format!("/_n3xu5/uploads/{key}")).await.status,
        StatusCode::NOT_FOUND
    );
    // The claimed upload is attached to the note.
    let attached: Option<i64> =
        sqlx::query_scalar("SELECT note_id FROM site_uploads WHERE key = ?")
            .bind(&key)
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(attached.is_some());

    // One mail to the one person on the site, with nothing from the note in it.
    let outbox = state.0.mailer.outbox();
    let sent = &outbox[before..];
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].to, "carol@example.org");
    let all = format!("{} {}", sent[0].subject, sent[0].text);
    assert!(all.contains("New notes on shop"), "{all}");
    assert!(
        all.contains(&format!("https://{COOP}/sites/{shop}")),
        "{all}"
    );
    for secret in [
        words,
        &key,
        "slot.jpg",
        "hero",
        "jpeg",
        &draft,
        draft.split('.').next().unwrap(),
    ] {
        assert!(
            !all.contains(secret),
            "{secret} leaked into the mail: {all}"
        );
    }
}

#[tokio::test]
async fn every_header_of_section_six_on_each_host() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w
        .publish(
            &[
                ("index.html", INDEX),
                ("style.css", CSS),
                ("logo.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
                ("a/index.html", A_INDEX),
            ],
            &[],
        )
        .await;
    go_live(&db, shop, v).await;
    let live = format!("shop.carol.{COOP}");

    for (host, is_draft) in [(&live, false), (&draft, true)] {
        let mut c = on(&state, host);
        c.jar.insert("n3xu5_session".into(), "carol".into());
        for (path, ct, sandboxed, body) in [
            ("/", "text/html", true, INDEX),
            ("/style.css", "text/css", false, CSS),
            (
                "/logo.svg",
                "image/svg+xml",
                true,
                &b"<svg xmlns='http://www.w3.org/2000/svg'/>"[..],
            ),
        ] {
            let r = c.get(path).await;
            let at = format!("{host}{path}");
            assert_eq!(r.status, StatusCode::OK, "{at}");
            assert_eq!(r.body.as_bytes(), body, "{at}");
            assert_eq!(r.headers["content-type"], ct, "{at}");
            assert_eq!(r.headers["x-content-type-options"], "nosniff", "{at}");
            assert_eq!(
                r.headers["etag"].to_str().unwrap(),
                format!("\"{}\"", sha_of(body)),
                "{at}"
            );
            assert_eq!(r.headers["accept-ranges"], "bytes", "{at}");
            assert_eq!(
                r.headers.contains_key("content-security-policy"),
                sandboxed,
                "{at}"
            );
            if sandboxed {
                let csp = r.headers["content-security-policy"].to_str().unwrap();
                assert_eq!(csp, n3xu5_web::user_pages::member_csp(true), "{at}");
            }
            if is_draft {
                assert_eq!(r.headers["cache-control"], "private, no-store", "{at}");
                assert_eq!(r.headers["x-robots-tag"], "noindex", "{at}");
                assert_eq!(r.headers["referrer-policy"], "no-referrer", "{at}");
            } else {
                assert_eq!(r.headers["cache-control"], "public, max-age=60", "{at}");
                assert!(!r.headers.contains_key("x-robots-tag"), "{at}");
            }
            assert!(!r.headers.contains_key("set-cookie"), "no cookies: {at}");
        }
        // The same on a 404, and a redirect, of the draft host.
        if is_draft {
            for path in ["/nope", "/a"] {
                let r = c.get(path).await;
                assert_eq!(r.headers["cache-control"], "private, no-store", "{path}");
                assert_eq!(r.headers["x-robots-tag"], "noindex", "{path}");
                assert_eq!(r.headers["referrer-policy"], "no-referrer", "{path}");
            }
        }
    }
    // Scripts follow `[pages] scripts`: off adds script-src 'none' (checked at the helper).
    assert!(n3xu5_web::user_pages::member_csp(false).ends_with("script-src 'none'"));
}

#[tokio::test]
async fn range_requests_stream_from_the_store() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w
        .publish(&[("index.html", INDEX), ("clip.mp4", b"0123456789")], &[])
        .await;
    go_live(&db, shop, v).await;
    for host in [format!("shop.carol.{COOP}"), draft] {
        let mut c = on(&state, &host);
        let get = |range: &'static str| Request::get("/clip.mp4").header("range", range);
        let r = c.send(get("bytes=2-5"), Body::empty()).await;
        assert_eq!(r.status, StatusCode::PARTIAL_CONTENT, "{host}");
        assert_eq!(r.body, "2345");
        assert_eq!(r.headers["content-range"], "bytes 2-5/10");
        assert_eq!(r.headers["content-length"], "4");
        let r = c.send(get("bytes=-3"), Body::empty()).await;
        assert_eq!(r.body, "789");
        assert_eq!(r.headers["content-range"], "bytes 7-9/10");
        let r = c.send(get("bytes=8-"), Body::empty()).await;
        assert_eq!(r.body, "89");
        let r = c.send(get("bytes=50-60"), Body::empty()).await;
        assert_eq!(r.status, StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(r.headers["content-range"], "bytes */10");
        // Without a range, the whole file; HEAD has the length and no body.
        let r = c.get("/clip.mp4").await;
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.body, "0123456789");
        let r = c.send(Request::head("/clip.mp4"), Body::empty()).await;
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.headers["content-length"], "10");
        assert_eq!(r.headers["content-type"], "video/mp4");
        assert!(r.body.is_empty());
    }
}

#[tokio::test]
async fn directory_redirects_and_the_two_kinds_of_404() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let blog = make_site(&db, carol, "blog").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w
        .publish(
            &[
                ("index.html", INDEX),
                ("a/index.html", A_INDEX),
                ("about.html", b"about"),
                ("404.html", b"<p>custom missing</p>"),
            ],
            &[],
        )
        .await;
    go_live(&db, shop, v).await;
    let mut w2 = wc(&state, carol, blog).await;
    let (v2, draft2) = w2.publish(&[("index.html", INDEX)], &[]).await;
    go_live(&db, blog, v2).await;

    for host in [format!("shop.carol.{COOP}"), draft] {
        let mut c = on(&state, &host);
        let r = c.get("/a").await;
        assert_eq!(r.status, StatusCode::PERMANENT_REDIRECT, "{host}");
        assert_eq!(r.location.as_deref(), Some("/a/"));
        let r = c.get("/a?x=1").await;
        assert_eq!(r.location.as_deref(), Some("/a/?x=1"));
        assert_eq!(c.get("/about").await.body, "about", "a.html");
        let r = c.get("/missing").await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert_eq!(r.body, "<p>custom missing</p>");
        assert_eq!(r.headers["content-type"], "text/html");
        // Nothing under /_n3xu5/ comes from files, whatever 404.html says.
        let r = c.get("/_n3xu5/anything").await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert_eq!(r.body, "not found");
        // Only GET and HEAD.
        let r = c.send(Request::post("/"), Body::empty()).await;
        assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED, "{host}");
    }
    for host in [format!("blog.carol.{COOP}"), draft2] {
        let mut c = on(&state, &host);
        let r = c.get("/missing").await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert_eq!(r.body, "not found");
        assert!(
            r.headers["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/plain")
        );
    }
}

#[tokio::test]
async fn unknown_closed_and_expired_hosts_are_one_plain_404() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    let origin = origin_of(&draft);

    // No live version yet; a name that isn't a site; a handle that isn't a member; the
    // upper-case handle is the same member.
    assert_eq!(
        on(&state, &format!("shop.carol.{COOP}"))
            .get("/")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    go_live(&db, shop, v).await;
    assert_eq!(
        on(&state, &format!("shop.carol.{COOP}"))
            .get("/")
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        on(&state, &format!("shop.CAROL.{COOP}"))
            .get("/")
            .await
            .status,
        StatusCode::OK
    );
    for host in [
        format!("blog.carol.{COOP}"),
        format!("shop.nobody.{COOP}"),
        format!("{}.drafts.{COOP}", "a".repeat(26)),
        format!("short.drafts.{COOP}"),
        format!("shop.carol.other.{COOP}"),
    ] {
        let r = on(&state, &host).get("/").await;
        assert!(
            r.status == StatusCode::NOT_FOUND || r.status == StatusCode::MISDIRECTED_REQUEST,
            "{host}: {}",
            r.status
        );
    }
    let unknown = on(&state, &format!("{}.drafts.{COOP}", "a".repeat(26)))
        .get("/")
        .await;

    // Expired: the same answer as a draft that never was, and the intake takes nothing.
    let mut d = on(&state, &draft);
    assert_eq!(d.get("/").await.status, StatusCode::OK);
    sqlx::query("UPDATE site_versions SET expires_at = unixepoch() - 1 WHERE id = ?")
        .bind(v)
        .execute(&db)
        .await
        .unwrap();
    let r = d.get("/").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(
        (r.body.as_str(), r.headers["content-type"].to_str().unwrap()),
        (
            unknown.body.as_str(),
            unknown.headers["content-type"].to_str().unwrap()
        )
    );
    assert_eq!(
        put_upload(&mut d, "name=a.jpg", b"x", Some(&origin))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post_note(&mut d, &note_with(&[], "w"), Some(&origin))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(note_count(&db, shop).await, 0);

    // Closed through the API: dead, though the version stays.
    sqlx::query("UPDATE site_versions SET expires_at = unixepoch() + 1000 WHERE id = ?")
        .bind(v)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(d.get("/").await.status, StatusCode::OK);
    let r = w.post(&format!("/drafts/{v}/close"), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(d.get("/").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        post_note(&mut d, &note_with(&[], "w"), Some(&origin))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_held_site_is_451_on_both_hosts() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    go_live(&db, shop, v).await;
    let live = format!("shop.carol.{COOP}");
    assert_eq!(on(&state, &live).get("/").await.status, StatusCode::OK);
    hold(&db, carol, shop).await;
    for host in [&live, &draft] {
        let r = on(&state, host).get("/").await;
        assert_eq!(
            r.status,
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            "{host}"
        );
        assert!(!r.body.contains("live"));
    }
    let mut d = on(&state, &draft);
    let r = post_note(&mut d, &note_with(&[], "w"), Some(&origin_of(&draft))).await;
    assert_eq!(r.status, StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS);
    assert_eq!(note_count(&db, shop).await, 0, "a held draft takes nothing");
}

#[tokio::test]
async fn a_hidden_site_is_451_on_both_hosts_and_its_number_starts_clean() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    go_live(&db, shop, v).await;
    let live = format!("shop.carol.{COOP}");
    sqlx::query("INSERT INTO hidden_pages (user_id, slug) VALUES (?, 'site:' || ?)")
        .bind(carol)
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    for host in [&live, &draft] {
        let r = on(&state, host).get("/").await;
        assert_eq!(
            r.status,
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            "{host}"
        );
    }
    sqlx::query("DELETE FROM sites WHERE id = ?")
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM hidden_pages")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0, "the next site may get this one's number");
}

#[tokio::test]
async fn the_intake_wants_the_drafts_own_origin_and_ignores_the_gate_word() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (_, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    let mut d = on(&state, &draft);
    let other = format!("https://other.drafts.{COOP}");
    for origin in [
        None,
        Some("https://evil.example"),
        Some(other.as_str()),
        Some("http://x"),
    ] {
        let r = put_upload(&mut d, "name=a.jpg", b"x", origin).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{origin:?}");
        let r = post_note(&mut d, &note_with(&[], "w"), origin).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{origin:?}");
    }
    let stored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_uploads")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored + note_count(&db, shop).await, 0);
    // The right origin works with the gate word sent (put_upload sends `X-Review-Key`) and
    // without it.
    let origin = origin_of(&draft);
    assert_eq!(
        put_upload(&mut d, "name=a.jpg", b"x", Some(&origin))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        post_note(&mut d, &note_with(&[], "w"), Some(&origin))
            .await
            .status,
        StatusCode::OK
    );
    // Wrong methods on the two routes.
    let r = d.send(Request::get("/_n3xu5/notes"), Body::empty()).await;
    assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
    let r = d
        .send(Request::post("/_n3xu5/uploads"), Body::empty())
        .await;
    assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
    // The live host has no intake: those paths are plain GET/HEAD there.
    let v: i64 = sqlx::query_scalar("SELECT id FROM site_versions WHERE site_id = ?")
        .bind(shop)
        .fetch_one(&db)
        .await
        .unwrap();
    go_live(&db, shop, v).await;
    let mut l = on(&state, &format!("shop.carol.{COOP}"));
    let r = post_note(
        &mut l,
        &note_with(&[], "w"),
        Some(&origin_of(&format!("shop.carol.{COOP}"))),
    )
    .await;
    assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn a_note_naming_a_file_that_isnt_this_drafts_or_is_already_used_stores_nothing() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (_, one) = w.publish(&[("index.html", INDEX)], &[]).await;
    let (_, two) = w.publish(&[("index.html", b"two")], &[]).await;
    let mut d1 = on(&state, &one);
    let mut d2 = on(&state, &two);
    let r = put_upload(&mut d1, "name=a.jpg", b"x", Some(&origin_of(&one))).await;
    let key = json_of(&r)["key"].as_str().unwrap().to_string();

    // Another draft's key, a key nobody holds, and a body that isn't the format.
    let r = post_note(&mut d2, &note_with(&[&key], "w"), Some(&origin_of(&two))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let r = post_note(&mut d1, &note_with(&["nope"], "w"), Some(&origin_of(&one))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = post_note(&mut d1, "{\"format\":\"x\"}", Some(&origin_of(&one))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = post_note(&mut d1, "not json", Some(&origin_of(&one))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(note_count(&db, shop).await, 0, "nothing stored");

    // One good key and one bad: the whole note is refused, and the good key stays free.
    let r = post_note(
        &mut d1,
        &note_with(&[&key, "nope"], "w"),
        Some(&origin_of(&one)),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(note_count(&db, shop).await, 0);
    let r = post_note(&mut d1, &note_with(&[&key], "w"), Some(&origin_of(&one))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // Now another note can't claim it.
    let r = post_note(
        &mut d1,
        &note_with(&[&key], "again"),
        Some(&origin_of(&one)),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(note_count(&db, shop).await, 1);

    // Too big a body is refused before it's read in full.
    let big = format!(
        "{{\"format\":\"webcraft-review-notes\",\"version\":1,\"pad\":\"{}\"}}",
        "x".repeat(300_000)
    );
    let r = post_note(&mut d1, &big, Some(&origin_of(&one))).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn per_draft_caps_name_and_note_limits_and_the_links_life() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    let (_, other_draft) = w.publish(&[("index.html", b"two")], &[]).await;
    let mut d = on(&state, &draft);
    let origin = origin_of(&draft);

    // name: 1 to 255 bytes; note: 300 characters at most.
    for q in [
        "".to_string(),
        "name=".to_string(),
        format!("name={}", "a".repeat(256)),
        format!("name=a.jpg&note={}", "n".repeat(301)),
        "name=a%00b".to_string(),
    ] {
        let r = put_upload(&mut d, &q, b"x", Some(&origin)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{q:.40}");
    }
    let ok = format!("name={}&note={}", "a".repeat(255), "n".repeat(300));
    assert_eq!(
        put_upload(&mut d, &ok, b"x", Some(&origin)).await.status,
        StatusCode::OK
    );
    // One file is never more than a site file may be, whatever the draft's total allows: the
    // declared length alone refuses it, before any body.
    let r = d
        .send(
            Request::put("/_n3xu5/uploads?name=big.jpg")
                .header("origin", &origin)
                .header("content-length", 25 * 1024 * 1024 + 1),
            Body::from(&b"x"[..]),
        )
        .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    // A body with no Content-Length is refused before it's read.
    let r = d
        .send(
            Request::put("/_n3xu5/uploads?name=a.jpg").header("origin", &origin),
            Body::from_stream(futures_util::stream::once(async {
                Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"x"))
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::LENGTH_REQUIRED);

    // 1 GiB of uploads in all: this draft is nearly full (rows put in directly), the next isn't.
    let near = 1i64 << 30; // with the one byte already sent, the draft is exactly full
    sqlx::query(
        "INSERT INTO site_uploads (site_id, version_id, key, name, size, store_key)
         VALUES (?, ?, 'filler', 'f.bin', ?, 'x/u/filler.bin')",
    )
    .bind(shop)
    .bind(v)
    .bind(near - 1)
    .execute(&db)
    .await
    .unwrap();
    let r = put_upload(&mut d, "name=big.bin", b"0123456789", Some(&origin)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    let mut d2 = on(&state, &other_draft);
    // (The filler also counts against carol's quota, which is far larger.)
    let r = put_upload(
        &mut d2,
        "name=small.bin",
        b"0123456789",
        Some(&origin_of(&other_draft)),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // 500 notes a draft.
    for _ in 0..500 {
        sqlx::query(
            "INSERT INTO site_notes (site_id, version_id, body) VALUES (?, ?, '{\"n\":1}')",
        )
        .bind(shop)
        .bind(v)
        .execute(&db)
        .await
        .unwrap();
    }
    let r = post_note(&mut d, &note_with(&[], "one too many"), Some(&origin)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    assert_eq!(note_count(&db, shop).await, 500);
    let r = post_note(
        &mut d2,
        &note_with(&[], "fine"),
        Some(&origin_of(&other_draft)),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);

    // An anonymous note or upload doesn't push the link's death out: it stays where it was.
    sqlx::query("UPDATE site_versions SET expires_at = unixepoch() + 60 WHERE id = ?")
        .bind(v)
        .execute(&db)
        .await
        .unwrap();
    let r = put_upload(&mut d, "name=tiny.bin", b"x", Some(&origin)).await;
    assert_eq!(
        r.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "still full: {}",
        r.body
    );
    sqlx::query("DELETE FROM site_uploads WHERE key = 'filler'")
        .execute(&db)
        .await
        .unwrap();
    let r = put_upload(&mut d, "name=tiny.bin", b"x", Some(&origin)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let expires: i64 = sqlx::query_scalar("SELECT expires_at FROM site_versions WHERE id = ?")
        .bind(v)
        .fetch_one(&db)
        .await
        .unwrap();
    let want = i64::try_from(unix_now()).unwrap() + 60;
    assert!((expires - want).abs() < 30, "{expires} vs {want}");
}

#[tokio::test]
async fn a_note_is_refused_on_a_full_disk_and_counts_against_the_hosts_quota() {
    // Full disk: refused before anything is stored.
    let full = instance_with(
        1000,
        &format!(
            "data_dir = \"{}\"\n[files]\nmin_free_bytes = 9223372036854775807",
            env!("CARGO_TARGET_TMPDIR")
        ),
    )
    .await;
    let db = full.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    // (A draft row put in directly: on a full disk the API can't take its blobs either.)
    let secret = "abcdefghijklmnopqrstuvwxyz".to_string();
    let draft = format!("{secret}.drafts.{COOP}");
    sqlx::query(
        "INSERT INTO site_versions (site_id, state, secret_hash, expires_at)
         VALUES (?, 'draft', ?, unixepoch() + 3600)",
    )
    .bind(shop)
    .bind(sha256_hex(&secret))
    .execute(&db)
    .await
    .unwrap();
    let mut d = on(&full, &draft);
    let r = post_note(&mut d, &note_with(&[], "hello"), Some(&origin_of(&draft))).await;
    assert_eq!(r.status, StatusCode::INSUFFICIENT_STORAGE, "{}", r.body);
    assert_eq!(note_count(&db, shop).await, 0);

    // Quota: notes already held count in the host's used figure, and a note over it is refused.
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    let mut d = on(&state, &draft);
    let origin = origin_of(&draft);
    let note = note_with(&[], "hello");
    let r = post_note(&mut d, &note, Some(&origin)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let used: i64 =
        sqlx::query_scalar("SELECT LENGTH(CAST(body AS BLOB)) FROM site_notes WHERE site_id = ?")
            .bind(shop)
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(used >= note.len() as i64);
    // Room for the held note and one byte short of a second.
    let blobs: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(size), 0) FROM site_blobs WHERE site_id = ?")
            .bind(shop)
            .fetch_one(&db)
            .await
            .unwrap();
    sqlx::query("UPDATE users SET files_quota = ? WHERE id = ?")
        .bind(blobs + used + note.len() as i64 - 1)
        .bind(carol)
        .execute(&db)
        .await
        .unwrap();
    let r = post_note(&mut d, &note, Some(&origin)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    assert_eq!(note_count(&db, shop).await, 1);
    let _ = v;
}

#[tokio::test]
async fn the_intake_is_limited_per_ip() {
    let state = instance(2).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (_, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    let mut d = on(&state, &draft);
    let origin = origin_of(&draft);
    for _ in 0..2 {
        assert_eq!(
            put_upload(&mut d, "name=a", b"x", Some(&origin))
                .await
                .status,
            StatusCode::OK
        );
    }
    assert_eq!(
        put_upload(&mut d, "name=a", b"x", Some(&origin))
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        post_note(&mut d, &note_with(&[], "w"), Some(&origin))
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Reading isn't limited.
    assert_eq!(d.get("/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn tls_ask_answers_only_the_box_and_only_for_live_unheld_sites() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let blog = make_site(&db, carol, "blog").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    let _ = blog;
    let ask = |host: &'static str, domain: String| {
        let mut c = Client::on(&state);
        c.host = host.into();
        async move { c.get(&format!("/tls/ask?domain={domain}")).await }
    };
    let live = format!("shop.carol.{COOP}");

    // Not live yet: no. Live: yes, from each spelling of loopback.
    assert_eq!(
        ask("127.0.0.1:2019", live.clone()).await.status,
        StatusCode::NOT_FOUND
    );
    go_live(&db, shop, v).await;
    // Caddy in its own container asks by n3xu5d's name on the private network.
    for host in [
        "127.0.0.1:2019",
        "127.0.0.1",
        "localhost",
        "[::1]:2019",
        "n3xu5d:8080",
    ] {
        assert_eq!(
            ask(host, live.clone()).await.status,
            StatusCode::OK,
            "{host}"
        );
    }
    assert_eq!(
        ask("127.0.0.1", format!("SHOP.Carol.{COOP}")).await.status,
        StatusCode::OK
    );
    // Anyone else asking: a plain 404, even for a live site.
    for host in [
        COOP,
        HOST,
        "shop.carol.n3xu5.art",
        "127.0.0.1.evil.example",
        "example.org",
        "n3xu5d",
    ] {
        let r = ask(host, live.clone()).await;
        assert!(
            r.status == StatusCode::NOT_FOUND || r.status == StatusCode::MISDIRECTED_REQUEST,
            "{host}: {}",
            r.status
        );
        assert_ne!(r.status, StatusCode::OK, "{host}");
    }
    assert_eq!(ask(COOP, live.clone()).await.status, StatusCode::NOT_FOUND);
    // No: a draft host (the wildcard covers it), an unknown site, a member's page, the apex, a
    // name with no domain at all.
    for domain in [
        draft.clone(),
        format!("blog.carol.{COOP}"),
        format!("nobody.carol.{COOP}"),
        format!("carol.{COOP}"),
        COOP.to_string(),
        "shop.carol.example.org".to_string(),
        String::new(),
    ] {
        assert_eq!(
            ask("127.0.0.1", domain.clone()).await.status,
            StatusCode::NOT_FOUND,
            "{domain}"
        );
    }
    // No: held.
    hold(&db, carol, shop).await;
    assert_eq!(
        ask("127.0.0.1", live.clone()).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn member_pages_and_the_reserved_handle_are_as_they_were() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, _) = w.publish(&[("index.html", INDEX)], &[]).await;
    go_live(&db, shop, v).await;
    // One label under the tenant is still a member's page (and not the site's).
    let r = on(&state, &format!("carol.{COOP}")).get("/").await;
    assert_ne!(r.body.as_bytes(), INDEX);
    assert!(state.reserved_handle("drafts"));
    assert!(state.reserved_handle("Drafts"));
}

/// Give `user` a confirmed email sign-in factor at `addr`, so the doorbell can reach them.
async fn give_address(state: &AppState, user: i64, addr: &str) {
    let db = state.db().await;
    let fid: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method, confirmed) VALUES (?, 'email_code', 1) RETURNING id",
    )
    .bind(user)
    .fetch_one(&db)
    .await
    .unwrap();
    let sealed = state
        .0
        .seal
        .seal(addr.as_bytes(), format!("email:{user}:{fid}").as_bytes());
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(sealed)
        .bind(fid)
        .execute(&db)
        .await
        .unwrap();
}

/// A site for `host` with a published draft; answers the draft's host name.
async fn site_with_draft(state: &AppState, host: i64, name: &str) -> (i64, String) {
    let site = make_site(&state.db().await, host, name).await;
    let mut w = wc(state, host, site).await;
    let (_, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    (site, draft)
}

/// D-54: the doorbell has its own budget per site, is outside the site-wide one and
/// the members' shares.
#[tokio::test]
async fn the_doorbell_has_its_own_budget_per_site_and_is_outside_the_members_budget() {
    let state = instance_limits(
        1000,
        "",
        &[
            (
                "RL_DOORBELL",
                serde_json::json!({"limit": 2, "period": 86400}),
            ),
            (
                "RL_SEND_SITE",
                serde_json::json!({"limit": 20, "period": 86400}),
            ),
        ],
    )
    .await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    give_address(&state, carol, "carol@example.org").await;
    let (shop, shop_draft) = site_with_draft(&state, carol, "shop").await;
    let (_, blog_draft) = site_with_draft(&state, carol, "blog").await;
    let note = |words: &str| note_with(&[], words);
    let ring = async |host: &str, words: &str| {
        let before = state.0.mailer.outbox().len();
        let mut c = on(&state, host);
        let r = post_note(&mut c, &note(words), Some(&origin_of(host))).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        state.0.mailer.outbox().len() - before
    };
    // Two mails fit the shop's budget; the third note is saved but its mail isn't sent.
    assert_eq!(ring(&shop_draft, "one").await, 1);
    assert_eq!(ring(&shop_draft, "two").await, 1);
    assert_eq!(ring(&shop_draft, "three").await, 0);
    assert_eq!(note_count(&db, shop).await, 3);
    // Another site still has its own.
    assert_eq!(ring(&blog_draft, "one").await, 1);
    // Neither the site-wide budget nor any member's share was touched by the three mails.
    let day = n3xu5_web::ratelimit::utc_day();
    assert!(state.limiters().await.share_allows(1, day));
    assert!(
        state
            .limiters()
            .await
            .allow(n3xu5_web::ratelimit::Bucket::SendSite, "site")
    );
    assert!(!state.limiters().await.share_record(1, false, day));
}

/// RS-136: a live site's manifest is read once per version, not once per request.
#[tokio::test]
async fn a_second_get_on_a_live_site_reads_no_file_rows() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, _) = w.publish(&[("index.html", INDEX)], &[]).await;
    go_live(&db, shop, v).await;
    let mut l = on(&state, &format!("shop.carol.{COOP}"));
    assert_eq!(l.get("/").await.body.as_bytes(), INDEX);
    assert_eq!(state.site_cache().await.len(), 1);
    // Take the rows away: only a cached manifest can still answer.
    sqlx::query("DELETE FROM site_files WHERE version_id = ?")
        .bind(v)
        .execute(&db)
        .await
        .unwrap();
    let again = l.get("/").await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.body.as_bytes(), INDEX);
}

/// RS-136: going live with another version, putting one back, and a site being gone are all
/// seen on the next request, cached or not.
#[tokio::test]
async fn a_version_change_is_seen_at_once_despite_the_cache() {
    let state = instance(1000).await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v1, _) = w.publish(&[("index.html", INDEX)], &[]).await;
    let (v2, _) = w.publish(&[("index.html", A_INDEX)], &[]).await;
    let mut l = on(&state, &format!("shop.carol.{COOP}"));
    assert_eq!(l.get("/").await.status, StatusCode::NOT_FOUND, "none live");
    go_live(&db, shop, v1).await;
    assert_eq!(l.get("/").await.body.as_bytes(), INDEX);
    go_live(&db, shop, v2).await;
    assert_eq!(l.get("/").await.body.as_bytes(), A_INDEX);
    // Put back, as the approval page does: the version's `live_from` moves too.
    go_live(&db, shop, v1).await;
    sqlx::query("UPDATE site_versions SET live_from = 12345 WHERE id = ?")
        .bind(v1)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(l.get("/").await.body.as_bytes(), INDEX);
    // Nothing live again, then a hold.
    sqlx::query("UPDATE sites SET live_version = NULL WHERE id = ?")
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(l.get("/").await.status, StatusCode::NOT_FOUND);
    go_live(&db, shop, v1).await;
    assert_eq!(l.get("/").await.body.as_bytes(), INDEX);
    hold(&db, carol, shop).await;
    assert_eq!(
        l.get("/").await.status,
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
    );
}

/// RS-136: live-site requests are limited per client, with a plain 429; drafts and other
/// hosts aren't touched by it.
#[tokio::test]
async fn live_site_requests_are_limited_per_ip() {
    let state = instance_limits(
        1000,
        "",
        &[(
            "RL_SITE_READ",
            serde_json::json!({"limit": 3, "period": 60}),
        )],
    )
    .await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = make_site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, draft) = w.publish(&[("index.html", INDEX)], &[]).await;
    go_live(&db, shop, v).await;
    let mut l = on(&state, &format!("shop.carol.{COOP}"));
    for _ in 0..3 {
        assert_eq!(l.get("/").await.status, StatusCode::OK);
    }
    let r = l.get("/").await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(r.body.len() < 200 && !r.body.contains('<'), "{}", r.body);
    assert_eq!(on(&state, &draft).get("/").await.status, StatusCode::OK);
}
