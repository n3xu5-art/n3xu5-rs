//! `Cert::verify_clearsigned` against signatures made by real `gpg --clearsign` (the warrant
//! canary, D-29). Fixtures in `tests/interop/canary/`, made with throwaway test keys: `good.asc`
//! signed 2026-11-01 12:00 UTC, `future.asc` dated 2030, `expires.asc` signed 2026-11-01 with
//! a one-day signature expiry.

use n3xu5_pgp::{Cert, PgpError};

const SIGNED_AT: i64 = 1_793_534_400; // 2026-11-01T12:00:00Z
const DAY: i64 = 86_400;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/interop/canary/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn signer() -> Cert {
    Cert::from_armored(&fixture("signer.pub.asc")).unwrap()
}

#[test]
fn a_gpg_clearsigned_canary_verifies_with_its_signing_time() {
    let v = signer()
        .verify_clearsigned(&fixture("good.asc"), SIGNED_AT + DAY)
        .unwrap();
    assert_eq!(v.signed_at, SIGNED_AT);
    assert_eq!(
        v.text, "n3xu5 canary\n\nAs of this date we have received no secret orders.\n- dash line",
        "dash-unescaped, LF endings"
    );
}

#[test]
fn tampered_text_or_the_wrong_key_fails() {
    let tampered = fixture("good.asc").replace("no secret orders", "no secret ordure");
    assert_eq!(
        signer().verify_clearsigned(&tampered, SIGNED_AT + DAY),
        Err(PgpError::BadSignature)
    );
    let other = Cert::from_armored(&fixture("other.pub.asc")).unwrap();
    assert_eq!(
        other.verify_clearsigned(&fixture("good.asc"), SIGNED_AT + DAY),
        Err(PgpError::BadSignature)
    );
    assert_eq!(
        signer().verify_clearsigned("not a signed message", SIGNED_AT),
        Err(PgpError::NotAMessage)
    );
}

#[test]
fn a_future_dated_or_expired_signature_fails() {
    assert_eq!(
        signer().verify_clearsigned(&fixture("future.asc"), SIGNED_AT + DAY),
        Err(PgpError::BadSignature),
        "dated 2030"
    );
    assert!(
        signer()
            .verify_clearsigned(&fixture("expires.asc"), SIGNED_AT + DAY / 2)
            .is_ok(),
        "inside its one-day life"
    );
    assert_eq!(
        signer().verify_clearsigned(&fixture("expires.asc"), SIGNED_AT + 2 * DAY),
        Err(PgpError::BadSignature),
        "after it"
    );
}

#[test]
fn an_archive_asks_if_a_signature_was_good_when_it_was_made() {
    let (good, expires) = (fixture("good.asc"), fixture("expires.asc"));
    let later = SIGNED_AT + 3650 * DAY;
    assert_eq!(
        signer().verify_when_signed(&good, later),
        signer().verify_clearsigned(&good, SIGNED_AT)
    );
    assert!(
        signer().verify_when_signed(&expires, later).is_ok(),
        "it expired since"
    );
    for (text, now, why) in [
        (fixture("future.asc"), SIGNED_AT + DAY, "dated after now"),
        (
            good.replace("no secret orders", "no secret ordure"),
            later,
            "changed",
        ),
    ] {
        assert_eq!(
            signer().verify_when_signed(&text, now),
            Err(PgpError::BadSignature),
            "{why}"
        );
    }
    let other = Cert::from_armored(&fixture("other.pub.asc")).unwrap();
    assert_eq!(
        other.verify_when_signed(&good, later),
        Err(PgpError::BadSignature)
    );
    assert!(!signer().revoked(later));
    assert_eq!(
        signer().verify_when_signed("no", later),
        Err(PgpError::NotAMessage)
    );
}
