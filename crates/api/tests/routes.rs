//! `routes_table::ROUTES` must say exactly what `docs/routes.json` says.

use n3xu5_api::route::{Auth, BodyKind, Port, RateLimit, ResponseKind, Worker};
use n3xu5_api::routes_table::ROUTES;

#[test]
fn table_matches_inventory() {
    let json: Vec<serde_json::Value> = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/routes.json"
        ))
        .expect("docs/routes.json"),
    )
    .expect("parse routes.json");
    assert_eq!(ROUTES.len(), json.len(), "route count");
    for (r, j) in ROUTES.iter().zip(&json) {
        let s = |k: &str| j[k].as_str().unwrap_or_default().to_string();
        let what = format!("{} {}", s("method"), s("path"));
        assert_eq!(r.method.as_str(), s("method"), "{what}: method");
        assert_eq!(r.path, s("path"), "{what}: path");
        assert_eq!(r.handler, s("handler"), "{what}: handler");
        assert_eq!(r.source, s("source"), "{what}: source");
        let worker = match r.worker {
            Worker::Auth => "auth",
            Worker::EmailGate => "email-gate",
            Worker::ManagementPortal => "management-portal",
            Worker::N3xu5Home => "n3xu5-home",
            Worker::N3xu5Pages => "n3xu5-pages",
        };
        assert_eq!(worker, s("worker"), "{what}: worker");
        let auth = match r.auth {
            Auth::Anon => "anon",
            Auth::User => "user",
            Auth::Crew => "crew",
            Auth::Admin => "admin",
            Auth::OidcBearer => "oidc-bearer",
            Auth::RpSecret => "rp-secret",
            Auth::Basic => "basic",
            Auth::PgpStage => "pgp-stage",
        };
        assert_eq!(auth, s("auth"), "{what}: auth");
        let body = match r.body {
            BodyKind::None => "none",
            BodyKind::Form => "form",
            BodyKind::Json => "json",
            BodyKind::FormOrJson => "form|json",
            BodyKind::Multipart => "multipart",
            BodyKind::Bytes => "bytes",
        };
        assert_eq!(body, s("body"), "{what}: body");
        let response = match r.response {
            ResponseKind::Page => "page",
            ResponseKind::Redirect => "redirect",
            ResponseKind::Json => "json",
            ResponseKind::Bytes => "bytes",
            ResponseKind::Zip => "zip",
            ResponseKind::Module => "module",
            ResponseKind::None => "none",
        };
        assert_eq!(response, s("response"), "{what}: response");
        let rl = match r.rate_limit {
            Some(RateLimit::Auth) => Some("RL_AUTH"),
            Some(RateLimit::Msg) => Some("RL_MSG"),
            None => None,
        };
        assert_eq!(rl, j["rate_limit"].as_str(), "{what}: rate_limit");
        let port = match r.port {
            Port::Yes => "yes",
            Port::NoChat => "no:D-8",
            Port::NoSavug => "no:D-9",
        };
        assert_eq!(port, s("port"), "{what}: port");
    }
}
