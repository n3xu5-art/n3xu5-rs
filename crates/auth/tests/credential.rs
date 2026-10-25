use n3xu5_auth::credential::{Credential, PasswordCredential};

#[test]
fn password_credential_round_trip_and_upgrade() {
    let c: &dyn Credential = &PasswordCredential;
    let stored = c.enroll("a long enough passphrase");
    assert!(c.verify("a long enough passphrase", &stored));
    assert!(!c.verify("wrong", &stored));
    assert!(!c.needs_upgrade(&stored));
    assert!(
        !c.verify("anything", "x"),
        "the seed placeholder never verifies"
    );
    assert!(c.needs_upgrade("pbkdf2$100000$c2FsdHNhbHRzYWx0c2FsdA==$aGFzaA=="));
}
