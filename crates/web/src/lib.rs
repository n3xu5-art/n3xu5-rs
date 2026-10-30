//! n3xu5-web — the HTTP surface of `n3xu5d`: tenant dispatch by `Host`, the reference's
//! response headers, sessions, rate limits, the browser modules, and (test mode only) the
//! reset endpoint the parity scenarios use. Areas (login, mail, calendar, …) plug in as
//! routers from RS-22 on.

pub mod admin;
pub mod apps;
pub mod config;
pub mod email_code;
pub mod error;
pub mod headers;
pub mod idp;
pub mod join;
pub mod mailer;
pub mod modules;
pub mod oidc;
pub mod oidc_keys;
pub mod passkey;
pub mod ratelimit;
pub mod rp;
pub mod security;
pub mod seed;
pub mod session;
pub mod state;

use std::net::SocketAddr;

use axum::Router;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{CONTENT_TYPE, HOST};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use n3xu5_core::Domain;

use crate::config::TenantKind;
use crate::error::AppError;
use crate::state::AppState;

/// The tenant a request is for, resolved from `Host` (port stripped, case folded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    pub domain: Domain,
    pub kind: TenantKind,
}

/// The client IP the rate limits key on: left-most `X-Forwarded-For` when the config trusts
/// the proxy, else the TCP peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIp(pub String);

pub fn router(state: AppState) -> Router {
    let mut app = Router::new()
        .merge(idp::routes())
        .merge(oidc::routes())
        .merge(rp::routes())
        .merge(security::routes())
        .merge(passkey::routes())
        .merge(email_code::routes())
        .merge(join::routes())
        .merge(apps::routes());
    if state.0.config.test_mode {
        app = app.route("/__test/reset", post(test_reset));
    }
    app.fallback(fallback)
        .layer(middleware::from_fn_with_state(state.clone(), resolve))
        .layer(middleware::from_fn(headers::security_headers))
        .with_state(state)
}

/// Resolve tenant and client IP; unknown hosts never reach a handler.
async fn resolve(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    // The reset endpoint is host-independent (the runner calls it without a tenant Host).
    if state.0.config.test_mode && req.uri().path() == "/__test/reset" {
        return next.run(req).await;
    }
    let host = req
        .headers()
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, port)| {
        if port.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    let tenant = Domain::parse(host).ok().and_then(|d| {
        state.0.tenants.get(&d).map(|k| Tenant {
            domain: d,
            kind: *k,
        })
    });
    let Some(tenant) = tenant else {
        return AppError::new(StatusCode::MISDIRECTED_REQUEST, "unknown host").into_response();
    };
    let ip = client_ip(
        &state,
        req.headers(),
        req.extensions().get::<ConnectInfo<SocketAddr>>(),
    );
    req.extensions_mut().insert(tenant);
    req.extensions_mut().insert(ClientIp(ip));
    next.run(req).await
}

fn client_ip(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<&ConnectInfo<SocketAddr>>,
) -> String {
    if state.0.config.trust_forwarded
        && let Some(first) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return first.to_string();
    }
    peer.map_or_else(|| "unknown".to_string(), |c| c.0.ip().to_string())
}

/// Browser modules, then the reference's JSON 404.
async fn fallback(State(state): State<AppState>, req: Request) -> Response {
    if let Some((ct, body)) = state.0.modules.get(req.uri().path()) {
        return ([(CONTENT_TYPE, ct.clone())], body.clone()).into_response();
    }
    AppError::not_found().into_response()
}

async fn test_reset(State(state): State<AppState>) -> Response {
    match state.reset().await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => AppError::Internal(format!("reset: {e}")).into_response(),
    }
}
