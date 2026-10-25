//! Differential tests against the reference's own `verifyPassword`
//! (`tests/fixtures/pbkdf2-vectors.json`, produced by `scripts/pbkdf2-vectors.mjs`), plus the
//! new Argon2id path.

use n3xu5_auth::password::{hash, needs_rehash, verify};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/pbkdf2-vectors.json")).unwrap()
}

#[test]
fn rust_verdict_matches_the_reference_on_every_case() {
    let doc = fixture();
    let cases = doc["cases"].as_array().unwrap();
    assert!(!cases.is_empty(), "fixture has no cases");

    let mut wrong = Vec::new();
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let password = case["password"].as_str().unwrap();
        let stored = case["stored"].as_str().unwrap();
        let reference = match &case["verdict"] {
            Value::Bool(value) => *value,
            Value::String(verdict) => {
                assert_eq!(verdict, "throws", "case {id}: unknown verdict");
                false
            }
            other => panic!("case {id}: unexpected verdict {other}"),
        };

        let rust = verify(password, stored);
        if rust != reference {
            wrong.push(format!("{id}: reference={reference} rust={rust}"));
        }
    }

    assert!(
        wrong.is_empty(),
        "verdict mismatches:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn malformed_stored_values_are_false_and_do_not_panic() {
    for stored in [
        "x",
        "",
        "pbkdf2$",
        "pbkdf2$99999999$c2FsdA==$aGFzaA==",
        "pbkdf2$0$c2FsdA==$aGFzaA==",
        "pbkdf2$-1$c2FsdA==$aGFzaA==",
        "pbkdf2$100000$!!!$aGFzaA==",
        "$argon2id$",
        "$argon2i$v=19$m=19456,t=2,p=1$c2FsdA$AAAA",
        "not-a-hash",
    ] {
        assert!(!verify("pw", stored), "stored {stored:?} should not verify");
    }
}

#[test]
fn argon2id_round_trip() {
    let stored = hash("correct horse battery staple");
    assert!(
        stored.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "unexpected PHC string: {stored}"
    );
    assert!(verify("correct horse battery staple", &stored));
    assert!(!verify("correct horse battery stapl", &stored));
    assert!(!verify("", &stored));

    let again = hash("correct horse battery staple");
    assert_ne!(stored, again, "each hash must use a fresh salt");
}

#[test]
fn needs_rehash_flags_legacy_and_weak_argon2id() {
    let doc = fixture();
    let legacy = doc["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|case| {
            let stored = case["stored"].as_str().unwrap();
            stored.starts_with("pbkdf2$").then_some(stored)
        })
        .expect("fixture has a legacy PBKDF2 hash");
    assert!(needs_rehash(legacy));

    assert!(!needs_rehash(&hash("a fresh password")));

    assert!(needs_rehash(
        "$argon2id$v=19$m=4096,t=2,p=1$c2FsdHNhbHQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    ));
}
