//! Obel Mono is self-hosted: the files answer on every kind of host, and the pages that name
//! them are allowed to load them.

mod common;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use tower::ServiceExt;

const REGULAR: &str = "/fonts/ObelMono-1.001-VF.woff2";

async fn instance() -> AppState {
    let config = Config::from_toml(&format!(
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
        "#
    ))
    .unwrap();
    AppState::build(config).await.unwrap()
}

fn header<'a>(r: &'a Res, name: &str) -> &'a str {
    r.headers.get(name).unwrap().to_str().unwrap()
}

async fn on(state: &AppState, host: String, path: &str) -> Res {
    let mut c = Client::on(state);
    c.host = host;
    c.get(path).await
}

/// `Client` reads bodies as text, and a font isn't.
async fn file(state: &AppState, host: &str, path: &str) -> (StatusCode, String, Vec<u8>) {
    let req = Request::get(path).header("host", host);
    let res = n3xu5_web::router(state.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = res.into_parts();
    let cached = parts
        .headers
        .get("cache-control")
        .map(|v| v.to_str().unwrap().to_string());
    let body = to_bytes(body, usize::MAX).await.unwrap().to_vec();
    (
        parts.status,
        format!("{:?} {:?}", parts.headers.get("content-type"), cached),
        body,
    )
}

#[tokio::test]
async fn the_files_answer_on_every_host_and_stay_cached() {
    let state = instance().await;
    for host in [HOST.to_string(), COOP.to_string(), format!("bob.{COOP}")] {
        let (status, headers, body) = file(&state, &host, REGULAR).await;
        assert_eq!(status, StatusCode::OK, "{host}");
        assert!(headers.contains("font/woff2"), "{host}: {headers}");
        assert!(headers.contains("immutable"), "{host}: {headers}");
        assert!(body.starts_with(b"wOF2"), "{host}");
    }
    let licence = on(&state, COOP.into(), "/fonts/OFL.txt").await;
    assert!(licence.body.contains("SIL OPEN FONT LICENSE"));
}

#[tokio::test]
async fn only_the_exact_paths_are_taken() {
    let state = instance().await;
    let r = on(&state, COOP.into(), "/fonts/other.woff2").await;
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn the_landing_page_may_load_its_font_and_nothing_else_new() {
    let state = instance().await;
    let r = on(&state, COOP.into(), "/").await;
    assert!(r.body.contains(REGULAR));
    let csp = header(&r, "content-security-policy");
    assert!(csp.contains("default-src 'none'"), "{csp}");
    assert!(csp.contains("font-src 'self'"), "{csp}");
}

#[tokio::test]
async fn a_members_markdown_page_uses_it_from_its_own_host() {
    let state = instance().await;
    let mut bob = Client::on(&state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    bob.send(
        Request::post("/api/account/page").header("content-type", "application/json"),
        Body::from(r##"{"publish":true,"format":"markdown","content":"# hello"}"##),
    )
    .await;
    let r = on(&state, format!("bob.{COOP}"), "/").await;
    assert!(r.body.contains(REGULAR), "{}", r.body);
}

#[tokio::test]
async fn the_sign_in_and_app_pages_use_it() {
    let state = instance().await;
    let idp = on(&state, HOST.into(), "/login").await;
    assert!(idp.body.contains(REGULAR), "{}", idp.status);
    assert!(!idp.body.contains("Inconsolata"));
}
