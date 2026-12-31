//! Member sites (MEMBER-SITES.md): RS-120's site scopes at the authorize step (`site:<id>` and
//! the `site:pick` picker) and the `SiteToken` check every `/api/sites/{id}/…` handler makes.
//! The extractor is exercised through a small router of its own here; RS-121 adds the real
//! routes.

mod common;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use axum::routing::get;
use base64::Engine as _;
use bytes::Bytes;
use common::*;
use n3xu5_store::{Namespace, keys};
use n3xu5_web::access::{self, ObjectRef};
use n3xu5_web::session::sha256_hex;
use n3xu5_web::site_token::SiteToken;
use n3xu5_web::state::AppState;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower::ServiceExt;

const CB: &str = "http://127.0.0.1:50999/callback";
const PW: &str = "correct-horse-battery";

fn b64u(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

struct Pkce {
    verifier: String,
    challenge: String,
}

fn pkce() -> Pkce {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).unwrap();
    let verifier = b64u(&b);
    let challenge = b64u(&Sha256::digest(verifier.as_bytes()));
    Pkce {
        verifier,
        challenge,
    }
}

fn authorize_url(client_id: &str, scope: &str, p: &Pkce) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", CB)
        .append_pair("scope", scope)
        .append_pair("state", "st")
        .append_pair("code_challenge", &p.challenge)
        .append_pair("code_challenge_method", "S256");
    format!("/oidc/authorize?{}", q.finish())
}

fn query(location: &str) -> std::collections::BTreeMap<String, String> {
    url::Url::parse(location)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

/// The picker's form fields for this request, plus `extra`.
fn pick_form<'a>(
    scope: &'a str,
    p: &'a Pkce,
    extra: (&'a str, &'a str),
) -> Vec<(&'a str, &'a str)> {
    vec![
        ("step", "pick"),
        ("response_type", "code"),
        ("client_id", "webcraft"),
        ("redirect_uri", CB),
        ("scope", scope),
        ("state", "st"),
        ("code_challenge", &p.challenge),
        ("code_challenge_method", "S256"),
        extra,
    ]
}

/// The WebCraft client as RS-124 registers it: public, first-party, a loopback redirect.
async fn register_webcraft(db: &SqlitePool) {
    sqlx::query(
        "INSERT INTO sso_clients (rp_id, secret_hash, redirects, require_scope, label,
                                  oidc, pkce_optional, first_party, public)
         VALUES ('webcraft', '', '[\"http://127.0.0.1/callback\"]', '', 'WebCraft', 1, 0, 1, 1)",
    )
    .execute(db)
    .await
    .unwrap();
}

async fn uid(db: &SqlitePool, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn site(db: &SqlitePool, host: i64, name: &str) -> i64 {
    let id: i64 =
        sqlx::query_scalar("INSERT INTO sites (host_user, name) VALUES (?, ?) RETURNING id")
            .bind(host)
            .bind(name)
            .fetch_one(db)
            .await
            .unwrap();
    join(db, id, host, "owner", true).await;
    id
}

async fn join(db: &SqlitePool, site: i64, user: i64, role: &str, accepted: bool) {
    sqlx::query(
        "INSERT INTO site_people (site_id, user_id, role, accepted_at)
         VALUES (?, ?, ?, CASE WHEN ? THEN unixepoch() END)",
    )
    .bind(site)
    .bind(user)
    .bind(role)
    .bind(accepted)
    .execute(db)
    .await
    .unwrap();
}

/// Redeem a code as the public client; answers the token response.
async fn redeem(c: &mut Client, code: &str, p: &Pkce) -> Value {
    let body = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", CB),
        ("code_verifier", p.verifier.as_str()),
        ("client_id", "webcraft"),
    ]
    .iter()
    .map(|(k, v)| format!("{k}={}", enc(v)))
    .collect::<Vec<_>>()
    .join("&");
    let r = c
        .send(
            Request::post("/oidc/token")
                .header("content-type", "application/x-www-form-urlencoded"),
            Body::from(body),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    serde_json::from_str(&r.body).unwrap()
}

/// A token row as the token endpoint writes it, for the extractor's tests.
async fn token(db: &SqlitePool, client: &str, user: i64, scope: &str, ttl: i64) -> String {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).unwrap();
    let tok = b64u(&b);
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (?, ?, ?, ?, unixepoch() + ?)",
    )
    .bind(sha256_hex(&tok))
    .bind(client)
    .bind(user)
    .bind(scope)
    .bind(ttl)
    .execute(db)
    .await
    .unwrap();
    tok
}

/// A router with two routes behind `SiteToken`, as RS-121's will be.
fn api(state: &AppState) -> Router {
    async fn ok(t: SiteToken) -> String {
        format!("{} {}", t.user_id.0, t.site_id)
    }
    Router::new()
        .route("/api/sites/{id}/versions", get(ok))
        .route("/api/sites/{id}/drafts", axum::routing::post(ok))
        .with_state(state.clone())
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, String, axum::http::HeaderMap) {
    let mut req = Request::builder().method(method).uri(path);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let h = res.headers().clone();
    let body =
        String::from_utf8(to_bytes(res.into_body(), 1 << 16).await.unwrap().to_vec()).unwrap();
    (status, body, h)
}

#[tokio::test]
async fn site_pick_lists_the_persons_sites_and_the_token_names_the_one_chosen() {
    let (mut c, state) = Client::new().await;
    let db = state.db().await;
    register_webcraft(&db).await;
    let carol = uid(&db, "carol").await;
    let bob = uid(&db, "bob").await;
    let dana = uid(&db, "dana").await;
    let shop = site(&db, carol, "shop").await;
    let blog = site(&db, bob, "blog").await;
    join(&db, blog, carol, "editor", true).await;
    let invited = site(&db, dana, "secret-plans").await;
    join(&db, invited, carol, "editor", false).await;

    c.login("carol", PW).await;
    let p = pkce();
    let scope = "openid site:pick";
    let picker = c.get(&authorize_url("webcraft", scope, &p)).await;
    assert_eq!(picker.status, StatusCode::OK, "{}", picker.body);
    assert!(picker.body.contains("Which site should"));
    assert!(picker.body.contains(">shop<") && picker.body.contains(">blog<"));
    assert!(picker.body.contains("hosted by bob, you're an editor"));
    assert!(
        !picker.body.contains("secret-plans"),
        "an invitation not yet accepted isn't a site to pick"
    );
    assert!(picker.body.contains("New site"), "carol may publish");

    // Not on that site: the picker again, nothing issued.
    let blog_id = blog.to_string();
    let r = c
        .post(
            "/oidc/authorize",
            &pick_form(scope, &p, ("site", &invited.to_string())),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("You aren't on that site."));

    let r = c
        .post("/oidc/authorize", &pick_form(scope, &p, ("site", &blog_id)))
        .await;
    let next = r.next().expect("a way back to WebCraft");
    assert!(next.starts_with(CB), "{next}");
    let tok = redeem(&mut c, &query(&next)["code"], &p).await;
    assert_eq!(tok["scope"], format!("openid site:{blog}"));

    let app = api(&state);
    let bearer = format!("Bearer {}", tok["access_token"].as_str().unwrap());
    let (s, body, _) = call(
        &app,
        "GET",
        &format!("/api/sites/{blog}/versions"),
        &[("authorization", &bearer)],
    )
    .await;
    assert_eq!((s, body), (StatusCode::OK, format!("{carol} {blog}")));
    let (s, _, _) = call(
        &app,
        "GET",
        &format!("/api/sites/{shop}/versions"),
        &[("authorization", &bearer)],
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNAUTHORIZED,
        "the token reaches one site only"
    );

    // Asking for a site by id: straight back for a first-party client, scope as asked.
    let p = pkce();
    let r = c
        .get(&authorize_url(
            "webcraft",
            &format!("openid site:{shop}"),
            &p,
        ))
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let tok = redeem(&mut c, &query(r.location.as_deref().unwrap())["code"], &p).await;
    assert_eq!(tok["scope"], format!("openid site:{shop}"));
}

#[tokio::test]
async fn the_picker_makes_a_new_site_only_for_someone_who_may_publish() {
    let (mut c, state) = Client::new().await;
    let db = state.db().await;
    register_webcraft(&db).await;
    let carol = uid(&db, "carol").await;
    site(&db, carol, "shop").await;
    c.login("carol", PW).await;
    let p = pkce();
    let scope = "openid site:pick";

    let r = c
        .post(
            "/oidc/authorize",
            &pick_form(scope, &p, ("new_site", "Bad Name")),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("1 to 32 lowercase letters"), "{}", r.body);
    let r = c
        .post(
            "/oidc/authorize",
            &pick_form(scope, &p, ("new_site", "shop")),
        )
        .await;
    assert!(r.body.contains("You already have a site with that name."));

    let r = c
        .post(
            "/oidc/authorize",
            &pick_form(scope, &p, ("new_site", "chair-co")),
        )
        .await;
    let tok = redeem(&mut c, &query(&r.next().unwrap())["code"], &p).await;
    let (id, role): (i64, String) = sqlx::query_as(
        "SELECT s.id, sp.role FROM sites s JOIN site_people sp ON sp.site_id = s.id
          WHERE s.host_user = ? AND s.name = 'chair-co' AND sp.user_id = ?
            AND sp.accepted_at IS NOT NULL",
    )
    .bind(carol)
    .bind(carol)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(role, "owner", "the host owns a new site from the start");
    assert_eq!(tok["scope"], format!("openid site:{id}"));

    // An account made without an invite can't, while pages are by request.
    sqlx::query("UPDATE users SET joined_open = 1 WHERE id = ?")
        .bind(carol)
        .execute(&db)
        .await
        .unwrap();
    let picker = c.get(&authorize_url("webcraft", scope, &p)).await;
    assert!(!picker.body.contains("New site"));
    let r = c
        .post(
            "/oidc/authorize",
            &pick_form(scope, &p, ("new_site", "another")),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("aren't open yet"));
    let made: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sites WHERE name = 'another'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(made, 0);

    // A GET never picks or makes anything, whatever it carries.
    let mut url = authorize_url("webcraft", scope, &p);
    url.push_str("&step=pick&site=1");
    let r = c.get(&url).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("Which site should"));
}

#[tokio::test]
async fn authorize_refuses_site_scopes_it_cant_honour() {
    let (mut c, state) = Client::new().await;
    let db = state.db().await;
    register_webcraft(&db).await;
    let bob = uid(&db, "bob").await;
    let carol = uid(&db, "carol").await;
    let theirs = site(&db, bob, "blog").await;
    let mine = site(&db, carol, "shop").await;
    c.login("carol", PW).await;
    let p = pkce();
    let err = |r: &Res| query(r.location.as_deref().expect("redirected back"))["error"].clone();

    let cases = [
        (
            "webcraft",
            format!("openid site:{theirs}"),
            "not on that site",
        ),
        (
            "webcraft",
            format!("openid site:{mine} site:pick"),
            "two site scopes",
        ),
        (
            "webcraft",
            format!("openid site:{mine} site:{mine}"),
            "the same one twice",
        ),
        (
            "webcraft",
            "openid site:abc".to_string(),
            "a malformed site scope",
        ),
        ("webcraft", "openid site:007".to_string(), "a padded id"),
        ("game", format!("openid site:{mine}"), "another client"),
    ];
    for (client, scope, why) in cases {
        let r = c.get(&authorize_url(client, &scope, &p)).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{why}: {}", r.body);
        assert_eq!(err(&r), "invalid_scope", "{why}");
    }
}

#[tokio::test]
async fn the_site_token_check_refuses_in_its_order() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    register_webcraft(&db).await;
    let app = api(&state);
    let carol = uid(&db, "carol").await;
    let bob = uid(&db, "bob").await;
    let shop = site(&db, carol, "shop").await;
    let other = site(&db, carol, "blog").await;
    join(&db, shop, bob, "editor", true).await;
    let scope = format!("openid site:{shop}");
    let versions = format!("/api/sites/{shop}/versions");
    let drafts = format!("/api/sites/{shop}/drafts");
    let auth = |t: &str| format!("Bearer {t}");

    let good = token(&db, "webcraft", carol, &scope, 600).await;
    let (s, body, _) = call(&app, "GET", &versions, &[("authorization", &auth(&good))]).await;
    assert_eq!((s, body), (StatusCode::OK, format!("{carol} {shop}")));

    // 401, the same each time, with the Bearer challenge.
    let expired = token(&db, "webcraft", carol, &scope, -1).await;
    let jmap = token(&db, "office-mailcraft", carol, "jmap", 600).await;
    let jmap_scoped = token(&db, "office-mailcraft", carol, &scope, 600).await;
    let for_other = token(&db, "webcraft", carol, &format!("openid site:{other}"), 600).await;
    let no_site = token(&db, "webcraft", carol, "openid", 600).await;
    let cases: Vec<(String, Vec<(&str, String)>)> = vec![
        ("no header".into(), vec![]),
        (
            "a session cookie".into(),
            vec![("cookie", "n3xu5_session=carol".into())],
        ),
        (
            "an unknown token".into(),
            vec![("authorization", auth("nothing-like-it"))],
        ),
        (
            "an expired token".into(),
            vec![("authorization", auth(&expired))],
        ),
        ("a JMAP token".into(), vec![("authorization", auth(&jmap))]),
        (
            "another client's token, even with the scope".into(),
            vec![("authorization", auth(&jmap_scoped))],
        ),
        (
            "a token for another site".into(),
            vec![("authorization", auth(&for_other))],
        ),
        (
            "a token with no site".into(),
            vec![("authorization", auth(&no_site))],
        ),
        (
            "Basic".into(),
            vec![("authorization", format!("Basic {good}"))],
        ),
    ];
    for (why, headers) in &cases {
        let h: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let (s, body, hdr) = call(&app, "GET", &versions, &h).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{why}");
        assert_eq!(body, r#"{"error":"invalid_token"}"#, "{why}");
        assert_eq!(
            hdr.get("www-authenticate").unwrap(),
            "Bearer error=\"invalid_token\"",
            "{why}"
        );
    }

    // 403: someone removed, or a disabled member. Read on every request.
    let bobs = token(&db, "webcraft", bob, &scope, 600).await;
    let (s, _, _) = call(&app, "GET", &versions, &[("authorization", &auth(&bobs))]).await;
    assert_eq!(s, StatusCode::OK);
    sqlx::query("DELETE FROM site_people WHERE site_id = ? AND user_id = ?")
        .bind(shop)
        .bind(bob)
        .execute(&db)
        .await
        .unwrap();
    let (s, body, _) = call(&app, "GET", &versions, &[("authorization", &auth(&bobs))]).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(body.contains("you aren't on this site"));
    sqlx::query("UPDATE users SET disabled = 1 WHERE id = ?")
        .bind(carol)
        .execute(&db)
        .await
        .unwrap();
    let (s, body, _) = call(&app, "GET", &versions, &[("authorization", &auth(&good))]).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(body.contains("disabled"));
    sqlx::query("UPDATE users SET disabled = 0 WHERE id = ?")
        .bind(carol)
        .execute(&db)
        .await
        .unwrap();

    // 401 again while the client asks for a grant that they don't have.
    for (needs, status) in [
        ("crew:shop", StatusCode::UNAUTHORIZED),
        ("", StatusCode::OK),
    ] {
        sqlx::query("UPDATE sso_clients SET require_scope = ? WHERE rp_id = 'webcraft'")
            .bind(needs)
            .execute(&db)
            .await
            .unwrap();
        let (s, _, _) = call(&app, "GET", &versions, &[("authorization", &auth(&good))]).await;
        assert_eq!(s, status, "{needs}");
    }

    // 451 on a held site, except reading notes and versions.
    let event: i64 = sqlx::query_scalar(
        "INSERT INTO safety_events (category) VALUES ('csam-report') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO content_holds (user_id, slug, event_id) VALUES (?, ?, ?)")
        .bind(carol)
        .bind(n3xu5_web::apps::safety::site_hold_slug(shop))
        .bind(event)
        .execute(&db)
        .await
        .unwrap();
    let (s, _, _) = call(&app, "GET", &versions, &[("authorization", &auth(&good))]).await;
    assert_eq!(s, StatusCode::OK, "versions stay readable");
    let (s, body, _) = call(&app, "POST", &drafts, &[("authorization", &auth(&good))]).await;
    assert_eq!(s, StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS, "{body}");
}

// ── RS-121: the publishing API (§5.1), through the real router ───────────────────────────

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
        register_webcraft(&db).await;
    }
    let tok = token(&db, "webcraft", user, &format!("openid site:{site}"), 3600).await;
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

    async fn put_blob(&mut self, bytes: &[u8]) -> Res {
        self.put_blob_as(&sha_of(bytes), bytes).await
    }

    async fn put_blob_as(&mut self, sha: &str, bytes: &[u8]) -> Res {
        let req = Request::put(format!("/api/sites/{}/blobs/{sha}", self.site))
            .header("authorization", &self.bearer)
            .header("content-length", bytes.len());
        self.c.send(req, Body::from(bytes.to_vec())).await
    }

    /// Make a draft of `files` (and `review`), upload what's asked for, finish it.
    async fn publish(&mut self, files: &[(&str, &[u8])], review: &[(&str, &[u8])]) -> (i64, Value) {
        let list = |l: &[(&str, &[u8])]| l.iter().map(|(p, b)| entry(p, b)).collect::<Vec<_>>();
        let r = self
            .post(
                "/drafts",
                serde_json::json!({ "label": "x", "files": list(files), "review": list(review) }),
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
                let r = self.put_blob(bytes).await;
                assert_eq!(r.status, StatusCode::OK, "{}", r.body);
            }
        }
        let r = self.post(&format!("/drafts/{v}/finish"), Value::Null).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        (v, serde_json::from_str(&r.body).unwrap())
    }
}

fn secret_of(url: &str) -> String {
    let host = url.strip_prefix("https://").unwrap();
    let (secret, rest) = host.split_once('.').unwrap();
    assert!(rest.starts_with("drafts.n3xu5.art/"), "{url}");
    secret.to_string()
}

async fn secret_hash(db: &SqlitePool, v: i64) -> Option<String> {
    sqlx::query_scalar("SELECT secret_hash FROM site_versions WHERE id = ?")
        .bind(v)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn blob_rows(db: &SqlitePool, site: i64) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM site_blobs WHERE site_id = ?")
        .bind(site)
        .fetch_one(db)
        .await
        .unwrap()
}

fn json_of(r: &Res) -> Value {
    serde_json::from_str(&r.body).unwrap_or(Value::Null)
}

#[tokio::test]
async fn a_second_version_sends_only_the_changed_blob() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;

    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "label": "one", "files": [
                entry("index.html", b"<h1>one</h1>"), entry("style.css", b"body{}")] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v1 = json_of(&r)["version"].as_i64().unwrap();
    assert_eq!(
        json_of(&r)["missing"],
        serde_json::json!([sha_of(b"<h1>one</h1>"), sha_of(b"body{}")])
    );
    // Not finished while blobs are missing.
    let r = w.post(&format!("/drafts/{v1}/finish"), Value::Null).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert_eq!(w.put_blob(b"<h1>one</h1>").await.status, StatusCode::OK);
    let r = w.post(&format!("/drafts/{v1}/finish"), Value::Null).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "one blob still missing");
    assert_eq!(w.put_blob(b"body{}").await.status, StatusCode::OK);
    // Putting one again writes nothing and says so.
    let again = w.put_blob(b"body{}").await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(json_of(&again)["held"], true);
    assert_eq!(blob_rows(&db, shop).await, 2);
    let r = w.post(&format!("/drafts/{v1}/finish"), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers["cache-control"], "no-store");
    let url = json_of(&r)["url"].as_str().unwrap().to_string();
    let secret = secret_of(&url);
    assert_eq!(secret.len(), 26);
    assert!(
        secret
            .bytes()
            .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
    );
    assert!(json_of(&r)["expires"].as_i64().unwrap() > 89 * 86400);
    // Only the hash is kept.
    assert_eq!(secret_hash(&db, v1).await, Some(sha256_hex(&secret)));
    let stored: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM site_versions WHERE secret_hash = ?")
            .bind(&secret)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(stored, 0, "the secret itself is never stored");
    let (files, bytes): (i64, i64) =
        sqlx::query_as("SELECT files, bytes FROM site_versions WHERE id = ?")
            .bind(v1)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!((files, bytes), (2, 12 + 6));
    // Finished already: a second finish is refused.
    let r = w.post(&format!("/drafts/{v1}/finish"), Value::Null).await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // Version two changes the page only.
    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "label": "two", "files": [
                entry("index.html", b"<h1>two</h1>"), entry("style.css", b"body{}")] }),
        )
        .await;
    assert_eq!(
        json_of(&r)["missing"],
        serde_json::json!([sha_of(b"<h1>two</h1>")]),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn the_review_layer_shares_blobs_and_never_shows_in_the_file_list() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;

    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "label": "r",
                "files": [entry("index.html", b"page"), entry("a.css", b"css")],
                "review": [entry("index.html", b"page+review"), entry("review/r.js", b"css")] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let missing = json_of(&r)["missing"].as_array().unwrap().clone();
    assert_eq!(
        missing.len(),
        3,
        "the shared blob is asked for once: {missing:?}"
    );
    let v = json_of(&r)["version"].as_i64().unwrap();
    for b in [&b"page"[..], b"css", b"page+review"] {
        assert_eq!(w.put_blob(b).await.status, StatusCode::OK);
    }
    assert_eq!(
        w.post(&format!("/drafts/{v}/finish"), Value::Null)
            .await
            .status,
        StatusCode::OK
    );
    let layers: Vec<(String, String)> = sqlx::query_as(
        "SELECT layer, path FROM site_files WHERE version_id = ? ORDER BY layer, path",
    )
    .bind(v)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(layers.iter().filter(|(l, _)| l == "review").count(), 2);

    let r = w.get(&format!("/versions/{v}/files")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let files = json_of(&r)["files"].as_array().unwrap().clone();
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["a.css", "index.html"]);
    assert!(!r.body.contains("review"), "{}", r.body);
    assert!(!r.body.contains(&sha_of(b"page+review")));
    // The live totals count the live layer only.
    let (n, bytes): (i64, i64) =
        sqlx::query_as("SELECT files, bytes FROM site_versions WHERE id = ?")
            .bind(v)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!((n, bytes), (2, 4 + 3));

    // A version that isn't this site's.
    assert_eq!(
        w.get("/versions/9999/files").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_blob_that_doesnt_match_keeps_nothing() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "files": [entry("index.html", b"right")] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Right length, wrong bytes.
    let r = w.put_blob_as(&sha_of(b"right"), b"wrong").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert_eq!(blob_rows(&db, shop).await, 0);
    let objects = state
        .store()
        .await
        .list(Namespace::Sites, &format!("{shop}/"))
        .await
        .unwrap();
    assert!(objects.is_empty(), "no object is left behind: {objects:?}");
    // A size the draft didn't declare.
    let r = w.put_blob_as(&sha_of(b"right"), b"much longer").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    // A hash no open draft names.
    let r = w.put_blob(b"stranger").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    assert_eq!(
        w.put_blob_as("nope", b"x").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(blob_rows(&db, shop).await, 0);
    // And the right bytes still go through.
    assert_eq!(w.put_blob(b"right").await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_full_quota_refuses_before_the_body_is_read() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    sqlx::query("UPDATE users SET files_quota = 10 WHERE id = ?")
        .bind(carol)
        .execute(&db)
        .await
        .unwrap();
    // Too big for the quota at the draft.
    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "files": [entry("index.html", &[b'x'; 50])] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    // Fits at the draft; then the quota shrinks.
    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "files": [entry("index.html", b"12345")] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    sqlx::query("UPDATE users SET files_quota = 3 WHERE id = ?")
        .bind(carol)
        .execute(&db)
        .await
        .unwrap();
    let polled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = polled.clone();
    let stream = futures_util::stream::once(async move {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"12345"))
    });
    let req = Request::put(format!("/api/sites/{shop}/blobs/{}", sha_of(b"12345")))
        .header("authorization", &w.bearer)
        .header("content-length", 5);
    let r = w.c.send(req, Body::from_stream(stream)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.body);
    assert!(
        !polled.load(std::sync::atomic::Ordering::SeqCst),
        "the body was never read"
    );
    assert_eq!(blob_rows(&db, shop).await, 0);
}

/// A link is its asker's, not the version's maker's: leaving the site ends the links someone asked for
/// and no others (SHARING §11.2).
#[tokio::test]
async fn a_link_belongs_to_whoever_asked_for_it() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let (carol, bob) = (uid(&db, "carol").await, uid(&db, "bob").await);
    let shop = site(&db, carol, "shop").await;
    join(&db, shop, bob, "editor", true).await;
    let mut host = wc(&state, carol, shop).await;
    let mut editor = wc(&state, bob, shop).await;
    let (hers, _) = host.publish(&[("index.html", b"hi")], &[]).await;
    let (his, _) = editor.publish(&[("index.html", b"yo")], &[]).await;
    let (third, _) = editor.publish(&[("index.html", b"ok")], &[]).await;
    editor
        .post(&format!("/drafts/{hers}/link"), Value::Null)
        .await;
    host.post(&format!("/drafts/{his}/link"), Value::Null).await;

    let obj = ObjectRef::Site(shop);
    let people = access::shares_on(&db, &obj).await.unwrap();
    let left = people.iter().find(|s| s.grantee_id == Some(bob)).unwrap();
    let mut conn = db.acquire().await.unwrap();
    access::revoke(&mut conn, &obj, left).await.unwrap();
    drop(conn);
    let mut open = Vec::new();
    for v in [hers, his, third] {
        let links = access::shares_on(&db, &ObjectRef::SiteVersion(v)).await;
        open.push(links.unwrap().len());
    }
    assert_eq!(open, [0, 1, 0]);
}

#[tokio::test]
async fn link_kills_the_old_secret_and_close_kills_the_link() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, first) = w.publish(&[("index.html", b"hi")], &[]).await;
    let old = secret_of(first["url"].as_str().unwrap());
    let r = w.post(&format!("/drafts/{v}/link"), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers["cache-control"], "no-store");
    let new = secret_of(json_of(&r)["url"].as_str().unwrap());
    assert_ne!(old, new);
    assert_eq!(secret_hash(&db, v).await, Some(sha256_hex(&new)));
    let old_live: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM site_versions WHERE secret_hash = ?")
            .bind(sha256_hex(&old))
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(old_live, 0, "the old secret opens nothing");

    let r = w.post(&format!("/drafts/{v}/close"), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(secret_hash(&db, v).await, None);
    let st: String = sqlx::query_scalar("SELECT state FROM site_versions WHERE id = ?")
        .bind(v)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(st, "closed");
    let r = w.post(&format!("/drafts/{v}/link"), Value::Null).await;
    assert_eq!(
        r.status,
        StatusCode::CONFLICT,
        "a closed draft has no link to renew"
    );
    assert_eq!(
        w.post("/drafts/777/close", Value::Null).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn open_drafts_are_capped_and_a_day_old_one_is_dropped() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let draft =
        |n: usize| serde_json::json!({ "files": [entry("index.html", format!("{n}").as_bytes())] });
    for n in 0..5 {
        let r = w.post("/drafts", draft(n)).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    }
    let r = w.post("/drafts", draft(5)).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    sqlx::query(
        "UPDATE site_versions SET made_at = unixepoch() - 200000
          WHERE id = (SELECT MIN(id) FROM site_versions WHERE site_id = ?)",
    )
    .bind(shop)
    .execute(&db)
    .await
    .unwrap();
    let r = w.post("/drafts", draft(6)).await;
    assert_eq!(
        r.status,
        StatusCode::OK,
        "the stale one no longer counts: {}",
        r.body
    );
    let open: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM site_versions WHERE site_id = ?")
        .bind(shop)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(open, 5, "and it was deleted (rows only)");
    // Bad manifests are refused with the path named.
    for (files, why) in [
        (serde_json::json!([entry("a.exe", b"x")]), "a.exe"),
        (serde_json::json!([entry("../a.html", b"x")]), "../a.html"),
        (
            serde_json::json!([entry("a.html", b"x"), entry("a.html", b"y")]),
            "a.html",
        ),
        (
            serde_json::json!([{ "path": "a.html", "sha256": "ABC", "size": 1 }]),
            "a.html",
        ),
    ] {
        let r = w
            .post("/drafts", serde_json::json!({ "files": files }))
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{why}: {}", r.body);
        assert!(r.body.contains(why), "{}", r.body);
    }
}

#[tokio::test]
async fn the_201st_version_of_a_site_is_refused_until_one_is_deleted() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    for _ in 0..200 {
        sqlx::query("INSERT INTO site_versions (site_id, state) VALUES (?, 'draft')")
            .bind(shop)
            .execute(&db)
            .await
            .unwrap();
    }
    let mut w = wc(&state, carol, shop).await;
    let draft = serde_json::json!({ "files": [entry("index.html", b"x")] });
    let r = w.post("/drafts", draft.clone()).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(
        r.body
            .contains("This site has 200 versions: delete some old ones on its page first"),
        "{}",
        r.body
    );
    sqlx::query("DELETE FROM site_versions WHERE id = (SELECT MIN(id) FROM site_versions)")
        .execute(&db)
        .await
        .unwrap();
    let r = w.post("/drafts", draft).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn golive_only_asks_and_a_newer_request_supersedes_the_older() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let bob = uid(&db, "bob").await;
    let shop = site(&db, carol, "shop").await;
    join(&db, shop, bob, "editor", true).await;
    let mut w = wc(&state, bob, shop).await;
    let (v1, _) = w.publish(&[("index.html", b"one")], &[]).await;
    let (v2, _) = w.publish(&[("index.html", b"two")], &[]).await;
    // v1 is live (as the approval page will have made it, RS-123).
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(v1)
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE site_versions SET live_from = unixepoch() WHERE id = ?")
        .bind(v1)
        .execute(&db)
        .await
        .unwrap();
    let live = || async {
        sqlx::query_scalar::<_, Option<i64>>("SELECT live_version FROM sites WHERE id = ?")
            .bind(shop)
            .fetch_one(&state.db().await)
            .await
            .unwrap()
    };

    let r = w
        .post("/golive", serde_json::json!({ "version": v1 }))
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "already live: {}", r.body);
    // Without the mail bridge, an owner hears at the outside address of their confirmed email
    // sign-in factor, as recovery mails are sent.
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
    let r = w
        .post("/golive", serde_json::json!({ "version": v2 }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let first = json_of(&r)["request"].as_i64().unwrap();
    assert_eq!(
        json_of(&r)["approve"],
        format!("https://n3xu5.art/sites/{shop}/approve/{first}")
    );
    assert_eq!(live().await, Some(v1), "asking changes nothing");
    let outbox = state.0.mailer.outbox();
    let mails: Vec<_> = outbox[before..].iter().collect();
    assert_eq!(mails.len(), 1, "one owner, one mail");
    assert_eq!(mails[0].to, "carol@example.org");
    assert!(mails[0].text.contains("bob") && mails[0].text.contains(&format!("version {v2}")));
    assert!(
        mails[0]
            .text
            .contains(&format!("/sites/{shop}/approve/{first}"))
    );

    let r = w.get(&format!("/golive/{first}")).await;
    assert_eq!(json_of(&r)["state"], "pending");
    sqlx::query("UPDATE site_golive SET asked_at = asked_at - 700")
        .execute(&db)
        .await
        .unwrap();
    let r = w
        .post("/golive", serde_json::json!({ "version": v2 }))
        .await;
    let second = json_of(&r)["request"].as_i64().unwrap();
    assert_ne!(first, second);
    assert_eq!(
        json_of(&w.get(&format!("/golive/{first}")).await)["state"],
        "superseded"
    );
    assert_eq!(
        json_of(&w.get(&format!("/golive/{second}")).await)["state"],
        "pending"
    );
    assert_eq!(live().await, Some(v1));
    // Fourteen days on, a pending request reads as expired.
    sqlx::query("UPDATE site_golive SET asked_at = unixepoch() - ? WHERE id = ?")
        .bind(15 * 86400)
        .bind(second)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        json_of(&w.get(&format!("/golive/{second}")).await)["state"],
        "expired"
    );
    assert_eq!(w.get("/golive/99999").await.status, StatusCode::NOT_FOUND);

    // An unfinished draft, and a closed draft that never was live, can't be asked for.
    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "files": [entry("index.html", b"three")] }),
        )
        .await;
    let v3 = json_of(&r)["version"].as_i64().unwrap();
    let r = w
        .post("/golive", serde_json::json!({ "version": v3 }))
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = w
        .post("/golive", serde_json::json!({ "version": 999 }))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Restoring a past version is the same request.
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(v2)
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE site_versions SET live_from = unixepoch() - 9, live_until = unixepoch() WHERE id = ?")
        .bind(v1)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE site_golive SET asked_at = asked_at - 700")
        .execute(&db)
        .await
        .unwrap();
    let r = w
        .post("/golive", serde_json::json!({ "version": v1 }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(live().await, Some(v2));
}

#[tokio::test]
async fn golive_asks_once_in_ten_minutes_and_mails_only_while_the_send_bucket_allows() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let bob = uid(&db, "bob").await;
    let shop = site(&db, carol, "shop").await;
    join(&db, shop, bob, "editor", true).await;
    let mut w = wc(&state, bob, shop).await;
    let (v1, _) = w.publish(&[("index.html", b"one")], &[]).await;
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
    let asks = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM site_golive WHERE site_id = ?")
            .bind(shop)
            .fetch_one(&state.db().await)
            .await
            .unwrap()
    };

    // The send bucket is spent: the request is still recorded, but no mail goes.
    let mut n = 0;
    while state
        .limiters()
        .await
        .allow(n3xu5_web::ratelimit::Bucket::SendSite, "site")
    {
        n += 1;
        assert!(n < 100_000, "the bucket never ran out");
    }
    let before = state.0.mailer.outbox().len();
    let r = w
        .post("/golive", serde_json::json!({ "version": v1 }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(asks().await, 1);
    assert_eq!(
        state.0.mailer.outbox().len(),
        before,
        "no mail past the bucket"
    );

    // A second ask inside ten minutes is refused and not recorded; after ten it goes through.
    let r = w
        .post("/golive", serde_json::json!({ "version": v1 }))
        .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    assert_eq!(asks().await, 1);
    sqlx::query("UPDATE site_golive SET asked_at = asked_at - 601")
        .execute(&db)
        .await
        .unwrap();
    let r = w
        .post("/golive", serde_json::json!({ "version": v1 }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(asks().await, 2);
}

#[tokio::test]
async fn a_draft_label_with_a_control_character_is_refused() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let files = serde_json::json!([entry("index.html", b"a")]);
    for label in ["bad\u{1b}[31mred", "two\nlines", "nul\u{0}"] {
        let r = w
            .post(
                "/drafts",
                serde_json::json!({ "label": label, "files": files }),
            )
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{label:?}: {}", r.body);
    }
    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "label": "fine label", "files": files }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[tokio::test]
async fn versions_are_listed_newest_first_with_their_kind() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let mut w = wc(&state, carol, shop).await;
    let (a, _) = w.publish(&[("index.html", b"a")], &[]).await;
    let (b, _) = w.publish(&[("index.html", b"b")], &[]).await;
    let (c, _) = w.publish(&[("index.html", b"c")], &[]).await;
    sqlx::query("UPDATE site_versions SET live_from = 5, live_until = 9 WHERE id = ?")
        .bind(a)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE site_versions SET live_from = 9 WHERE id = ?")
        .bind(b)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE sites SET live_version = ? WHERE id = ?")
        .bind(b)
        .bind(shop)
        .execute(&db)
        .await
        .unwrap();
    let r = w.get("/versions").await;
    let list = json_of(&r)["versions"].as_array().unwrap().clone();
    let got: Vec<(i64, &str)> = list
        .iter()
        .map(|v| (v["version"].as_i64().unwrap(), v["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(got, [(c, "draft"), (b, "live"), (a, "past")]);
    assert_eq!(list[0]["made_by"], "carol");
    assert_eq!(list[0]["files"], 1);
    assert_eq!(list[2]["live_until"], 9);
    assert_eq!(json_of(&r)["more"], false);
    let r = w.get(&format!("/versions?before={b}")).await;
    assert_eq!(json_of(&r)["versions"].as_array().unwrap().len(), 1);

    let r = w.get("").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let info = json_of(&r);
    assert_eq!(info["name"], "shop");
    assert_eq!(info["address"], "https://shop.carol.n3xu5.art/");
    assert_eq!(info["role"], "owner");
    assert_eq!(info["limits"]["max_file_bytes"], 25 * 1024 * 1024);
    assert_eq!(info["limits"]["open_drafts"], 5);
    assert!(info["quota"]["left"].as_i64().unwrap() > 0);
    assert_eq!(
        info["can"],
        serde_json::json!(["draft", "promote", "versions", "restore", "notes"])
    );
}

#[tokio::test]
async fn notes_page_oldest_first_and_uploads_are_fetched_by_key() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let other = site(&db, carol, "blog").await;
    let mut w = wc(&state, carol, shop).await;
    let (v, _) = w.publish(&[("index.html", b"hi")], &[]).await;
    for i in 0..120 {
        sqlx::query("INSERT INTO site_notes (site_id, version_id, body) VALUES (?, ?, ?)")
            .bind(shop)
            .bind(v)
            .bind(format!(
                "{{\"format\":\"webcraft-review-notes\",\"n\":{i}}}"
            ))
            .execute(&db)
            .await
            .unwrap();
    }
    let page = |r: &Res| json_of(r)["notes"].as_array().unwrap().clone();
    let r = w.get("/notes").await;
    let first = page(&r);
    assert_eq!(first.len(), 50);
    assert_eq!(json_of(&r)["more"], true);
    assert_eq!(first[0]["body"]["n"], 0, "the body is JSON, not a string");
    assert_eq!(first[0]["version"], v);
    assert!(first[0]["received_at"].as_i64().unwrap() > 0);
    assert!(first[0]["done_at"].is_null());
    let last = first[49]["id"].as_i64().unwrap();
    let r = w.get(&format!("/notes?since={last}")).await;
    let second = page(&r);
    assert_eq!(second.len(), 50);
    assert_eq!(second[0]["body"]["n"], 50);
    let last = second[49]["id"].as_i64().unwrap();
    let r = w.get(&format!("/notes?since={last}")).await;
    assert_eq!(page(&r).len(), 20);
    assert_eq!(json_of(&r)["more"], false);
    assert_eq!(
        w.get("/notes?since=x").await.status,
        StatusCode::BAD_REQUEST
    );

    let id = first[0]["id"].as_i64().unwrap();
    let r = w.post(&format!("/notes/{id}/done"), Value::Null).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = w.get("/notes").await;
    assert!(page(&r)[0]["done_at"].as_i64().unwrap() > 0);
    // A note of another site is not found.
    let foreign: i64 = sqlx::query_scalar(
        "INSERT INTO site_versions (site_id, state) VALUES (?, 'draft') RETURNING id",
    )
    .bind(other)
    .fetch_one(&db)
    .await
    .unwrap();
    let note: i64 = sqlx::query_scalar(
        "INSERT INTO site_notes (site_id, version_id, body) VALUES (?, ?, '{}') RETURNING id",
    )
    .bind(other)
    .bind(foreign)
    .fetch_one(&db)
    .await
    .unwrap();
    let r = w.post(&format!("/notes/{note}/done"), Value::Null).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Uploads: by the reader's key, this site's only, as an attachment.
    let key = keys::site_upload(shop);
    state
        .store()
        .await
        .put(Namespace::Sites, &key, Bytes::from_static(b"jpeg bytes"))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO site_uploads (site_id, version_id, key, name, size, store_key)
         VALUES (?, ?, 'reader-key', 'p.jpg', 10, ?)",
    )
    .bind(shop)
    .bind(v)
    .bind(key.as_str())
    .execute(&db)
    .await
    .unwrap();
    let r = w.get("/uploads/reader-key").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, "jpeg bytes");
    assert_eq!(r.headers["content-type"], "application/octet-stream");
    assert_eq!(r.headers["content-disposition"], "attachment");
    assert_eq!(
        w.get("/uploads/other-key").await.status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE site_uploads SET site_id = ?, version_id = ? WHERE key = 'reader-key'")
        .bind(other)
        .bind(foreign)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        w.get("/uploads/reader-key").await.status,
        StatusCode::NOT_FOUND,
        "another site's upload isn't reachable with this site's token"
    );
}

#[tokio::test]
async fn a_held_site_refuses_drafts_and_a_token_for_another_site_is_refused_everywhere() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let carol = uid(&db, "carol").await;
    let shop = site(&db, carol, "shop").await;
    let blog = site(&db, carol, "blog").await;
    let mut w = wc(&state, carol, shop).await;
    let mut other = wc(&state, carol, blog).await;

    let sha = sha_of(b"x");
    let routes: Vec<(&str, String)> = vec![
        ("GET", String::new()),
        ("POST", "/drafts".into()),
        ("PUT", format!("/blobs/{sha}")),
        ("POST", "/drafts/1/finish".into()),
        ("POST", "/drafts/1/link".into()),
        ("POST", "/drafts/1/close".into()),
        ("GET", "/versions".into()),
        ("GET", "/versions/1/files".into()),
        ("POST", "/golive".into()),
        ("GET", "/golive/1".into()),
        ("GET", "/notes".into()),
        ("GET", "/uploads/k".into()),
        ("POST", "/notes/1/done".into()),
    ];
    for (method, path) in &routes {
        // The token is for `blog`; the path says `shop`.
        let r = other
            .c
            .send(
                Request::builder()
                    .method(*method)
                    .uri(format!("/api/sites/{shop}{path}"))
                    .header("authorization", &other.bearer),
                Body::empty(),
            )
            .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{method} {path}");
        let r = other
            .c
            .send(
                Request::builder()
                    .method(*method)
                    .uri(format!("/api/sites/{shop}{path}")),
                Body::empty(),
            )
            .await;
        assert_eq!(
            r.status,
            StatusCode::UNAUTHORIZED,
            "no token: {method} {path}"
        );
    }

    let event: i64 = sqlx::query_scalar(
        "INSERT INTO safety_events (category) VALUES ('csam-report') RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO content_holds (user_id, slug, event_id) VALUES (?, ?, ?)")
        .bind(carol)
        .bind(n3xu5_web::apps::safety::site_hold_slug(shop))
        .bind(event)
        .execute(&db)
        .await
        .unwrap();
    let r = w
        .post(
            "/drafts",
            serde_json::json!({ "files": [entry("index.html", b"x")] }),
        )
        .await;
    assert_eq!(
        r.status,
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
        "{}",
        r.body
    );
    assert_eq!(
        w.put_blob(b"x").await.status,
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
    );
    assert_eq!(w.get("/versions").await.status, StatusCode::OK);
    assert_eq!(
        other.get("/versions").await.status,
        StatusCode::OK,
        "the host's other site"
    );
}

#[test]
fn no_code_in_the_api_moves_a_sites_live_version() {
    let src =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/apps/sites.rs")).unwrap();
    let flat: String = src.split_whitespace().collect::<Vec<_>>().join(" ");
    // `live_version` is read here but never assigned: no `=` (other than `==`) after it.
    for (at, _) in flat.match_indices("live_version") {
        let rest = flat[at + "live_version".len()..].trim_start();
        assert!(
            !(rest.starts_with('=') && !rest.starts_with("==")),
            "src/apps/sites.rs assigns live_version near {:?}",
            &flat[at.saturating_sub(20)..(at + 40).min(flat.len())]
        );
    }
    for bad in ["SET live_version", "UPDATE sites", "INSERT INTO sites"] {
        assert!(
            !flat.contains(bad),
            "src/apps/sites.rs must not contain {bad:?}"
        );
    }
}
