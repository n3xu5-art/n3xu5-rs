//! Lenient request fields accept what the reference's `body()` accepts: form strings or JSON values.

use n3xu5_api::admin::{InviteRequest, LedgerAddRequest, SsoClientRequest};
use n3xu5_api::auth::LoginResponse;
use n3xu5_api::cal::EventId;
use n3xu5_api::wire::{Ack, Reply};

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> T {
    serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"))
}

#[test]
fn ints_from_numbers_or_strings() {
    assert_eq!(parse::<EventId>(r#"{"id": 7}"#).id, Some(7));
    assert_eq!(parse::<EventId>(r#"{"id": "7"}"#).id, Some(7));
    assert_eq!(parse::<EventId>(r#"{"id": " 7 "}"#).id, Some(7));
    assert_eq!(parse::<EventId>(r#"{"id": 7.0}"#).id, Some(7));
    assert_eq!(parse::<EventId>(r#"{"id": ""}"#).id, None);
    assert_eq!(parse::<EventId>(r#"{"id": "x"}"#).id, None);
    assert_eq!(parse::<EventId>(r#"{"id": null}"#).id, None);
    assert_eq!(parse::<EventId>("{}").id, None);
    assert_eq!(
        parse::<InviteRequest>(r#"{"ttl_days": "3"}"#).ttl_days,
        Some(3)
    );
}

#[test]
fn floats_like_parse_float() {
    let l = parse::<LedgerAddRequest>(r#"{"amount_usd": "4.99", "amount_native": 0.0002}"#);
    assert_eq!(l.amount_usd, Some(4.99));
    assert_eq!(l.amount_native, Some(0.0002));
    assert_eq!(
        parse::<LedgerAddRequest>(r#"{"amount_usd": "NaN"}"#).amount_usd,
        None
    );
}

#[test]
fn truthiness_matches_javascript() {
    let oidc = |v: &str| parse::<SsoClientRequest>(&format!(r#"{{"oidc": {v}}}"#)).oidc;
    assert!(oidc("true") && oidc("1") && oidc(r#""1""#) && oidc(r#""0""#) && oidc(r#""no""#));
    assert!(!oidc("false") && !oidc("0") && !oidc(r#""""#) && !oidc("null"));
    assert!(!parse::<SsoClientRequest>("{}").oidc);
}

#[test]
fn redirects_from_array_or_comma_string() {
    let r = |v: &str| parse::<SsoClientRequest>(&format!(r#"{{"redirects": {v}}}"#)).redirects;
    assert_eq!(
        r(r#"["https://a/cb", "https://b/cb"]"#),
        ["https://a/cb", "https://b/cb"]
    );
    assert_eq!(
        r(r#"" https://a/cb , ,https://b/cb ""#),
        ["https://a/cb", "https://b/cb"]
    );
    assert!(r("null").is_empty());
}

#[test]
fn reply_prefers_error_and_login_is_tagged() {
    assert!(matches!(
        parse::<Reply<Ack>>(r#"{"error": "nope"}"#),
        Reply::Err(_)
    ));
    assert!(matches!(
        parse::<Reply<Ack>>(r#"{"ok": true}"#),
        Reply::Ok(_)
    ));
    let pgp = parse::<LoginResponse>(
        r#"{"ok": true, "stage": "pgp", "token": "t", "challenge": "-----BEGIN PGP MESSAGE-----", "hint": "h"}"#,
    );
    assert!(matches!(pgp, LoginResponse::Pgp { .. }));
}
