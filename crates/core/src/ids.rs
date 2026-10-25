//! Row ids as distinct types, so a `UserId` can't be passed where an `EventId` belongs.
//! All are SQLite `INTEGER PRIMARY KEY` values.

use std::fmt;

macro_rules! id {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub i64);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    )*};
}

id!(
    /// `users.id`. Also the OIDC `sub` (as a string); never the handle, which can change.
    UserId,
    EventId,
    MailId,
    FileId,
    TicketId,
    GroupId,
    ForumId,
    ThreadId,
    PostId,
);
