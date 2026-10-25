//! Typed JSON endpoints: each pairs a method + path with its request and success-response
//! types. Shared by `n3xu5d` (handlers) and native clients (C2-Panel, Android via uniffi).
//!
//! Failure bodies aren't part of `Response`: they're always [`crate::wire::ApiError`] (or
//! [`crate::wire::OAuthError`] under `/oidc/*`) with a non-2xx status, **except** where
//! `Response` is a [`crate::wire::Reply`], which marks the reference's 200-with-error quirk.

use crate::route::Method;

pub trait Endpoint {
    const METHOD: Method;
    /// Same spelling as `docs/routes.json` (`:name` for path parameters).
    const PATH: &'static str;
    /// The JSON (or form) body. For a `GET`, the query parameters; `()` when there are none.
    type Request;
    /// The success body.
    type Response;
}

/// `(method, path)` of an endpoint, usable in const context.
pub const fn info<E: Endpoint>() -> (Method, &'static str) {
    (E::METHOD, E::PATH)
}

/// Declares a unit struct implementing [`Endpoint`].
macro_rules! endpoint {
    ($(#[$doc:meta])* $name:ident: $method:ident $path:literal, $req:ty => $resp:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy)]
        pub struct $name;
        impl $crate::endpoint::Endpoint for $name {
            const METHOD: $crate::route::Method = $crate::route::Method::$method;
            const PATH: &'static str = $path;
            type Request = $req;
            type Response = $resp;
        }
    };
}
pub(crate) use endpoint;

use crate::{
    account as ac, admin as ad, auth as au, board as bo, cal as ca, federation as fe, files as fi,
    mail as ma,
};

/// Every typed endpoint. `tests/endpoints.rs` checks this list against `docs/routes.json`:
/// every ported JSON route must be here, and nothing here may be missing from the inventory.
pub const ALL: &[(Method, &str)] = &[
    // auth
    info::<au::Register>(),
    info::<au::Login>(),
    info::<au::Verify>(),
    info::<au::Session>(),
    info::<au::Logout>(),
    // admin
    info::<ad::Invite>(),
    info::<ad::Elevate>(),
    info::<ad::AssignEmail>(),
    info::<ad::GrantScope>(),
    info::<ad::RevokeGrant>(),
    info::<ad::CreateGroup>(),
    info::<ad::CreateAlias>(),
    info::<ad::AddGroupMember>(),
    info::<ad::ListGroups>(),
    info::<ad::AddLedgerEntry>(),
    info::<ad::CreateProject>(),
    info::<ad::RegisterSsoClient>(),
    info::<ad::ListTickets>(),
    info::<ad::ReplyTicket>(),
    info::<ad::SetTicketStatus>(),
    info::<ad::Ledger>(),
    info::<ad::ListMessages>(),
    info::<ad::PostGuestMessage>(),
    // account
    info::<ac::ChangeHandle>(),
    info::<ac::StartKeyRotation>(),
    info::<ac::CommitKeyRotation>(),
    info::<ac::GetKeyless>(),
    info::<ac::SetKeyless>(),
    info::<ac::SavePage>(),
    info::<ac::DeletePage>(),
    info::<ac::ListPages>(),
    info::<ac::ChangePassword>(),
    info::<ac::GetUdk>(),
    info::<ac::SetUdk>(),
    // calendar
    info::<ca::ListEvents>(),
    info::<ca::GetEvent>(),
    info::<ca::CreateEvent>(),
    info::<ca::UpdateEvent>(),
    info::<ca::DeleteEvent>(),
    info::<ca::SetAction>(),
    info::<ca::ListProjects>(),
    info::<ca::Share>(),
    info::<ca::Unshare>(),
    // mail
    info::<ma::ListMail>(),
    info::<ma::Preview>(),
    info::<ma::MarkRead>(),
    info::<ma::Send>(),
    // files
    info::<fi::ListFiles>(),
    info::<fi::Upload>(),
    info::<fi::DeleteFile>(),
    // board
    info::<bo::ListBoard>(),
    info::<bo::PostBoard>(),
    // federation
    info::<fe::SsoVerify>(),
    info::<fe::OidcDiscovery>(),
    info::<fe::OidcJwks>(),
    info::<fe::OidcToken>(),
    info::<fe::OidcUserinfo>(),
    info::<fe::MatrixClientDiscovery>(),
];

/// Ported routes that look like JSON in the inventory but aren't typed here, with the reason.
/// `tests/endpoints.rs` treats these as accounted for.
pub const UNTYPED: &[(Method, &str, &str)] = &[
    (
        Method::Post,
        "/auth/onboard",
        "returns a .zip onboarding package; only its errors are JSON",
    ),
    (
        Method::Post,
        "/auth/reset",
        "returns a .zip (or a plain temp password); only its errors are JSON",
    ),
];
