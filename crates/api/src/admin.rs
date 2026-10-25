//! Admin-only operations, plus the public contact form they moderate.
//!
//! The `/auth/*` ops below are also `ADMIN_OPS` in the reference: posted as an HTML form from
//! `/admin`, they run the same handler and then redirect to `/admin?msg=…` instead of
//! answering JSON. These types describe the JSON form. Values can arrive as form strings,
//! hence the [`lenient`](crate::wire::lenient) fields.

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;
use crate::rows::{GuestMessage, LedgerEntry, TicketSummary};
use crate::wire::{Ack, lenient};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InviteRequest {
    /// `user` (default) or `crew`.
    #[serde(default, deserialize_with = "lenient::string")]
    pub role: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub scope: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub group: Option<String>,
    /// Default 7.
    #[serde(default, deserialize_with = "lenient::int")]
    pub ttl_days: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteMinted {
    pub ok: bool,
    pub code: String,
    pub link: String,
    pub role: String,
    pub scope: Option<String>,
    pub group: Option<String>,
    #[serde(default, deserialize_with = "lenient::int")]
    pub expires_in_days: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HandleRequest {
    #[serde(default, deserialize_with = "lenient::string")]
    pub handle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elevated {
    pub ok: bool,
    pub handle: String,
    /// Always `crew`: elevation never reaches admin.
    pub role: String,
    pub email_eligible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AssignEmailRequest {
    #[serde(default, deserialize_with = "lenient::string")]
    pub handle: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub address: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub forward_to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailAssigned {
    pub ok: bool,
    pub handle: String,
    pub address: String,
    pub forward_to: String,
    pub reminder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GrantRequest {
    #[serde(default, deserialize_with = "lenient::string")]
    pub handle: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub scope: Option<String>,
    /// `read` (default) · `write` · `manage`.
    #[serde(default, deserialize_with = "lenient::string")]
    pub level: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Granted {
    pub ok: bool,
    pub handle: String,
    pub scope: String,
    pub level: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RevokeRequest {
    #[serde(default, deserialize_with = "lenient::string")]
    pub handle: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoked {
    pub ok: bool,
    pub handle: String,
    pub scope: String,
    pub revoked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NameRequest {
    #[serde(default, deserialize_with = "lenient::string")]
    pub name: Option<String>,
}

/// `{ok, name}`. For groups `name` is lowercased; for projects it echoes the id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameAck {
    pub ok: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AliasRequest {
    #[serde(default, deserialize_with = "lenient::string")]
    pub group: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AliasCreated {
    pub ok: bool,
    pub group: String,
    /// Lowercased.
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GroupMemberRequest {
    #[serde(default, deserialize_with = "lenient::string")]
    pub group: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub handle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMemberAdded {
    pub ok: bool,
    pub group: String,
    pub handle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub members: Vec<String>,
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LedgerAddRequest {
    /// Required, along with `description`, `direction` and `amount_usd`.
    #[serde(default, deserialize_with = "lenient::string")]
    pub entry_date: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub description: Option<String>,
    /// `in` or `out`.
    #[serde(default, deserialize_with = "lenient::string")]
    pub direction: Option<String>,
    #[serde(default, deserialize_with = "lenient::float")]
    pub amount_usd: Option<f64>,
    /// Default `USD`.
    #[serde(default, deserialize_with = "lenient::string")]
    pub currency: Option<String>,
    #[serde(default, deserialize_with = "lenient::float")]
    pub amount_native: Option<f64>,
}

/// `POST /auth/project` is form-only in the reference.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProjectCreateRequest {
    /// 2–40 chars, lowercase letters, digits, hyphen.
    #[serde(default, deserialize_with = "lenient::string")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SsoClientRequest {
    #[serde(default)]
    pub rp: Option<String>,
    /// OIDC clients need at least 24 characters.
    #[serde(default)]
    pub secret: Option<String>,
    /// A JSON array, or a comma-separated string.
    #[serde(default, deserialize_with = "lenient::list")]
    pub redirects: Vec<String>,
    #[serde(default)]
    pub require_scope: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    /// JavaScript truthiness of the posted value.
    #[serde(default, deserialize_with = "lenient::truthy")]
    pub oidc: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SsoClientRegistered {
    pub ok: bool,
    pub rp: String,
    pub redirects: Vec<String>,
    pub oidc: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TicketReplyRequest {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TicketStatusRequest {
    #[serde(default)]
    pub token: Option<String>,
    /// `open` · `in_progress` · `resolved` · `closed`.
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GuestMessageRequest {
    /// 1–10k chars.
    #[serde(default, deserialize_with = "lenient::string")]
    pub body: Option<String>,
}

endpoint!(Invite: Post "/auth/invite", InviteRequest => InviteMinted);
endpoint!(Elevate: Post "/auth/elevate", HandleRequest => Elevated);
endpoint!(AssignEmail: Post "/auth/email", AssignEmailRequest => EmailAssigned);
endpoint!(GrantScope: Post "/auth/grant", GrantRequest => Granted);
endpoint!(RevokeGrant: Post "/auth/grant/revoke", RevokeRequest => Revoked);
endpoint!(CreateGroup: Post "/auth/group", NameRequest => NameAck);
endpoint!(CreateAlias: Post "/auth/group/alias", AliasRequest => AliasCreated);
endpoint!(AddGroupMember: Post "/auth/group/member", GroupMemberRequest => GroupMemberAdded);
endpoint!(ListGroups: Get "/auth/groups", () => Vec<Group>);
endpoint!(AddLedgerEntry: Post "/auth/ledger", LedgerAddRequest => Ack);
endpoint!(CreateProject: Post "/auth/project", ProjectCreateRequest => NameAck);
endpoint!(RegisterSsoClient: Post "/auth/sso/client", SsoClientRequest => SsoClientRegistered);
endpoint!(
    /// Open tickets first, then by last update; at most 50, closed ones excluded.
    ListTickets: Get "/api/admin/tickets", () => Vec<TicketSummary>
);
endpoint!(ReplyTicket: Post "/api/admin/ticket/reply", TicketReplyRequest => Ack);
endpoint!(SetTicketStatus: Post "/api/admin/ticket/status", TicketStatusRequest => Ack);
endpoint!(
    /// Newest first, at most 100.
    Ledger: Get "/api/finances/ledger", () => Vec<LedgerEntry>
);
endpoint!(ListMessages: Get "/api/messages", () => Vec<GuestMessage>);
endpoint!(
    /// Anonymous contact form; accepts form or JSON. Rate-limited (`RL_MSG`).
    PostGuestMessage: Post "/api/messages", GuestMessageRequest => Ack
);
