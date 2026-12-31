//! The site token (MEMBER-SITES.md §4, RS-120): an ordinary OIDC access token, issued to the
//! public client [`CLIENT_ID`] (WebCraft) with one `site:<id>` scope, and the check every
//! `/api/sites/{id}/…` handler makes by taking a [`SiteToken`].
//!
//! The checks, in this order:
//! 1. `401` (one body, `WWW-Authenticate: Bearer error="invalid_token"`, as JMAP.md §3): there's
//!    exactly one well-formed `Authorization: Bearer`; its SHA-256 is in `oidc_tokens` and not
//!    expired; its client is [`CLIENT_ID`]; its scope holds `site:<id>` for the `{id}` in the
//!    path.
//! 2. `403`, with fixed text: the member isn't disabled (then a `401` if they may not use the
//!    client any more, `oidc::may_use`); they are on the site now (an accepted row in
//!    `site_people`, read on every request, so removing someone ends their token at once).
//!    Every §5.1 route is open to editors and owners alike, so being on the site is the role check;
//!    [`SiteToken::role`] is there for a handler that ever needs more.
//! 3. `451` when the site is held (CP-11), for everything except reading the notes and the
//!    versions list.
//!
//! It never reads a cookie: a session can't pass, and a site token is never a session
//! (`session::lookup` reads `sessions`, not `oidc_tokens`). The IdP's `userinfo` answers it only
//! for its `openid` scope, which tells nothing about the site.

use axum::extract::{FromRequestParts, MatchedPath, RawPathParams};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use n3xu5_core::UserId;

use crate::error::AppError;
use crate::jmap::token::{bearer, unauthorized};
use crate::session::sha256_hex;
use crate::state::AppState;

/// The one client whose tokens reach `/api/sites/`. Registered `--public --first-party` (RS-124).
pub const CLIENT_ID: &str = "webcraft";
/// At the authorize step: the person picks one of their sites (or makes one), and the token
/// carries `site:<that id>`.
pub const PICK: &str = "site:pick";

/// The routes a held site still answers (§4: reading notes and versions).
const READABLE_WHEN_HELD: [&str; 2] = ["/api/sites/{id}/notes", "/api/sites/{id}/versions"];

/// The scope naming one site.
pub fn scope(site_id: i64) -> String {
    format!("site:{site_id}")
}

/// A site scope as requested at the authorize step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requested {
    Pick,
    Site(i64),
}

/// A `site:` scope word that isn't `site:pick` or `site:<positive id>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadSiteScope;

/// Reads a scope word that starts with `site:`: `Ok(None)` for any other word, [`BadSiteScope`]
/// for a `site:` word that isn't `site:pick` or `site:<positive id>`.
pub fn parse_scope(word: &str) -> Result<Option<Requested>, BadSiteScope> {
    let Some(rest) = word.strip_prefix("site:") else {
        return Ok(None);
    };
    if word == PICK {
        return Ok(Some(Requested::Pick));
    }
    let plain = !rest.is_empty() && rest.len() <= 18 && rest.bytes().all(|b| b.is_ascii_digit());
    match rest.parse::<i64>() {
        Ok(id) if plain && id > 0 && !rest.starts_with('0') => Ok(Some(Requested::Site(id))),
        _ => Err(BadSiteScope),
    }
}

/// Someone's role on a site (§3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Owner,
    Editor,
}

/// The member's role on a site, if they're on it now (invited but not yet accepted is not on it).
pub async fn role_on(
    db: &sqlx::SqlitePool,
    site_id: i64,
    user_id: i64,
) -> Result<Option<Role>, sqlx::Error> {
    // `access` (RS-145): the host and accepted owners manage, accepted editors write; an
    // invitation not yet accepted gives nothing.
    let caller = crate::access::Caller::Member(user_id);
    let site = crate::access::ObjectRef::Site(site_id);
    let role = crate::access::role(db, caller, &site, crate::access::now()).await?;
    Ok(match role {
        Some(crate::access::Role::Manage) => Some(Role::Owner),
        Some(crate::access::Role::Write) => Some(Role::Editor),
        _ => None,
    })
}

/// A request that passed §4's checks for the site in its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteToken {
    pub user_id: UserId,
    pub site_id: i64,
    pub role: Role,
}

fn forbidden(text: &'static str) -> Response {
    AppError::new(StatusCode::FORBIDDEN, text).into_response()
}

impl FromRequestParts<AppState> for SiteToken {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        // The route's `{id}`. A route without one is a mistake in this server, not the caller's.
        let site_id = match RawPathParams::from_request_parts(parts, state).await {
            Ok(params) => params
                .iter()
                .find(|(k, _)| *k == "id")
                .and_then(|(_, v)| parse_scope(&format!("site:{v}")).ok().flatten()),
            Err(_) => None,
        };
        let Some(Requested::Site(site_id)) = site_id else {
            return Err(AppError::not_found().into_response());
        };

        let Some(token) = bearer(&parts.headers) else {
            return Err(unauthorized());
        };
        let db = state.db().await;
        let row: Option<(String, i64, String, bool)> = sqlx::query_as(
            "SELECT t.client_id, t.user_id, t.scope, u.disabled != 0
               FROM oidc_tokens t JOIN users u ON u.id = t.user_id
              WHERE t.token_hash = ? AND t.expires_at > unixepoch()",
        )
        .bind(sha256_hex(token))
        .fetch_optional(&db)
        .await
        .map_err(|e| AppError::from(e).into_response())?;
        let Some((client_id, user_id, scopes, disabled)) = row else {
            return Err(unauthorized());
        };
        let wanted = scope(site_id);
        if client_id != CLIENT_ID || !scopes.split(' ').any(|s| s == wanted) {
            return Err(unauthorized());
        }

        if disabled {
            return Err(forbidden("this account is disabled"));
        }
        if !crate::oidc::may_use(&db, user_id, &client_id)
            .await
            .map_err(|e| AppError::from(e).into_response())?
        {
            return Err(unauthorized());
        }
        let role = role_on(&db, site_id, user_id)
            .await
            .map_err(|e| AppError::from(e).into_response())?;
        let Some(role) = role else {
            return Err(forbidden("you aren't on this site"));
        };

        let held = crate::apps::safety::site_held(&db, site_id)
            .await
            .map_err(IntoResponse::into_response)?;
        if held {
            let route = parts
                .extensions
                .get::<MatchedPath>()
                .map(MatchedPath::as_str);
            let readable = parts.method == Method::GET
                && route.is_some_and(|r| READABLE_WHEN_HELD.contains(&r));
            if !readable {
                return Err(AppError::new(
                    StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
                    "this site is held",
                )
                .into_response());
            }
        }
        Ok(SiteToken {
            user_id: UserId(user_id),
            site_id,
            role,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_scopes_parse_strictly() {
        assert_eq!(parse_scope("openid"), Ok(None));
        assert_eq!(parse_scope("site:pick"), Ok(Some(Requested::Pick)));
        assert_eq!(parse_scope("site:7"), Ok(Some(Requested::Site(7))));
        assert_eq!(
            parse_scope("site:123456789"),
            Ok(Some(Requested::Site(123456789)))
        );
        for bad in [
            "site:",
            "site:0",
            "site:07",
            "site:-1",
            "site:+1",
            "site:1a",
            "site: 1",
            "site:PICK",
            "site:9999999999999999999",
        ] {
            assert_eq!(parse_scope(bad), Err(BadSiteScope), "{bad:?}");
        }
        assert_eq!(scope(7), "site:7");
    }
}
