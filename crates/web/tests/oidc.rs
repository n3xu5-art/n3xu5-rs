//! RS-35 core through the real router: the authorization code + PKCE flow at the IdP, from an
//! RP's redirect through sign-in (and any second factor) to a verified ID token, and the
//! guards: nothing redirects before the client and redirect_uri are trusted, codes are
//! single-use even when redemption fails, consent for outside clients, public clients with
//! loopback redirects, `require_scope`, and 503 without a signing key. Clients come from
//! `scenarios/seed.json`.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use common::*;
use n3xu5_auth::totp;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const ISS: &str = "https://sso.n3xu5.art";
const MAIL_CB: &str = "https://n3xu5.art/mail/callback";
const MAIL_SECRET: &str = "mail-client-secret-0123456789";
const ZINES_CB: &str = "https://zines.example/callback";
const ZINES_SECRET: &str = "zines-client-secret-0123456789";

fn b64u(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}
fn unb64u(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .unwrap()
}

struct Pkce {
    verifier: String,
    challenge: String,
}

fn pkce() -> Pkce {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).unwrap();
    let verifier = b64u(&b);
    let challenge = b64u(&Sha256::digest(verifier.as_bytes()));
    Pkce {
        verifier,
        challenge,
    }
}

fn authorize_url(client_id: &str, redirect: &str, scope: &str, challenge: Option<&str>) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("scope", scope)
        .append_pair("state", "st-123")
        .append_pair("nonce", "n-456");
    if let Some(c) = challenge {
        q.append_pair("code_challenge", c)
            .append_pair("code_challenge_method", "S256");
    }
    format!("/oidc/authorize?{}", q.finish())
}

/// The query of a redirect to the RP as (key, value) pairs.
fn query(location: &str) -> std::collections::BTreeMap<String, String> {
    let u = url::Url::parse(location).unwrap();
    u.query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

impl Client {
    /// Redeem a code at the token endpoint. `basic`: send the secret with HTTP Basic.
    async fn token(
        &mut self,
        client_id: &str,
        secret: Option<&str>,
        basic: bool,
        fields: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut form: Vec<(String, String)> = fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut req = Request::post("/oidc/token")
            .header("content-type", "application/x-www-form-urlencoded");
        match (secret, basic) {
            (Some(s), true) => {
                let raw = format!("{}:{}", enc(client_id), enc(s));
                req = req.header(
                    "authorization",
                    format!(
                        "Basic {}",
                        base64::engine::general_purpose::STANDARD.encode(raw)
                    ),
                );
            }
            (Some(s), false) => {
                form.push(("client_id".into(), client_id.into()));
                form.push(("client_secret".into(), s.into()));
            }
            (None, _) => form.push(("client_id".into(), client_id.into())),
        }
        let body: Vec<String> = form
            .iter()
            .map(|(k, v)| format!("{k}={}", enc(v)))
            .collect();
        let r = self.send(req, Body::from(body.join("&"))).await;
        assert_eq!(
            r.headers.get("cache-control").map(|v| v.to_str().unwrap()),
            Some("no-store")
        );
        (r.status, serde_json::from_str(&r.body).unwrap())
    }

    /// Follow `/oidc/authorize` for a signed-in member to the RP's callback; returns its query.
    async fn code_for(&mut self, url: &str) -> std::collections::BTreeMap<String, String> {
        let r = self.get(url).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
        query(r.location.as_deref().unwrap())
    }
}

/// Verify an ES256 ID token against the IdP's own JWKS; returns its claims.
async fn verify_id_token(c: &mut Client, jwt: &str) -> Value {
    let jwks: Value = serde_json::from_str(&c.get("/oidc/jwks.json").await.body).unwrap();
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header: Value = serde_json::from_slice(&unb64u(parts[0])).unwrap();
    assert_eq!(header["alg"], "ES256");
    let key = jwks["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["kid"] == header["kid"])
        .expect("kid is in the JWKS");
    let mut sec1 = vec![4u8];
    sec1.extend(unb64u(key["x"].as_str().unwrap()));
    sec1.extend(unb64u(key["y"].as_str().unwrap()));
    let vk = VerifyingKey::from_sec1_bytes(&sec1).unwrap();
    let sig = Signature::from_slice(&unb64u(parts[2])).unwrap();
    vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
        .expect("signature verifies");
    serde_json::from_slice(&unb64u(parts[1])).unwrap()
}

#[tokio::test]
async fn code_flow_from_rp_redirect_to_verified_id_token() {
    let (mut c, _) = Client::new().await;
    let p = pkce();
    let url = authorize_url("mail", MAIL_CB, "openid profile email", Some(&p.challenge));

    // Not signed in: off to the IdP's own login page, which says who's asking.
    let r = c.get(&url).await;
    let login = r.location.clone().unwrap();
    assert!(login.starts_with("/login?return_to="), "{login}");
    let page = c.get(&login).await;
    assert!(
        page.body.contains("<b>n3xu5 mail</b> wants you to sign in"),
        "{}",
        page.body
    );
    let return_to = cap(&page.body, r#"name="return_to" value="([^"]+)""#);
    assert!(return_to.starts_with("/oidc/authorize?"));

    let l = c
        .post(
            "/login",
            &[
                ("handle", "carol"),
                ("password", "correct-horse-battery"),
                ("return_to", &return_to),
            ],
        )
        .await;
    assert_eq!(l.next().as_deref(), Some(return_to.as_str()));

    // Signed in, first-party client: straight back to the RP with a code.
    let back = c.get(&return_to).await;
    let to = back.location.unwrap();
    assert!(to.starts_with(MAIL_CB), "{to}");
    let q = query(&to);
    assert_eq!(q["state"], "st-123");
    assert_eq!(q["iss"], ISS);
    let code = q["code"].clone();

    let (status, tok) = c
        .token(
            "mail",
            Some(MAIL_SECRET),
            true,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", MAIL_CB),
                ("code_verifier", &p.verifier),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{tok}");
    assert_eq!(tok["token_type"], "Bearer");
    assert_eq!(tok["expires_in"], 3600);
    assert_eq!(tok["scope"], "openid profile email");
    let claims = verify_id_token(&mut c, tok["id_token"].as_str().unwrap()).await;
    assert_eq!(claims["iss"], ISS);
    assert_eq!(claims["aud"], "mail");
    assert_eq!(claims["nonce"], "n-456");
    assert_eq!(claims["preferred_username"], "carol");
    assert_eq!(claims["n3xu5_role"], "user");
    assert_eq!(claims["email"], "carol@n3xu5.art");
    assert_eq!(
        claims["email_verified"], false,
        "derived address, no mailbox"
    );
    assert_eq!(claims["amr"], serde_json::json!(["pwd"]));
    assert!(
        claims["sub"].as_str().unwrap().parse::<i64>().is_ok(),
        "sub is the numeric id"
    );
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        600
    );
    assert!(claims.get("groups").is_none(), "groups not requested");

    // Codes are single-use.
    let (status, again) = c
        .token(
            "mail",
            Some(MAIL_SECRET),
            true,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", MAIL_CB),
                ("code_verifier", &p.verifier),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(again["error"], "invalid_grant");

    // Userinfo with the access token; nothing without it.
    let access = tok["access_token"].as_str().unwrap();
    let ui = c
        .send(
            Request::get("/oidc/userinfo").header("authorization", format!("Bearer {access}")),
            Body::empty(),
        )
        .await;
    let ui: Value = serde_json::from_str(&ui.body).unwrap();
    assert_eq!(ui["sub"], claims["sub"]);
    assert_eq!(ui["preferred_username"], "carol");
    let none = c
        .send(
            Request::get("/oidc/userinfo").header("authorization", "Bearer nope"),
            Body::empty(),
        )
        .await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    assert!(none.headers.contains_key("www-authenticate"));
}

/// `clients/web/oidc-rp.mjs`, the module websites copy, finishing a sign-in with what this
/// server really sends: its discovery document, its keys, its callback and its ID token.
#[tokio::test]
async fn the_website_module_accepts_this_servers_sign_in_and_nothing_altered() {
    let (mut c, _) = Client::new().await;
    let p = pkce();
    let url = authorize_url("mail", MAIL_CB, "openid profile groups", Some(&p.challenge));
    let login = c.get(&url).await.location.unwrap();
    let page = c.get(&login).await;
    let return_to = cap(&page.body, r#"name="return_to" value="([^"]+)""#);
    c.post(
        "/login",
        &[
            ("handle", "carol"),
            ("password", "correct-horse-battery"),
            ("return_to", &return_to),
        ],
    )
    .await;
    let to = c.get(&return_to).await.location.unwrap();
    let callback = to.split_once('?').unwrap().1.to_string();
    let code = query(&to)["code"].clone();
    let (status, token) = c
        .token(
            "mail",
            Some(MAIL_SECRET),
            true,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", MAIL_CB),
                ("code_verifier", &p.verifier),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{token}");
    let discovery: Value =
        serde_json::from_str(&c.get("/.well-known/openid-configuration").await.body).unwrap();
    let jwks: Value = serde_json::from_str(&c.get("/oidc/jwks.json").await.body).unwrap();

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let run = |name: &str, nonce: &str, token: &Value| {
        let args = dir.join(name);
        std::fs::write(
            &args,
            serde_json::json!({
                "issuer": ISS, "clientId": "mail", "redirectUri": MAIL_CB,
                "callback": callback,
                "pending": { "state": "st-123", "nonce": nonce, "verifier": p.verifier },
                "discovery": discovery, "jwks": jwks, "token": token,
            })
            .to_string(),
        )
        .unwrap();
        std::process::Command::new("node")
            .arg("clients/web/oidc-rp-drive.mjs")
            .arg(&args)
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .output()
            .expect("node runs the website module")
    };

    let ok = run("oidc-rp-ok.json", "n-456", &token);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let claims: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(claims["preferred_username"], "carol");
    assert_eq!(claims["n3xu5_role"], "user");
    assert!(claims["sub"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(claims["groups"].is_array());

    // The same token against another nonce, and with one character of its payload changed.
    let other = run("oidc-rp-nonce.json", "not-the-nonce", &token);
    assert!(!other.status.success());
    assert_eq!(String::from_utf8_lossy(&other.stderr).trim(), "bad_token");
    let jwt = token["id_token"].as_str().unwrap();
    let dot = jwt.find('.').unwrap() + 2;
    let flipped = if &jwt[dot..=dot] == "A" { "B" } else { "A" };
    let mut altered = token.clone();
    altered["id_token"] = format!("{}{flipped}{}", &jwt[..dot], &jwt[dot + 1..]).into();
    let bad = run("oidc-rp-altered.json", "n-456", &altered);
    assert!(!bad.status.success());
    assert_eq!(String::from_utf8_lossy(&bad.stderr).trim(), "bad_token");
}

#[tokio::test]
async fn sign_in_with_a_second_factor_returns_to_the_rp() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let (secret, _, _) = c.enrol_totp().await;
    c.post("/logout", &[]).await;

    let p = pkce();
    let url = authorize_url("mail", MAIL_CB, "openid", Some(&p.challenge));
    let login = c.get(&url).await.location.unwrap();
    let page = c.get(&login).await;
    let return_to = cap(&page.body, r#"name="return_to" value="([^"]+)""#);
    let l = c
        .post(
            "/login",
            &[
                ("handle", "carol"),
                ("password", "correct-horse-battery"),
                ("return_to", &return_to),
            ],
        )
        .await;
    assert_eq!(
        l.location.as_deref(),
        Some("/verify"),
        "the factor comes first"
    );
    // Enrolment just used this 30 s step, and the replay guard would refuse it again: forget
    // it, rather than wait for the next step.
    sqlx::query("UPDATE user_factors SET last_used_step = last_used_step - 2")
        .execute(&state.db().await)
        .await
        .unwrap();
    let v = c
        .post("/verify", &[("code", &totp::code_at(&secret, unix_now()))])
        .await;
    assert_eq!(v.next().as_deref(), Some(return_to.as_str()), "{}", v.body);
    let q = c.code_for(&return_to).await;
    let (status, tok) = c
        .token(
            "mail",
            Some(MAIL_SECRET),
            false,
            &[
                ("grant_type", "authorization_code"),
                ("code", &q["code"]),
                ("redirect_uri", MAIL_CB),
                ("code_verifier", &p.verifier),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{tok}");
    let claims = verify_id_token(&mut c, tok["id_token"].as_str().unwrap()).await;
    assert_eq!(claims["amr"], serde_json::json!(["pwd", "mfa", "otp"]));
}

#[tokio::test]
async fn crew_enrol_out_of_the_floor_then_continue_to_the_rp() {
    let (mut c, _) = Client::new().await;
    let p = pkce();
    let url = authorize_url("mail", MAIL_CB, "openid", Some(&p.challenge));
    let login = c.get(&url).await.location.unwrap();
    let return_to = cap(
        &c.get(&login).await.body,
        r#"name="return_to" value="([^"]+)""#,
    );
    c.post(
        "/login",
        &[
            ("handle", "dana"),
            ("password", "dana-crew-passphrase"),
            ("return_to", &return_to),
        ],
    )
    .await;
    // Enrol-only: the RP doesn't get a code yet.
    let r = c.get(&return_to).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    let page = c.get("/factors/totp/new").await;
    let secret =
        totp::secret_from_base32(&cap(&page.body, r"<code>([A-Z2-7]{16,})</code>")).unwrap();
    let factor_id = cap(&page.body, r#"name="factor_id" value="(\d+)""#);
    let codes = c
        .post(
            "/factors/totp/new",
            &[
                ("factor_id", &factor_id),
                ("code", &totp::code_at(&secret, unix_now())),
            ],
        )
        .await;
    let next = cap(
        &codes.body,
        r#"<a href="([^"]+)">I've saved them, continue"#,
    );
    assert_eq!(next, return_to, "continue goes back to the RP's request");
    let q = c.code_for(&next).await;
    assert!(q.contains_key("code"));
}

#[tokio::test]
async fn outside_clients_get_a_consent_page_first() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let p = pkce();
    let url = authorize_url("zines", ZINES_CB, "openid email groups", Some(&p.challenge));
    let consent = c.get(&url).await;
    assert_eq!(consent.status, StatusCode::OK);
    assert!(
        consent.body.contains("Sign in to <em>Forsyth Zines</em>?"),
        "{}",
        consent.body
    );
    assert!(consent.body.contains("your n3xu5 address"));
    assert!(consent.body.contains(ZINES_CB));
    // A crafted GET can't skip it.
    let skip = c.get(&format!("{url}&step=consent")).await;
    assert_eq!(skip.status, StatusCode::OK, "still the consent page");
    assert!(skip.location.is_none());
    // Accepting it, by the form's POST, sends the code.
    let accept = c
        .post(
            "/oidc/authorize",
            &[
                ("step", "consent"),
                ("response_type", "code"),
                ("client_id", "zines"),
                ("redirect_uri", ZINES_CB),
                ("scope", "openid email groups"),
                ("state", "st-123"),
                ("nonce", "n-456"),
                ("code_challenge", &p.challenge),
                ("code_challenge_method", "S256"),
            ],
        )
        .await;
    assert!(
        accept.location.is_none(),
        "after a form POST: a continue page, not a redirect"
    );
    let q = query(&accept.next().unwrap());
    let (status, tok) = c
        .token(
            "zines",
            Some(ZINES_SECRET),
            false,
            &[
                ("grant_type", "authorization_code"),
                ("code", &q["code"]),
                ("redirect_uri", ZINES_CB),
                ("code_verifier", &p.verifier),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{tok}");
    let claims = verify_id_token(&mut c, tok["id_token"].as_str().unwrap()).await;
    assert_eq!(claims["groups"], serde_json::json!(["user"]));
    // A cross-site POST is refused.
    let r = c
        .send(
            Request::post("/oidc/authorize")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", "https://zines.example"),
            Body::from("step=consent&client_id=zines"),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn untrusted_requests_never_redirect_and_trusted_errors_go_back() {
    let (mut c, _) = Client::new().await;
    let p = pkce();
    for (url, status) in [
        (
            authorize_url("nobody", MAIL_CB, "openid", Some(&p.challenge)),
            StatusCode::NOT_FOUND,
        ),
        (
            authorize_url(
                "mail",
                "https://evil.example/cb",
                "openid",
                Some(&p.challenge),
            ),
            StatusCode::BAD_REQUEST,
        ),
        (
            authorize_url(
                "mail",
                &format!("{MAIL_CB}/x"),
                "openid",
                Some(&p.challenge),
            ),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/oidc/authorize?client_id=mail".to_string(),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let r = c.get(&url).await;
        assert_eq!(r.status, status, "{url}");
        assert!(r.location.is_none(), "no redirect for {url}");
    }
    // The redirect_uri is trusted from here: errors go back to it, with state and iss.
    let cases = [
        (
            authorize_url("mail", MAIL_CB, "openid", None),
            "invalid_request",
        ),
        (
            authorize_url("mail", MAIL_CB, "openid", Some("short")),
            "invalid_request",
        ),
        (
            authorize_url("mail", MAIL_CB, "openid", Some(&p.challenge))
                .replace("method=S256", "method=plain"),
            "invalid_request",
        ),
        (
            authorize_url("mail", MAIL_CB, "profile email", Some(&p.challenge)),
            "invalid_scope",
        ),
        (
            authorize_url("mail", MAIL_CB, "openid", Some(&p.challenge))
                .replace("response_type=code", "response_type=token"),
            "unsupported_response_type",
        ),
    ];
    for (url, error) in cases {
        let r = c.get(&url).await;
        let loc = r.location.unwrap_or_else(|| panic!("{url}: {}", r.body));
        assert!(loc.starts_with(MAIL_CB), "{loc}");
        let q = query(&loc);
        assert_eq!(q["error"], error, "{url}");
        assert_eq!(q["state"], "st-123");
        assert_eq!(q["iss"], ISS);
    }
    // return_to only ever points back at /oidc/authorize on this host.
    let page = c
        .get("/login?return_to=https%3A%2F%2Fevil.example%2F")
        .await;
    assert!(!page.body.contains("name=\"return_to\""));
    let l = c
        .post(
            "/login",
            &[
                ("handle", "carol"),
                ("password", "correct-horse-battery"),
                ("return_to", "//evil.example/oidc/authorize?x"),
            ],
        )
        .await;
    assert_eq!(l.location.as_deref(), Some("/"));
}

#[tokio::test]
async fn failed_redemptions_still_burn_the_code() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    async fn fresh(c: &mut Client) -> (String, Pkce) {
        let p = pkce();
        let url = authorize_url("mail", MAIL_CB, "openid", Some(&p.challenge));
        (c.code_for(&url).await["code"].clone(), p)
    }
    let redeem = |code: &str, verifier: &str, redirect: &str| {
        vec![
            ("grant_type".to_string(), "authorization_code".to_string()),
            ("code".to_string(), code.to_string()),
            ("redirect_uri".to_string(), redirect.to_string()),
            ("code_verifier".to_string(), verifier.to_string()),
        ]
    };
    async fn go(c: &mut Client, secret: &str, f: Vec<(String, String)>) -> (StatusCode, Value) {
        let f: Vec<(&str, &str)> = f.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        c.token("mail", Some(secret), true, &f).await
    }

    let (code, p) = fresh(&mut c).await;
    let (s, e) = go(&mut c, "wrong-secret", redeem(&code, &p.verifier, MAIL_CB)).await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client"))
    );
    // A bad client doesn't touch the code; the right client can still redeem it.
    let (s, _) = go(&mut c, MAIL_SECRET, redeem(&code, &p.verifier, MAIL_CB)).await;
    assert_eq!(s, StatusCode::OK);

    let wrong_verifier = pkce().verifier;
    let (code, p) = fresh(&mut c).await;
    let (_, e) = go(&mut c, MAIL_SECRET, redeem(&code, &wrong_verifier, MAIL_CB)).await;
    assert_eq!(e["error"], "invalid_grant");
    let (_, e) = go(&mut c, MAIL_SECRET, redeem(&code, &p.verifier, MAIL_CB)).await;
    assert_eq!(e["error"], "invalid_grant", "burned by the failed attempt");

    let (code, p) = fresh(&mut c).await;
    let (_, e) = go(
        &mut c,
        MAIL_SECRET,
        redeem(&code, &p.verifier, "https://n3xu5.art/other"),
    )
    .await;
    assert_eq!(e["error"], "invalid_grant");

    let (code, p) = fresh(&mut c).await;
    sqlx::query("UPDATE oidc_codes SET expires_at = unixepoch() - 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let (_, e) = go(&mut c, MAIL_SECRET, redeem(&code, &p.verifier, MAIL_CB)).await;
    assert_eq!(e["error"], "invalid_grant", "expired");

    let (code, p) = fresh(&mut c).await;
    let mut twice = redeem(&code, &p.verifier, MAIL_CB);
    twice.push(("code".into(), "other".into()));
    let (s, e) = go(&mut c, MAIL_SECRET, twice).await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_request"))
    );

    let json = c
        .send(
            Request::post("/oidc/token").header("content-type", "application/json"),
            Body::from("{}"),
        )
        .await;
    assert_eq!(json.status, StatusCode::BAD_REQUEST);
    assert!(json.body.contains("form-encoded body required"));

    // A disabled account gets no tokens from a code issued before it was disabled.
    let (code, p) = fresh(&mut c).await;
    sqlx::query("UPDATE users SET disabled = 1 WHERE handle = 'carol'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let (_, e) = go(&mut c, MAIL_SECRET, redeem(&code, &p.verifier, MAIL_CB)).await;
    assert_eq!(e["error"], "invalid_grant");
}

#[tokio::test]
async fn public_clients_use_pkce_and_a_loopback_port_without_a_secret() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let p = pkce();
    let cb = "http://127.0.0.1:51234/callback";
    let consent = c
        .get(&authorize_url(
            "game",
            cb,
            "openid profile",
            Some(&p.challenge),
        ))
        .await;
    assert!(consent.body.contains("A game"), "outside client: consent");
    let accept = c
        .post(
            "/oidc/authorize",
            &[
                ("step", "consent"),
                ("response_type", "code"),
                ("client_id", "game"),
                ("redirect_uri", cb),
                ("scope", "openid profile"),
                ("code_challenge", &p.challenge),
                ("code_challenge_method", "S256"),
            ],
        )
        .await;
    let loc = accept.next().unwrap();
    assert!(loc.starts_with(cb), "{loc}");
    let code = query(&loc)["code"].clone();
    let fields = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", cb),
        ("code_verifier", p.verifier.as_str()),
    ];
    let (s, e) = c.token("game", Some("guessed"), false, &fields).await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client")),
        "a public client never authenticates with a secret"
    );
    let (s, tok) = c.token("game", None, false, &fields).await;
    assert_eq!(s, StatusCode::OK, "{tok}");
    let claims = verify_id_token(&mut c, tok["id_token"].as_str().unwrap()).await;
    assert_eq!(claims["aud"], "game");

    // Without PKCE, or off loopback, it doesn't start.
    let r = c.get(&authorize_url("game", cb, "openid", None)).await;
    assert_eq!(query(&r.location.unwrap())["error"], "invalid_request");
    let r = c
        .get(&authorize_url(
            "game",
            "http://localhost:51234/callback",
            "openid",
            Some(&p.challenge),
        ))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.location.is_none());
    // Even if a public client were registered pkce_optional, PKCE stays required.
    sqlx::query("UPDATE sso_clients SET pkce_optional = 1 WHERE rp_id = 'game'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = c.get(&authorize_url("game", cb, "openid", None)).await;
    assert_eq!(query(&r.location.unwrap())["error"], "invalid_request");
    // And a confidential client can't redeem without its secret.
    let (s, _) = c.token("mail", None, false, &fields).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn require_scope_admits_only_members_holding_the_grant() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let p = pkce();
    let url = authorize_url(
        "crewgit",
        "https://git.example/callback",
        "openid groups",
        Some(&p.challenge),
    );
    let r = c.get(&url).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(
        r.body.contains("isn't authorized for Crew Git"),
        "{}",
        r.body
    );
    sqlx::query(
        "INSERT INTO grants (user_id, scope) SELECT id, 'crew:git' FROM users WHERE handle = 'carol'",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    let q = c.code_for(&url).await;
    let (_, tok) = c
        .token(
            "crewgit",
            Some("crewgit-client-secret-0123456"),
            true,
            &[
                ("grant_type", "authorization_code"),
                ("code", &q["code"]),
                ("redirect_uri", "https://git.example/callback"),
                ("code_verifier", &p.verifier),
            ],
        )
        .await;
    let claims = verify_id_token(&mut c, tok["id_token"].as_str().unwrap()).await;
    assert_eq!(claims["groups"], serde_json::json!(["user", "crew:git"]));
}

#[tokio::test]
async fn pkce_optional_clients_may_skip_it_but_never_half_do_it() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let cb = "https://old.example/callback";
    let secret = "oldapp-client-secret-01234567";
    let consent = c.get(&authorize_url("oldapp", cb, "openid", None)).await;
    assert_eq!(consent.status, StatusCode::OK, "{}", consent.body);
    async fn code_without(c: &mut Client, cb: &str) -> String {
        let r = c
            .post(
                "/oidc/authorize",
                &[
                    ("step", "consent"),
                    ("response_type", "code"),
                    ("client_id", "oldapp"),
                    ("redirect_uri", cb),
                    ("scope", "openid"),
                ],
            )
            .await;
        query(&r.next().unwrap())["code"].clone()
    }
    let code = code_without(&mut c, cb).await;
    let stray = pkce().verifier;
    let (_, e) = c
        .token(
            "oldapp",
            Some(secret),
            true,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", cb),
                ("code_verifier", &stray),
            ],
        )
        .await;
    assert_eq!(e["error"], "invalid_grant", "a stray verifier is refused");
    let code = code_without(&mut c, cb).await;
    let (s, _) = c
        .token(
            "oldapp",
            Some(secret),
            true,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", cb),
            ],
        )
        .await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn a_rotated_secret_authenticates_and_the_old_one_no_longer_does() {
    use n3xu5_web::admin::{ClientChange, set_oidc_client};
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    async fn redeem(c: &mut Client, secret: &str) -> (StatusCode, Value) {
        let p = pkce();
        let url = authorize_url("mail", MAIL_CB, "openid", Some(&p.challenge));
        let code = c.code_for(&url).await["code"].clone();
        let fields = [
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", MAIL_CB),
            ("code_verifier", p.verifier.as_str()),
        ];
        c.token("mail", Some(secret), true, &fields).await
    }
    let (s, _) = redeem(&mut c, MAIL_SECRET).await;
    assert_eq!(s, StatusCode::OK, "the seeded secret works before rotation");

    let rotate = ClientChange {
        pkce_optional: None,
        rotate_secret: true,
    };
    let new = set_oidc_client(&state.db().await, "mail", &rotate)
        .await
        .unwrap()
        .expect("a new secret");

    let (s, e) = redeem(&mut c, MAIL_SECRET).await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client")),
        "the old secret is refused at once"
    );
    let (s, tok) = redeem(&mut c, &new).await;
    assert_eq!(s, StatusCode::OK, "{tok}");
    let claims = verify_id_token(&mut c, tok["id_token"].as_str().unwrap()).await;
    assert_eq!(claims["aud"], "mail");
}

#[tokio::test]
async fn discovery_names_the_configured_issuer() {
    let (mut c, _) = Client::new().await;
    let d = c.get("/.well-known/openid-configuration").await;
    assert_eq!(
        d.headers.get("cache-control").unwrap(),
        "public, max-age=300"
    );
    let d: Value = serde_json::from_str(&d.body).unwrap();
    assert_eq!(d["issuer"], ISS);
    assert_eq!(d["token_endpoint"], format!("{ISS}/oidc/token"));
    assert_eq!(d["jwks_uri"], format!("{ISS}/oidc/jwks.json"));
    assert_eq!(
        d["code_challenge_methods_supported"],
        serde_json::json!(["S256"])
    );
    let jwks: Value = serde_json::from_str(&c.get("/oidc/jwks.json").await.body).unwrap();
    let k = &jwks["keys"][0];
    assert_eq!(
        (k["alg"].as_str(), k["crv"].as_str()),
        (Some("ES256"), Some("P-256"))
    );
    assert!(k.get("d").is_none());
}

/// Production config with an IdP tenant, optionally with an OIDC key file.
fn prod(dir: &std::path::Path, oidc_key: Option<&std::path::Path>) -> Config {
    let key = dir.join("seal.key");
    std::fs::write(&key, "22".repeat(32)).unwrap();
    Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        data_dir = "{data}"
        secrets_key_file = "{key}"
        {oidc}
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        "#,
        data = dir.join("data").display(),
        key = key.display(),
        oidc = oidc_key
            .map(|p| format!("oidc_signing_key_file = \"{}\"", p.display()))
            .unwrap_or_default(),
    ))
    .unwrap()
}

#[tokio::test]
async fn production_needs_a_signing_key_file_or_answers_503() {
    let dir = std::env::temp_dir().join(format!("n3xu5d-oidc-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let get = |app: axum::Router, path: &'static str| async move {
        app.oneshot(
            Request::get(path)
                .header("host", HOST)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
    };

    let off = n3xu5_web::router(AppState::build(prod(&dir, None)).await.unwrap());
    for path in ["/.well-known/openid-configuration", "/oidc/jwks.json"] {
        assert_eq!(
            get(off.clone(), path).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    // The reference's oidc-keygen format: a private P-256 JWK with a kid.
    let sk = p256::ecdsa::SigningKey::random(&mut rand::thread_rng());
    let point = sk.verifying_key().to_encoded_point(false);
    let jwk = serde_json::json!({
        "kty": "EC", "crv": "P-256", "kid": "test-2026",
        "x": b64u(point.x().unwrap()), "y": b64u(point.y().unwrap()), "d": b64u(&sk.to_bytes()),
    });
    let key_path = dir.join("oidc.jwk");
    std::fs::write(&key_path, jwk.to_string()).unwrap();
    let on = n3xu5_web::router(AppState::build(prod(&dir, Some(&key_path))).await.unwrap());
    let res = get(on, "/oidc/jwks.json").await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 1 << 16)
        .await
        .unwrap();
    let jwks: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(jwks["keys"][0]["kid"], "test-2026");
    assert_eq!(jwks["keys"][0]["x"], jwk["x"]);

    std::fs::write(&key_path, "{\"kty\":\"EC\"}").unwrap();
    assert!(
        AppState::build(prod(&dir, Some(&key_path))).await.is_err(),
        "a bad key file stops startup"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn token_limits_count_per_confidential_client_not_per_ip() {
    // Two auth attempts from this IP a minute, three redemptions per confidential client.
    let (mut c, _) = Client::with_limits(2, Some(3)).await;
    let mail = [
        ("grant_type", "authorization_code"),
        ("code", "not-a-code"),
        ("redirect_uri", MAIL_CB),
    ];

    // A confidential client redeems from its own server, for all its members: its bucket is
    // its own, not this IP's (bad codes, so `invalid_grant`, but never "slow down").
    for _ in 0..3 {
        let (status, body) = c.token("mail", Some(MAIL_SECRET), true, &mail).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let (status, body) = c.token("mail", Some(MAIL_SECRET), true, &mail).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "temporarily_unavailable");

    // Another client's bucket is untouched.
    let zines = [
        ("grant_type", "authorization_code"),
        ("code", "not-a-code"),
        ("redirect_uri", ZINES_CB),
    ];
    let (status, body) = c.token("zines", Some(ZINES_SECRET), false, &zines).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // A wrong secret counts against the caller's IP, so guessing stays slow.
    for _ in 0..2 {
        let (status, body) = c.token("mail", Some("wrong-secret"), true, &mail).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    }
    let (status, _) = c.token("mail", Some("wrong-secret"), true, &mail).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Public clients (anyone can name one) count against the IP too, now spent.
    let game = [("grant_type", "authorization_code"), ("code", "not-a-code")];
    let (status, _) = c.token("game", None, false, &game).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

/// UPSTREAM-SIGNIN §4: a session first proven by an upstream provider says `fed`, not `pwd`,
/// in the ID token, and the provider's own factors never count as `mfa`.
#[tokio::test]
async fn a_session_signed_in_upstream_says_fed_in_amr() {
    let (mut c, state) = Client::new().await;
    let p = pkce();
    let url = authorize_url("mail", MAIL_CB, "openid", Some(&p.challenge));
    let login = c.get(&url).await.location.unwrap();
    let page = c.get(&login).await;
    let return_to = cap(&page.body, r#"name="return_to" value="([^"]+)""#);
    c.post(
        "/login",
        &[
            ("handle", "carol"),
            ("password", "correct-horse-battery"),
            ("return_to", &return_to),
        ],
    )
    .await;
    // RS-126 makes these sessions; until then, mark carol's as one.
    sqlx::query(
        "UPDATE idp_sessions SET first_factor = 'fed'
          WHERE user_id = (SELECT id FROM users WHERE handle = 'carol')",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    let to = c.get(&return_to).await.location.unwrap();
    let code = query(&to)["code"].clone();
    let (status, tok) = c
        .token(
            "mail",
            Some(MAIL_SECRET),
            true,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", MAIL_CB),
                ("code_verifier", &p.verifier),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{tok}");
    let claims = verify_id_token(&mut c, tok["id_token"].as_str().unwrap()).await;
    assert_eq!(claims["amr"], serde_json::json!(["fed"]));
}
