//! `endpoint::ALL` must cover every ported JSON route in the inventory, and only those.

use std::collections::BTreeSet;

use n3xu5_api::endpoint::{ALL, UNTYPED};
use n3xu5_api::route::{BodyKind, Port, ResponseKind};
use n3xu5_api::routes_table::ROUTES;

fn json_routes() -> BTreeSet<(&'static str, &'static str)> {
    ROUTES
        .iter()
        .filter(|r| r.port == Port::Yes)
        .filter(|r| {
            r.response == ResponseKind::Json
                || matches!(r.body, BodyKind::Json | BodyKind::FormOrJson)
        })
        .map(|r| (r.method.as_str(), r.path))
        .collect()
}

#[test]
fn every_ported_json_route_is_typed_or_explained() {
    let typed: BTreeSet<_> = ALL.iter().map(|(m, p)| (m.as_str(), *p)).collect();
    let untyped: BTreeSet<_> = UNTYPED.iter().map(|(m, p, _)| (m.as_str(), *p)).collect();
    let missing: Vec<_> = json_routes()
        .into_iter()
        .filter(|k| !typed.contains(k) && !untyped.contains(k))
        .collect();
    assert!(
        missing.is_empty(),
        "ported JSON routes with no endpoint type: {missing:?}"
    );
}

#[test]
fn every_endpoint_exists_in_the_inventory() {
    let all: BTreeSet<_> = ROUTES.iter().map(|r| (r.method.as_str(), r.path)).collect();
    let unknown: Vec<_> = ALL
        .iter()
        .map(|(m, p)| (m.as_str(), *p))
        .filter(|k| !all.contains(k))
        .collect();
    assert!(
        unknown.is_empty(),
        "endpoints not in docs/routes.json: {unknown:?}"
    );
}

#[test]
fn no_duplicates() {
    let set: BTreeSet<_> = ALL.iter().map(|(m, p)| (m.as_str(), *p)).collect();
    assert_eq!(set.len(), ALL.len(), "an endpoint is listed twice in ALL");
}
