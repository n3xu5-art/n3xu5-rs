//! Roles, grant levels and the other closed sets the schema enforces with `CHECK (… IN (…))`.

use std::fmt;
use std::str::FromStr;

use crate::error::CoreError;

/// `user < crew < admin` (`ROLE_RANK`, index.js:1615; `users.role` CHECK).
///
/// Admin is **seed-only**: there is no invite or elevation path to it. Use [`InviteRole`] and
/// [`Role::elevated`] for the paths that do exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    User = 1,
    Crew = 2,
    Admin = 3,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Crew => "crew",
            Role::Admin => "admin",
        }
    }

    /// `ROLE_RANK[role] >= ROLE_RANK[need]`.
    pub fn at_least(self, need: Role) -> bool {
        self >= need
    }

    /// Crew or admin: may hold an `@domain` address and must have a PGP key.
    pub fn is_crew(self) -> bool {
        self >= Role::Crew
    }

    /// The only elevation: user → crew (`elevate`). Crew and admin stay where they are.
    pub fn elevated(self) -> Role {
        match self {
            Role::User => Role::Crew,
            other => other,
        }
    }
}

impl FromStr for Role {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<Role, CoreError> {
        match s {
            "user" => Ok(Role::User),
            "crew" => Ok(Role::Crew),
            "admin" => Ok(Role::Admin),
            _ => Err(CoreError::Unknown {
                field: "role",
                value: s.to_string(),
            }),
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What an invite can grant: `user` or `crew`, never admin (index.js:468; `invites.role` CHECK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InviteRole {
    User,
    Crew,
}

impl InviteRole {
    pub fn as_str(self) -> &'static str {
        match self {
            InviteRole::User => "user",
            InviteRole::Crew => "crew",
        }
    }

    pub fn role(self) -> Role {
        match self {
            InviteRole::User => Role::User,
            InviteRole::Crew => Role::Crew,
        }
    }
}

impl FromStr for InviteRole {
    type Err = CoreError;
    /// The reference's message is `role must be user|crew`.
    fn from_str(s: &str) -> Result<InviteRole, CoreError> {
        match s {
            "user" => Ok(InviteRole::User),
            "crew" => Ok(InviteRole::Crew),
            _ => Err(CoreError::Unknown {
                field: "role",
                value: s.to_string(),
            }),
        }
    }
}

/// `read < write < manage` (`grants.level` CHECK). Project crew may issue only `read`/`write`;
/// `manage` is admin-issued (index.js:2994).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GrantLevel {
    Read,
    Write,
    Manage,
}

impl GrantLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            GrantLevel::Read => "read",
            GrantLevel::Write => "write",
            GrantLevel::Manage => "manage",
        }
    }

    /// Whether a project's crew (not an admin) may hand this level out.
    pub fn crew_may_grant(self) -> bool {
        self != GrantLevel::Manage
    }
}

impl FromStr for GrantLevel {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<GrantLevel, CoreError> {
        match s {
            "read" => Ok(GrantLevel::Read),
            "write" => Ok(GrantLevel::Write),
            "manage" => Ok(GrantLevel::Manage),
            _ => Err(CoreError::Unknown {
                field: "level",
                value: s.to_string(),
            }),
        }
    }
}

/// `sessions.stage`: `pgp` = password accepted, PGP challenge outstanding (crew/admin only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionStage {
    Pgp,
    Full,
}

impl SessionStage {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionStage::Pgp => "pgp",
            SessionStage::Full => "full",
        }
    }
}

impl FromStr for SessionStage {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<SessionStage, CoreError> {
        match s {
            "pgp" => Ok(SessionStage::Pgp),
            "full" => Ok(SessionStage::Full),
            _ => Err(CoreError::Unknown {
                field: "stage",
                value: s.to_string(),
            }),
        }
    }
}

/// Support ticket status (index.js:4010).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TicketStatus {
    Open,
    InProgress,
    Resolved,
    Closed,
}

impl TicketStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TicketStatus::Open => "open",
            TicketStatus::InProgress => "in_progress",
            TicketStatus::Resolved => "resolved",
            TicketStatus::Closed => "closed",
        }
    }
}

impl FromStr for TicketStatus {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<TicketStatus, CoreError> {
        match s {
            "open" => Ok(TicketStatus::Open),
            "in_progress" => Ok(TicketStatus::InProgress),
            "resolved" => Ok(TicketStatus::Resolved),
            "closed" => Ok(TicketStatus::Closed),
            _ => Err(CoreError::Unknown {
                field: "status",
                value: s.to_string(),
            }),
        }
    }
}

/// Event visibility. **Lenient on input, like the reference:** `public` is public and
/// *anything else* is stored as `crew` (`apiCalEventCreate`), so there's no parse error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Visibility {
    Public,
    Crew,
}

impl Visibility {
    pub fn from_input(s: Option<&str>) -> Visibility {
        if s == Some("public") {
            Visibility::Public
        } else {
            Visibility::Crew
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Public => "public",
            Visibility::Crew => "crew",
        }
    }
}
