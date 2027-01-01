//! n3xu5-web — the HTTP surface of `n3xu5d`: tenant dispatch by `Host`, the reference's
//! response headers, sessions, rate limits, the browser modules, and (test mode only) the
//! reset endpoint the parity scenarios use. Areas (login, mail, calendar, …) plug in as
//! routers from RS-22 on.

pub mod abuse;
pub mod access;
pub mod admin;
pub mod alerts;
pub mod apps;
pub mod config;
pub mod cookies;
pub mod disk;
pub mod email_code;
pub mod error;
pub mod fonts;
/// The house headers, shared with every site on `n3xu5-site`.
pub use n3xu5_site::headers;
pub mod idp;
pub mod idp_theme;
pub mod incoming;
pub mod jmap;
pub mod join;
pub mod limits;
pub mod mail_bridge;
pub mod mailer;
pub mod map;
pub mod mcp;
pub mod media;
pub mod modules;
pub mod net;
pub mod office;
pub mod oidc;
pub mod oidc_keys;
pub mod passkey;
pub mod podcasts;
pub mod portal;
pub mod purge;
pub mod ratelimit;
pub mod recover;
pub mod remote_files;
pub mod role_mail;
pub mod rp;
pub mod sealed_rows;
pub mod security;
pub mod seed;
pub mod session;
pub mod site_token;
pub mod split;
pub mod state;
pub use n3xu5_core::look as theme;
pub mod ticket_seal;
pub mod upstream;
pub mod user_pages;
pub mod util;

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
    /// Where it's reached: `https://<domain>`, or its test-mode `origin`.
    pub origin: String,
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
        .merge(upstream::routes())
        .merge(security::routes())
        .merge(recover::routes())
        .merge(passkey::routes())
        .merge(split::routes())
        .merge(email_code::routes())
        .merge(join::routes())
        .merge(jmap::routes())
        .merge(mcp::routes())
        .merge(mail_bridge::routes())
        .merge(apps::routes(&state.0.config.limits));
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
    // Caddy's on-demand TLS question: answered before any tenant is looked up, because it comes
    // from the box itself (a loopback `Host`), and 404s for anyone else.
    if req.uri().path() == "/tls/ask" {
        return apps::site_hosts::tls_ask(&state, req.headers(), req.uri()).await;
    }
    // Fonts answer on every host, member sites and project sites included.
    if let Some(font) = fonts::serve(&req) {
        return font;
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
    let domain = Domain::parse(host).ok();
    let tenant = domain.as_ref().and_then(|d| {
        state.0.tenants.get(d).map(|k| Tenant {
            domain: d.clone(),
            kind: *k,
            origin: state.origin(d.as_str()),
        })
    });
    let Some(tenant) = tenant else {
        // `<handle>.<coop domain>`: a member's site, answered whole by `user_pages` (the
        // reference's separate `n3xu5-pages` worker).
        let member_site = domain.as_ref().and_then(|d| {
            let (label, parent) = d.as_str().split_once('.')?;
            let parent = Domain::parse(parent).ok()?;
            state
                .0
                .user_pages
                .contains(&parent)
                .then(|| label.to_string())
        });
        if let Some(label) = member_site {
            let ip = client_ip(
                &state,
                req.headers(),
                req.extensions().get::<ConnectInfo<SocketAddr>>(),
            );
            return user_pages::serve(&state, &label, req.uri().path(), &ip).await;
        }
        // `<name>.<handle>.<coop domain>` and `<secret>.drafts.<coop domain>`: a member's
        // site and a draft of one (MEMBER-SITES.md §2), answered whole by `apps::site_hosts`.
        if let Some(d) = domain.as_ref()
            && let Some(site) = apps::site_hosts::site_host(&state, d)
        {
            let ip = client_ip(
                &state,
                req.headers(),
                req.extensions().get::<ConnectInfo<SocketAddr>>(),
            );
            if let apps::site_hosts::SiteHost::Live { name, handle } = &site
                && name == media::LABEL
                && state.0.media.is_some()
            {
                let coop = d.as_str().splitn(3, '.').nth(2).unwrap_or("").to_string();
                return media::proxy::serve(&state, handle, &coop, &ip, req).await;
            }
            return apps::site_hosts::serve(&state, site, d, &ip, req).await;
        }
        return AppError::new(StatusCode::MISDIRECTED_REQUEST, "unknown host").into_response();
    };
    let ip = client_ip(
        &state,
        req.headers(),
        req.extensions().get::<ConnectInfo<SocketAddr>>(),
    );
    if let Some(site) = state.0.offices.get(&tenant.domain) {
        return office::serve(site, req).await;
    }
    let portal = state.0.portals.get(&tenant.domain).cloned();
    req.extensions_mut().insert(tenant);
    req.extensions_mut().insert(ClientIp(ip));
    if let Some(p) = portal
        && !portal::routed(req.uri().path())
    {
        return portal::serve(&state, &p, req).await;
    }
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
    let coop = req
        .extensions()
        .get::<Tenant>()
        .is_some_and(|t| t.kind == TenantKind::Coop);
    if coop && !auth_routed(req.uri().path()) {
        // On the reference's apex, Cloudflare sent these to `n3xu5-home`, which 404s in text.
        return (
            StatusCode::NOT_FOUND,
            [(CONTENT_TYPE, "text/plain;charset=UTF-8")],
            "not found",
        )
            .into_response();
    }
    AppError::not_found().into_response()
}

/// The auth worker's routes on the reference's apex (`workers/auth/wrangler.toml`, production):
/// everything else there belonged to `n3xu5-home`.
const AUTH_ROUTES: &[&str] = &[
    "/auth/*",
    "/api/*",
    "/join",
    "/mail",
    "/mail/*",
    "/admin",
    "/admin/*",
    "/board",
    "/board/*",
    "/chat",
    "/chat/*",
    "/hub",
    "/hub/",
    "/sso",
    "/sso/*",
    "/oidc/*",
    "/.well-known/openid-configuration",
    "/account",
    "/account/*",
    "/project",
    "/project/*",
    "/cal",
    "/cal/*",
    "/finances",
    "/support",
    "/support/*",
    "/openpgp.min.mjs",
    "/mail.mjs",
    "/chat.mjs",
    "/udk.mjs",
    "/keys.mjs",
    "/groups.mjs",
    "/boards.mjs",
    "/boards",
    "/boards/*",
    "/spaces",
    "/spaces/*",
    "/games",
    "/games/*",
    "/apps",
    "/md.mjs",
    "/.well-known/matrix/*",
    "/argon2id.min.mjs",
    "/eff-wordlist.mjs",
    "/unlock.mjs",
    "/datefmt.mjs",
    "/files.mjs",
    "/drive",
    "/drive/*",
    "/drive.mjs",
    "/link.mjs",
    "/link-keys.mjs",
    "/words.mjs",
    "/files",
    "/files/*",
    "/watch",
    "/watch/*",
    "/podcast-lists.mjs",
    "/podcasts.mjs",
    "/podcasts",
    "/podcasts/*",
    "/share",
    "/share/*",
    "/s/*",
];

fn auth_routed(path: &str) -> bool {
    AUTH_ROUTES.iter().any(|r| match r.strip_suffix('*') {
        Some(prefix) => path.starts_with(prefix),
        None => path == *r,
    })
}

async fn test_reset(State(state): State<AppState>) -> Response {
    match state.reset().await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => AppError::Internal(format!("reset: {e}")).into_response(),
    }
}
