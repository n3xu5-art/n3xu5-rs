//! Signing in through an upstream provider (D-49, `docs/design/UPSTREAM-SIGNIN.md`).
//!
//! - RS-125, the ground: the operator's `[[upstream]]` entries, checked and loaded at start
//!   (§2), and the keyed subject hash links are stored under (§4).
//! - RS-126, the routes (§3): `GET /upstream/{id}/start` and `GET /upstream/{id}/callback` on the
//!   IdP tenant. A linked subject goes on exactly as a password does at `/login`
//!   ([`crate::idp::begin_session`], `first_factor = 'fed'`); an unlinked one gets a page that
//!   names nobody.
//!
//! - RS-127, joining (§5): with open sign-up on, the unlinked page offers "Make a new n3xu5
//!   account". The subject's key is held for fifteen minutes in an `upstream_logins` row of its
//!   own, behind this browser's cookie, while `GET`/`POST /upstream/join` ask for a handle (and
//!   optionally a PGP key) under open sign-up's rules. The account has no password
//!   ([`crate::split::NO_PASSWORD`]), is linked, and is signed in with `first_factor = 'fed'`.
//!
//! Nothing a provider hands back is kept or logged: its code and tokens are dropped once the
//! subject is known, and the subject is stored only as [`subject_key`]. Log lines and error pages
//! name the step that failed and the provider's config id, never a value (AGENTS.md rule 7).

use std::fmt;
use std::sync::Arc;

use askama::Template;
use axum::Router;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use n3xu5_oidc_rp::http::{Answer, InFlight, Rp, Transport};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::ClientIp;
use crate::config::{UpstreamConfig, UpstreamKind};
use crate::error::AppError;
use crate::idp::{IdpHost, message, now_secs, page, valid_return_to};
use crate::ratelimit::Bucket;
use crate::session::{sha256_hex, token};
use crate::state::AppState;

/// GitHub's sign-in isn't OpenID Connect, so it has no discovery document; this is the issuer
/// its subjects are keyed under.
pub const GITHUB_ISSUER: &str = "https://github.com";

/// One configured provider, ready to use.
#[derive(Clone)]
pub struct Upstream {
    pub id: String,
    pub label: String,
    pub kind: UpstreamKind,
    /// The OIDC issuer, or [`GITHUB_ISSUER`].
    pub issuer: String,
    pub client_id: String,
    client_secret: String,
    /// Space-separated: `openid` by default for `oidc`, nothing for `github`.
    pub scopes: String,
}

impl Upstream {
    pub fn client_secret(&self) -> &str {
        &self.client_secret
    }
}

/// Never prints the secret.
impl fmt::Debug for Upstream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Upstream")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("issuer", &self.issuer)
            .finish_non_exhaustive()
    }
}

/// Checks the `[[upstream]]` entries (§2) and reads their secrets. A bad entry stops the server.
/// Errors name the entry and the problem, never a secret.
pub fn load(entries: &[UpstreamConfig], test_mode: bool) -> Result<Vec<Upstream>, String> {
    let mut out: Vec<Upstream> = Vec::new();
    for e in entries {
        let name = format!("upstream {:?}", e.id);
        let id_ok = !e.id.is_empty()
            && e.id.len() <= 32
            && e.id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !e.id.starts_with('-')
            && !e.id.ends_with('-');
        if !id_ok {
            return Err(format!(
                "{name}: id must be 1-32 of a-z, 0-9 and -, not starting or ending with -"
            ));
        }
        if out.iter().any(|u| u.id == e.id) {
            return Err(format!("{name}: listed twice"));
        }
        if e.label.trim().is_empty() {
            return Err(format!("{name}: label is empty"));
        }
        if e.client_id.trim().is_empty() {
            return Err(format!("{name}: client_id is empty"));
        }
        let issuer = match (e.kind, e.issuer.as_deref()) {
            (UpstreamKind::Github, None) => GITHUB_ISSUER.to_string(),
            (UpstreamKind::Github, Some(_)) => {
                return Err(format!("{name}: kind = \"github\" takes no issuer"));
            }
            (UpstreamKind::Oidc, None) => {
                return Err(format!("{name}: kind = \"oidc\" needs an issuer"));
            }
            (UpstreamKind::Oidc, Some(i)) => {
                if !issuer_allowed(i, test_mode) {
                    return Err(format!(
                        "{name}: issuer must be an https address (http only for loopback or .test, in test mode)"
                    ));
                }
                i.to_string()
            }
        };
        // One entry per issuer: links are keyed by it (§4), so two entries would share accounts.
        if out.iter().any(|u| u.issuer == issuer) {
            return Err(format!("{name}: issuer is already another entry's"));
        }
        let secret = std::fs::read_to_string(&e.client_secret_file)
            .map_err(|err| format!("{name}: client_secret_file unreadable: {}", err.kind()))?;
        let secret = secret.trim().to_string();
        if secret.is_empty() {
            return Err(format!("{name}: client_secret_file is empty"));
        }
        let scopes = e.scopes.clone().unwrap_or_else(|| match e.kind {
            UpstreamKind::Oidc => "openid".into(),
            UpstreamKind::Github => String::new(),
        });
        if e.kind == UpstreamKind::Oidc && !scopes.split_whitespace().any(|s| s == "openid") {
            return Err(format!("{name}: scopes must include openid"));
        }
        out.push(Upstream {
            id: e.id.clone(),
            label: e.label.trim().to_string(),
            kind: e.kind,
            issuer,
            client_id: e.client_id.trim().to_string(),
            client_secret: secret,
            scopes,
        });
    }
    Ok(out)
}

/// `https` with a host, no query or fragment; in test mode also `http` to a loopback address
/// or a `.test` name.
fn issuer_allowed(issuer: &str, test_mode: bool) -> bool {
    let Ok(u) = url::Url::parse(issuer) else {
        return false;
    };
    if u.query().is_some() || u.fragment().is_some() || !u.username().is_empty() {
        return false;
    }
    let Some(host) = u.host() else {
        return false;
    };
    let local = match host {
        url::Host::Ipv4(a) => a.is_loopback(),
        url::Host::Ipv6(a) => a.is_loopback(),
        url::Host::Domain(d) => d == "localhost" || d.ends_with(".test"),
    };
    match u.scheme() {
        "https" => true,
        "http" => test_mode && local,
        _ => false,
    }
}

/// The key a link is stored under (§4): a hash under the instance's label key, so the database
/// alone doesn't say which upstream account is whose. The issuer, not the config id, goes in,
/// so renaming an entry keeps its links. An issuer is a URL and has no NUL byte, so the
/// separator makes `(issuer, subject)` unambiguous.
pub fn subject_key(label_key: &[u8; 32], issuer: &str, subject: &str) -> String {
    let mut h = Sha256::new();
    h.update(label_key);
    h.update(b"n3xu5 upstream v1");
    h.update([0]);
    h.update(issuer.as_bytes());
    h.update([0]);
    h.update(subject.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

// ── talking to providers ─────────────────────────────────────────────────────────────────

/// GitHub's fixed endpoints (its sign-in has no discovery document).
pub const GITHUB_AUTHORIZE: &str = "https://github.com/login/oauth/authorize";
pub const GITHUB_TOKEN: &str = "https://github.com/login/oauth/access_token";
pub const GITHUB_USER: &str = "https://api.github.com/user";

/// The requests sign-in makes to a provider. [`Reqwest`] is the real one; tests stand in a
/// provider ([`AppState::use_upstream_net`]). Errors are short descriptions for logs and never
/// hold a token or a code.
pub trait Net: Send + Sync {
    /// GET a JSON document, with `Authorization: Bearer` when `bearer` is given. Anything but a
    /// 2xx JSON answer is an error.
    fn get_json<'a>(&'a self, url: &'a str, bearer: Option<&'a str>) -> InFlight<'a, Value>;
    /// POST a form; `basic` is the full `Authorization` value when there is one.
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer>;
}

/// The real transport: ten seconds a request, no redirects (a redirect could carry the client
/// secret or a token somewhere else), answers capped at 256 KiB.
pub struct Reqwest(reqwest::Client);

impl Reqwest {
    pub fn new() -> Self {
        Self(
            reqwest::Client::builder()
                .timeout(n3xu5_oidc_rp::http::TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                // GitHub's API refuses a request without one.
                .user_agent("n3xu5d")
                .build()
                .expect("the HTTP client builds (TLS backend available)"),
        )
    }
}

impl Default for Reqwest {
    fn default() -> Self {
        Self::new()
    }
}

async fn capped(mut res: reqwest::Response) -> Result<Vec<u8>, String> {
    let max = n3xu5_oidc_rp::http::MAX_BODY;
    if res.content_length().is_some_and(|n| n > max as u64) {
        return Err("answer too large".into());
    }
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| e.to_string())? {
        if out.len() + chunk.len() > max {
            return Err("answer too large".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

impl Net for Reqwest {
    fn get_json<'a>(&'a self, url: &'a str, bearer: Option<&'a str>) -> InFlight<'a, Value> {
        Box::pin(async move {
            let mut req = self.0.get(url).header("Accept", "application/json");
            if let Some(b) = bearer {
                req = req.header("Authorization", format!("Bearer {b}"));
            }
            let res = req.send().await.map_err(|e| e.without_url().to_string())?;
            if !res.status().is_success() {
                return Err(format!("{url} answered {}", res.status().as_u16()));
            }
            let bytes = capped(res).await?;
            serde_json::from_slice(&bytes).map_err(|_| format!("{url} isn't JSON"))
        })
    }

    fn post_form<'a>(
        &'a self,
        url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer> {
        Box::pin(async move {
            let mut req = self
                .0
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header("Accept", "application/json")
                .body(form);
            if let Some(b) = basic {
                req = req.header("Authorization", b);
            }
            let res = req.send().await.map_err(|e| e.without_url().to_string())?;
            let status = res.status().as_u16();
            let bytes = capped(res).await.unwrap_or_default();
            let body = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::Object(Default::default()));
            Ok(Answer { status, body })
        })
    }
}

/// `n3xu5-oidc-rp`'s transport over a [`Net`], so the `oidc` path and GitHub's share one.
struct Shared(Arc<dyn Net>);

impl Transport for Shared {
    fn get_json<'a>(&'a self, url: &'a str) -> InFlight<'a, Value> {
        self.0.get_json(url, None)
    }
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer> {
        self.0.post_form(url, basic, form)
    }
}

/// The transport and the relying party built on it (which caches discovery and key sets).
#[derive(Clone)]
pub struct Client {
    pub net: Arc<dyn Net>,
    pub rp: Arc<Rp>,
}

impl Client {
    pub fn new(net: Arc<dyn Net>) -> Self {
        Self {
            rp: Arc::new(Rp::new(Shared(net.clone()))),
            net,
        }
    }
}

// ── routes ───────────────────────────────────────────────────────────────────────────────

/// How long a sign-in at a provider may take (§3.2).
const PENDING_TTL: i64 = 600;

/// How long an unlinked subject is held for a join (§5).
const HOLD_TTL: i64 = 900;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/upstream/{id}/start", get(start))
        .route("/upstream/{id}/callback", get(callback))
        .route("/upstream/join", get(join_form).post(join))
        .route("/upstream/{id}/link", post(link))
        .route("/upstream/links/{id}/delete", post(unlink))
}

fn upstream_cookie(value: &str, max_age: i64) -> HeaderValue {
    // Lax, not Strict: it has to come back on the provider's top-level redirect.
    HeaderValue::from_str(&format!(
        "{}={value}; Max-Age={max_age}; Path=/; Secure; HttpOnly; SameSite=Lax",
        crate::cookies::upstream()
    ))
    .expect("state is base64url")
}

fn redirect_uri(t: &crate::Tenant, id: &str) -> String {
    format!("{}/upstream/{id}/callback", crate::oidc::issuer(t))
}

/// GitHub's authorize address: no scope (public profile only), PKCE S256.
fn github_authorize_url(
    up: &Upstream,
    redirect_uri: &str,
    pending: &n3xu5_oidc_rp::Pending,
) -> String {
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", &up.client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("state", &pending.state)
        .append_pair("code_challenge", &pending.challenge())
        .append_pair("code_challenge_method", "S256")
        .append_pair("allow_signup", "false")
        .finish();
    format!("{GITHUB_AUTHORIZE}?{q}")
}

#[derive(Deserialize)]
struct StartQuery {
    #[serde(default)]
    return_to: String,
}

/// A sign-in that couldn't finish: the step's sentence, never a value. The cookie is cleared.
fn refused(host: &str, status: StatusCode, msg: &str) -> Response {
    let mut r = message(host, status, "Sign-in didn't finish", msg, "/login");
    r.headers_mut().insert(SET_COOKIE, upstream_cookie("", 0));
    r
}

/// `GET /upstream/{id}/start`: remember a fresh `state`, `nonce` and PKCE verifier for ten
/// minutes, put `state` in this browser's cookie, and send the browser to the provider with only
/// random values and the callback address (§3.2). `return_to` stays here.
async fn start(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    Path(id): Path<String>,
    Query(q): Query<StartQuery>,
) -> Response {
    let Some(up) = state.0.upstreams.iter().find(|u| u.id == id) else {
        return AppError::not_found().into_response();
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
    }
    let return_to = valid_return_to(&q.return_to).then_some(q.return_to.as_str());
    to_provider(&state, &t, up, return_to, None).await
}

/// Sends the browser to the provider (§3.2): a sign-in, or with `link_user_id` a link (§6).
async fn to_provider(
    state: &AppState,
    t: &crate::Tenant,
    up: &Upstream,
    return_to: Option<&str>,
    link_user_id: Option<i64>,
) -> Response {
    let host = t.domain.as_str();
    let redirect_uri = redirect_uri(t, &up.id);
    let (url, pending) = match up.kind {
        UpstreamKind::Oidc => {
            let client = state.upstream_client();
            match client.rp.discover(&up.issuer).await {
                Ok(doc) => {
                    let pending = n3xu5_oidc_rp::Pending::new();
                    let url =
                        doc.authorize_url(&up.client_id, &redirect_uri, &up.scopes, &[], &pending);
                    (url, pending)
                }
                Err(e) => {
                    tracing::warn!(provider = %up.id, step = "discovery", code = e.code.as_str(), "upstream sign-in");
                    return refused(
                        host,
                        StatusCode::BAD_GATEWAY,
                        &format!("{} couldn't be reached. Try again in a while.", up.label),
                    );
                }
            }
        }
        UpstreamKind::Github => {
            let pending = n3xu5_oidc_rp::Pending::new();
            (github_authorize_url(up, &redirect_uri, &pending), pending)
        }
    };
    let db = state.db().await;
    if let Err(e) = sqlx::query(
        "INSERT INTO upstream_logins (state_hash, provider, verifier, nonce, return_to, link_user_id, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, unixepoch() + ?)",
    )
    .bind(sha256_hex(&pending.state))
    .bind(&up.id)
    .bind(&pending.verifier)
    .bind(&pending.nonce)
    .bind(return_to)
    .bind(link_user_id)
    .bind(PENDING_TTL)
    .execute(&db)
    .await
    {
        return AppError::from(e).into_response();
    }
    let mut res = crate::util::see_other(&url);
    res.headers_mut()
        .insert(SET_COOKIE, upstream_cookie(&pending.state, PENDING_TTL));
    res
}

#[derive(sqlx::FromRow)]
struct PendingRow {
    provider: String,
    verifier: String,
    nonce: String,
    return_to: Option<String>,
    link_user_id: Option<i64>,
    expires_at: i64,
}

#[derive(sqlx::FromRow)]
struct Linked {
    link_id: i64,
    user_id: i64,
    role: String,
    disabled: i64,
}

#[derive(Template)]
#[template(path = "idp/upstream_unlinked.html")]
struct UnlinkedPage<'a> {
    host: &'a str,
    label: &'a str,
    login: String,
    /// Open sign-up is on and the subject is held: offer "Make a new n3xu5 account".
    join: bool,
}

/// Why a callback was refused: the step, for the log and the page. Never a value.
struct Refusal {
    step: &'static str,
    status: StatusCode,
    msg: &'static str,
}

impl Refusal {
    const fn new(step: &'static str, msg: &'static str) -> Self {
        Self {
            step,
            status: StatusCode::BAD_REQUEST,
            msg,
        }
    }
}

const R_STATE: Refusal = Refusal::new(
    "state",
    "This sign-in wasn't started in this browser, expired, or was already used. Start again.",
);
const R_DENIED: Refusal = Refusal::new("denied", "Sign-in was cancelled or refused.");
const R_ISSUER: Refusal = Refusal::new("issuer", "The sign-in response came from the wrong place.");
const R_TOKEN: Refusal = Refusal {
    step: "token",
    status: StatusCode::BAD_GATEWAY,
    msg: "The provider didn't confirm this sign-in. Start again.",
};
const R_ID_TOKEN: Refusal = Refusal::new(
    "id_token",
    "The provider's answer couldn't be checked, so this sign-in was refused.",
);
const R_UNREACHABLE: Refusal = Refusal {
    step: "unreachable",
    status: StatusCode::BAD_GATEWAY,
    msg: "The provider couldn't be reached. Try again in a while.",
};
const R_USER: Refusal = Refusal {
    step: "user",
    status: StatusCode::BAD_GATEWAY,
    msg: "The provider didn't say which account this is. Start again.",
};

/// The `oidc` path: `n3xu5-oidc-rp` checks the callback, redeems the code with the verifier
/// and the client secret, and verifies the ID token (signature from the provider's key set,
/// `iss`, `aud`, `azp`, `nonce`, `exp`). The subject is the token's `sub`.
async fn oidc_subject(
    client: &Client,
    up: &Upstream,
    redirect_uri: &str,
    params: &[(String, String)],
    pending: &n3xu5_oidc_rp::Pending,
) -> Result<String, &'static Refusal> {
    use n3xu5_oidc_rp::Code;
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    let finish = n3xu5_oidc_rp::http::Finish {
        issuer: &up.issuer,
        client_id: &up.client_id,
        client_secret: Some(up.client_secret()),
        redirect_uri,
        params,
        pending,
        now,
    };
    match client.rp.finish(&finish).await {
        Ok(claims) => claims
            .get("sub")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or(&R_ID_TOKEN),
        Err(e) => Err(match e.code {
            Code::StateMismatch => &R_STATE,
            Code::Denied => &R_DENIED,
            Code::IssuerMismatch => &R_ISSUER,
            Code::TokenExchangeFailed => &R_TOKEN,
            Code::BadToken => &R_ID_TOKEN,
            Code::IdpUnreachable | Code::BadDiscovery => &R_UNREACHABLE,
        }),
    }
}

/// GitHub's path (OAuth 2, not OpenID Connect): redeem the code with the verifier and the
/// client secret, then `GET /user` with the access token and take only the numeric `id`
/// (never `login`, which people rename). The token is dropped on return.
async fn github_subject(
    client: &Client,
    up: &Upstream,
    redirect_uri: &str,
    params: &[(String, String)],
    pending: &n3xu5_oidc_rp::Pending,
) -> Result<String, &'static Refusal> {
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if !n3xu5_oidc_rp::same(get("state").unwrap_or(""), &pending.state) {
        return Err(&R_STATE);
    }
    if get("error").is_some_and(|e| !e.is_empty()) {
        return Err(&R_DENIED);
    }
    // RFC 9207: where the provider names itself, it must be this one.
    if get("iss").is_some_and(|iss| iss != up.issuer) {
        return Err(&R_ISSUER);
    }
    let Some(code) = get("code").filter(|c| !c.is_empty()) else {
        return Err(&R_DENIED);
    };
    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!(
            "{}:{}",
            up.client_id,
            up.client_secret()
        ))
    );
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", code)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("code_verifier", &pending.verifier)
        .finish();
    let answer = client
        .net
        .post_form(GITHUB_TOKEN, Some(basic), form)
        .await
        .map_err(|_| &R_UNREACHABLE)?;
    let access = match answer.body.get("access_token").and_then(Value::as_str) {
        Some(t) if (200..300).contains(&answer.status) && !t.is_empty() => t.to_string(),
        _ => return Err(&R_TOKEN),
    };
    let user = client
        .net
        .get_json(GITHUB_USER, Some(&access))
        .await
        .map_err(|_| &R_USER)?;
    drop(access);
    match user.get("id").and_then(Value::as_u64) {
        Some(id) if id > 0 => Ok(id.to_string()),
        _ => Err(&R_USER),
    }
}

/// `GET /upstream/{id}/callback` (§3.3): only the browser that started the sign-in may finish
/// it (the cookie must match `state`), the row is used once and must be unexpired and for this
/// provider; then the provider's own checks. A linked subject with an enabled account signs in
/// as a password would (§3.4); an unlinked one gets a page that names nobody (§3.5).
async fn callback(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    Path(id): Path<String>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let host = t.domain.as_str();
    let Some(up) = state.0.upstreams.iter().find(|u| u.id == id) else {
        return AppError::not_found().into_response();
    };
    let fail = |r: &Refusal| {
        tracing::warn!(provider = %up.id, step = r.step, "upstream sign-in refused");
        refused(host, r.status, r.msg)
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
    }
    let params: Vec<(String, String)> =
        url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes())
            .into_owned()
            .collect();
    let q_state = params
        .iter()
        .find(|(k, _)| k == "state")
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    let started_here = token(&headers, crate::cookies::upstream()).is_some_and(|c| {
        !q_state.is_empty() && n3xu5_auth::ct_eq(c.as_bytes(), q_state.as_bytes())
    });
    if !started_here {
        return fail(&R_STATE);
    }
    let db = state.db().await;
    let row: Option<PendingRow> = match sqlx::query_as(
        "DELETE FROM upstream_logins WHERE state_hash = ? AND subject_key IS NULL
         RETURNING provider, verifier, nonce, return_to, link_user_id, expires_at",
    )
    .bind(sha256_hex(q_state))
    .fetch_optional(&db)
    .await
    {
        Ok(r) => r,
        Err(e) => return AppError::from(e).into_response(),
    };
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    let Some(row) = row.filter(|r| r.provider == up.id && r.expires_at > now) else {
        return fail(&R_STATE);
    };
    let pending = n3xu5_oidc_rp::Pending {
        state: q_state.to_string(),
        nonce: row.nonce,
        verifier: row.verifier,
    };
    let redirect_uri = redirect_uri(&t, &up.id);
    let client = state.upstream_client();
    let subject = match up.kind {
        UpstreamKind::Oidc => oidc_subject(&client, up, &redirect_uri, &params, &pending).await,
        UpstreamKind::Github => github_subject(&client, up, &redirect_uri, &params, &pending).await,
    };
    let subject = match subject {
        Ok(s) => s,
        Err(r) => return fail(r),
    };
    let key = subject_key(state.0.seal.label_key(), &up.issuer, &subject);
    drop(subject);
    if let Some(user_id) = row.link_user_id {
        let mut res = finish_link(&state, host, &headers, up, user_id, &key).await;
        res.headers_mut().append(SET_COOKIE, upstream_cookie("", 0));
        return res;
    }
    let linked: Option<Linked> = match sqlx::query_as(
        "SELECT l.id AS link_id, u.id AS user_id, u.role, u.disabled
           FROM upstream_links l JOIN users u ON u.id = l.user_id
          WHERE l.subject_key = ?",
    )
    .bind(&key)
    .fetch_optional(&db)
    .await
    {
        Ok(l) => l,
        Err(e) => return AppError::from(e).into_response(),
    };
    // The browser's cookie afterwards: cleared, unless it now points at a join's hold.
    let mut next_cookie = upstream_cookie("", 0);
    let mut res = match linked {
        None => {
            tracing::info!(provider = %up.id, "upstream sign-in: not linked");
            let login = match row.return_to.as_deref() {
                Some(r) => format!(
                    "/login?return_to={}",
                    url::form_urlencoded::byte_serialize(r.as_bytes()).collect::<String>()
                ),
                None => "/login".to_string(),
            };
            let join = if state.0.config.join.open {
                match hold(&db, &up.id, &key, row.return_to.as_deref()).await {
                    Ok(h) => {
                        next_cookie = upstream_cookie(&h, HOLD_TTL);
                        true
                    }
                    Err(e) => return e.into_response(),
                }
            } else {
                false
            };
            page(
                StatusCode::OK,
                UnlinkedPage {
                    host,
                    label: &up.label,
                    login,
                    join,
                }
                .render(),
            )
        }
        Some(l) if l.disabled != 0 => {
            tracing::info!(provider = %up.id, user_id = l.user_id, "upstream sign-in: account disabled");
            message(
                host,
                StatusCode::FORBIDDEN,
                "Sign-in didn't finish",
                "This n3xu5 account can't be signed in to.",
                "/login",
            )
        }
        Some(l) => {
            if let Err(e) =
                sqlx::query("UPDATE upstream_links SET last_used_at = unixepoch() WHERE id = ?")
                    .bind(l.link_id)
                    .execute(&db)
                    .await
            {
                return AppError::from(e).into_response();
            }
            tracing::info!(provider = %up.id, user_id = l.user_id, "upstream sign-in");
            let return_to = row.return_to.as_deref().filter(|r| valid_return_to(r));
            match crate::idp::begin_session(&state, &db, l.user_id, &l.role, return_to, "fed").await
            {
                Ok(r) => r,
                Err(e) => return e.into_response(),
            }
        }
    };
    res.headers_mut().append(SET_COOKIE, next_cookie);
    res
}

// ── joining through a provider (§5, RS-127) ──────────────────────────────────────────────

/// Holds an unlinked subject's key for a join: a row of its own, under a fresh random state
/// that only this browser's cookie carries. `verifier` and `nonce` are empty: a hold is never a
/// sign-in in flight, and the callback won't take one.
async fn hold(
    db: &sqlx::SqlitePool,
    provider: &str,
    key: &str,
    return_to: Option<&str>,
) -> Result<String, AppError> {
    let state = crate::idp::new_token();
    sqlx::query(
        "INSERT INTO upstream_logins (state_hash, provider, verifier, nonce, return_to, subject_key, expires_at)
         VALUES (?, ?, '', '', ?, ?, unixepoch() + ?)",
    )
    .bind(sha256_hex(&state))
    .bind(provider)
    .bind(return_to)
    .bind(key)
    .bind(HOLD_TTL)
    .execute(db)
    .await?;
    Ok(state)
}

#[derive(sqlx::FromRow)]
struct Held {
    provider: String,
    return_to: Option<String>,
    subject_key: String,
}

/// This browser's unexpired hold, if it has one.
async fn held(db: &sqlx::SqlitePool, headers: &HeaderMap) -> Result<Option<Held>, AppError> {
    let Some(c) = token(headers, crate::cookies::upstream()) else {
        return Ok(None);
    };
    Ok(sqlx::query_as(
        "SELECT provider, return_to, subject_key FROM upstream_logins
          WHERE state_hash = ? AND subject_key IS NOT NULL AND expires_at > unixepoch()",
    )
    .bind(sha256_hex(&c))
    .fetch_optional(db)
    .await?)
}

const R_HOLD: Refusal = Refusal::new(
    "hold",
    "This sign-up wasn't started in this browser, or it took longer than fifteen minutes. Sign in with your provider again.",
);

#[derive(Template)]
#[template(path = "idp/upstream_join.html")]
struct JoinPage<'a> {
    host: &'a str,
    label: &'a str,
    handle: &'a str,
    error: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "idp/upstream_welcome.html")]
struct WelcomePage<'a> {
    host: &'a str,
    handle: &'a str,
    label: &'a str,
    next: &'a str,
}

fn label_of<'a>(state: &'a AppState, provider: &str) -> &'a str {
    state
        .0
        .upstreams
        .iter()
        .find(|u| u.id == provider)
        .map_or("provider", |u| u.label.as_str())
}

/// `GET /upstream/join`: the join form, minus the password, for the subject this browser holds.
/// Nothing from the provider is filled in (§5): suggesting its username would tie the two in
/// public.
async fn join_form(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let host = t.domain.as_str();
    if !state.0.config.join.open {
        return AppError::not_found().into_response();
    }
    let db = state.db().await;
    let held = match held(&db, &headers).await {
        Ok(h) => h,
        Err(e) => return e.into_response(),
    };
    let Some(h) = held else {
        tracing::warn!(step = R_HOLD.step, "upstream join refused");
        return refused(host, R_HOLD.status, R_HOLD.msg);
    };
    page(
        StatusCode::OK,
        JoinPage {
            host,
            label: label_of(&state, &h.provider),
            handle: "",
            error: None,
        }
        .render(),
    )
}

#[derive(Deserialize)]
struct JoinForm {
    #[serde(default)]
    handle: String,
    #[serde(default)]
    pgp_pubkey: String,
}

/// `POST /upstream/join`: open sign-up's rules (`join::handle_problem`, `join::open_checks`,
/// `join::insert_open`), with `pass_hash = '!'`, `auth_v = 1` and no salt, and the link. The
/// hold is used once, inside the same transaction, so two tabs can't both join with it, and a
/// subject linked meanwhile is refused. Then the account is signed in as a linked sign-in is.
async fn join(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    axum::Form(f): axum::Form<JoinForm>,
) -> Response {
    let host = t.domain.as_str();
    let cfg = &state.0.config.join;
    if !cfg.open {
        return AppError::not_found().into_response();
    }
    if !crate::idp::origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
    }
    let db = state.db().await;
    let h = match held(&db, &headers).await {
        Ok(Some(h)) => h,
        Ok(None) => {
            tracing::warn!(step = R_HOLD.step, "upstream join refused");
            return refused(host, R_HOLD.status, R_HOLD.msg);
        }
        Err(e) => return e.into_response(),
    };
    let label = label_of(&state, &h.provider);
    let again = |error: &str| {
        page(
            StatusCode::OK,
            JoinPage {
                host,
                label,
                handle: &f.handle,
                error: Some(error),
            }
            .render(),
        )
    };
    let handle = f.handle.as_str();
    match crate::join::handle_problem(&state, handle).await {
        Ok(Some(problem)) => return again(problem),
        Ok(None) => {}
        Err(e) => return e.into_response(),
    }
    let pubkey = f.pgp_pubkey.trim();
    let fpr = match crate::join::open_checks(&db, cfg.open_per_hour, pubkey).await {
        Ok(Ok(fpr)) => fpr,
        Ok(Err(e)) => return again(e),
        Err(e) => return e.into_response(),
    };
    let made = async {
        let mut tx = db.begin().await?;
        let cookie = token(&headers, crate::cookies::upstream()).unwrap_or_default();
        let used = sqlx::query(
            "DELETE FROM upstream_logins
              WHERE state_hash = ? AND subject_key = ? AND expires_at > unixepoch()",
        )
        .bind(sha256_hex(&cookie))
        .bind(&h.subject_key)
        .execute(&mut *tx)
        .await?;
        if used.rows_affected() == 0 {
            return Ok::<_, AppError>(Err(None));
        }
        let linked: Option<i64> =
            sqlx::query_scalar("SELECT id FROM upstream_links WHERE subject_key = ?")
                .bind(&h.subject_key)
                .fetch_optional(&mut *tx)
                .await?;
        if linked.is_some() {
            return Ok(Err(Some(
                "This account at the provider was linked to a n3xu5 account meanwhile. Sign in with the provider again to use it.",
            )));
        }
        let member = crate::join::OpenMember {
            handle,
            pass_hash: crate::split::NO_PASSWORD,
            auth_salt: None,
            auth_v: 1,
            pgp_pubkey: pubkey,
            pgp_fpr: fpr.as_deref(),
            files_quota: state.0.config.files.open_signup_quota,
        };
        let id = match crate::join::insert_open(&mut *tx, &member).await? {
            Ok(id) => id,
            // The hold comes back with the rollback, so they can pick another handle.
            Err(e) => return Ok(Err(Some(e))),
        };
        sqlx::query("INSERT INTO upstream_links (user_id, provider, subject_key) VALUES (?, ?, ?)")
            .bind(id)
            .bind(&h.provider)
            .bind(&h.subject_key)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Ok(id))
    }
    .await;
    let id = match made {
        Ok(Ok(id)) => id,
        Ok(Err(None)) => {
            tracing::warn!(step = R_HOLD.step, "upstream join refused");
            return refused(host, R_HOLD.status, R_HOLD.msg);
        }
        Ok(Err(Some(e))) => return again(e),
        Err(e) => return e.into_response(),
    };
    tracing::info!(provider = %h.provider, user_id = id, "upstream join");
    let return_to = h.return_to.as_deref().filter(|r| valid_return_to(r));
    let signed_in = match crate::idp::begin_session(&state, &db, id, "user", return_to, "fed").await
    {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    // The welcome page in the sign-in's place: the session cookie it set, and where it led as
    // the way on. That's its redirect (a second-factor step, or the IdP's home), or, where it
    // answers with a page that continues to the app, the app's `return_to`.
    let next = signed_in
        .headers()
        .get(axum::http::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .or(return_to)
        .unwrap_or("/")
        .to_string();
    let mut res = page(
        StatusCode::OK,
        WelcomePage {
            host,
            handle,
            label,
            next: &next,
        }
        .render(),
    );
    for c in signed_in.headers().get_all(SET_COOKIE) {
        res.headers_mut().append(SET_COOKIE, c.clone());
    }
    res.headers_mut().append(SET_COOKIE, upstream_cookie("", 0));
    res
}

// ── linking and unlinking (§6, RS-128) ───────────────────────────────────────────────────

/// How recent a sign-in must be to link a provider, or to set a first password (§6, §9).
pub(crate) const FRESH_SECS: i64 = 600;

/// Was this session's sign-in proven in the last [`FRESH_SECS`]?
pub(crate) fn fresh(s: &crate::idp::IdpSession) -> bool {
    let now = i64::try_from(now_secs()).unwrap_or(i64::MAX);
    now.saturating_sub(s.auth_time) < FRESH_SECS
}

/// "Sign in again first", for a step that needs a recent sign-in.
pub(crate) fn sign_in_again(host: &str, what: &str) -> Response {
    message(
        host,
        StatusCode::FORBIDDEN,
        "Sign in again first",
        &format!("To {what}, sign in again: your last sign-in was more than ten minutes ago."),
        "/login",
    )
}

/// One provider on the sign-in page: "Or sign in with …", a plain link, so it works with no
/// script. `return_to` goes along, and stays at n3xu5.
pub struct ProviderLink {
    pub href: String,
    pub label: String,
}

pub(crate) fn provider_links(state: &AppState, return_to: &str) -> Vec<ProviderLink> {
    state
        .0
        .upstreams
        .iter()
        .map(|u| ProviderLink {
            href: if return_to.is_empty() {
                format!("/upstream/{}/start", u.id)
            } else {
                format!(
                    "/upstream/{}/start?return_to={}",
                    u.id,
                    url::form_urlencoded::byte_serialize(return_to.as_bytes()).collect::<String>()
                )
            },
            label: u.label.clone(),
        })
        .collect()
}

/// A link, as the security page lists it.
pub struct LinkView {
    pub id: i64,
    pub label: String,
    pub linked: String,
    pub used: Option<String>,
}

/// A provider this account could link.
pub struct Linkable {
    pub id: String,
    pub label: String,
}

/// The account's links, and the configured providers it hasn't linked.
pub(crate) async fn links_of(
    state: &AppState,
    db: &sqlx::SqlitePool,
    user_id: i64,
) -> Result<(Vec<LinkView>, Vec<Linkable>), AppError> {
    let rows: Vec<(i64, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT id, provider, created_at, last_used_at FROM upstream_links
          WHERE user_id = ? ORDER BY created_at, id",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    let linkable = state
        .0
        .upstreams
        .iter()
        .filter(|u| !rows.iter().any(|(_, p, _, _)| *p == u.id))
        .map(|u| Linkable {
            id: u.id.clone(),
            label: u.label.clone(),
        })
        .collect();
    let links = rows
        .into_iter()
        .map(|(id, provider, created, used)| LinkView {
            id,
            label: label_of(state, &provider).to_string(),
            linked: day(created),
            used: used.map(day),
        })
        .collect();
    Ok((links, linkable))
}

/// A UTC day, `YYYY-MM-DD` (Howard Hinnant's `civil_from_days`).
fn day(ts: i64) -> String {
    let z = ts.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `POST /upstream/{id}/link` from the security page: a full session whose sign-in is under ten
/// minutes old, then §3 with `link_user_id` set.
async fn link(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let host = t.domain.as_str();
    let Some(up) = state.0.upstreams.iter().find(|u| u.id == id) else {
        return AppError::not_found().into_response();
    };
    if !crate::idp::origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
    }
    if !fresh(&s) {
        return sign_in_again(host, &format!("link {}", up.label));
    }
    to_provider(&state, &t, up, None, Some(s.user_id)).await
}

/// The callback's end for a link (§6): only while this browser is still signed in as the account
/// that asked, and never onto a subject linked to anyone, or a second link to one provider.
/// Neither refusal names a handle.
async fn finish_link(
    state: &AppState,
    host: &str,
    headers: &HeaderMap,
    up: &Upstream,
    user_id: i64,
    key: &str,
) -> Response {
    let db = state.db().await;
    let say = |status: StatusCode, msg: &str| {
        tracing::info!(provider = %up.id, user_id, "upstream link refused");
        message(host, status, "Not linked", msg, "/")
    };
    match crate::idp::current(&db, headers).await {
        Ok(Some(s)) if s.user_id == user_id && s.stage == "full" => {}
        Ok(_) => {
            return say(
                StatusCode::BAD_REQUEST,
                "This browser isn't signed in to the account that asked for the link any more. Sign in, then link again from your security page.",
            );
        }
        Err(e) => return e.into_response(),
    }
    let owner: Option<i64> =
        match sqlx::query_scalar("SELECT user_id FROM upstream_links WHERE subject_key = ?")
            .bind(key)
            .fetch_optional(&db)
            .await
        {
            Ok(o) => o,
            Err(e) => return AppError::from(e).into_response(),
        };
    match owner {
        Some(o) if o == user_id => {
            return say(
                StatusCode::OK,
                &format!("That {} account is already linked to yours.", up.label),
            );
        }
        Some(_) => {
            return say(
                StatusCode::CONFLICT,
                &format!(
                    "That {} account is already linked to another n3xu5 account.",
                    up.label
                ),
            );
        }
        None => {}
    }
    let inserted =
        sqlx::query("INSERT INTO upstream_links (user_id, provider, subject_key) VALUES (?, ?, ?)")
            .bind(user_id)
            .bind(&up.id)
            .bind(key)
            .execute(&db)
            .await;
    match inserted {
        Ok(_) => {
            tracing::info!(provider = %up.id, user_id, "upstream link");
            crate::idp::redirect("/")
        }
        // A race on the subject, or a second link to the same provider.
        Err(e) if e.to_string().contains("UNIQUE") => say(
            StatusCode::CONFLICT,
            &format!(
                "This account already has a {} link, or that {} account was just linked elsewhere. Unlink first, then try again.",
                up.label, up.label
            ),
        ),
        Err(e) => AppError::from(e).into_response(),
    }
}

/// `POST /upstream/links/{id}/delete`: unlink, while the account keeps another way in (a
/// password, or another link). Otherwise §6's refusal.
async fn unlink(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Response {
    let host = t.domain.as_str();
    if !crate::idp::origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["full"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let result: Result<Option<bool>, AppError> = async {
        let mut tx = db.begin().await?;
        let mine: Option<String> =
            sqlx::query_scalar("SELECT provider FROM upstream_links WHERE id = ? AND user_id = ?")
                .bind(id)
                .bind(s.user_id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(provider) = mine else {
            return Ok(None);
        };
        let (pass_hash, others): (String, i64) = sqlx::query_as(
            "SELECT u.pass_hash,
                    (SELECT COUNT(*) FROM upstream_links l WHERE l.user_id = u.id AND l.id != ?)
               FROM users u WHERE u.id = ?",
        )
        .bind(id)
        .bind(s.user_id)
        .fetch_one(&mut *tx)
        .await?;
        if pass_hash == crate::split::NO_PASSWORD && others == 0 {
            return Ok(Some(false));
        }
        sqlx::query("DELETE FROM upstream_links WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        tracing::info!(provider = %provider, user_id = s.user_id, "upstream unlink");
        Ok(Some(true))
    }
    .await;
    match result {
        Ok(Some(true)) => crate::idp::redirect("/"),
        Ok(Some(false)) => message(
            host,
            StatusCode::CONFLICT,
            "Not unlinked",
            "Add a password or another sign-in first, or you couldn't get back in.",
            "/",
        ),
        Ok(None) => AppError::not_found().into_response(),
        Err(e) => e.into_response(),
    }
}

/// `n3x upstream orphans`: the handles whose only way in is `provider`, by its config id (no
/// password, and no other link). Before a provider entry is removed, these are the accounts that
/// would be locked out.
pub async fn orphans(db: &sqlx::SqlitePool, provider: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT u.handle FROM users u
          WHERE u.pass_hash = ?
            AND EXISTS (SELECT 1 FROM upstream_links l WHERE l.user_id = u.id AND l.provider = ?)
            AND NOT EXISTS (SELECT 1 FROM upstream_links l WHERE l.user_id = u.id AND l.provider != ?)
          ORDER BY u.handle",
    )
    .bind(crate::split::NO_PASSWORD)
    .bind(provider)
    .bind(provider)
    .fetch_all(db)
    .await
}

/// How many accounts have a link to `provider` at all. `n3x upstream orphans` says so when it
/// finds no orphans, so a mistyped id isn't read as an all-clear (review of #68).
pub async fn links(db: &sqlx::SqlitePool, provider: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(DISTINCT user_id) FROM upstream_links WHERE provider = ?")
        .bind(provider)
        .fetch_one(db)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_key_is_stable_and_separates_issuers_and_keys() {
        let k = [7u8; 32];
        let a = subject_key(&k, "https://gitlab.com", "42");
        assert_eq!(a, subject_key(&k, "https://gitlab.com", "42"));
        assert_eq!(a.len(), 64);
        assert_ne!(a, subject_key(&k, "https://accounts.google.com", "42"));
        assert_ne!(a, subject_key(&k, "https://gitlab.com", "43"));
        assert_ne!(a, subject_key(&[8u8; 32], "https://gitlab.com", "42"));
        // The separator: moving a character across the boundary changes the key.
        assert_ne!(
            subject_key(&k, "https://a.example", "b"),
            subject_key(&k, "https://a.exampleb", "")
        );
    }

    #[test]
    fn days() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(951_782_400), "2000-02-29");
        assert_eq!(day(1_797_379_200), "2026-12-16");
    }

    #[test]
    fn issuers() {
        assert!(issuer_allowed("https://gitlab.com", false));
        assert!(issuer_allowed("https://sso.other.example/", false));
        assert!(!issuer_allowed("http://gitlab.com", false));
        assert!(!issuer_allowed("http://127.0.0.1:9000", false));
        assert!(issuer_allowed("http://127.0.0.1:9000", true));
        assert!(issuer_allowed("http://[::1]:9000", true));
        assert!(issuer_allowed("http://idp.test", true));
        assert!(!issuer_allowed("http://gitlab.com", true));
        assert!(!issuer_allowed("https://gitlab.com/?x=1", false));
        assert!(!issuer_allowed("https://u@gitlab.com", false));
        assert!(!issuer_allowed("ftp://gitlab.com", true));
        assert!(!issuer_allowed("gitlab.com", false));
    }
}
