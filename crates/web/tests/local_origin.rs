//! Test mode's per-tenant `origin` (`[[tenant]] origin`): a local instance on several
//! `*.localhost` hosts and a port writes its own addresses with that scheme and port, so
//! clients like WebCraft can sign in and publish against it end to end.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

const IDP: &str = "sso.n3xu5.localhost";
const CO: &str = "n3xu5.localhost";

fn config(origins: bool) -> Config {
    let o = |d: &str| {
        if origins {
            format!("origin = \"http://{d}:8080\"")
        } else {
            String::new()
        }
    };
    Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{IDP}"
        kind = "idp"
        {oi}
        [[tenant]]
        domain = "{CO}"
        kind = "coop"
        idp = "{IDP}"
        sso_client = "n3xu5-apex"
        {oc}
        "#,
        oi = o(IDP),
        oc = o(CO),
    ))
    .unwrap()
}

#[tokio::test]
async fn discovery_and_hosts_under_a_tenant_use_its_local_origin() {
    let state = AppState::build(config(true)).await.unwrap();
    let mut c = Client::on(&state);
    c.host = IDP.into();
    let r = c
        .send(
            Request::get("/.well-known/openid-configuration"),
            Body::empty(),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let doc: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(doc["issuer"], "http://sso.n3xu5.localhost:8080");
    assert!(
        doc["authorization_endpoint"]
            .as_str()
            .unwrap()
            .starts_with("http://sso.n3xu5.localhost:8080/"),
        "{doc}"
    );

    assert_eq!(state.origin(CO), "http://n3xu5.localhost:8080");
    assert_eq!(
        state.own_origin("abc.drafts.n3xu5.localhost"),
        "http://abc.drafts.n3xu5.localhost:8080"
    );
    assert_eq!(
        state.own_origin("shop.bob.n3xu5.localhost"),
        "http://shop.bob.n3xu5.localhost:8080"
    );
    // The nearest tenant wins: the IdP is under the co-op's name too.
    assert_eq!(state.own_origin(IDP), "http://sso.n3xu5.localhost:8080");
    assert_eq!(
        state.own_origin("elsewhere.example"),
        "https://elsewhere.example"
    );
}

#[tokio::test]
async fn without_an_origin_every_address_is_https() {
    let state = AppState::build(config(false)).await.unwrap();
    assert_eq!(state.origin(IDP), "https://sso.n3xu5.localhost");
    assert_eq!(
        state.own_origin("abc.drafts.n3xu5.localhost"),
        "https://abc.drafts.n3xu5.localhost"
    );
}
