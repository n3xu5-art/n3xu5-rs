//! The OpenID Connect provider at the IdP (RS-35 core): discovery, JWKS, authorize, token,
//! userinfo. Authorization Code + PKCE (S256) only: no implicit, no hybrid, no password grant,
//! no refresh tokens.
//!
//! It's the reference's provider (`oidc*` in `reference/workers/auth/src/index.js`) with the
//! decisions in `tasks/00-RESTACK.md` § Identity applied:
//! - **Issuer `https://<idp tenant>`**, fixed by config, not taken from the request.
//! - **No login form inside `/oidc/authorize`.** Signing in happens on the IdP's own pages
//!   (password, then any second factor) and comes back here through `return_to`.
//! - **Consent:** first-party clients skip it, every other client gets a consent page
//!   ("which service is asking" is also shown on the login page).
//! - **Public clients** (native apps, games; RFC 8252): no secret, PKCE always, and a loopback
//!   redirect (`http://127.0.0.1/…`, `http://[::1]/…`) matches on any port. The reference had
//!   no way for them to sign in at all.
//! - ID tokens also carry `amr` (`pwd`, plus `mfa` and the factor's RFC 8176 value).
//!
//! As in the reference: exact `redirect_uri` match; errors are shown on the IdP until the
//! client and `redirect_uri` are trusted, and only then redirected back (RFC 6749 §4.1.2.1);
//! codes live 60 s and are claimed atomically before anything else is checked, so they're
//! single-use even when redemption fails; client secrets are stored as SHA-256 and compared
//! in constant time; `require_scope` gates who may sign in to a client; 503 everywhere without
//! a signing key.
//!
//! Tokens end early in two ways: [`may_use`] is asked again at each use, and [`forget`] deletes
//! them.

use askama::Template;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Form, Query, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, LOCATION, PRAGMA, WWW_AUTHENTICATE,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine as _;
use n3xu5_api::federation::{Claims, Discovery, TokenResponse};
use n3xu5_api::wire::OAuthError;
use serde::Deserialize;
use sqlx::{SqliteConnection, SqlitePool};

use crate::error::AppError;
use crate::idp::{
    IdpHost, IdpSession, current, message, now_secs, origin_ok, page, redirect, valid_return_to,
};
use crate::ratelimit::Bucket;
use crate::session::sha256_hex;
use crate::site_token::{self, Requested};
use crate::state::AppState;
use crate::util::b64u;
use crate::{ClientIp, Tenant};

const SCOPES: [&str; 4] = ["openid", "profile", "email", "groups"];
/// Scopes beyond OIDC's that a client may be allowed (`sso_clients.extra_scopes`, 0036). Only
/// a client registered with one can ask for it.
pub const EXTRA_SCOPES: [&str; 2] = [CALENDAR_SCOPE, INBOX_SCOPE];
/// Read and change the member's calendar through `/mcp` (`crate::mcp`).
pub const CALENDAR_SCOPE: &str = "calendar";
/// Read the co-op's role mail through `/mcp` (`crate::role_mail`); it opens anything only for
/// an admin.
pub const INBOX_SCOPE: &str = "inbox";
const CODE_TTL: i64 = 60;
const ACCESS_TTL: i64 = 3600;
const ID_TTL: i64 = 600;
/// A refresh token lives this long from when it's issued; each use issues a new one.
pub const REFRESH_TTL: i64 = 30 * 86_400;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/.well-known/oauth-authorization-server", get(as_metadata))
        .route("/oidc/jwks.json", get(jwks))
        .route("/oidc/authorize", get(authorize_get).post(authorize_post))
        .route("/oidc/token", axum::routing::post(token))
        .route("/oidc/userinfo", get(userinfo))
}

pub(crate) fn issuer(t: &Tenant) -> String {
    t.origin.clone()
}

fn no_store(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(PRAGMA, HeaderValue::from_static("no-cache"));
    res
}

fn oauth_err(status: StatusCode, error: &str, description: &str) -> Response {
    no_store(
        (
            status,
            axum::Json(OAuthError {
                error: error.into(),
                error_description: Some(description.into()),
            }),
        )
            .into_response(),
    )
}

fn unconfigured() -> Response {
    oauth_err(
        StatusCode::SERVICE_UNAVAILABLE,
        "temporarily_unavailable",
        "OIDC is not configured",
    )
}

fn public_cache(mut res: Response) -> Response {
    res.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    res
}

fn ct_eq(a: &str, b: &str) -> bool {
    n3xu5_auth::ct_eq(a.as_bytes(), b.as_bytes())
}

// ── discovery and keys ───────────────────────────────────────────────────────────────────

async fn discovery(IdpHost(t): IdpHost, State(state): State<AppState>) -> Response {
    if state.0.oidc.is_none() {
        return unconfigured();
    }
    let iss = issuer(&t);
    let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    public_cache(
        axum::Json(Discovery {
            authorization_endpoint: format!("{iss}/oidc/authorize"),
            token_endpoint: format!("{iss}/oidc/token"),
            userinfo_endpoint: format!("{iss}/oidc/userinfo"),
            jwks_uri: format!("{iss}/oidc/jwks.json"),
            issuer: iss,
            response_types_supported: v(&["code"]),
            grant_types_supported: v(&["authorization_code"]),
            subject_types_supported: v(&["public"]),
            id_token_signing_alg_values_supported: v(&["ES256"]),
            scopes_supported: v(&SCOPES),
            token_endpoint_auth_methods_supported: v(&[
                "client_secret_basic",
                "client_secret_post",
                "none",
            ]),
            code_challenge_methods_supported: v(&["S256"]),
            claims_supported: v(&[
                "sub",
                "iss",
                "aud",
                "exp",
                "iat",
                "auth_time",
                "nonce",
                "amr",
                "preferred_username",
                "name",
                "n3xu5_role",
                "email",
                "email_verified",
                "groups",
            ]),
        })
        .into_response(),
    )
}

/// RFC 8414 authorization server metadata, for OAuth clients that don't read OIDC discovery
/// (MCP clients such as Claude's connectors). The same endpoints; it also lists the extra scopes
/// and the refresh grant, which only clients registered for them get.
async fn as_metadata(IdpHost(t): IdpHost, State(state): State<AppState>) -> Response {
    if state.0.oidc.is_none() {
        return unconfigured();
    }
    let iss = issuer(&t);
    let scopes: Vec<&str> = SCOPES.iter().chain(EXTRA_SCOPES.iter()).copied().collect();
    public_cache(
        axum::Json(serde_json::json!({
            "issuer": iss,
            "authorization_endpoint": format!("{iss}/oidc/authorize"),
            "token_endpoint": format!("{iss}/oidc/token"),
            "jwks_uri": format!("{iss}/oidc/jwks.json"),
            "userinfo_endpoint": format!("{iss}/oidc/userinfo"),
            "response_types_supported": ["code"],
            "response_modes_supported": ["query"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "token_endpoint_auth_methods_supported":
                ["client_secret_basic", "client_secret_post", "none"],
            "code_challenge_methods_supported": ["S256"],
            "scopes_supported": scopes,
            "authorization_response_iss_parameter_supported": true,
        }))
        .into_response(),
    )
}

async fn jwks(IdpHost(_): IdpHost, State(state): State<AppState>) -> Response {
    match &state.0.oidc {
        Some(k) => public_cache(axum::Json(k.jwks()).into_response()),
        None => unconfigured(),
    }
}

// ── authorize ────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize)]
struct AuthParams {
    #[serde(default)]
    response_type: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    nonce: String,
    #[serde(default)]
    code_challenge: String,
    #[serde(default)]
    code_challenge_method: String,
    /// `consent` on the consent form's POST.
    #[serde(default)]
    step: String,
    /// OIDC `prompt`: `login` forces a fresh sign-in (RS-24: sensitive account actions).
    #[serde(default)]
    prompt: String,
    /// OIDC `max_age` (seconds): sign in again if the last sign-in is older.
    #[serde(default)]
    max_age: String,
    /// On the site picker's POST (`step=pick`): the site chosen, by id.
    #[serde(default)]
    site: String,
    /// On the site picker's POST (`step=pick`): the name of a new site to make.
    #[serde(default)]
    new_site: String,
}

impl AuthParams {
    /// This request as a same-origin `/oidc/authorize?…` URL (the `return_to` for sign-in).
    fn self_url(&self) -> String {
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        q.append_pair("response_type", &self.response_type)
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("scope", &self.scope);
        for (k, v) in [
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge", &self.code_challenge),
            ("code_challenge_method", &self.code_challenge_method),
        ] {
            if !v.is_empty() {
                q.append_pair(k, v);
            }
        }
        format!("/oidc/authorize?{}", q.finish())
    }
}

#[derive(sqlx::FromRow)]
struct ClientRow {
    redirects: String,
    require_scope: String,
    label: String,
    pkce_optional: bool,
    first_party: bool,
    public: bool,
    /// Scopes from [`EXTRA_SCOPES`] this client may ask for, space-separated.
    extra_scopes: String,
}

impl ClientRow {
    fn extra(&self) -> Vec<&str> {
        self.extra_scopes
            .split_ascii_whitespace()
            .filter(|s| EXTRA_SCOPES.contains(s))
            .collect()
    }
}

/// RFC 8252 §7.3: for a public client, a registered `http://127.0.0.1/path` (or `[::1]`)
/// matches the same URL on any port, since the app picks a free port at run time.
fn loopback_match(registered: &str, given: &str) -> bool {
    let (Ok(r), Ok(g)) = (url::Url::parse(registered), url::Url::parse(given)) else {
        return false;
    };
    let loopback = |u: &url::Url| {
        u.scheme() == "http"
            && matches!(u.host_str(), Some("127.0.0.1") | Some("[::1]"))
            && u.username().is_empty()
            && u.password().is_none()
            && u.fragment().is_none()
    };
    loopback(&r)
        && loopback(&g)
        && r.port().is_none()
        && r.host_str() == g.host_str()
        && r.path() == g.path()
        && r.query() == g.query()
}

fn redirect_allowed(client: &ClientRow, given: &str) -> bool {
    let list: Vec<String> = serde_json::from_str(&client.redirects).unwrap_or_default();
    list.iter()
        .any(|r| r == given || (client.public && loopback_match(r, given)))
}

/// An error sent back to the (trusted) client, RFC 6749 §4.1.2.1 + RFC 9207 `iss`.
fn redirect_err(p: &AuthParams, iss: &str, error: &str, description: &str) -> Response {
    let Ok(mut u) = url::Url::parse(&p.redirect_uri) else {
        return bad(iss, StatusCode::BAD_REQUEST, "redirect_uri is not a URL");
    };
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("error", error)
            .append_pair("error_description", description);
        if !p.state.is_empty() {
            q.append_pair("state", &p.state);
        }
        q.append_pair("iss", iss);
    }
    see_other(u.as_str())
}

fn see_other(location: &str) -> Response {
    match HeaderValue::from_str(location) {
        Ok(l) => no_store((StatusCode::SEE_OTHER, [(LOCATION, l)]).into_response()),
        Err(_) => AppError::new(StatusCode::BAD_REQUEST, "bad redirect").into_response(),
    }
}

/// An error shown on the IdP, never redirected (the client or its `redirect_uri` isn't trusted).
fn bad(iss: &str, status: StatusCode, msg: &str) -> Response {
    let host = iss.trim_start_matches("https://");
    message(host, status, "Can't sign in", msg, "/")
}

struct Checked {
    params: AuthParams,
    client: ClientRow,
    /// The one site scope asked for, if any (MEMBER-SITES §4).
    site: Option<Requested>,
}

/// Everything the reference checks before it looks at the session, in the same order.
fn refuse(r: Response) -> Result<Checked, Box<Response>> {
    Err(Box::new(r))
}

async fn check(db: &SqlitePool, iss: &str, mut p: AuthParams) -> Result<Checked, Box<Response>> {
    if p.client_id.is_empty() || p.redirect_uri.is_empty() {
        return refuse(bad(
            iss,
            StatusCode::BAD_REQUEST,
            "missing client_id or redirect_uri",
        ));
    }
    let client: Option<ClientRow> = sqlx::query_as(
        "SELECT redirects, require_scope, label, pkce_optional, first_party, public, extra_scopes
           FROM sso_clients WHERE rp_id = ? AND oidc = 1",
    )
    .bind(&p.client_id)
    .fetch_optional(db)
    .await
    .map_err(|e| Box::new(AppError::from(e).into_response()))?;
    let Some(client) = client else {
        return refuse(bad(iss, StatusCode::NOT_FOUND, "unknown client"));
    };
    if !redirect_allowed(&client, &p.redirect_uri) {
        return refuse(bad(
            iss,
            StatusCode::BAD_REQUEST,
            "redirect_uri is not registered for this client",
        ));
    }
    // From here on the redirect_uri is trusted: errors go back to the client.
    if p.response_type != "code" {
        return refuse(redirect_err(
            &p,
            iss,
            "unsupported_response_type",
            "only response_type=code is supported",
        ));
    }
    let pkce_required = || {
        redirect_err(
            &p,
            iss,
            "invalid_request",
            "PKCE with code_challenge_method=S256 is required",
        )
    };
    if !p.code_challenge.is_empty() || !p.code_challenge_method.is_empty() {
        let well_formed = (43..=128).contains(&p.code_challenge.len())
            && p.code_challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if p.code_challenge_method != "S256" || !well_formed {
            return refuse(pkce_required());
        }
    } else if !client.pkce_optional || client.public {
        return refuse(pkce_required());
    }
    let mut scopes: Vec<&str> = Vec::new();
    let mut site: Option<Requested> = None;
    let extra = client.extra();
    // A connector client (one with extra scopes) may send no scope, or leave `openid` out, as
    // MCP clients do: it gets `openid` and everything it's registered for, or what it named.
    let connector_default = format!("openid {}", extra.join(" "));
    let requested = if !extra.is_empty() && p.scope.trim().is_empty() {
        connector_default.as_str()
    } else {
        p.scope.as_str()
    };
    if !extra.is_empty() {
        scopes.push("openid");
    }
    for s in requested.split_ascii_whitespace() {
        match site_token::parse_scope(s) {
            Ok(None) => {
                let allowed = SCOPES.contains(&s) || extra.contains(&s);
                if allowed && !scopes.contains(&s) {
                    scopes.push(s);
                }
            }
            Ok(Some(_)) if site.is_some() => {
                return refuse(redirect_err(
                    &p,
                    iss,
                    "invalid_scope",
                    "at most one site scope",
                ));
            }
            Ok(Some(r)) => site = Some(r),
            Err(site_token::BadSiteScope) => {
                return refuse(redirect_err(
                    &p,
                    iss,
                    "invalid_scope",
                    "a site scope is site:pick or site:<id>",
                ));
            }
        }
    }
    if !scopes.contains(&"openid") {
        return refuse(redirect_err(
            &p,
            iss,
            "invalid_scope",
            "scope must include openid",
        ));
    }
    if site.is_some() && p.client_id != site_token::CLIENT_ID {
        return refuse(redirect_err(
            &p,
            iss,
            "invalid_scope",
            "this client can't ask for a site",
        ));
    }
    let mut scope = scopes.join(" ");
    match site {
        Some(Requested::Pick) => scope = format!("{scope} {}", site_token::PICK),
        Some(Requested::Site(id)) => scope = format!("{scope} {}", site_token::scope(id)),
        None => {}
    }
    p.scope = scope;
    if p.nonce.len() > 256 || p.state.len() > 1024 {
        return refuse(bad(iss, StatusCode::BAD_REQUEST, "state or nonce too long"));
    }
    Ok(Checked {
        params: p,
        client,
        site,
    })
}

/// Whether a member may use a client now: it is still registered, they aren't disabled, and they
/// have what its `require_scope` asks (nothing, admin, crew for `crew:*`, or a grant). Asked at
/// sign-in and again each time a token is issued or used, so it stops at once when any of that is
/// taken away.
pub(crate) async fn may_use(
    db: impl sqlx::SqliteExecutor<'_>,
    user_id: i64,
    client_id: &str,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM sso_clients c JOIN users u ON u.id = ?1
            WHERE c.rp_id = ?2 AND c.oidc = 1 AND u.disabled = 0
              AND (c.require_scope = '' OR u.role = 'admin'
                   OR (u.role = 'crew' AND substr(c.require_scope, 1, 5) = 'crew:')
                   OR EXISTS (SELECT 1 FROM grants g
                               WHERE g.user_id = u.id AND g.scope = c.require_scope)))",
    )
    .bind(user_id)
    .bind(client_id)
    .fetch_one(db)
    .await
}

/// Take back everything issued to clients for a member: unredeemed codes, access tokens (site and
/// `/jmap/` tokens too) and refresh tokens. Part of every "sign out everywhere": a new password,
/// a recovery, an admin's button. Answers how many refresh tokens went.
pub(crate) async fn forget(db: &mut SqliteConnection, user_id: i64) -> sqlx::Result<u64> {
    for sql in [
        "DELETE FROM oidc_codes WHERE user_id = ?",
        "DELETE FROM oidc_tokens WHERE user_id = ?",
    ] {
        sqlx::query(sql).bind(user_id).execute(&mut *db).await?;
    }
    let gone = sqlx::query("DELETE FROM oidc_refresh WHERE user_id = ?")
        .bind(user_id)
        .execute(&mut *db)
        .await?;
    Ok(gone.rows_affected())
}

#[derive(Template)]
#[template(path = "idp/consent.html")]
struct ConsentPage<'a> {
    host: &'a str,
    handle: &'a str,
    label: &'a str,
    p: &'a AuthParams,
    shares_email: bool,
    shares_groups: bool,
    shares_calendar: bool,
    shares_inbox: bool,
}

async fn authorize_get(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(p): Query<AuthParams>,
) -> Response {
    authorize(t, state, headers, p, false, false).await
}

async fn authorize_post(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(p): Form<AuthParams>,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let consented = p.step == "consent";
    authorize(t, state, headers, p, consented, true).await
}

async fn authorize(
    t: Tenant,
    state: AppState,
    headers: HeaderMap,
    p: AuthParams,
    consented: bool,
    posted: bool,
) -> Response {
    let iss = issuer(&t);
    let host = t.domain.as_str();
    if state.0.oidc.is_none() {
        return bad(
            &iss,
            StatusCode::SERVICE_UNAVAILABLE,
            "OIDC is not configured on this server.",
        );
    }
    let db = state.db().await;
    let Checked {
        params: mut p,
        client,
        site,
    } = match check(&db, &iss, p).await {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let return_to = p.self_url();
    let s = match current(&db, &headers).await {
        Ok(Some(s)) => s,
        Ok(None) => {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            if valid_return_to(&return_to) {
                q.append_pair("return_to", &return_to);
            }
            return redirect(&format!("/login?{}", q.finish()));
        }
        Err(e) => return e.into_response(),
    };
    if s.stage != "full" {
        // Half signed in: finish the factor (or enrolment) first, then come back here.
        if valid_return_to(&return_to)
            && let Err(e) =
                sqlx::query("UPDATE idp_sessions SET return_to = ? WHERE token_hash = ?")
                    .bind(&return_to)
                    .bind(&s.token_hash)
                    .execute(&db)
                    .await
        {
            return AppError::from(e).into_response();
        }
        return redirect(if s.stage == "second_factor" {
            "/verify"
        } else {
            "/"
        });
    }
    // `prompt=login` / `max_age`: the client wants a fresh sign-in. End this IdP session and sign
    // in again (with any second factor), then come back. `return_to` carries neither parameter,
    // so the fresh session satisfies the request instead of asking again.
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    let wants_login = p.prompt.split_ascii_whitespace().any(|v| v == "login");
    let too_old =
        p.max_age.trim().parse::<u64>().ok().is_some_and(|m| {
            now.saturating_sub(s.auth_time) > i64::try_from(m).unwrap_or(i64::MAX)
        });
    if wants_login || too_old {
        if let Err(e) = sqlx::query("DELETE FROM idp_sessions WHERE token_hash = ?")
            .bind(&s.token_hash)
            .execute(&db)
            .await
        {
            return AppError::from(e).into_response();
        }
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        if valid_return_to(&return_to) {
            q.append_pair("return_to", &return_to);
        }
        let mut res = redirect(&format!("/login?{}", q.finish()));
        res.headers_mut().insert(
            axum::http::header::SET_COOKIE,
            HeaderValue::from_str(&format!(
                "{}=; Max-Age=0; Path=/; Secure; HttpOnly; SameSite=Lax",
                crate::cookies::idp()
            ))
            .expect("ascii cookie"),
        );
        return res;
    }
    match may_use(&db, s.user_id, &p.client_id).await {
        Ok(true) => {}
        Ok(false) => {
            return message(
                host,
                StatusCode::FORBIDDEN,
                "Not authorized",
                &format!(
                    "Your n3xu5 account ({}) isn't authorized for {}. Ask an admin to grant access.",
                    s.handle,
                    label(&client, &p)
                ),
                "/",
            );
        }
        Err(e) => return AppError::from(e).into_response(),
    }
    // The member's floor and the project's own requirements (RS-22f): step up if short.
    match crate::security::enforce(
        &state,
        &db,
        &s,
        &client.require_scope,
        label(&client, &p),
        &return_to,
    )
    .await
    {
        Ok(None) => {}
        Ok(Some(step_up)) => return step_up,
        Err(e) => return e.into_response(),
    }
    // MEMBER-SITES §4: a site scope names a site the person is on now, or they pick one here.
    let mut picked = false;
    match site {
        Some(Requested::Site(id)) => match site_token::role_on(&db, id, s.user_id).await {
            Ok(Some(_)) => {}
            Ok(None) => {
                return redirect_err(&p, &iss, "invalid_scope", "you aren't on that site");
            }
            Err(e) => return AppError::from(e).into_response(),
        },
        Some(Requested::Pick) => {
            match pick_site(&state, &db, host, &s, &client, &p, posted).await {
                Ok(Ok(id)) => {
                    p.scope = p
                        .scope
                        .split(' ')
                        .map(|w| {
                            if w == site_token::PICK {
                                site_token::scope(id)
                            } else {
                                w.to_string()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    picked = true;
                }
                Ok(Err(page)) => return page,
                Err(e) => return e.into_response(),
            }
        }
        None => {}
    }
    if !client.first_party && !consented {
        let scopes: Vec<&str> = p.scope.split(' ').collect();
        return page(
            StatusCode::OK,
            ConsentPage {
                host,
                handle: &s.handle,
                label: label(&client, &p),
                p: &p,
                shares_email: scopes.contains(&"email"),
                shares_groups: scopes.contains(&"groups"),
                shares_calendar: scopes.contains(&CALENDAR_SCOPE),
                shares_inbox: scopes.contains(&INBOX_SCOPE),
            }
            .render(),
        );
    }
    issue_code(&db, &iss, &p, &s, consented || picked).await
}

#[derive(Template)]
#[template(path = "idp/site_pick.html")]
struct SitePickPage<'a> {
    host: &'a str,
    handle: &'a str,
    label: &'a str,
    p: &'a AuthParams,
    sites: Vec<PickRow>,
    may_publish: bool,
    problem: &'a str,
}

#[derive(sqlx::FromRow)]
struct PickRow {
    id: i64,
    name: String,
    host_handle: String,
    role: String,
}

/// `site:pick` (MEMBER-SITES §4): the person chooses one of their sites, or makes a new one if
/// they may publish (§10). `Ok(Ok(id))` once chosen; `Ok(Err(page))` shows the picker (again,
/// with what was wrong). Only a POST from the picker's own form chooses or makes anything.
async fn pick_site(
    state: &AppState,
    db: &SqlitePool,
    host: &str,
    s: &IdpSession,
    client: &ClientRow,
    p: &AuthParams,
    posted: bool,
) -> Result<Result<i64, Response>, AppError> {
    let may_publish = crate::apps::account::may_publish(state, db, s.user_id).await?;
    let mut problem = "";
    if posted && p.step == "pick" {
        if !p.site.is_empty() {
            let id = site_token::parse_scope(&format!("site:{}", p.site.trim()));
            if let Ok(Some(Requested::Site(id))) = id
                && site_token::role_on(db, id, s.user_id).await?.is_some()
            {
                return Ok(Ok(id));
            }
            problem = "You aren't on that site.";
        } else if !may_publish {
            problem = "New sites aren't open yet to accounts made without an invite.";
        } else {
            match n3xu5_core::sites::SiteName::parse(p.new_site.trim()) {
                Err(_) => {
                    problem = "A site's name is 1 to 32 lowercase letters, digits or hyphens, \
                               not starting or ending with a hyphen, and not \"media\".";
                }
                Ok(name) => {
                    if let Some(id) =
                        crate::apps::site_pages::create_site(db, s.user_id, name.as_str()).await?
                    {
                        return Ok(Ok(id));
                    }
                    problem = "You already have a site with that name.";
                }
            }
        }
    }
    let sites: Vec<PickRow> = sqlx::query_as(
        "SELECT s.id, s.name, u.handle AS host_handle, sp.role
           FROM site_people sp
           JOIN sites s ON s.id = sp.site_id
           JOIN users u ON u.id = s.host_user
          WHERE sp.user_id = ? AND sp.accepted_at IS NOT NULL
          ORDER BY u.handle, s.name",
    )
    .bind(s.user_id)
    .fetch_all(db)
    .await?;
    let status = if problem.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    Ok(Err(no_store(page(
        status,
        SitePickPage {
            host,
            handle: &s.handle,
            label: label(client, p),
            p,
            sites,
            may_publish,
            problem,
        }
        .render(),
    ))))
}

fn label<'a>(client: &'a ClientRow, p: &'a AuthParams) -> &'a str {
    if client.label.is_empty() {
        &p.client_id
    } else {
        &client.label
    }
}

/// `via_form`: answering the consent form's POST, so the way back to the client is a continue
/// page (`form-action 'self'` would block a redirect to its origin).
async fn issue_code(
    db: &SqlitePool,
    iss: &str,
    p: &AuthParams,
    s: &IdpSession,
    via_form: bool,
) -> Response {
    let code = crate::idp::new_token();
    // Only while this sign-in still stands: a "sign out everywhere" in this same moment wins.
    let made = sqlx::query(
        "INSERT INTO oidc_codes (code_hash, client_id, user_id, redirect_uri, scope, nonce,
                                 code_challenge, auth_time, expires_at, factors_used, first_factor)
         SELECT ?, ?, ?, ?, ?, ?, ?, ?, unixepoch() + ?, ?, ?
          WHERE EXISTS (SELECT 1 FROM idp_sessions WHERE token_hash = ?)",
    )
    .bind(sha256_hex(&code))
    .bind(&p.client_id)
    .bind(s.user_id)
    .bind(&p.redirect_uri)
    .bind(&p.scope)
    .bind(&p.nonce)
    .bind(&p.code_challenge)
    .bind(s.auth_time)
    .bind(CODE_TTL)
    .bind(&s.factors_used)
    .bind(&s.first_factor)
    .bind(&s.token_hash)
    .execute(db)
    .await;
    match made {
        Ok(done) if done.rows_affected() == 1 => {}
        Ok(_) => return redirect("/login"),
        Err(e) => return AppError::from(e).into_response(),
    }
    let Ok(mut u) = url::Url::parse(&p.redirect_uri) else {
        return bad(iss, StatusCode::BAD_REQUEST, "redirect_uri is not a URL");
    };
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("code", &code);
        if !p.state.is_empty() {
            q.append_pair("state", &p.state);
        }
        q.append_pair("iss", iss);
    }
    if via_form {
        return no_store(crate::rp::continue_page("Signed in.", u.as_str()));
    }
    see_other(u.as_str())
}

// ── token ────────────────────────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
pub(crate) struct TokenClient {
    secret_hash: String,
    pkce_optional: bool,
    pub public: bool,
    /// Issues refresh tokens and accepts `grant_type=refresh_token` (0036).
    refresh: bool,
}

/// A registered OIDC client, for the token endpoint (and in-process first-party sites).
pub(crate) async fn load_client(
    db: &SqlitePool,
    client_id: &str,
) -> Result<Option<TokenClient>, AppError> {
    Ok(sqlx::query_as(
        "SELECT secret_hash, pkce_optional, public, refresh FROM sso_clients WHERE rp_id = ? AND oidc = 1",
    )
    .bind(client_id)
    .fetch_optional(db)
    .await?)
}

#[derive(sqlx::FromRow)]
struct CodeRow {
    client_id: String,
    user_id: i64,
    redirect_uri: String,
    scope: String,
    nonce: String,
    code_challenge: String,
    auth_time: i64,
    factors_used: String,
    first_factor: String,
}

/// `client_secret_basic`: `Basic base64(urlencode(id) ":" urlencode(secret))` (RFC 6749 §2.3.1).
fn basic_credentials(headers: &HeaderMap) -> Option<(String, String)> {
    let v = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(v.strip_prefix("Basic ")?)
        .ok()?;
    let raw = String::from_utf8(raw).ok()?;
    let (id, secret) = raw.split_once(':')?;
    let dec = |s: &str| {
        url::form_urlencoded::parse(format!("x={s}").as_bytes())
            .next()
            .map(|(_, v)| v.into_owned())
    };
    Some((dec(id)?, dec(secret)?))
}

async fn token(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if state.0.oidc.is_none() {
        return unconfigured();
    }
    // The rate limit comes after client authentication (below), so it can tell who's asking.
    let form_encoded = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.to_ascii_lowercase()
                .starts_with("application/x-www-form-urlencoded")
        });
    if !form_encoded {
        return oauth_err(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "form-encoded body required",
        );
    }
    // RFC 6749 §3.2: parameters must not repeat.
    let mut f = std::collections::BTreeMap::new();
    for (k, v) in url::form_urlencoded::parse(&body) {
        if f.insert(k.into_owned(), v.into_owned()).is_some() {
            return oauth_err(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "repeated parameter",
            );
        }
    }
    let field = |k: &str| f.get(k).cloned().unwrap_or_default();

    let basic = basic_credentials(&headers);
    let used_basic = basic.is_some();
    let (client_id, secret) = basic.unwrap_or_else(|| (field("client_id"), field("client_secret")));
    let db = state.db().await;
    let client = match load_client(&db, &client_id).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let authenticated = match &client {
        // A public client sends no secret, by either method.
        Some(c) if c.public => secret.is_empty() && !used_basic,
        Some(c) => !secret.is_empty() && ct_eq(&sha256_hex(&secret), &c.secret_hash),
        None => false,
    };
    // D-31: an authenticated confidential client is limited per `client_id`. It
    // redeems from its own server, so a per-IP limit would make all its members share one
    // budget. Everything else counts against the caller's IP as before: failed client
    // authentication (so guessing a secret stays slow) and public clients (anyone can name a
    // public client, so its bucket would be anyone's to drain; they run on members' devices).
    let confidential =
        matches!(&client, Some(c) if authenticated && !c.public && !client_id.is_empty());
    let within_limit = if confidential {
        state.limiters().await.allow(Bucket::Token, &client_id)
    } else {
        state.limiters().await.allow(Bucket::Auth, &ip)
    };
    if !within_limit {
        return oauth_err(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
            "slow down",
        );
    }
    let Some(client) = client.filter(|_| authenticated && !client_id.is_empty()) else {
        let mut r = oauth_err(
            StatusCode::UNAUTHORIZED,
            "invalid_client",
            "client authentication failed",
        );
        r.headers_mut().insert(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"n3xu5\""),
        );
        return r;
    };
    if field("grant_type") == "refresh_token" && client.refresh {
        return match refresh(&state, &t, &client_id, &field("refresh_token")).await {
            Ok(Ok(tokens)) => no_store(axum::Json(tokens).into_response()),
            Ok(Err(why)) => oauth_err(StatusCode::BAD_REQUEST, "invalid_grant", why),
            Err(e) => e.into_response(),
        };
    }
    if field("grant_type") != "authorization_code" {
        return oauth_err(
            StatusCode::BAD_REQUEST,
            "unsupported_grant_type",
            "only authorization_code is supported",
        );
    }
    let code = field("code");
    if code.is_empty() {
        return oauth_err(StatusCode::BAD_REQUEST, "invalid_grant", "code is required");
    }
    let verifier = field("code_verifier");
    let verifier_ok = (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b));
    if !verifier.is_empty() && !verifier_ok {
        return oauth_err(
            StatusCode::BAD_REQUEST,
            "invalid_grant",
            "malformed code_verifier",
        );
    }

    match redeem(
        &state,
        &t,
        &client,
        &client_id,
        &code,
        &field("redirect_uri"),
        &verifier,
    )
    .await
    {
        Ok(Ok(tokens)) => no_store(axum::Json(tokens).into_response()),
        Ok(Err(why)) => oauth_err(StatusCode::BAD_REQUEST, "invalid_grant", why),
        Err(e) => e.into_response(),
    }
}

/// Redeem an authorization code for an authenticated `client`: the token endpoint's core,
/// also called in-process by first-party sites (`crate::rp`). `Ok(Err(reason))` is an
/// `invalid_grant`. The code is claimed before anything else is checked, so a failed
/// redemption still uses it up.
pub(crate) async fn redeem(
    state: &AppState,
    t: &Tenant,
    client: &TokenClient,
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    verifier: &str,
) -> Result<Result<TokenResponse, &'static str>, AppError> {
    if state.0.oidc.is_none() {
        return Err(AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "OIDC is not configured",
        ));
    }
    let db = state.db().await;
    sqlx::query("DELETE FROM oidc_codes WHERE expires_at < unixepoch() - 3600")
        .execute(&db)
        .await?;
    sqlx::query("DELETE FROM oidc_tokens WHERE expires_at < unixepoch() - 3600")
        .execute(&db)
        .await?;
    // Claim the code before checking anything else: whatever the checks say, it can never be used
    // twice. The claim and the new tokens are one transaction, so a "sign out everywhere"
    // (`forget`) comes before both or takes back both.
    let mut tx = db.begin().await?;
    let row: Option<CodeRow> = sqlx::query_as(
        "UPDATE oidc_codes SET used = 1
          WHERE code_hash = ? AND used = 0 AND expires_at > unixepoch()
          RETURNING client_id, user_id, redirect_uri, scope, nonce, code_challenge, auth_time,
                    factors_used, first_factor",
    )
    .bind(sha256_hex(code))
    .fetch_optional(&mut *tx)
    .await?;
    let answer = match row {
        Some(row) => {
            redeem_claimed(
                state,
                t,
                &mut tx,
                client,
                client_id,
                redirect_uri,
                verifier,
                &row,
            )
            .await?
        }
        None => Err("code is invalid, expired or already used"),
    };
    tx.commit().await?;
    Ok(answer)
}

/// The rest of [`redeem`], for a code that is claimed.
#[allow(clippy::too_many_arguments)] // `redeem`'s own, with the code's row
async fn redeem_claimed(
    state: &AppState,
    t: &Tenant,
    db: &mut SqliteConnection,
    client: &TokenClient,
    client_id: &str,
    redirect_uri: &str,
    verifier: &str,
    row: &CodeRow,
) -> Result<Result<TokenResponse, &'static str>, AppError> {
    if row.client_id != client_id || row.redirect_uri != redirect_uri {
        return Ok(Err(
            "client or redirect_uri does not match the authorization request",
        ));
    }
    let pkce_ok = if row.code_challenge.is_empty() {
        // Only a pkce_optional (confidential) client may redeem a code with no challenge,
        // and then a stray verifier is refused.
        client.pkce_optional && !client.public && verifier.is_empty()
    } else {
        !verifier.is_empty()
            && ct_eq(
                &b64u(&sha2::Sha256::digest(verifier.as_bytes())),
                &row.code_challenge,
            )
    };
    if !pkce_ok {
        return Ok(Err("PKCE verification failed"));
    }
    issue_tokens(
        state,
        t,
        db,
        &Grant {
            client_id,
            user_id: row.user_id,
            scope: &row.scope,
            nonce: &row.nonce,
            auth_time: row.auth_time,
            factors_used: &row.factors_used,
            first_factor: &row.first_factor,
            refresh: client.refresh,
        },
    )
    .await
}

/// What a code or a refresh token was issued for: everything the new tokens carry.
struct Grant<'a> {
    client_id: &'a str,
    user_id: i64,
    scope: &'a str,
    nonce: &'a str,
    auth_time: i64,
    factors_used: &'a str,
    first_factor: &'a str,
    /// Also issue a refresh token.
    refresh: bool,
}

/// The ID token, the access token and (for a refresh client) a refresh token for `g`.
/// `Ok(Err(_))` when the account can't sign in to this client any more (disabled, gone, or without
/// what the client requires).
async fn issue_tokens(
    state: &AppState,
    t: &Tenant,
    db: &mut SqliteConnection,
    g: &Grant<'_>,
) -> Result<Result<TokenResponse, &'static str>, AppError> {
    let Some(keys) = &state.0.oidc else {
        return Err(AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "OIDC is not configured",
        ));
    };
    if !may_use(&mut *db, g.user_id, g.client_id).await? {
        return Ok(Err("account is unavailable"));
    }
    let scopes: Vec<&str> = g.scope.split(' ').collect();
    let Some(claims) = claims(state, t, db, g.user_id, &scopes).await? else {
        return Ok(Err("account is unavailable"));
    };
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    let mut id = serde_json::to_value(&claims).expect("claims serialise");
    let obj = id.as_object_mut().expect("object");
    obj.insert("iss".into(), issuer(t).into());
    obj.insert("aud".into(), g.client_id.into());
    obj.insert("iat".into(), now.into());
    obj.insert("exp".into(), (now + ID_TTL).into());
    obj.insert("auth_time".into(), g.auth_time.into());
    obj.insert("amr".into(), amr(g.first_factor, g.factors_used).into());
    if !g.nonce.is_empty() {
        obj.insert("nonce".into(), g.nonce.into());
    }
    let access = crate::idp::new_token();
    obj.insert("at_hash".into(), at_hash(&access).into());
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (?, ?, ?, ?, unixepoch() + ?)",
    )
    .bind(sha256_hex(&access))
    .bind(g.client_id)
    .bind(g.user_id)
    .bind(g.scope)
    .bind(ACCESS_TTL)
    .execute(&mut *db)
    .await?;
    let refresh_token = if g.refresh {
        let r = crate::idp::new_token();
        sqlx::query(
            "INSERT INTO oidc_refresh (token_hash, client_id, user_id, scope, auth_time,
                                       factors_used, first_factor, expires_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, unixepoch() + ?)",
        )
        .bind(sha256_hex(&r))
        .bind(g.client_id)
        .bind(g.user_id)
        .bind(g.scope)
        .bind(g.auth_time)
        .bind(g.factors_used)
        .bind(g.first_factor)
        .bind(REFRESH_TTL)
        .execute(&mut *db)
        .await?;
        Some(r)
    } else {
        None
    };
    Ok(Ok(TokenResponse {
        access_token: access,
        token_type: "Bearer".into(),
        expires_in: ACCESS_TTL,
        id_token: keys.sign(&id),
        scope: g.scope.to_string(),
        refresh_token,
    }))
}

/// OIDC Core §3.1.3.6, for ES256: the left half of the access token's SHA-256. It ties an ID token
/// to the access token that came with it.
fn at_hash(access: &str) -> String {
    b64u(&sha2::Sha256::digest(access.as_bytes())[..16])
}

/// An ID token's `at_hash` as `oidc_tokens` has it: the first 32 characters of `token_hash`. Empty,
/// which matches nothing, when it isn't one.
pub(crate) fn at_hash_hex(at_hash: &str) -> String {
    use std::fmt::Write as _;
    let bytes = crate::util::unb64u(at_hash).unwrap_or_default();
    bytes.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

#[derive(sqlx::FromRow)]
struct RefreshRow {
    client_id: String,
    user_id: i64,
    scope: String,
    auth_time: i64,
    factors_used: String,
    first_factor: String,
}

/// `grant_type=refresh_token` for an authenticated refresh client. The token is claimed
/// (deleted) before anything else is checked, so it's single use whatever happens next; the
/// answer carries its replacement. A token issued to another client is refused, and so is any
/// token once the member may not use the client ([`may_use`]).
async fn refresh(
    state: &AppState,
    t: &Tenant,
    client_id: &str,
    token: &str,
) -> Result<Result<TokenResponse, &'static str>, AppError> {
    if token.is_empty() || token.len() > 128 {
        return Ok(Err("refresh_token is required"));
    }
    let db = state.db().await;
    sqlx::query("DELETE FROM oidc_refresh WHERE expires_at < unixepoch()")
        .execute(&db)
        .await?;
    // One transaction, as in `redeem`.
    let mut tx = db.begin().await?;
    let row: Option<RefreshRow> = sqlx::query_as(
        "DELETE FROM oidc_refresh WHERE token_hash = ? AND expires_at > unixepoch()
         RETURNING client_id, user_id, scope, auth_time, factors_used, first_factor",
    )
    .bind(sha256_hex(token))
    .fetch_optional(&mut *tx)
    .await?;
    let answer = match row {
        None => Err("refresh token is invalid, expired or already used"),
        Some(row) if row.client_id != client_id => {
            Err("refresh token was issued to another client")
        }
        Some(row) => {
            let grant = Grant {
                client_id,
                user_id: row.user_id,
                scope: &row.scope,
                nonce: "",
                auth_time: row.auth_time,
                factors_used: &row.factors_used,
                first_factor: &row.first_factor,
                refresh: true,
            };
            issue_tokens(state, t, &mut tx, &grant).await?
        }
    };
    tx.commit().await?;
    Ok(answer)
}

use sha2::Digest as _;

/// RFC 8176 authentication method references: the first factor (`pwd`, or `fed` for an upstream
/// provider, UPSTREAM-SIGNIN §4), then `mfa` and each n3xu5 factor in `factors_used`. A
/// provider's own second factor is never counted.
fn amr(first_factor: &str, factors_used: &str) -> Vec<String> {
    let first = if first_factor == "fed" { "fed" } else { "pwd" };
    let mut out = vec![first.to_string()];
    let factors: Vec<&str> = factors_used.split(',').filter(|f| !f.is_empty()).collect();
    if !factors.is_empty() {
        out.push("mfa".into());
    }
    for f in factors {
        let v = match f {
            "totp" => "otp",
            "pgp_challenge" => "swk",
            "passkey" => "hwk",
            _ => continue,
        };
        if !out.iter().any(|o| o == v) {
            out.push(v.into());
        }
    }
    out
}

/// The reference's `oidcClaims`, with the derived-address domain from the tenant config.
async fn claims(
    state: &AppState,
    t: &Tenant,
    db: &mut SqliteConnection,
    user_id: i64,
    scopes: &[&str],
) -> Result<Option<Claims>, AppError> {
    let user: Option<(i64, String, String)> =
        sqlx::query_as("SELECT id, handle, role FROM users WHERE id = ? AND disabled = 0")
            .bind(user_id)
            .fetch_optional(&mut *db)
            .await?;
    let Some((id, handle, role)) = user else {
        return Ok(None);
    };
    let mut c = Claims {
        sub: id.to_string(),
        preferred_username: None,
        name: None,
        n3xu5_role: None,
        email: None,
        email_verified: None,
        groups: None,
    };
    if scopes.contains(&"profile") {
        c.preferred_username = Some(handle.clone());
        c.name = Some(handle.clone());
        c.n3xu5_role = Some(role.clone());
    }
    if scopes.contains(&"email") {
        let mailbox: Option<String> = sqlx::query_scalar(
            "SELECT address FROM crew_emails WHERE user_id = ? ORDER BY rowid LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&mut *db)
        .await?;
        let email_domain = state
            .0
            .config
            .tenants
            .iter()
            .find(|tc| tc.domain.eq_ignore_ascii_case(t.domain.as_str()))
            .and_then(|tc| tc.email_domain.clone());
        match (mailbox, email_domain) {
            (Some(a), _) => {
                c.email = Some(a);
                c.email_verified = Some(true);
            }
            (None, Some(d)) => {
                c.email = Some(format!("{handle}@{d}"));
                c.email_verified = Some(false);
            }
            (None, None) => {}
        }
    }
    if scopes.contains(&"groups") {
        let grants: Vec<String> = sqlx::query_scalar("SELECT scope FROM grants WHERE user_id = ?")
            .bind(id)
            .fetch_all(&mut *db)
            .await?;
        let mut g = vec![role];
        g.extend(grants);
        c.groups = Some(g);
    }
    Ok(Some(c))
}

// ── userinfo ─────────────────────────────────────────────────────────────────────────────

async fn userinfo(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let unauth = || {
        let mut r = no_store(
            (
                StatusCode::UNAUTHORIZED,
                axum::Json(OAuthError {
                    error: "invalid_token".into(),
                    error_description: None,
                }),
            )
                .into_response(),
        );
        r.headers_mut().insert(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer error=\"invalid_token\""),
        );
        r
    };
    let Some(tok) = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| !t.is_empty() && !t.contains(' '))
    else {
        return unauth();
    };
    let db = state.db().await;
    let row: Option<(i64, String, String)> = match sqlx::query_as(
        "SELECT user_id, client_id, scope FROM oidc_tokens
         WHERE token_hash = ? AND expires_at > unixepoch()",
    )
    .bind(sha256_hex(tok))
    .fetch_optional(&db)
    .await
    {
        Ok(r) => r,
        Err(e) => return AppError::from(e).into_response(),
    };
    let Some((user_id, client_id, scope)) = row else {
        return unauth();
    };
    let scopes: Vec<&str> = scope.split(' ').collect();
    // Only an OpenID token reads userinfo (OIDC Core §5.3): a `jmap` token (`jmap::token`)
    // shares this table and must read nothing here.
    if !scopes.contains(&"openid") {
        return unauth();
    }
    let who = async {
        let mut conn = db.acquire().await?;
        if !may_use(&mut *conn, user_id, &client_id).await? {
            return Ok(None);
        }
        claims(&state, &t, &mut conn, user_id, &scopes).await
    };
    match who.await {
        Ok(Some(c)) => no_store(axum::Json(c).into_response()),
        Ok(None) => unauth(),
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_redirects_match_any_port_only_for_loopback() {
        let reg = "http://127.0.0.1/callback";
        assert!(loopback_match(reg, "http://127.0.0.1:49152/callback"));
        assert!(loopback_match(reg, "http://127.0.0.1/callback"));
        assert!(loopback_match("http://[::1]/cb", "http://[::1]:5000/cb"));
        for bad in [
            "http://127.0.0.1:49152/other",
            "http://localhost:49152/callback",
            "https://127.0.0.1:49152/callback",
            "http://127.0.0.2:49152/callback",
            "http://user@127.0.0.1:49152/callback",
            "http://127.0.0.1:49152/callback?x=1",
            "http://127.0.0.1:49152/callback#frag",
        ] {
            assert!(!loopback_match(reg, bad), "{bad}");
        }
        assert!(
            !loopback_match("https://app.example/cb", "https://app.example:444/cb"),
            "only loopback"
        );
        assert!(
            !loopback_match("http://127.0.0.1:8000/cb", "http://127.0.0.1:9000/cb"),
            "a registered port is exact"
        );
    }

    #[test]
    fn an_at_hash_finds_the_stored_hash_of_its_token() {
        let stored = sha256_hex("an access token");
        assert_eq!(at_hash_hex(&at_hash("an access token")), stored[..32]);
        assert_eq!(at_hash_hex("not base64!"), "");
    }

    /// RFC 7636 Appendix B: the S256 challenge for its example verifier.
    #[test]
    fn s256_matches_rfc_7636() {
        let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            b64u(&sha2::Sha256::digest(v.as_bytes())),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn amr_lists_password_then_factors() {
        assert_eq!(amr("pwd", ""), ["pwd"]);
        assert_eq!(amr("pwd", "totp"), ["pwd", "mfa", "otp"]);
        assert_eq!(amr("pwd", "pgp_challenge"), ["pwd", "mfa", "swk"]);
        assert_eq!(amr("pwd", "recovery_code"), ["pwd", "mfa"]);
    }

    #[test]
    fn amr_starts_from_an_upstream_first_factor() {
        assert_eq!(amr("fed", ""), ["fed"]);
        assert_eq!(amr("fed", "passkey"), ["fed", "mfa", "hwk"]);
        // Anything unexpected reads as a password, never as more than it is.
        assert_eq!(amr("", ""), ["pwd"]);
    }
}
