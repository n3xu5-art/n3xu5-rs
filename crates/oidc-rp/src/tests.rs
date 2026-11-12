//! The checks without IO. `tests/flow.rs` runs the whole flow against a stand-in provider.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64U;
use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer as _;
use serde_json::{Value, json};

use super::*;

const ISS: &str = "https://sso.example";
const CLIENT: &str = "site";
const NOW: i64 = 1_800_000_000;

fn key() -> SigningKey {
    SigningKey::random(&mut rand::thread_rng())
}

fn public(k: &SigningKey, kid: &str) -> Key {
    let p = k.verifying_key().to_encoded_point(false);
    Key {
        kid: Some(kid.into()),
        x: B64U.encode(p.x().unwrap()),
        y: B64U.encode(p.y().unwrap()),
    }
}

fn jwt(k: &SigningKey, header: &Value, claims: &Value) -> String {
    let h = B64U.encode(header.to_string());
    let c = B64U.encode(claims.to_string());
    let sig: p256::ecdsa::Signature = k.sign(format!("{h}.{c}").as_bytes());
    format!("{h}.{c}.{}", B64U.encode(sig.to_bytes()))
}

fn good_claims() -> Value {
    json!({ "iss": ISS, "aud": CLIENT, "sub": "42", "nonce": "the-nonce", "exp": NOW + 300, "iat": NOW })
}

fn expect() -> Expect<'static> {
    Expect {
        issuer: ISS,
        client_id: CLIENT,
        nonce: Some("the-nonce"),
        now: NOW,
        skew_secs: SKEW_SECS,
    }
}

fn header() -> Value {
    json!({ "alg": "ES256", "kid": "k1" })
}

fn code_of(r: Result<Claims>) -> Code {
    r.expect_err("should be refused").code
}

#[test]
fn a_good_token_gives_its_claims() {
    let k = key();
    let claims = verify_id_token(
        &jwt(&k, &header(), &good_claims()),
        &[public(&k, "k1")],
        &expect(),
    )
    .unwrap();
    assert_eq!(claims["sub"], "42");
}

#[test]
fn a_token_without_kid_may_use_any_key() {
    let k = key();
    let t = jwt(&k, &json!({ "alg": "ES256" }), &good_claims());
    assert!(verify_id_token(&t, &[public(&k, "k1")], &expect()).is_ok());
}

#[test]
fn a_token_signed_by_another_key_is_refused() {
    let (k, other) = (key(), key());
    let t = jwt(&other, &header(), &good_claims());
    assert_eq!(
        code_of(verify_id_token(&t, &[public(&k, "k1")], &expect())),
        Code::BadToken
    );
}

#[test]
fn an_unknown_kid_is_refused() {
    let k = key();
    let t = jwt(&k, &json!({ "alg": "ES256", "kid": "k2" }), &good_claims());
    let e = verify_id_token(&t, &[public(&k, "k1")], &expect()).unwrap_err();
    assert_eq!(e.detail, "no matching signing key");
}

#[test]
fn alg_none_and_hmac_are_refused() {
    let k = key();
    let c = B64U.encode(good_claims().to_string());
    for alg in ["none", "HS256"] {
        let h = B64U.encode(json!({ "alg": alg, "kid": "k1" }).to_string());
        let t = format!("{h}.{c}.");
        assert_eq!(
            code_of(verify_id_token(&t, &[public(&k, "k1")], &expect())),
            Code::BadToken,
            "{alg}"
        );
        // Even with a real ES256 signature over those bytes.
        let sig: p256::ecdsa::Signature = k.sign(format!("{h}.{c}").as_bytes());
        let t = format!("{h}.{c}.{}", B64U.encode(sig.to_bytes()));
        assert_eq!(
            code_of(verify_id_token(&t, &[public(&k, "k1")], &expect())),
            Code::BadToken,
            "{alg}"
        );
    }
}

#[test]
fn a_changed_payload_is_refused() {
    let k = key();
    let t = jwt(&k, &header(), &good_claims());
    let mut parts: Vec<String> = t.split('.').map(str::to_string).collect();
    let mut c = good_claims();
    c["sub"] = "1".into();
    parts[1] = B64U.encode(c.to_string());
    let e = verify_id_token(&parts.join("."), &[public(&k, "k1")], &expect()).unwrap_err();
    assert_eq!(e.detail, "signature");
}

#[test]
fn malformed_tokens_are_refused() {
    let k = key();
    for t in ["", "a.b", "a.b.c.d", "!!.!!.!!", "e30.e30"] {
        assert_eq!(
            code_of(verify_id_token(t, &[public(&k, "k1")], &expect())),
            Code::BadToken,
            "{t}"
        );
    }
}

#[test]
fn each_claim_is_checked() {
    let k = key();
    let keys = [public(&k, "k1")];
    let cases: Vec<(&str, Value)> = vec![
        ("iss", json!({ "iss": "https://other.example" })),
        ("aud", json!({ "aud": "another-site" })),
        ("aud", json!({ "aud": null })),
        ("azp", json!({ "aud": [CLIENT, "another-site"] })),
        (
            "azp",
            json!({ "aud": [CLIENT, "another-site"], "azp": "another-site" }),
        ),
        ("expired", json!({ "exp": NOW - 61 })),
        ("expired", json!({ "exp": "soon" })),
        ("issued in the future", json!({ "iat": NOW + 61 })),
        ("nonce", json!({ "nonce": "other" })),
        ("nonce", json!({ "nonce": null })),
        ("sub", json!({ "sub": "" })),
        ("sub", json!({ "sub": 42 })),
    ];
    for (why, change) in cases {
        let mut c = good_claims();
        for (k, v) in change.as_object().unwrap() {
            c[k] = v.clone();
        }
        let e = verify_id_token(&jwt(&k, &header(), &c), &keys, &expect()).unwrap_err();
        assert_eq!((e.code, e.detail.as_str()), (Code::BadToken, why), "{c}");
    }
}

#[test]
fn the_clock_may_be_a_minute_off() {
    let k = key();
    let mut c = good_claims();
    c["exp"] = (NOW - 59).into();
    c["iat"] = (NOW + 59).into();
    assert!(verify_id_token(&jwt(&k, &header(), &c), &[public(&k, "k1")], &expect()).is_ok());
}

#[test]
fn no_skew_means_expired_is_expired() {
    let k = key();
    let mut c = good_claims();
    c["exp"] = (NOW - 1).into();
    let e = Expect {
        skew_secs: 0,
        ..expect()
    };
    let err = verify_id_token(&jwt(&k, &header(), &c), &[public(&k, "k1")], &e).unwrap_err();
    assert_eq!(err.detail, "expired");
}

#[test]
fn two_audiences_with_azp_us_pass() {
    let k = key();
    let mut c = good_claims();
    c["aud"] = json!([CLIENT, "another-site"]);
    c["azp"] = CLIENT.into();
    assert!(verify_id_token(&jwt(&k, &header(), &c), &[public(&k, "k1")], &expect()).is_ok());
}

#[test]
fn no_nonce_expected_skips_that_check_only() {
    let k = key();
    let mut c = good_claims();
    c.as_object_mut().unwrap().remove("nonce");
    let e = Expect {
        nonce: None,
        ..expect()
    };
    assert!(verify_id_token(&jwt(&k, &header(), &c), &[public(&k, "k1")], &e).is_ok());
    c["iss"] = "https://other.example".into();
    assert_eq!(
        code_of(verify_id_token(
            &jwt(&k, &header(), &c),
            &[public(&k, "k1")],
            &e
        )),
        Code::BadToken
    );
}

fn pending() -> Pending {
    Pending {
        state: "st".into(),
        nonce: "the-nonce".into(),
        verifier: "v".into(),
    }
}

fn q(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn the_callback_is_checked_in_order() {
    let p = pending();
    assert_eq!(
        check_callback(&q(&[("state", "st"), ("code", "c"), ("iss", ISS)]), &p, ISS),
        Ok("c".into())
    );
    // Without iss: accepted (RFC 9207 is optional for the provider).
    assert_eq!(
        check_callback(&q(&[("state", "st"), ("code", "c")]), &p, ISS),
        Ok("c".into())
    );
    let refused =
        |pairs: &[(&str, &str)], p: &Pending| check_callback(&q(pairs), p, ISS).unwrap_err().code;
    assert_eq!(
        refused(&[("state", "x"), ("code", "c")], &p),
        Code::StateMismatch
    );
    assert_eq!(refused(&[("code", "c")], &p), Code::StateMismatch);
    // A wrong state beats an error from the provider: nothing from a stranger is believed.
    assert_eq!(
        refused(&[("state", "x"), ("error", "access_denied")], &p),
        Code::StateMismatch
    );
    assert_eq!(
        refused(&[("state", "st"), ("error", "access_denied")], &p),
        Code::Denied
    );
    assert_eq!(
        refused(
            &[
                ("state", "st"),
                ("code", "c"),
                ("iss", "https://evil.example")
            ],
            &p
        ),
        Code::IssuerMismatch
    );
    assert_eq!(refused(&[("state", "st"), ("code", "")], &p), Code::Denied);
    assert_eq!(refused(&[("state", "st")], &p), Code::Denied);
    let empty = Pending {
        state: String::new(),
        ..pending()
    };
    assert_eq!(
        refused(&[("state", ""), ("code", "c")], &empty),
        Code::StateMismatch
    );
}

#[test]
fn pending_values_differ_are_long_and_hide_in_debug() {
    let (a, b) = (Pending::new(), Pending::new());
    assert_ne!(a.state, b.state);
    assert_ne!(a.state, a.nonce);
    assert_eq!(
        (a.state.len(), a.nonce.len(), a.verifier.len()),
        (22, 22, 43)
    );
    assert_eq!(format!("{a:?}"), "Pending { .. }");
}

#[test]
fn the_challenge_is_the_verifier_hashed() {
    // RFC 7636 appendix B.
    let p = Pending {
        verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
        ..pending()
    };
    assert_eq!(p.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
}

#[test]
fn discovery_must_name_our_issuer_over_https() {
    let doc = json!({
        "issuer": ISS,
        "authorization_endpoint": format!("{ISS}/oidc/authorize"),
        "token_endpoint": format!("{ISS}/oidc/token"),
        "jwks_uri": format!("{ISS}/oidc/jwks.json"),
    });
    assert!(Discovery::from_json(&doc, ISS).is_ok());
    let mut other = doc.clone();
    other["issuer"] = "https://evil.example".into();
    assert_eq!(
        Discovery::from_json(&other, ISS).unwrap_err().code,
        Code::BadDiscovery
    );
    let mut plain = doc.clone();
    plain["token_endpoint"] = "http://sso.example/oidc/token".into();
    assert_eq!(
        Discovery::from_json(&plain, ISS).unwrap_err().code,
        Code::BadDiscovery
    );
    let mut missing = doc;
    missing.as_object_mut().unwrap().remove("jwks_uri");
    assert_eq!(
        Discovery::from_json(&missing, ISS).unwrap_err().code,
        Code::BadDiscovery
    );
}

#[test]
fn the_authorize_url_carries_the_flow_and_extras_cannot_replace_it() {
    let doc = Discovery {
        issuer: ISS.into(),
        authorization_endpoint: format!("{ISS}/oidc/authorize"),
        token_endpoint: format!("{ISS}/oidc/token"),
        jwks_uri: format!("{ISS}/oidc/jwks.json"),
    };
    let p = pending();
    let u = doc.authorize_url(
        CLIENT,
        "https://site.example/auth/callback",
        "openid profile",
        &[
            ("prompt", "login"),
            ("response_type", "token"),
            ("state", "mine"),
        ],
        &p,
    );
    let parsed = url::Url::parse(&u).unwrap();
    assert_eq!(parsed.path(), "/oidc/authorize");
    let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    let get = |k: &str| {
        pairs
            .iter()
            .filter(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(get("response_type"), ["code"]);
    assert_eq!(get("state"), ["st"]);
    assert_eq!(get("prompt"), ["login"]);
    assert_eq!(get("client_id"), [CLIENT]);
    assert_eq!(get("redirect_uri"), ["https://site.example/auth/callback"]);
    assert_eq!(get("scope"), ["openid profile"]);
    assert_eq!(get("nonce"), ["the-nonce"]);
    assert_eq!(get("code_challenge"), [p.challenge().as_str()]);
    assert_eq!(get("code_challenge_method"), ["S256"]);
    assert!(
        get("code_verifier").is_empty(),
        "the verifier never goes to the browser"
    );
}

#[test]
fn keys_come_from_a_jwks_document_ec_p256_only() {
    let k = key();
    let pk = public(&k, "k1");
    let doc = json!({ "keys": [
        { "kty": "RSA", "n": "x", "e": "AQAB", "kid": "r" },
        { "kty": "EC", "crv": "P-384", "x": "a", "y": "b", "kid": "p384" },
        { "kty": "EC", "crv": "P-256", "x": pk.x, "y": pk.y, "kid": "k1" },
    ]});
    assert_eq!(keys_from_json(&doc), vec![pk]);
    assert!(keys_from_json(&json!({})).is_empty());
}

#[test]
fn same_compares_whole_strings() {
    assert!(same("", ""));
    assert!(same("abc", "abc"));
    assert!(!same("abc", "abx"));
    assert!(!same("abc", "ab"));
}
