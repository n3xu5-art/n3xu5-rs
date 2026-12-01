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
use common::*;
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
