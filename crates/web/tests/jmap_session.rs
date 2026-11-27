//! The JMAP session resource and its CORS (`docs/design/JMAP.md` §2, §5): only a JMAP token
//! reads it, only the office origin is let in, and `/.well-known/jmap` answers without a
//! redirect.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::jmap::session::{MAIL, account_id};
use n3xu5_web::state::AppState;
use serde_json::Value;

const OFFICE: &str = "office.n3xu5.art";
const OFFICE_ORIGIN: &str = "https://office.n3xu5.art";

async fn state() -> AppState {
    // No assets fetched: the office host answers with no apps, which is all CORS needs.
    let assets = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("jmap-no-office-assets");
    let cfg = Config::from_toml(&format!(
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
        [[tenant]]
        domain = "{OFFICE}"
        kind = "office"
        [tenant.office]
        parent = "{COOP}"
        assets = "{}"
        "#,
        assets.display()
    ))
    .unwrap();
    AppState::build(cfg).await.unwrap()
}

fn coop(state: &AppState) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c
}

async fn token(state: &AppState, handle: &str) -> String {
    let mut c = coop(state);
    c.jar.insert("n3xu5_session".into(), handle.into());
    let r = c
        .send(
            Request::post("/api/jmap/token").header("origin", "https://n3xu5.art"),
            Body::empty(),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    v["token"].as_str().unwrap().to_string()
}

async fn get(c: &mut Client, path: &str, tok: Option<&str>, origin: Option<&str>) -> Res {
    let mut req = Request::get(path);
    if let Some(t) = tok {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    c.send(req, Body::empty()).await
}

fn allow_origin(r: &Res) -> Option<&str> {
    r.headers
        .get("access-control-allow-origin")
        .map(|v| v.to_str().unwrap())
}

#[tokio::test]
async fn a_jmap_token_reads_the_session_and_only_the_office_is_let_in() {
    let state = state().await;
    let tok = token(&state, "alice").await;
    let mut c = coop(&state);

    let r = get(&mut c, "/jmap/session", Some(&tok), Some(OFFICE_ORIGIN)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(allow_origin(&r), Some(OFFICE_ORIGIN));
    assert_eq!(
        r.headers.get("access-control-expose-headers").unwrap(),
        "Retry-After"
    );
    assert!(r.headers.get("access-control-allow-credentials").is_none());
    assert_eq!(r.headers.get("vary").unwrap(), "Origin");
    assert_eq!(r.headers.get("cache-control").unwrap(), "no-store");

    let v: Value = serde_json::from_str(&r.body).unwrap();
    let alice: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'alice'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let id = account_id(n3xu5_core::UserId(alice));
    assert_eq!(v["primaryAccounts"][MAIL], id.as_str());
    assert_eq!(v["username"], "alice@n3xu5.art");
    assert_eq!(v["accounts"][&id]["isPersonal"], true);
    assert_eq!(v["apiUrl"], "https://n3xu5.art/jmap/api");
    assert!(v["state"].is_string());

    // Another origin gets the same answer but no CORS, so its page can't read it.
    let r = get(
        &mut c,
        "/jmap/session",
        Some(&tok),
        Some("https://evil.example"),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(allow_origin(&r), None);
    assert_eq!(r.headers.get("vary").unwrap(), "Origin");

    // `/.well-known/jmap` is the session itself, not a redirect.
    let r = get(&mut c, "/.well-known/jmap", Some(&tok), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.location.is_none());
    assert_eq!(serde_json::from_str::<Value>(&r.body).unwrap(), v);
}

#[tokio::test]
async fn no_token_or_a_session_cookie_is_refused_readably_by_the_office() {
    let state = state().await;
    let mut c = coop(&state);
    let r = get(&mut c, "/jmap/session", None, Some(OFFICE_ORIGIN)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        r.headers.get("www-authenticate").unwrap(),
        "Bearer error=\"invalid_token\""
    );
    assert_eq!(
        allow_origin(&r),
        Some(OFFICE_ORIGIN),
        "MailCraft can read the refusal"
    );

    let r = get(&mut c, "/jmap/session", Some("alice"), None).await;
    assert_eq!(
        r.status,
        StatusCode::UNAUTHORIZED,
        "a session token as a bearer"
    );

    c.jar.insert("n3xu5_session".into(), "alice".into());
    let r = get(&mut c, "/jmap/session", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "a session cookie");
}

#[tokio::test]
async fn the_preflight_admits_the_office_for_get_and_post_only() {
    let state = state().await;
    let mut c = coop(&state);
    let pre = |origin: &'static str, method: &'static str| {
        Request::options("/jmap/api")
            .header("origin", origin)
            .header("access-control-request-method", method)
            .header(
                "access-control-request-headers",
                "authorization, content-type",
            )
    };
    let r = c.send(pre(OFFICE_ORIGIN, "POST"), Body::empty()).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(allow_origin(&r), Some(OFFICE_ORIGIN));
    assert_eq!(
        r.headers.get("access-control-allow-headers").unwrap(),
        "Authorization, Content-Type, Accept"
    );
    assert_eq!(
        r.headers.get("access-control-allow-methods").unwrap(),
        "GET, POST"
    );
    for (origin, method) in [("https://evil.example", "POST"), (OFFICE_ORIGIN, "DELETE")] {
        let r = c.send(pre(origin, method), Body::empty()).await;
        assert_eq!(allow_origin(&r), None, "{origin} {method}");
        assert!(r.headers.get("access-control-allow-methods").is_none());
    }
}

#[tokio::test]
async fn jmap_lives_on_the_coop_only() {
    let state = state().await;
    let tok = token(&state, "alice").await;
    let mut idp = Client::on(&state);
    let r = get(&mut idp, "/jmap/session", Some(&tok), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
