//! A site's sign-in end to end, against a stand-in provider with a real ES256 key. Each case
//! is a rule from `clients/web/PORTING.md` or `docs/design/SITES.md`.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64U;
use n3xu5_oidc_rp::http::{Answer, InFlight, Transport};
use n3xu5_site::{Config, MaybeMember, Member, Site};
use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer as _;
use serde_json::{Value, json};
use sqlx::migrate::Migrator;
use tower::ServiceExt as _;

static MIGRATOR: Migrator = sqlx::migrate!("examples/migrations");
const ISS: &str = "https://sso.example";
const ORIGIN: &str = "https://site.example";

struct Provider {
    key: SigningKey,
    up: bool,
    sign_with_other_key: bool,
    groups: Value,
    /// (challenge, nonce) from the authorize URL the site handed out.
    issued: Mutex<Option<(String, String)>>,
}

impl Provider {
    fn new() -> Self {
        Self {
            key: SigningKey::random(&mut rand::thread_rng()),
            up: true,
            sign_with_other_key: false,
            groups: json!([]),
            issued: Mutex::new(None),
        }
    }
}

struct Shared(Arc<Provider>);

impl Transport for Shared {
    fn get_json<'a>(&'a self, url: &'a str) -> InFlight<'a, Value> {
        Box::pin(async move {
            let p = &self.0;
            if !p.up {
                return Err("connection refused".into());
            }
            if url == format!("{ISS}/.well-known/openid-configuration") {
                return Ok(json!({
                    "issuer": ISS,
                    "authorization_endpoint": format!("{ISS}/oidc/authorize"),
                    "token_endpoint": format!("{ISS}/oidc/token"),
                    "jwks_uri": format!("{ISS}/oidc/jwks.json"),
                }));
            }
            let pt = p.key.verifying_key().to_encoded_point(false);
            Ok(json!({ "keys": [{ "kty": "EC", "crv": "P-256", "kid": "k1",
                "x": B64U.encode(pt.x().unwrap()), "y": B64U.encode(pt.y().unwrap()) }]}))
        })
    }

    fn post_form<'a>(
        &'a self,
        _url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer> {
        Box::pin(async move {
            let p = &self.0;
            let f: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
                .into_owned()
                .collect();
            let get = |k: &str| {
                f.iter()
                    .find(|(n, _)| n == k)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default()
            };
            let (challenge, nonce) = p.issued.lock().unwrap().clone().unwrap_or_default();
            let verifier_ok = B64U.encode(<sha2::Sha256 as sha2::Digest>::digest(
                get("code_verifier").as_bytes(),
            )) == challenge;
            if get("code") != "good" || !verifier_ok || basic.is_none() {
                return Ok(Answer {
                    status: 400,
                    body: json!({ "error": "invalid_grant" }),
                });
            }
            let claims = json!({ "iss": ISS, "aud": "site", "sub": "42", "preferred_username": "nova",
                "n3xu5_role": "member", "groups": p.groups, "nonce": nonce,
                "exp": now() + 300, "iat": now() });
            let key = if p.sign_with_other_key {
                SigningKey::random(&mut rand::thread_rng())
            } else {
                p.key.clone()
            };
            let h = B64U.encode(json!({ "alg": "ES256", "kid": "k1" }).to_string());
            let c = B64U.encode(claims.to_string());
            let sig: p256::ecdsa::Signature = key.sign(format!("{h}.{c}").as_bytes());
            Ok(Answer {
                status: 200,
                body: json!({ "id_token": format!("{h}.{c}.{}", B64U.encode(sig.to_bytes())) }),
            })
        })
    }
}

fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

fn config() -> Config {
    Config::parse(&format!(
        r#"listen = "127.0.0.1:0"
origin = "{ORIGIN}"
database = "unused-in-tests.db"
[sign_in]
issuer = "{ISS}"
client_id = "site"
secret_env = "UNUSED"
scope = "openid profile groups""#
    ))
    .unwrap()
}

async fn me(m: Member) -> String {
    format!("hello {}", m.handle)
}

async fn crew(m: Member) -> Result<&'static str, n3xu5_site::NotAllowed> {
    m.require_group("crew")?;
    Ok("crew only")
}

async fn home(MaybeMember(m): MaybeMember) -> String {
    m.map_or_else(
        || "hello stranger".into(),
        |m| format!("hello {}", m.handle),
    )
}

struct T {
    app: Router,
    provider: Arc<Provider>,
    site: Site,
}

async fn site_with(p: Provider, secret: Option<&str>) -> T {
    let provider = Arc::new(p);
    let site = Site::for_tests(config(), &MIGRATOR, secret, Shared(Arc::clone(&provider)))
        .await
        .unwrap();
    let app = site.router(
        Router::new()
            .route("/", get(home))
            .route("/me", get(me).post(me))
            .route("/crew", get(crew)),
    );
    T {
        app,
        provider,
        site,
    }
}

struct Res {
    status: StatusCode,
    location: String,
    cookies: Vec<String>,
    headers: axum::http::HeaderMap,
    body: String,
}

async fn call(app: &Router, method: &str, path: &str, cookie: &str) -> Res {
    let mut req = Request::builder().method(method).uri(path);
    if !cookie.is_empty() {
        req = req.header("cookie", cookie);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let location = headers
        .get("location")
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    let cookies = headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    let body = String::from_utf8(
        axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    Res {
        status,
        location,
        cookies,
        headers,
        body,
    }
}

fn value_of(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|c| {
        c.strip_prefix(&format!("{name}="))
            .map(|v| v.split(';').next().unwrap().to_string())
    })
}

/// Start at /auth/login, let the stand-in record the challenge, come back with `code`.
/// Returns the callback's response.
async fn sign_in(t: &T, next: &str, code: &str) -> Res {
    let r = call(
        &t.app,
        "GET",
        &format!("/auth/login?next={}", urlenc(next)),
        "",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let state = value_of(&r.cookies, "__Host-n3xu5_login").unwrap();
    let u = url::Url::parse(&r.location).unwrap();
    let q = |k: &str| {
        u.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
            .unwrap()
    };
    *t.provider.issued.lock().unwrap() = Some((q("code_challenge"), q("nonce")));
    call(
        &t.app,
        "GET",
        &format!(
            "/auth/callback?code={code}&state={}&iss={}",
            q("state"),
            urlenc(ISS)
        ),
        &format!("__Host-n3xu5_login={state}"),
    )
    .await
}

fn urlenc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[tokio::test]
async fn login_sends_the_member_to_the_provider_with_pkce_and_a_host_only_cookie() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let r = call(&t.app, "GET", "/auth/login?next=/me", "").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let u = url::Url::parse(&r.location).unwrap();
    assert_eq!(
        u.as_str().split('?').next(),
        Some(&*format!("{ISS}/oidc/authorize"))
    );
    let pairs: Vec<(String, String)> = u.query_pairs().into_owned().collect();
    let has = |k: &str, v: &str| pairs.iter().any(|(n, x)| n == k && x == v);
    assert!(has("response_type", "code") && has("code_challenge_method", "S256"));
    assert!(has("redirect_uri", &format!("{ORIGIN}/auth/callback")) && has("client_id", "site"));
    assert!(!r.location.contains("s3cret") && !r.location.contains("code_verifier"));
    let c = r
        .cookies
        .iter()
        .find(|c| c.starts_with("__Host-n3xu5_login="))
        .unwrap();
    for part in [
        "Max-Age=300",
        "Path=/",
        "Secure",
        "HttpOnly",
        "SameSite=Lax",
    ] {
        assert!(c.contains(part), "{c}");
    }
    assert!(!c.contains("Domain"), "{c}");
}

#[tokio::test]
async fn a_good_sign_in_makes_a_session_and_returns_to_next() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let r = sign_in(&t, "/me", "good").await;
    assert_eq!(
        (r.status, r.location.as_str()),
        (StatusCode::SEE_OTHER, "/me"),
        "{}",
        r.body
    );
    let session = value_of(&r.cookies, "__Host-n3xu5_session").unwrap();
    assert!(value_of(&r.cookies, "__Host-n3xu5_login").is_some_and(|v| v.is_empty()));
    let me = call(
        &t.app,
        "GET",
        "/me",
        &format!("__Host-n3xu5_session={session}"),
    )
    .await;
    assert_eq!(
        (me.status, me.body.as_str()),
        (StatusCode::OK, "hello nova")
    );
    // Only the hash is stored.
    let stored: String = sqlx::query_scalar("SELECT token_hash FROM n3xu5_site_sessions")
        .fetch_one(t.site.db())
        .await
        .unwrap();
    assert_ne!(stored, session);
    assert_eq!(stored, n3xu5_site::sha256_hex(&session));
}

#[tokio::test]
async fn the_callback_without_or_with_a_stale_state_is_400_and_finishes_once() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let r = call(&t.app, "GET", "/auth/callback?code=good&state=x", "").await;
    assert_eq!(
        (r.status, r.body.as_str()),
        (StatusCode::BAD_REQUEST, "sso state mismatch — start again")
    );
    let r = call(
        &t.app,
        "GET",
        "/auth/callback?code=good&state=x",
        "__Host-n3xu5_login=x",
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // A real one, replayed: the second time the pending row is gone.
    let login = call(&t.app, "GET", "/auth/login", "").await;
    let state = value_of(&login.cookies, "__Host-n3xu5_login").unwrap();
    let u = url::Url::parse(&login.location).unwrap();
    let q = |k: &str| {
        u.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
            .unwrap()
    };
    *t.provider.issued.lock().unwrap() = Some((q("code_challenge"), q("nonce")));
    let path = format!("/auth/callback?code=good&state={state}");
    let cookie = format!("__Host-n3xu5_login={state}");
    assert_eq!(
        call(&t.app, "GET", &path, &cookie).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        call(&t.app, "GET", &path, &cookie).await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_cookie_for_another_sign_in_is_a_state_mismatch() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let a = call(&t.app, "GET", "/auth/login", "").await;
    let b = call(&t.app, "GET", "/auth/login", "").await;
    let b_state = value_of(&b.cookies, "__Host-n3xu5_login").unwrap();
    let a_url = url::Url::parse(&a.location).unwrap();
    let a_state = a_url
        .query_pairs()
        .find(|(n, _)| n == "state")
        .unwrap()
        .1
        .into_owned();
    // The query carries sign-in A, the browser holds B's cookie.
    let r = call(
        &t.app,
        "GET",
        &format!("/auth/callback?code=good&state={a_state}"),
        &format!("__Host-n3xu5_login={b_state}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(value_of(&r.cookies, "__Host-n3xu5_session").is_none());
}

#[tokio::test]
async fn any_other_failure_is_403_with_fixed_text_and_no_session() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let r = sign_in(&t, "/me", "refused").await;
    assert_eq!(
        (r.status, r.body.as_str()),
        (StatusCode::FORBIDDEN, "sign-in failed — start again")
    );
    assert!(value_of(&r.cookies, "__Host-n3xu5_session").is_none());

    let mut p = Provider::new();
    p.sign_with_other_key = true;
    let t = site_with(p, Some("s3cret")).await;
    let r = sign_in(&t, "/me", "good").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(!r.body.contains("bad_token") && !r.body.contains("signature"));
}

#[tokio::test]
async fn next_never_leaves_the_site() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    for evil in [
        "//evil.example/x",
        "https://evil.example",
        "/\\evil.example",
    ] {
        let r = sign_in(&t, evil, "good").await;
        assert_eq!(
            (r.status, r.location.as_str()),
            (StatusCode::SEE_OTHER, "/"),
            "{evil}"
        );
    }
}

#[tokio::test]
async fn without_a_secret_sign_in_and_gated_pages_are_503_and_public_pages_work() {
    let t = site_with(Provider::new(), None).await;
    assert_eq!(
        call(&t.app, "GET", "/auth/login", "").await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        call(&t.app, "GET", "/auth/callback", "").await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        call(&t.app, "GET", "/me", "").await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let home = call(&t.app, "GET", "/", "").await;
    assert_eq!(
        (home.status, home.body.as_str()),
        (StatusCode::OK, "hello stranger")
    );
}

#[tokio::test]
async fn an_unreachable_provider_at_login_is_503() {
    let mut p = Provider::new();
    p.up = false;
    let t = site_with(p, Some("s3cret")).await;
    let r = call(&t.app, "GET", "/auth/login", "").await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(value_of(&r.cookies, "__Host-n3xu5_login").is_none());
}

#[tokio::test]
async fn a_page_without_a_session_sends_you_to_sign_in_and_a_post_is_refused() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let r = call(&t.app, "GET", "/me?x=1", "").await;
    assert_eq!(
        (r.status, r.location.as_str()),
        (StatusCode::SEE_OTHER, "/auth/login?next=%2Fme%3Fx%3D1")
    );
    let r = call(&t.app, "POST", "/me", "").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&t.app, "GET", "/me", "__Host-n3xu5_session=made-up").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn logout_is_post_only_and_ends_the_session() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let session = value_of(
        &sign_in(&t, "/me", "good").await.cookies,
        "__Host-n3xu5_session",
    )
    .unwrap();
    let cookie = format!("__Host-n3xu5_session={session}");
    assert_eq!(
        call(&t.app, "GET", "/auth/logout", &cookie).await.status,
        StatusCode::METHOD_NOT_ALLOWED
    );
    assert_eq!(
        call(&t.app, "GET", "/me", &cookie).await.status,
        StatusCode::OK
    );
    let r = call(&t.app, "POST", "/auth/logout", &cookie).await;
    assert_eq!(
        (r.status, r.location.as_str()),
        (StatusCode::SEE_OTHER, "/")
    );
    assert!(value_of(&r.cookies, "__Host-n3xu5_session").is_some_and(|v| v.is_empty()));
    assert_eq!(
        call(&t.app, "GET", "/me", &cookie).await.status,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn an_expired_session_is_no_session() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let session = value_of(
        &sign_in(&t, "/me", "good").await.cookies,
        "__Host-n3xu5_session",
    )
    .unwrap();
    sqlx::query("UPDATE n3xu5_site_sessions SET expires_at = 1")
        .execute(t.site.db())
        .await
        .unwrap();
    let r = call(
        &t.app,
        "GET",
        "/me",
        &format!("__Host-n3xu5_session={session}"),
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_gated_area_needs_the_grant() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    let s = value_of(
        &sign_in(&t, "/", "good").await.cookies,
        "__Host-n3xu5_session",
    )
    .unwrap();
    let r = call(&t.app, "GET", "/crew", &format!("__Host-n3xu5_session={s}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let mut p = Provider::new();
    p.groups = json!(["crew", "other"]);
    let t = site_with(p, Some("s3cret")).await;
    let s = value_of(
        &sign_in(&t, "/", "good").await.cookies,
        "__Host-n3xu5_session",
    )
    .unwrap();
    let r = call(&t.app, "GET", "/crew", &format!("__Host-n3xu5_session={s}")).await;
    assert_eq!((r.status, r.body.as_str()), (StatusCode::OK, "crew only"));
}

#[tokio::test]
async fn every_response_has_the_house_headers() {
    let t = site_with(Provider::new(), Some("s3cret")).await;
    for path in ["/", "/auth/login", "/me", "/nowhere"] {
        let r = call(&t.app, "GET", path, "").await;
        assert_eq!(r.headers["x-frame-options"], "DENY", "{path}");
        assert_eq!(r.headers["x-content-type-options"], "nosniff", "{path}");
    }
}
