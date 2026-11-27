//! JMAP (RFC 8620, RFC 8621) for MailCraft's browser build (D-51, `docs/design/JMAP.md`). So far
//! the token, the session resource, and reading mail with the two marks it stores (JMAP.md §7).

pub mod api;
pub mod mail;
pub mod message;
pub mod session;
pub mod token;

use axum::Router;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .merge(token::routes())
        .merge(session::routes())
        .merge(api::routes())
}
