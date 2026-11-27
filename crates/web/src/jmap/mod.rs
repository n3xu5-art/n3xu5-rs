//! JMAP (RFC 8620, RFC 8621) for MailCraft's browser build (D-51, `docs/design/JMAP.md`). So far
//! the token and the session resource; the mail methods come next (JMAP.md §7).

pub mod session;
pub mod token;

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .merge(token::routes())
        .merge(session::routes())
}
