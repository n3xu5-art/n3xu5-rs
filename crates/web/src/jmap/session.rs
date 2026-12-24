//! The JMAP session resource (RFC 8620 §2, `docs/design/JMAP.md` §2 and §5) and the CORS every
//! `/jmap/` answer carries.
//!
//! - `GET /jmap/session`, and the same at `/.well-known/jmap` (an answer, not a redirect:
//!   MailCraft follows none), on the co-op tenant only. The caller is the member a JMAP token
//!   was minted for (`token::verify`); cookies are never read.
//! - **CORS:** only the co-op's office origin, read from config, gets
//!   `Access-Control-Allow-Origin`, and never with credentials. Every answer says
//!   `Vary: Origin`. `OPTIONS` on any `/jmap/` path answers the preflight for `GET` and `POST`
//!   with `Authorization`, `Content-Type` and `Accept`.
//! - **What it names:** the `core` and `mail` capabilities with our limits, one account per
//!   member (an opaque id, not the row id), and the API, download, upload and event-source URLs
//!   on the co-op's own origin. Of those, only this resource is built so far; the others come
//!   with the methods (JMAP.md §7).
//! - **`state`** changes when the session object does (RFC 8620 §2), so it's a digest of the
//!   rest of the object, not of the member's mail.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE, ACCESS_CONTROL_REQUEST_METHOD,
    CACHE_CONTROL, ORIGIN, VARY,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, options};
use n3xu5_core::UserId;
use serde_json::{Value, json};

use super::token;
use crate::Tenant;
use crate::config::TenantKind;
use crate::error::AppError;
use crate::session::sha256_hex;
use crate::state::AppState;

/// Everything JMAP on the co-op is under this path: the one place the office lets MailCraft's page
/// connect (`crate::office`, JMAP.md §6).
pub const JMAP_PREFIX: &str = "/jmap/";
pub const SESSION_PATH: &str = "/jmap/session";
pub const WELL_KNOWN: &str = "/.well-known/jmap";

pub const CORE: &str = "urn:ietf:params:jmap:core";
pub const MAIL: &str = "urn:ietf:params:jmap:mail";

/// The core limits (RFC 8620 §2) are the operator's (`limits.jmap`; JMAP.md §5 set the
/// defaults), except uploads, which this server doesn't take.
pub const MAX_SIZE_UPLOAD: u64 = 0;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(SESSION_PATH, get(session).options(preflight))
        .route(WELL_KNOWN, get(session).options(preflight))
        .route("/jmap/{*rest}", options(preflight))
}

/// A member's JMAP account id: `a` and the first 20 hex digits of
/// `sha256("n3xu5-jmap-account\0" || decimal user id)`. Stable, and not the row id.
pub fn account_id(user: UserId) -> String {
    let hex = sha256_hex(&format!("n3xu5-jmap-account\0{}", user.0));
    format!("a{}", &hex[..20])
}

/// Is this request for the co-op tenant? `/jmap/` exists nowhere else.
pub(crate) fn coop(req: &Request) -> Option<Tenant> {
    req.extensions()
        .get::<Tenant>()
        .filter(|t| t.kind == TenantKind::Coop)
        .cloned()
}

/// The co-op's office origin, if it has an office host, and the co-op's own origin as browsers
/// see it (the office config's `parent_origin`, else `https://<domain>`).
pub(crate) fn origins(state: &AppState, coop: &Tenant) -> (Option<String>, String) {
    let office = state
        .0
        .office_of
        .get(&coop.domain)
        .and_then(|d| state.0.offices.get(d));
    let own = office.map_or_else(|| coop.origin.clone(), |o| o.parent_origin.clone());
    (office.map(|o| o.origin.clone()), own)
}

/// The CORS headers for an answer to `req_headers`: `Allow-Origin` only for the office origin.
pub(crate) fn cors(state: &AppState, coop: &Tenant, req_headers: &HeaderMap, out: &mut HeaderMap) {
    out.append(VARY, HeaderValue::from_static("Origin"));
    let (Some(office), _) = origins(state, coop) else {
        return;
    };
    let asked = req_headers.get(ORIGIN).and_then(|v| v.to_str().ok());
    if asked != Some(office.as_str()) {
        return;
    }
    if let Ok(v) = HeaderValue::from_str(&office) {
        out.insert(ACCESS_CONTROL_ALLOW_ORIGIN, v);
        out.insert(
            ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static("Retry-After"),
        );
    }
}

pub(crate) async fn preflight(State(state): State<AppState>, req: Request) -> Response {
    let Some(t) = coop(&req) else {
        return AppError::not_found().into_response();
    };
    let mut r = StatusCode::NO_CONTENT.into_response();
    let method_ok = req
        .headers()
        .get(ACCESS_CONTROL_REQUEST_METHOD)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|m| m == "GET" || m == "POST");
    cors(&state, &t, req.headers(), r.headers_mut());
    let h = r.headers_mut();
    if !method_ok || !h.contains_key(ACCESS_CONTROL_ALLOW_ORIGIN) {
        h.remove(ACCESS_CONTROL_ALLOW_ORIGIN);
        h.remove(ACCESS_CONTROL_EXPOSE_HEADERS);
        return r;
    }
    h.insert(
        ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST"),
    );
    h.insert(
        ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Authorization, Content-Type, Accept"),
    );
    h.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    r
}

/// The domain members' addresses and Message-IDs are on: the IdP's `email_domain` when the
/// mail bridge is on, else the co-op's own.
pub(crate) fn mail_domain(state: &AppState, coop: &Tenant) -> String {
    crate::mail_bridge::email_domain(state)
        .unwrap_or(coop.domain.as_str())
        .to_string()
}

/// The session object for `user` on `coop`, or `None` if the member is gone.
pub(crate) async fn object_for(
    state: &AppState,
    coop: &Tenant,
    user: UserId,
) -> Result<Option<Value>, AppError> {
    let handle: Option<String> = sqlx::query_scalar("SELECT handle FROM users WHERE id = ?")
        .bind(user.0)
        .fetch_optional(&state.db().await)
        .await?;
    let (_, own) = origins(state, coop);
    Ok(handle.map(|h| {
        object(
            user,
            &format!("{h}@{}", mail_domain(state, coop)),
            &own,
            &state.0.config.limits.jmap,
        )
    }))
}

async fn session(State(state): State<AppState>, req: Request) -> Result<Response, AppError> {
    let Some(t) = coop(&req) else {
        return Err(AppError::not_found());
    };
    let user = token::verify(&state.db().await, req.headers()).await?;
    let body = match user {
        Some(u) => object_for(&state, &t, u).await?,
        None => None,
    };
    let mut r = match body {
        None => token::unauthorized(),
        Some(body) => {
            let mut r = crate::util::json(StatusCode::OK, body.to_string());
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            r
        }
    };
    cors(&state, &t, req.headers(), r.headers_mut());
    Ok(r)
}

/// The session object for `user`, whose address is `username`, on the co-op at `origin`.
pub fn object(user: UserId, username: &str, origin: &str, l: &crate::limits::JmapLimits) -> Value {
    let id = account_id(user);
    let mut o = json!({
        "capabilities": {
            CORE: {
                "maxSizeUpload": MAX_SIZE_UPLOAD,
                "maxConcurrentUpload": l.max_concurrent_uploads,
                "maxSizeRequest": l.max_size_request,
                "maxConcurrentRequests": l.max_concurrent_requests,
                "maxCallsInRequest": l.max_calls_in_request,
                "maxObjectsInGet": l.max_objects_in_get,
                "maxObjectsInSet": l.max_objects_in_set,
                "collationAlgorithms": [],
            },
            MAIL: {},
        },
        "accounts": {
            &id: {
                "name": username,
                "isPersonal": true,
                "isReadOnly": false,
                "accountCapabilities": {
                    CORE: {},
                    MAIL: {
                        "maxMailboxesPerEmail": 1,
                        "maxMailboxDepth": 1,
                        "maxSizeMailboxName": 64,
                        "maxSizeAttachmentsPerEmail": 0,
                        "emailQuerySortOptions": ["receivedAt"],
                        "mayCreateTopLevelMailbox": false,
                    },
                },
            },
        },
        "primaryAccounts": { CORE: &id, MAIL: &id },
        "username": username,
        "apiUrl": format!("{origin}/jmap/api"),
        "downloadUrl": format!("{origin}/jmap/download/{{accountId}}/{{blobId}}/{{name}}?accept={{type}}"),
        "uploadUrl": format!("{origin}/jmap/upload/{{accountId}}"),
        "eventSourceUrl": format!("{origin}/jmap/eventsource?types={{types}}&closeafter={{closeafter}}&ping={{ping}}"),
    });
    let digest = sha256_hex(&o.to_string());
    o["state"] = Value::String(digest[..16].to_string());
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_ids_are_stable_opaque_and_distinct() {
        let a = account_id(UserId(1));
        assert_eq!(a, account_id(UserId(1)));
        assert_ne!(a, account_id(UserId(2)));
        assert_eq!(a.len(), 21);
        assert!(a.starts_with('a'));
        assert!(a[1..].bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn the_object_names_one_account_and_urls_on_the_given_origin() {
        let o = object(
            UserId(7),
            "ada@n3xu5.art",
            "https://n3xu5.art",
            &Default::default(),
        );
        let id = account_id(UserId(7));
        assert_eq!(o["primaryAccounts"][MAIL], id.as_str());
        assert_eq!(o["accounts"][&id]["name"], "ada@n3xu5.art");
        assert_eq!(o["apiUrl"], "https://n3xu5.art/jmap/api");
        for k in ["{accountId}", "{blobId}", "{name}", "{type}"] {
            assert!(o["downloadUrl"].as_str().unwrap().contains(k), "{k}");
        }
        assert_eq!(o["uploadUrl"], "https://n3xu5.art/jmap/upload/{accountId}");
        let s = o["state"].as_str().unwrap().to_string();
        assert_eq!(
            s,
            object(
                UserId(7),
                "ada@n3xu5.art",
                "https://n3xu5.art",
                &Default::default()
            )["state"]
        );
        assert_ne!(
            s,
            object(
                UserId(7),
                "bea@n3xu5.art",
                "https://n3xu5.art",
                &Default::default()
            )["state"]
        );
    }
}
