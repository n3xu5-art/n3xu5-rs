//! Behaviour the parity corpus can't express: identity, ordering, and the closed sets.

use std::collections::HashSet;
use std::str::FromStr;

use n3xu5_core::{
    EmailAddress, GrantLevel, Handle, InviteRole, Role, SessionStage, TicketStatus, Visibility,
};

#[test]
fn handles_compare_case_insensitively_but_keep_their_case() {
    let a = Handle::parse("Nova").unwrap();
    let b = Handle::parse("nOVA").unwrap();
    assert_eq!(a, b);
    assert_eq!(a.as_str(), "Nova", "display keeps what the member typed");
    let set: HashSet<_> = [a.clone(), b].into_iter().collect();
    assert_eq!(set.len(), 1, "hash agrees with eq");
    assert!(a.same_as("NOVA"));
    assert!(
        Handle::parse("alice").unwrap() < Handle::parse("Bob").unwrap(),
        "order ignores case"
    );
}

#[test]
fn email_identity_is_case_insensitive() {
    let a = EmailAddress::parse("Nova@N3xu5.art").unwrap();
    assert_eq!(a, EmailAddress::parse("nova@n3xu5.ART").unwrap());
    assert_eq!((a.local(), a.domain()), ("Nova", "N3xu5.art"));
}

#[test]
fn role_ladder_and_no_path_to_admin() {
    assert!(Role::User < Role::Crew && Role::Crew < Role::Admin);
    assert!(Role::Admin.at_least(Role::Crew) && !Role::User.at_least(Role::Crew));
    assert!(Role::Crew.is_crew() && Role::Admin.is_crew() && !Role::User.is_crew());
    assert_eq!(Role::User.elevated(), Role::Crew);
    assert_eq!(Role::Crew.elevated(), Role::Crew, "elevation stops at crew");
    assert!(
        InviteRole::from_str("admin").is_err(),
        "no invite path to admin"
    );
    for r in ["user", "crew", "admin"] {
        assert_eq!(Role::from_str(r).unwrap().as_str(), r);
    }
    assert!(
        Role::from_str("agent").is_err(),
        "0014's agent role is not in the baseline"
    );
    assert!(
        Role::from_str("Admin").is_err(),
        "role strings are exact, as the CHECK constraint is"
    );
}

#[test]
fn closed_sets_round_trip() {
    for s in ["read", "write", "manage"] {
        assert_eq!(GrantLevel::from_str(s).unwrap().as_str(), s);
    }
    assert!(GrantLevel::Read < GrantLevel::Manage);
    assert!(!GrantLevel::Manage.crew_may_grant() && GrantLevel::Write.crew_may_grant());
    for s in ["pgp", "full"] {
        assert_eq!(SessionStage::from_str(s).unwrap().as_str(), s);
    }
    for s in ["open", "in_progress", "resolved", "closed"] {
        assert_eq!(TicketStatus::from_str(s).unwrap().as_str(), s);
    }
    assert!(TicketStatus::from_str("reopened").is_err());
}

#[test]
fn visibility_is_lenient_like_the_reference() {
    assert_eq!(Visibility::from_input(Some("public")), Visibility::Public);
    for other in [Some("crew"), Some("Public"), Some(""), None] {
        assert_eq!(Visibility::from_input(other), Visibility::Crew, "{other:?}");
    }
}
