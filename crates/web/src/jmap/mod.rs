//! JMAP (RFC 8620, RFC 8621) for MailCraft's browser build (D-51, `docs/design/JMAP.md`). So far
//! only the token; the session resource and the mail methods come next (JMAP.md §7).

pub mod token;

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().merge(token::routes())
}
