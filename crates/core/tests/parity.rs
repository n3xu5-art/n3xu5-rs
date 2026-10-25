//! The Rust rules must judge every case exactly as the reference's own JS rules did
//! (`tests/fixtures/js-verdicts.json`, produced by `scripts/core-parity.mjs` from the regexes
//! on the cited lines of the pinned reference).

use n3xu5_core::policy::{check_password, check_pkce_challenge, check_pkce_verifier, js_len};
use n3xu5_core::{Domain, EmailAddress, GroupName, Handle, PageSlug, ProjectId};
use serde_json::Value;

#[test]
fn rust_agrees_with_the_reference_on_every_case() {
    let doc: Value = serde_json::from_str(include_str!("fixtures/js-verdicts.json")).unwrap();
    let cases = doc["cases"].as_array().unwrap();
    let mut wrong = Vec::new();
    for c in cases {
        let rule = c["rule"].as_str().unwrap();
        let input = c["input"].as_str().unwrap();
        let js = c["js"].as_bool().unwrap();
        let out = c.get("out").and_then(Value::as_str);
        let (rust, rust_out): (bool, Option<String>) = match rule {
            "handle" => (Handle::parse(input).is_ok(), None),
            "group_admin" => match GroupName::parse(input) {
                Ok(g) => (true, Some(g.as_str().to_string())),
                Err(_) => (false, None),
            },
            "group_project" => match GroupName::parse_project(input) {
                Ok(g) => (true, Some(g.as_str().to_string())),
                Err(_) => (false, None),
            },
            "project_id" => (ProjectId::parse(input).is_ok(), None),
            "slug" => match PageSlug::parse(input) {
                Ok(s) => {
                    let home = c["home"].as_bool().unwrap();
                    assert_eq!(s == PageSlug::Home, home, "slug {input:?}: home");
                    (true, None)
                }
                Err(_) => (false, None),
            },
            "domain" => match Domain::parse(input) {
                Ok(d) => (true, Some(d.as_str().to_string())),
                Err(_) => (false, None),
            },
            "pkce_verifier" => (check_pkce_verifier(input).is_ok(), None),
            "pkce_challenge" => (check_pkce_challenge(input).is_ok(), None),
            "email" => (EmailAddress::parse(input).is_ok(), None),
            "password" => {
                assert_eq!(
                    js_len(input) as u64,
                    c["js_len"].as_u64().unwrap(),
                    "password {input:?}: js_len"
                );
                (check_password(input).is_ok(), None)
            }
            other => panic!("unknown rule {other}"),
        };
        if rust != js || (out.is_some() && rust_out.as_deref() != out) {
            wrong.push(format!(
                "{rule} {input:?}: js={js} {out:?} rust={rust} {rust_out:?}"
            ));
        }
    }
    assert!(cases.len() > 600, "corpus shrank to {}", cases.len());
    assert!(
        wrong.is_empty(),
        "{} disagreements:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
