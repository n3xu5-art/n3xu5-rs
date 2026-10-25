//! Real reference responses must round-trip through their types unchanged.

use n3xu5_api::account::{KeylessState, PageSaved, UdkState};
use n3xu5_api::admin::{Granted, Group, InviteMinted, NameAck, SsoClientRegistered};
use n3xu5_api::auth::{LoginResponse, Whoami};
use n3xu5_api::files::FilesList;
use n3xu5_api::rows::{
    BoardPostMeta, Event, GuestMessage, LedgerEntry, MailItem, Project, TicketSummary, UserPage,
};
use n3xu5_api::wire::{Ack, OAuthError, Reply};
use serde::Serialize;
use serde::de::DeserializeOwned;

fn load(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

/// Deserialize into `T`, serialize back, and require the same JSON value.
fn round_trip<T: DeserializeOwned + Serialize>(name: &str) -> T {
    let raw = load(name);
    let want: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let typed: T = serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("{name}: doesn't fit {}: {e}", std::any::type_name::<T>()));
    let got = serde_json::to_value(&typed).unwrap();
    assert_eq!(got, want, "{name}: round trip changed the body");
    typed
}

#[test]
fn account() {
    round_trip::<Whoami>("whoami");
    round_trip::<UdkState>("udk");
    round_trip::<KeylessState>("keyless");
    round_trip::<Vec<UserPage>>("pages");
    let pages = round_trip::<Vec<UserPage>>("pages_after");
    assert_eq!(pages.len(), 1, "pages_after should hold the saved page");
}

#[test]
fn reply_quirk_is_real() {
    // HTTP 200 with an error body: the reason `Reply` exists.
    assert!(matches!(
        round_trip::<Reply<Ack>>("password_wrong"),
        Reply::Err(_)
    ));
    assert!(matches!(
        round_trip::<Reply<PageSaved>>("page_bad_slug"),
        Reply::Err(_)
    ));
    assert!(matches!(
        round_trip::<Reply<PageSaved>>("page_save"),
        Reply::Ok(_)
    ));
}

#[test]
fn auth() {
    let login = round_trip::<LoginResponse>("login_full");
    assert!(matches!(login, LoginResponse::Full { .. }));
}

#[test]
fn lists() {
    round_trip::<Vec<Project>>("cal_projects");
    round_trip::<Vec<Event>>("cal_events");
    round_trip::<FilesList>("files");
    round_trip::<Vec<MailItem>>("mail_list");
    round_trip::<Vec<BoardPostMeta>>("board_list");
    round_trip::<Vec<TicketSummary>>("tickets");
    round_trip::<Vec<LedgerEntry>>("ledger");
    let ledger = round_trip::<Vec<LedgerEntry>>("ledger_after");
    assert_eq!(ledger.len(), 1);
    let msgs = round_trip::<Vec<GuestMessage>>("messages");
    assert_eq!(msgs.len(), 1, "the form-posted message");
}

#[test]
fn admin() {
    round_trip::<Vec<Group>>("groups");
    round_trip::<Vec<Group>>("groups_after");
    round_trip::<InviteMinted>("invite");
    round_trip::<NameAck>("group_create");
    round_trip::<Ack>("ledger_add");
    round_trip::<Granted>("grant");
    let c = round_trip::<SsoClientRegistered>("sso_client");
    assert_eq!(c.redirects.len(), 2, "comma-separated redirects were split");
}

#[test]
fn oidc_unconfigured() {
    round_trip::<OAuthError>("oidc_discovery_off");
}
