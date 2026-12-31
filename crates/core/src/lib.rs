//! n3xu5-core — domain types: ids, names, roles, limits, and their validation.
//!
//! No IO, no async, no dependencies. It must build for wasm32 and stay simple enough for
//! uniffi, because the server, C2-Panel and the Android app all validate with the same rules.
//! Every rule is the reference's, cited by line; `tests/` has one test per rule.

pub mod error;
pub mod ids;
pub mod look;
pub mod markdown;
pub mod names;
pub mod policy;
pub mod reserved;
pub mod roles;
pub mod security;
pub mod sites;
pub mod when;
pub mod words;

pub use error::CoreError;
pub use ids::*;
pub use names::{Domain, EmailAddress, GroupName, Handle, PageSlug, ProjectId};
pub use roles::{GrantLevel, InviteRole, Role, SessionStage, TicketStatus, Visibility};
