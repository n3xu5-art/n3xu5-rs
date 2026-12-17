//! Upstream sign-in's ground (RS-125, `docs/design/UPSTREAM-SIGNIN.md` §2 and §4): the
//! `[[upstream]]` entries are checked at start, and an account with no password can't be
//! signed in to with any password.

mod common;

use axum::http::StatusCode;
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

const SECRET: &str = "upstream-client-secret-that-must-never-print";

fn dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("upstream-config");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn secret_file(name: &str, contents: &str) -> String {
    let p = dir().join(name);
    std::fs::write(&p, contents).unwrap();
    p.display().to_string()
}

fn config(upstreams: &str) -> Config {
    Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        {upstreams}
        "#
    ))
    .unwrap()
}

async fn start(upstreams: &str) -> Result<AppState, String> {
    AppState::build(config(upstreams))
        .await
        .map_err(|e| e.to_string())
}

fn entry(id: &str, kind: &str, issuer: Option<&str>, secret: &str, extra: &str) -> String {
    format!(
        r#"
        [[upstream]]
        id = "{id}"
        label = "Label {id}"
        kind = "{kind}"
        {issuer}
        client_id = "client-{id}"
        client_secret_file = "{secret}"
        {extra}
        "#,
        issuer = issuer
            .map(|i| format!("issuer = \"{i}\""))
            .unwrap_or_default(),
    )
}

#[tokio::test]
async fn good_entries_load_and_never_print_their_secret() {
    let s = secret_file("good", &format!("{SECRET}\n"));
    let state = start(&format!(
        "{}{}",
        entry("gitlab", "oidc", Some("https://gitlab.com"), &s, ""),
        entry("github", "github", None, &s, "")
    ))
    .await
    .unwrap();
    let ups = &state.0.upstreams;
    assert_eq!(ups.len(), 2);
    assert_eq!(
        (ups[0].issuer.as_str(), ups[0].scopes.as_str()),
        ("https://gitlab.com", "openid")
    );
    assert_eq!(
        (ups[1].issuer.as_str(), ups[1].scopes.as_str()),
        ("https://github.com", ""),
        "github: a fixed issuer and no scope (§8)"
    );
    assert_eq!(ups[0].client_secret(), SECRET, "read and trimmed");
    assert!(!format!("{ups:?}").contains(SECRET));
}

#[tokio::test]
async fn none_configured_is_the_default() {
    assert!(start("").await.unwrap().0.upstreams.is_empty());
}

#[tokio::test]
async fn each_bad_entry_stops_the_server_without_printing_a_secret() {
    let s = secret_file("bad", SECRET);
    let empty = secret_file("empty", " \n");
    let missing = dir().join("no-such-file").display().to_string();
    let gl = Some("https://gitlab.com");
    let cases: Vec<(String, &str)> = vec![
        (entry("Git_Lab", "oidc", gl, &s, ""), "id must be"),
        (entry("-gl", "oidc", gl, &s, ""), "id must be"),
        (
            format!(
                "{}{}",
                entry("gl", "oidc", gl, &s, ""),
                entry("gl", "github", None, &s, "")
            ),
            "listed twice",
        ),
        (
            format!(
                "{}{}",
                entry("a", "oidc", gl, &s, ""),
                entry("b", "oidc", gl, &s, "")
            ),
            "already another entry's",
        ),
        (
            format!(
                "{}{}",
                entry("gh", "github", None, &s, ""),
                entry("gh2", "github", None, &s, "")
            ),
            "already another entry's",
        ),
        (
            format!(
                "{}{}",
                entry("gh", "github", None, &s, ""),
                entry("fake", "oidc", Some("https://github.com"), &s, "")
            ),
            "already another entry's",
        ),
        (entry("gl", "oidc", None, &s, ""), "needs an issuer"),
        (
            entry("gh", "github", Some("https://github.com"), &s, ""),
            "takes no issuer",
        ),
        (
            entry("gl", "oidc", Some("http://gitlab.com"), &s, ""),
            "issuer must be",
        ),
        (
            entry("gl", "oidc", Some("https://gitlab.com/?a=b"), &s, ""),
            "issuer must be",
        ),
        (entry("gl", "oidc", gl, &missing, ""), "unreadable"),
        (entry("gl", "oidc", gl, &empty, ""), "is empty"),
        (
            entry("gl", "oidc", gl, &s, r#"scopes = "profile""#),
            "must include openid",
        ),
        (
            entry("gl", "oidc", gl, &s, "").replace("client-gl", " "),
            "client_id is empty",
        ),
        (
            entry("gl", "oidc", gl, &s, "").replace("Label gl", " "),
            "label is empty",
        ),
    ];
    for (toml, want) in cases {
        let err = start(&toml)
            .await
            .err()
            .unwrap_or_else(|| panic!("started: {toml}"));
        assert!(err.contains(want), "{want:?} not in {err:?}");
        assert!(!err.contains(SECRET), "{err}");
    }
}

#[tokio::test]
async fn loopback_and_test_issuers_only_in_test_mode() {
    let s = secret_file("local", SECRET);
    for issuer in [
        "http://127.0.0.1:9000",
        "http://[::1]:9000",
        "http://idp.test",
    ] {
        start(&entry("local", "oidc", Some(issuer), &s, ""))
            .await
            .unwrap();
    }
    // Outside test mode the same entry is refused (checked without starting a server).
    let entries = config(&entry(
        "local",
        "oidc",
        Some("http://127.0.0.1:9000"),
        &s,
        "",
    ))
    .upstreams;
    let err = n3xu5_web::upstream::load(&entries, false).unwrap_err();
    assert!(err.contains("issuer must be"), "{err}");
}

/// §4: an account made through a provider has `pass_hash = '!'`. No password opens it, with
/// the split on or off.
#[tokio::test]
async fn an_account_with_no_password_never_signs_in_with_one() {
    for split in [false, true] {
        let (mut c, state) = if split {
            Client::split().await
        } else {
            Client::new().await
        };
        sqlx::query(
            "UPDATE users SET pass_hash = '!', auth_v = 1, auth_salt = NULL WHERE handle = 'carol'",
        )
        .execute(&state.db().await)
        .await
        .unwrap();
        for attempt in ["!", "", "correct-horse-battery", "n3xu5-auth-v1:00"] {
            let r = c.login("carol", attempt).await;
            assert_ne!(
                r.status,
                StatusCode::SEE_OTHER,
                "split {split}: {attempt:?} signed in"
            );
        }
    }
}

// ── RS-126: the sign-in routes, end to end ───────────────────────────────────────────────
//
// The `oidc` provider is a second n3xu5 instance (`up.test`) that knows the first as a client;
// GitHub is a stand-in that checks what n3xu5 sends it. Both are reached through
// `AppState::use_upstream_net`, so nothing leaves the process.

use std::sync::{Arc, Mutex};

use axum::body::{Body, to_bytes};
use axum::http::Request;
use base64::Engine as _;
use n3xu5_oidc_rp::http::{Answer, InFlight};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tower::ServiceExt as _;

const UP: &str = "up.test";
const UP_ISSUER: &str = "https://up.test";
const PEER_CB: &str = "https://sso.n3xu5.art/upstream/peer/callback";
const PEER_SECRET: &str = "peer-client-secret-0123456789-abcdef";
const PEER2_SECRET: &str = "peer2-client-secret-0123456789-abcdef";
const GH_SECRET: &str = "github-client-secret-0123456789-abcdef";
const GH_CODE: &str = "gh-code-must-never-print-0123";
const GH_TOKEN: &str = "gho_access-token-must-never-print";
const GH_ID: u64 = 98_765_432_101;
const MAIL_CB: &str = "https://n3xu5.art/mail/callback";
const MAIL_SECRET: &str = "mail-client-secret-0123456789";

fn b64u(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// The providers, as n3xu5 reaches them.
#[derive(Default)]
struct Stand {
    up: Mutex<Option<axum::Router>>,
    /// The PKCE challenge GitHub was sent at authorize time.
    gh_challenge: Mutex<String>,
    /// Redeem codes at `up.test` as this `Authorization` instead of n3xu5's own (a code issued
    /// to another client, so its ID token names another audience).
    swap_basic: Mutex<Option<String>>,
}

async fn call(
    app: axum::Router,
    method: &str,
    url: &str,
    auth: Option<String>,
    form: Option<String>,
) -> Result<(u16, Value), String> {
    let u = url::Url::parse(url).map_err(|e| e.to_string())?;
    let path = match u.query() {
        Some(q) => format!("{}?{q}", u.path()),
        None => u.path().to_string(),
    };
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", u.host_str().unwrap_or(""));
    if let Some(a) = auth {
        req = req.header("authorization", a);
    }
    let body = match form {
        Some(f) => {
            req = req.header("content-type", "application/x-www-form-urlencoded");
            Body::from(f)
        }
        None => Body::empty(),
    };
    let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Object(Default::default())),
    ))
}

impl n3xu5_web::upstream::Net for Stand {
    fn get_json<'a>(&'a self, url: &'a str, bearer: Option<&'a str>) -> InFlight<'a, Value> {
        Box::pin(async move {
            if url == n3xu5_web::upstream::GITHUB_USER {
                return if bearer == Some(GH_TOKEN) {
                    Ok(json!({ "id": GH_ID, "login": "someone-who-renames" }))
                } else {
                    Err("401".into())
                };
            }
            let app = self.up.lock().unwrap().clone().ok_or("no route")?;
            let (status, body) = call(app, "GET", url, None, None).await?;
            if status == 200 {
                Ok(body)
            } else {
                Err(format!("answered {status}"))
            }
        })
    }

    fn post_form<'a>(
        &'a self,
        url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer> {
        Box::pin(async move {
            if url == n3xu5_web::upstream::GITHUB_TOKEN {
                let f: std::collections::BTreeMap<String, String> =
                    url::form_urlencoded::parse(form.as_bytes())
                        .into_owned()
                        .collect();
                let want_basic = format!(
                    "Basic {}",
                    base64::engine::general_purpose::STANDARD
                        .encode(format!("client-gh:{GH_SECRET}"))
                );
                let verifier_ok = f.get("code_verifier").is_some_and(|v| {
                    b64u(&Sha256::digest(v.as_bytes())) == *self.gh_challenge.lock().unwrap()
                });
                let ok = basic.as_deref() == Some(want_basic.as_str())
                    && f.get("code").map(String::as_str) == Some(GH_CODE)
                    && f.get("grant_type").map(String::as_str) == Some("authorization_code")
                    && f.get("redirect_uri").map(String::as_str)
                        == Some("https://sso.n3xu5.art/upstream/gh/callback")
                    && verifier_ok;
                return Ok(if ok {
                    Answer {
                        status: 200,
                        body: json!({ "access_token": GH_TOKEN, "token_type": "bearer" }),
                    }
                } else {
                    Answer {
                        status: 200,
                        body: json!({ "error": "bad_verification_code" }),
                    }
                });
            }
            let app = self.up.lock().unwrap().clone().ok_or("no route")?;
            let basic = self.swap_basic.lock().unwrap().clone().or(basic);
            let (status, body) = call(app, "POST", url, basic, Some(form)).await?;
            Ok(Answer { status, body })
        })
    }
}

static SEEDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The shared seed with room for a flow's sign-ins, and these extra OIDC clients.
fn seed_file(extra_clients: Value) -> std::path::PathBuf {
    let mut seed: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    seed["rate_limits"]["RL_AUTH"]["limit"] = 1000.into();
    if let Value::Array(extra) = extra_clients {
        seed["oidc_clients"].as_array_mut().unwrap().extend(extra);
    }
    let p = dir().join(format!(
        "seed-{}-{}.json",
        std::process::id(),
        SEEDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&p, seed.to_string()).unwrap();
    p
}

fn basic(id: &str, secret: &str) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", enc(id), enc(secret)))
    )
}

struct Flow {
    /// The browser at n3xu5 (`sso.n3xu5.art`), and n3xu5.
    c: Client,
    state: AppState,
    /// The same browser at the provider, signed in there as carol.
    up: Client,
    up_state: AppState,
    stand: Arc<Stand>,
}

async fn flow() -> Flow {
    flow_with("", "").await
}

/// [`flow`], with more of n3xu5's config: `top` as top-level keys, `extra` as tables (such as
/// `[join]`).
async fn flow_with(top: &str, extra: &str) -> Flow {
    let up_seed = seed_file(json!([
        { "client_id": "client-peer", "secret": PEER_SECRET, "redirects": [PEER_CB],
          "label": "n3xu5 downstream", "first_party": true },
        { "client_id": "client-peer2", "secret": PEER2_SECRET, "redirects": [PEER_CB],
          "label": "another site", "first_party": true },
    ]));
    let up_state = AppState::build(
        Config::from_toml(&format!(
            r#"
            listen = "127.0.0.1:0"
            static_dir = "{ROOT}/static"
            test_mode = true
            seed = "{}"
            [[tenant]]
            domain = "{UP}"
            kind = "idp"
            "#,
            up_seed.display()
        ))
        .unwrap(),
    )
    .await
    .unwrap();
    let n = SEEDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let peer = secret_file(&format!("flow-peer-{pid}-{n}"), PEER_SECRET);
    let gh = secret_file(&format!("flow-gh-{pid}-{n}"), GH_SECRET);
    let seed = seed_file(json!([]));
    let state = AppState::build(
        Config::from_toml(&format!(
            r#"
            listen = "127.0.0.1:0"
            static_dir = "{ROOT}/static"
            test_mode = true
            seed = "{}"
            {top}
            [[tenant]]
            domain = "{HOST}"
            kind = "idp"
            email_domain = "n3xu5.art"
            {}{}
            {extra}
            "#,
            seed.display(),
            entry("peer", "oidc", Some(UP_ISSUER), &peer, "label = \"Peer\"")
                .replace("label = \"Label peer\"\n", ""),
            entry("gh", "github", None, &gh, "")
        ))
        .unwrap(),
    )
    .await
    .unwrap();
    let stand = Arc::new(Stand::default());
    *stand.up.lock().unwrap() = Some(n3xu5_web::router(up_state.clone()));
    state.use_upstream_net(stand.clone());
    let mut up = Client::on(&up_state);
    up.host = UP.into();
    let r = up.login("carol", "correct-horse-battery").await;
    assert!(r.status.is_redirection(), "{}", r.body);
    Flow {
        c: Client::on(&state),
        state,
        up,
        up_state,
        stand,
    }
}

fn path_of(url: &str) -> String {
    let u = url::Url::parse(url).unwrap();
    match u.query() {
        Some(q) => format!("{}?{q}", u.path()),
        None => u.path().to_string(),
    }
}

fn param(url: &str, k: &str) -> String {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(n, _)| n == k)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| panic!("{k} not in {url}"))
}

impl Flow {
    /// carol's subject at the provider.
    async fn carols_sub(&self) -> String {
        let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'carol'")
            .fetch_one(&self.up_state.db().await)
            .await
            .unwrap();
        id.to_string()
    }

    /// Link `handle` here to `subject` at `issuer`.
    async fn link(&self, handle: &str, provider: &str, issuer: &str, subject: &str) {
        let key = n3xu5_web::upstream::subject_key(self.state.0.seal.label_key(), issuer, subject);
        sqlx::query(
            "INSERT INTO upstream_links (user_id, provider, subject_key)
             VALUES ((SELECT id FROM users WHERE handle = ?), ?, ?)",
        )
        .bind(handle)
        .bind(provider)
        .bind(key)
        .execute(&self.state.db().await)
        .await
        .unwrap();
    }

    async fn link_carol(&self, handle: &str) {
        let sub = self.carols_sub().await;
        self.link(handle, "peer", UP_ISSUER, &sub).await;
    }

    /// Start at n3xu5, sign in at the provider; the callback address the provider sends back.
    async fn sign_in_at_provider(&mut self, return_to: &str) -> String {
        let start = self
            .c
            .get(&format!(
                "/upstream/peer/start?return_to={}",
                enc(return_to)
            ))
            .await;
        assert_eq!(start.status, StatusCode::SEE_OTHER, "{}", start.body);
        let at_provider = start.location.unwrap();
        assert!(
            at_provider.starts_with("https://up.test/oidc/authorize?"),
            "{at_provider}"
        );
        let back = self.up.get(&path_of(&at_provider)).await;
        let back = back.next().unwrap_or_else(|| panic!("{}", back.body));
        assert!(back.starts_with(PEER_CB), "{back}");
        back
    }

    async fn session(&self, handle: &str) -> Option<(String, String)> {
        sqlx::query_as(
            "SELECT stage, first_factor FROM idp_sessions
              WHERE user_id = (SELECT id FROM users WHERE handle = ?) ORDER BY rowid DESC",
        )
        .bind(handle)
        .fetch_optional(&self.state.db().await)
        .await
        .unwrap()
    }
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Logs {
    type Writer = Logs;
    fn make_writer(&'a self) -> Logs {
        self.clone()
    }
}

impl Logs {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

#[tokio::test]
async fn a_linked_account_signs_in_through_an_oidc_provider_and_its_id_token_says_fed() {
    let logs = Logs::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_writer(logs.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .finish(),
    );
    let mut f = flow().await;
    f.link_carol("carol").await;

    // An app sends the browser to n3xu5 to sign in.
    let p_verifier = b64u(&[9u8; 32]);
    let challenge = b64u(&Sha256::digest(p_verifier.as_bytes()));
    let authorize = format!(
        "/oidc/authorize?response_type=code&client_id=mail&redirect_uri={}&scope=openid&state=app-st&nonce=app-n&code_challenge={challenge}&code_challenge_method=S256",
        enc(MAIL_CB)
    );
    let login = f.c.get(&authorize).await.location.unwrap();
    let page = f.c.get(&login).await;
    let return_to = cap(&page.body, r#"name="return_to" value="([^"]+)""#);

    let back = f.sign_in_at_provider(&return_to).await;
    let code_at_provider = param(&back, "code");
    let done = f.c.get(&path_of(&back)).await;
    assert_eq!(
        done.next().as_deref(),
        Some(return_to.as_str()),
        "back to the app's sign-in: {}",
        done.body
    );
    assert_eq!(
        f.session("carol").await,
        Some(("full".into(), "fed".into()))
    );
    assert_eq!(
        f.c.jar.get("n3xu5_upstream").map(String::as_str),
        Some(""),
        "the pending cookie is cleared"
    );
    let used: Option<i64> = sqlx::query_scalar("SELECT last_used_at FROM upstream_links")
        .fetch_one(&f.state.db().await)
        .await
        .unwrap();
    assert!(used.is_some(), "the link's last use is recorded");

    // The app's code, and the ID token n3xu5 then issues.
    let to = f.c.get(&return_to).await.next().unwrap();
    let app_code = param(&to, "code");
    let form = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&code_verifier={p_verifier}",
        enc(&app_code),
        enc(MAIL_CB)
    );
    let app = n3xu5_web::router(f.state.clone());
    let (status, tok) = call(
        app,
        "POST",
        "https://sso.n3xu5.art/oidc/token",
        Some(basic("mail", MAIL_SECRET)),
        Some(form),
    )
    .await
    .unwrap();
    assert_eq!(status, 200, "{tok}");
    let id_token = tok["id_token"].as_str().unwrap();
    let payload = id_token.split('.').nth(1).unwrap();
    let claims: Value = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(claims["amr"], json!(["fed"]));

    // Nothing the provider handed back is in a log line or a page.
    let text = logs.text();
    assert!(text.contains("upstream sign-in"), "the sign-in is logged");
    for secret in [code_at_provider.as_str(), PEER_SECRET, "eyJ"] {
        assert!(!text.contains(secret), "{secret} is in the log");
        assert!(!done.body.contains(secret), "{secret} is in the page");
    }
}

#[tokio::test]
async fn a_second_factor_still_comes_next_and_crew_without_one_get_enrol_only() {
    let mut f = flow().await;
    // carol with an authenticator app: the provider is only the first factor.
    f.link_carol("carol").await;
    f.c.login("carol", "correct-horse-battery").await;
    f.c.enrol_totp().await;
    f.c.post("/logout", &[]).await;
    let back = f.sign_in_at_provider("").await;
    let r = f.c.get(&path_of(&back)).await;
    assert_eq!(r.location.as_deref(), Some("/verify"), "{}", r.body);
    assert_eq!(
        f.session("carol").await,
        Some(("second_factor".into(), "fed".into()))
    );

    // dana is crew with no factor: enrol-only, as after a password.
    let mut f = flow().await;
    f.link_carol("dana").await;
    let back = f.sign_in_at_provider("").await;
    f.c.get(&path_of(&back)).await;
    assert_eq!(
        f.session("dana").await,
        Some(("enroll".into(), "fed".into()))
    );
    assert!(f.c.get("/").await.body.contains("second factor"));
}

#[tokio::test]
async fn an_unlinked_subject_gets_a_page_that_names_nobody() {
    let mut f = flow().await;
    let back = f.sign_in_at_provider("").await;
    let r = f.c.get(&path_of(&back)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body
            .contains("This Peer account isn't linked to a n3xu5 account.")
    );
    let main = r.body.split("<main").nth(1).unwrap();
    for handle in ["alice", "bob", "carol", "dana", "root"] {
        assert!(!main.contains(handle), "{handle} is named");
    }
    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM idp_sessions")
        .fetch_one(&f.state.db().await)
        .await
        .unwrap();
    assert_eq!(sessions, 0);
}

#[tokio::test]
async fn only_the_browser_that_started_it_finishes_it_once_in_time() {
    let mut f = flow().await;
    f.link_carol("carol").await;
    let refused = |r: &Res| {
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
        assert!(
            r.body.contains("wasn't started in this browser"),
            "{}",
            r.body
        );
    };

    // Another browser (no cookie, then a wrong one).
    let back = f.sign_in_at_provider("").await;
    let mut other = Client::on(&f.state);
    refused(&other.get(&path_of(&back)).await);
    other
        .jar
        .insert("n3xu5_upstream".into(), "someone-elses-state".into());
    refused(&other.get(&path_of(&back)).await);

    // Used once: the right browser finishes it, and the same answer can't sign in again.
    let cookie = f.c.jar["n3xu5_upstream"].clone();
    assert_eq!(f.c.get(&path_of(&back)).await.status, StatusCode::SEE_OTHER);
    f.c.post("/logout", &[]).await;
    f.c.jar.insert("n3xu5_upstream".into(), cookie);
    refused(&f.c.get(&path_of(&back)).await);

    // Expired.
    let back = f.sign_in_at_provider("").await;
    sqlx::query("UPDATE upstream_logins SET expires_at = 0")
        .execute(&f.state.db().await)
        .await
        .unwrap();
    refused(&f.c.get(&path_of(&back)).await);

    // Started for one provider, answered at another's callback.
    let back = f.sign_in_at_provider("").await;
    let r =
        f.c.get(&path_of(&back).replace("/upstream/peer/", "/upstream/gh/"))
            .await;
    refused(&r);
}

#[tokio::test]
async fn a_wrong_nonce_issuer_or_audience_is_refused() {
    let mut f = flow().await;
    f.link_carol("carol").await;

    // The nonce n3xu5 remembered isn't the one in the ID token.
    let back = f.sign_in_at_provider("").await;
    sqlx::query("UPDATE upstream_logins SET nonce = 'not-the-one-sent'")
        .execute(&f.state.db().await)
        .await
        .unwrap();
    let r = f.c.get(&path_of(&back)).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("couldn't be checked"), "{}", r.body);

    // The answer names another issuer.
    let back = f.sign_in_at_provider("").await;
    let wrong = path_of(&back).replace(&enc(UP_ISSUER), &enc("https://evil.test"));
    assert_ne!(wrong, path_of(&back));
    let r = f.c.get(&wrong).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("wrong place"), "{}", r.body);

    // The ID token was issued to another client: its audience isn't n3xu5's client id.
    let start = f.c.get("/upstream/peer/start").await.location.unwrap();
    let as_peer2 = path_of(&start).replace("client_id=client-peer&", "client_id=client-peer2&");
    let back = f.up.get(&as_peer2).await.next().unwrap();
    *f.stand.swap_basic.lock().unwrap() = Some(basic("client-peer2", PEER2_SECRET));
    let r = f.c.get(&path_of(&back)).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("couldn't be checked"), "{}", r.body);

    assert_eq!(f.session("carol").await, None, "nobody was signed in");
}

#[tokio::test]
async fn a_disabled_account_is_not_signed_in() {
    let mut f = flow().await;
    f.link_carol("carol").await;
    sqlx::query("UPDATE users SET disabled = 1 WHERE handle = 'carol'")
        .execute(&f.state.db().await)
        .await
        .unwrap();
    let back = f.sign_in_at_provider("").await;
    let r = f.c.get(&path_of(&back)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(f.session("carol").await, None);
}

#[tokio::test]
async fn github_signs_in_by_numeric_id_and_never_logs_the_token() {
    let logs = Logs::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_writer(logs.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .finish(),
    );
    let mut f = flow().await;
    f.link(
        "bob",
        "gh",
        n3xu5_web::upstream::GITHUB_ISSUER,
        &GH_ID.to_string(),
    )
    .await;
    let start = f.c.get("/upstream/gh/start").await;
    let at_github = start.location.unwrap();
    assert!(
        at_github.starts_with("https://github.com/login/oauth/authorize?"),
        "{at_github}"
    );
    assert_eq!(param(&at_github, "client_id"), "client-gh");
    assert_eq!(param(&at_github, "code_challenge_method"), "S256");
    *f.stand.gh_challenge.lock().unwrap() = param(&at_github, "code_challenge");
    let st = param(&at_github, "state");
    let r =
        f.c.get(&format!(
            "/upstream/gh/callback?code={GH_CODE}&state={}",
            enc(&st)
        ))
        .await;
    assert_eq!(r.location.as_deref(), Some("/"), "{}", r.body);
    assert_eq!(f.session("bob").await, Some(("full".into(), "fed".into())));

    // A wrong code: GitHub says no, and nobody else is signed in.
    let at_github = f.c.get("/upstream/gh/start").await.location.unwrap();
    *f.stand.gh_challenge.lock().unwrap() = param(&at_github, "code_challenge");
    let r =
        f.c.get(&format!(
            "/upstream/gh/callback?code=wrong&state={}",
            enc(&param(&at_github, "state"))
        ))
        .await;
    assert_eq!(r.status, StatusCode::BAD_GATEWAY, "{}", r.body);

    let text = logs.text();
    for secret in [
        GH_CODE,
        GH_TOKEN,
        GH_SECRET,
        &GH_ID.to_string(),
        st.as_str(),
    ] {
        assert!(!text.contains(secret), "{secret} is in the log");
    }
}

// ── RS-127: making an account through a provider ─────────────────────────────────────────

const OPEN: &str = "[join]\nopen = true\n";

impl Flow {
    /// An unlinked sign-in at the provider, landing on the unlinked page.
    async fn unlinked(&mut self, return_to: &str) -> Res {
        let back = self.sign_in_at_provider(return_to).await;
        let r = self.c.get(&path_of(&back)).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        r
    }

    async fn join(&mut self, handle: &str) -> Res {
        self.c.post("/upstream/join", &[("handle", handle)]).await
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.state.db().await)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_new_account_is_made_through_a_provider_linked_and_signed_in() {
    let mut f = flow_with("", OPEN).await;
    let page = f.unlinked("").await;
    assert!(
        page.body.contains(r#"href="/upstream/join""#),
        "{}",
        page.body
    );

    let form = f.c.get("/upstream/join").await;
    assert_eq!(form.status, StatusCode::OK, "{}", form.body);
    assert!(!form.body.contains("type=\"password\""), "{}", form.body);
    // Nothing from the provider is filled in: carol's handle there isn't offered here.
    assert!(!form.body.contains("carol"), "{}", form.body);

    let r = f.join("newbie").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("Welcome, newbie"), "{}", r.body);
    assert!(r.body.contains("Your other devices"), "{}", r.body);
    let (pass_hash, salt, v, open): (String, Option<String>, i64, i64) = sqlx::query_as(
        "SELECT pass_hash, auth_salt, auth_v, joined_open FROM users WHERE handle = 'newbie'",
    )
    .fetch_one(&f.state.db().await)
    .await
    .unwrap();
    assert_eq!((pass_hash.as_str(), salt, v, open), ("!", None, 1, 1));
    assert_eq!(
        f.session("newbie").await,
        Some(("full".into(), "fed".into()))
    );
    assert_eq!(
        f.c.jar.get("n3xu5_upstream").map(String::as_str),
        Some(""),
        "the hold's cookie is cleared"
    );
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_logins").await, 0);

    // The link works: the next sign-in at the provider lands in the new account.
    f.c.post("/logout", &[]).await;
    let back = f.sign_in_at_provider("").await;
    let done = f.c.get(&path_of(&back)).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    assert_eq!(
        f.session("newbie").await,
        Some(("full".into(), "fed".into()))
    );
    assert_eq!(
        f.count("SELECT COUNT(*) FROM upstream_links WHERE last_used_at IS NOT NULL")
            .await,
        1
    );
}

#[tokio::test]
async fn a_join_started_by_an_app_continues_to_the_app() {
    let mut f = flow_with("", OPEN).await;
    let return_to = "/oidc/authorize?response_type=code&client_id=mail&scope=openid";
    f.unlinked(return_to).await;
    let r = f.join("newbie").await;
    assert!(r.body.contains("Welcome, newbie"), "{}", r.body);
    let href = cap(&r.body, r#"<a href="([^"]+)">Continue</a>"#);
    assert_eq!(href.replace("&amp;", "&"), return_to);
}

#[tokio::test]
async fn with_open_sign_up_off_the_choice_is_hidden_and_the_post_refused() {
    let mut f = flow().await;
    let page = f.unlinked("").await;
    assert!(!page.body.contains("/upstream/join"), "{}", page.body);
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_logins").await, 0);
    assert_eq!(
        f.c.get("/upstream/join").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(f.join("newbie").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM users WHERE handle = 'newbie'")
            .await,
        0
    );
}

#[tokio::test]
async fn the_per_hour_cap_applies_and_the_hold_survives_a_refusal() {
    let mut f = flow_with("", "[join]\nopen = true\nopen_per_hour = 1\n").await;
    f.unlinked("").await;
    sqlx::query("UPDATE users SET joined_open = 1, created_at = unixepoch() WHERE handle = 'bob'")
        .execute(&f.state.db().await)
        .await
        .unwrap();
    let r = f.join("newbie").await;
    assert!(r.body.contains("lots of people are joining"), "{}", r.body);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM users WHERE handle = 'newbie'")
            .await,
        0
    );
    // A bad or taken handle gets the form back, and the same hold still works.
    assert!(f.join("x").await.body.contains("handle: 2-32 chars"));
    sqlx::query("UPDATE users SET joined_open = 0 WHERE handle = 'bob'")
        .execute(&f.state.db().await)
        .await
        .unwrap();
    assert!(f.join("bob").await.body.contains("handle taken"));
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
}

#[tokio::test]
async fn an_expired_or_missing_hold_is_refused() {
    let mut f = flow_with("", OPEN).await;
    f.unlinked("").await;
    sqlx::query("UPDATE upstream_logins SET expires_at = unixepoch() - 1")
        .execute(&f.state.db().await)
        .await
        .unwrap();
    for r in [f.c.get("/upstream/join").await, f.join("newbie").await] {
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
        assert!(r.body.contains("fifteen minutes"), "{}", r.body);
    }
    // Another browser, with no hold of its own.
    let mut other = Client::on(&f.state);
    let r = other.post("/upstream/join", &[("handle", "newbie")]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM users WHERE handle = 'newbie'")
            .await,
        0
    );
}

#[tokio::test]
async fn a_hold_is_never_taken_as_a_sign_in_in_flight() {
    let mut f = flow_with("", OPEN).await;
    f.unlinked("").await;
    let hold = f.c.jar["n3xu5_upstream"].clone();
    let r =
        f.c.get(&format!("/upstream/peer/callback?state={hold}&code=x"))
            .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    // Still there for the join.
    f.c.jar.insert("n3xu5_upstream".into(), hold);
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
}

#[tokio::test]
async fn the_salt_answer_for_an_account_with_no_password_is_nobodys() {
    let mut f = flow_with("password_split = true", OPEN).await;
    f.unlinked("").await;
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
    let ask = |handle: &str| {
        let state = f.state.clone();
        let handle = handle.to_string();
        async move {
            let mut c = Client::on(&state);
            c.send(
                Request::builder()
                    .method("POST")
                    .uri("/login/salt")
                    .header("content-type", "application/json")
                    .header("origin", format!("https://{HOST}")),
                Body::from(json!({ "handle": handle }).to_string()),
            )
            .await
        }
    };
    let new = ask("newbie").await;
    assert_eq!(new.status, StatusCode::OK, "{}", new.body);
    let fake: Value = serde_json::from_str(&new.body).unwrap();
    assert_eq!(fake["v"], 1);
    assert_eq!(fake["salt"].as_str().unwrap().len(), 24);
    // The same shape as for a handle nobody has; and stable, as a made-up salt is.
    let nobody: Value = serde_json::from_str(&ask("nobody-here").await.body).unwrap();
    assert_eq!(nobody["v"], 1);
    assert_ne!(nobody["salt"], fake["salt"]);
    let again: Value = serde_json::from_str(&ask("newbie").await.body).unwrap();
    assert_eq!(again, fake);
}

#[tokio::test]
async fn a_second_join_with_the_same_subject_is_refused() {
    let mut f = flow_with("", OPEN).await;
    // Two tabs: two holds for the same subject, each behind its own cookie.
    f.unlinked("").await;
    let first = f.c.jar["n3xu5_upstream"].clone();
    f.unlinked("").await;
    let second = f.c.jar["n3xu5_upstream"].clone();
    assert_ne!(first, second);
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
    f.c.jar.insert("n3xu5_upstream".into(), first);
    let r = f.join("another").await;
    assert!(
        r.body.contains("linked to a n3xu5 account meanwhile"),
        "{}",
        r.body
    );
    assert!(!r.body.contains("newbie"), "{}", r.body);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM users WHERE handle = 'another'")
            .await,
        0
    );
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_links").await, 1);
}

// ── RS-128: linking, unlinking, buttons, a first password, orphans ───────────────────────

impl Flow {
    /// From the security page: link the provider, through to the callback's answer.
    async fn link_from_security_page(&mut self) -> Res {
        let r = self.c.post("/upstream/peer/link", &[]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
        let at_provider = r.location.unwrap();
        assert!(
            at_provider.starts_with("https://up.test/oidc/authorize?"),
            "{at_provider}"
        );
        let back = self.up.get(&path_of(&at_provider)).await;
        let back = back.next().unwrap_or_else(|| panic!("{}", back.body));
        self.c.get(&path_of(&back)).await
    }

    async fn stale(&self) {
        sqlx::query("UPDATE idp_sessions SET auth_time = auth_time - 700")
            .execute(&self.state.db().await)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn link_and_unlink_from_the_security_page() {
    let mut f = flow().await;
    assert!(
        f.c.login("carol", "correct-horse-battery")
            .await
            .status
            .is_redirection()
    );
    let home = f.c.get("/").await;
    assert!(home.body.contains("Link Peer"), "{}", home.body);

    let r = f.link_from_security_page().await;
    assert_eq!(r.location.as_deref(), Some("/"), "{}", r.body);
    let home = f.c.get("/").await;
    assert!(home.body.contains("<b>Peer</b>: linked "), "{}", home.body);
    assert!(
        home.body
            .contains("unless you add a passkey or an app code")
    );
    assert!(!home.body.contains("Link Peer"));
    assert!(
        home.body.contains("Link GitHub") || home.body.contains("Link Label gh"),
        "{}",
        home.body
    );

    // The link signs carol in.
    f.c.post("/logout", &[]).await;
    let back = f.sign_in_at_provider("").await;
    assert_eq!(f.c.get(&path_of(&back)).await.status, StatusCode::SEE_OTHER);
    assert_eq!(
        f.session("carol").await,
        Some(("full".into(), "fed".into()))
    );

    // Unlinked: carol still has her password.
    let id: i64 = f.count("SELECT id FROM upstream_links").await;
    let r = f.c.post(&format!("/upstream/links/{id}/delete"), &[]).await;
    assert_eq!(r.location.as_deref(), Some("/"), "{}", r.body);
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_links").await, 0);
}

#[tokio::test]
async fn linking_a_subject_already_linked_elsewhere_names_nobody() {
    let mut f = flow().await;
    f.link_carol("bob").await;
    assert!(
        f.c.login("carol", "correct-horse-battery")
            .await
            .status
            .is_redirection()
    );
    let r = f.link_from_security_page().await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(
        r.body.contains("already linked to another n3xu5 account"),
        "{}",
        r.body
    );
    let main = r.body.split("<main").nth(1).unwrap_or(&r.body);
    assert!(!main.contains("bob"), "{}", r.body);
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_links").await, 1);
}

#[tokio::test]
async fn someone_elses_link_and_a_missing_one_are_not_found() {
    let mut f = flow().await;
    f.link_carol("bob").await;
    let id: i64 = f.count("SELECT id FROM upstream_links").await;
    assert!(
        f.c.login("carol", "correct-horse-battery")
            .await
            .status
            .is_redirection()
    );
    let r = f.c.post(&format!("/upstream/links/{id}/delete"), &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_links").await, 1);
}

#[tokio::test]
async fn unlinking_the_last_way_in_is_refused() {
    let mut f = flow_with("", OPEN).await;
    f.unlinked("").await;
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
    let home = f.c.get("/").await;
    assert!(home.body.contains("Add a n3xu5 password"), "{}", home.body);
    let id: i64 = f.count("SELECT id FROM upstream_links").await;
    let r = f.c.post(&format!("/upstream/links/{id}/delete"), &[]).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(
        r.body.contains("Add a password or another sign-in first"),
        "{}",
        r.body
    );
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_links").await, 1);
}

#[tokio::test]
async fn a_stale_sign_in_is_asked_to_sign_in_again_to_link_or_add_a_first_password() {
    let mut f = flow_with("", OPEN).await;
    assert!(
        f.c.login("carol", "correct-horse-battery")
            .await
            .status
            .is_redirection()
    );
    f.stale().await;
    let r = f.c.post("/upstream/peer/link", &[]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    assert!(r.body.contains("Sign in again first"), "{}", r.body);
    assert_eq!(f.count("SELECT COUNT(*) FROM upstream_logins").await, 0);

    f.c.post("/logout", &[]).await;
    f.unlinked("").await;
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
    f.stale().await;
    assert_eq!(f.c.get("/password").await.status, StatusCode::FORBIDDEN);
    let r =
        f.c.post(
            "/password",
            &[
                ("next", "a-first-password-for-newbie"),
                ("confirm", "a-first-password-for-newbie"),
            ],
        )
        .await;
    assert!(r.body.contains("Sign in again first"), "{}", r.body);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM users WHERE handle = 'newbie' AND pass_hash = '!'")
            .await,
        1
    );
}

#[tokio::test]
async fn a_first_password_needs_no_old_one_and_then_signs_in() {
    let mut f = flow_with("", OPEN).await;
    f.unlinked("").await;
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
    let page = f.c.get("/password").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("Add a password"), "{}", page.body);
    assert!(!page.body.contains("name=\"current\""), "{}", page.body);
    let pw = "a-first-password-for-newbie";
    let r =
        f.c.post("/password", &[("next", pw), ("confirm", pw)])
            .await;
    assert!(r.body.contains("Password changed"), "{}", r.body);
    // Now the link can go, and the password signs in.
    let id: i64 = f.count("SELECT id FROM upstream_links").await;
    let r = f.c.post(&format!("/upstream/links/{id}/delete"), &[]).await;
    assert_eq!(r.location.as_deref(), Some("/"), "{}", r.body);
    f.c.post("/logout", &[]).await;
    assert!(f.c.login("newbie", pw).await.status.is_redirection());
    assert_eq!(
        f.session("newbie").await,
        Some(("full".into(), "pwd".into()))
    );
}

#[tokio::test]
async fn the_sign_in_page_offers_each_provider_as_a_plain_link() {
    let mut f = flow().await;
    let r = f.c.get("/login").await;
    assert!(
        r.body.contains(r#"href="/upstream/peer/start""#),
        "{}",
        r.body
    );
    assert!(
        r.body.contains(r#"href="/upstream/gh/start""#),
        "{}",
        r.body
    );
    let return_to = "/oidc/authorize?response_type=code&client_id=mail";
    let r =
        f.c.get(&format!("/login?return_to={}", enc(return_to)))
            .await;
    assert!(
        r.body.replace("&amp;", "&").contains(&format!(
            "/upstream/peer/start?return_to={}",
            url::form_urlencoded::byte_serialize(return_to.as_bytes()).collect::<String>()
        )),
        "{}",
        r.body
    );
    // None configured: none offered.
    let (mut c, _) = Client::new().await;
    assert!(!c.get("/login").await.body.contains("/upstream/"));
}

#[tokio::test]
async fn orphans_are_the_accounts_a_provider_alone_lets_in() {
    let mut f = flow_with("", OPEN).await;
    f.unlinked("").await;
    assert!(f.join("newbie").await.body.contains("Welcome, newbie"));
    // carol has a password, so her GitHub link doesn't make her an orphan.
    f.link("carol", "gh", n3xu5_web::upstream::GITHUB_ISSUER, "1")
        .await;
    let db = f.state.db().await;
    assert_eq!(
        n3xu5_web::upstream::orphans(&db, "peer").await.unwrap(),
        ["newbie"]
    );
    assert!(
        n3xu5_web::upstream::orphans(&db, "gh")
            .await
            .unwrap()
            .is_empty()
    );
    // A second link means two ways in.
    f.link("newbie", "gh", n3xu5_web::upstream::GITHUB_ISSUER, "2")
        .await;
    assert!(
        n3xu5_web::upstream::orphans(&db, "peer")
            .await
            .unwrap()
            .is_empty()
    ); // No orphans for gh, but two accounts linked; a mistyped id has none at all.
    assert_eq!(n3xu5_web::upstream::links(&db, "gh").await.unwrap(), 2);
    assert_eq!(n3xu5_web::upstream::links(&db, "githb").await.unwrap(), 0);
}
