//! The whole flow against a stand-in provider with a real ES256 key, the cases
//! `clients/web/oidc-rp.test.mjs` runs against the JavaScript module.

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64U};
use n3xu5_oidc_rp::http::{Answer, Finish, InFlight, Rp, Transport};
use n3xu5_oidc_rp::{Code, Pending};
use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer as _;
use serde_json::{Value, json};

const ISS: &str = "https://sso.example";
const CLIENT: &str = "site";
const SECRET: &str = "s3cr:et";
const CB: &str = "https://site.example/auth/callback";
const NOW: i64 = 1_800_000_000;

/// What the stand-in does when the code is redeemed.
#[derive(Clone)]
enum Mint {
    Good,
    OtherKey,
    Claims(Value),
    Refuse,
}

/// A request the stand-in saw: (method, url, authorization, body).
type Seen = (String, String, Option<String>, String);

struct Provider {
    key: SigningKey,
    issuer: String,
    reachable: bool,
    mint: Mint,
    /// Every request: (method, url, authorization, body).
    seen: Mutex<Vec<Seen>>,
    /// The challenge and nonce of the last authorize URL handed out, as the real provider stores them.
    challenge: Mutex<Option<(String, String)>>,
}

impl Provider {
    fn new() -> Self {
        Self {
            key: SigningKey::random(&mut rand::thread_rng()),
            issuer: ISS.into(),
            reachable: true,
            mint: Mint::Good,
            seen: Mutex::new(vec![]),
            challenge: Mutex::new(None),
        }
    }

    fn jwt(&self, key: &SigningKey, claims: &Value) -> String {
        let h = B64U.encode(json!({ "alg": "ES256", "kid": "k1" }).to_string());
        let c = B64U.encode(claims.to_string());
        let sig: p256::ecdsa::Signature = key.sign(format!("{h}.{c}").as_bytes());
        format!("{h}.{c}.{}", B64U.encode(sig.to_bytes()))
    }
}

impl Provider {
    async fn get(&self, url: &str) -> Result<Value, String> {
        self.seen
            .lock()
            .unwrap()
            .push(("GET".into(), url.into(), None, String::new()));
        if !self.reachable {
            return Err("connection refused".into());
        }
        if url == format!("{ISS}/.well-known/openid-configuration") {
            return Ok(json!({
                "issuer": self.issuer,
                "authorization_endpoint": format!("{ISS}/oidc/authorize"),
                "token_endpoint": format!("{ISS}/oidc/token"),
                "jwks_uri": format!("{ISS}/oidc/jwks.json"),
            }));
        }
        if url == format!("{ISS}/oidc/jwks.json") {
            let p = self.key.verifying_key().to_encoded_point(false);
            return Ok(json!({ "keys": [{
                "kty": "EC", "crv": "P-256", "kid": "k1", "alg": "ES256", "use": "sig",
                "x": B64U.encode(p.x().unwrap()), "y": B64U.encode(p.y().unwrap()),
            }]}));
        }
        Err(format!("{url} answered 404"))
    }

    async fn post(&self, url: &str, basic: Option<String>, form: String) -> Result<Answer, String> {
        self.seen
            .lock()
            .unwrap()
            .push(("POST".into(), url.into(), basic, form.clone()));
        let f: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
            .into_owned()
            .collect();
        let get = |k: &str| {
            f.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let (challenge, nonce) = self.challenge.lock().unwrap().clone().unwrap_or_default();
        let verifier_ok = B64U.encode(<sha2::Sha256 as sha2::Digest>::digest(
            get("code_verifier").as_bytes(),
        )) == challenge;
        if matches!(self.mint, Mint::Refuse)
            || get("code") != "the-code"
            || !verifier_ok
            || get("redirect_uri") != CB
        {
            return Ok(Answer {
                status: 400,
                body: json!({ "error": "invalid_grant" }),
            });
        }
        let claims = json!({ "iss": ISS, "aud": CLIENT, "sub": "42", "preferred_username": "nova",
                             "nonce": nonce, "exp": NOW + 300, "iat": NOW });
        let token = match &self.mint {
            Mint::Good => self.jwt(&self.key, &claims),
            Mint::OtherKey => self.jwt(&SigningKey::random(&mut rand::thread_rng()), &claims),
            Mint::Claims(change) => {
                let mut c = claims;
                for (k, v) in change.as_object().unwrap() {
                    c[k] = v.clone();
                }
                self.jwt(&self.key, &c)
            }
            Mint::Refuse => unreachable!(),
        };
        Ok(Answer {
            status: 200,
            body: json!({ "id_token": token, "token_type": "Bearer" }),
        })
    }
}

/// The stand-in as a transport, shared with the test that inspects it afterwards.
struct Shared(Arc<Provider>);

impl Transport for Shared {
    fn get_json<'a>(&'a self, url: &'a str) -> InFlight<'a, Value> {
        Box::pin(self.0.get(url))
    }
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer> {
        Box::pin(self.0.post(url, basic, form))
    }
}

fn rp(p: &Arc<Provider>) -> Rp {
    Rp::new(Shared(Arc::clone(p)))
}

/// Start a sign-in and come back to the callback with `query` (the state filled in unless given).
async fn round(
    p: &Arc<Provider>,
    secret: Option<&str>,
    query: &[(&str, &str)],
) -> (String, Result<n3xu5_oidc_rp::Claims, n3xu5_oidc_rp::Error>) {
    let rp = rp(p);
    let (url, pending) = rp
        .begin(ISS, CLIENT, CB, "openid profile groups", &[])
        .await
        .unwrap();
    let u = url::Url::parse(&url).unwrap();
    let q: Vec<(String, String)> = u.query_pairs().into_owned().collect();
    let get = |k: &str| {
        q.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    *p.challenge.lock().unwrap() = Some((get("code_challenge"), get("nonce")));
    let mut params: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect();
    if !params.iter().any(|(k, _)| k == "state") {
        params.push(("state".into(), pending.state.clone()));
    }
    let r = rp
        .finish(&Finish {
            issuer: ISS,
            client_id: CLIENT,
            client_secret: secret,
            redirect_uri: CB,
            params: &params,
            pending: &pending,
            now: NOW,
        })
        .await;
    (url, r)
}

fn posts(p: &Arc<Provider>) -> Vec<(String, Option<String>, String)> {
    p.seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.0 == "POST")
        .map(|s| (s.1.clone(), s.2.clone(), s.3.clone()))
        .collect()
}

#[tokio::test]
async fn a_good_sign_in_returns_the_claims() {
    let p = Arc::new(Provider::new());
    let (_, r) = round(&p, Some(SECRET), &[("code", "the-code"), ("iss", ISS)]).await;
    let claims = r.unwrap();
    assert_eq!(
        (
            claims["sub"].as_str(),
            claims["preferred_username"].as_str()
        ),
        (Some("42"), Some("nova"))
    );
}

#[tokio::test]
async fn authorize_asks_for_a_code_with_pkce_s256_and_the_exact_callback() {
    let p = Arc::new(Provider::new());
    let (url, _) = round(&p, Some(SECRET), &[("code", "the-code")]).await;
    let u = url::Url::parse(&url).unwrap();
    assert_eq!(
        format!("{}://{}{}", u.scheme(), u.host_str().unwrap(), u.path()),
        format!("{ISS}/oidc/authorize")
    );
    let q: Vec<(String, String)> = u.query_pairs().into_owned().collect();
    let has = |k: &str, v: &str| q.iter().any(|(n, x)| n == k && x == v);
    assert!(
        has("response_type", "code")
            && has("code_challenge_method", "S256")
            && has("redirect_uri", CB)
    );
    assert!(has("scope", "openid profile groups"));
}

#[tokio::test]
async fn the_verifier_and_secret_go_only_to_the_token_endpoint_by_basic() {
    let p = Arc::new(Provider::new());
    let (url, r) = round(&p, Some(SECRET), &[("code", "the-code")]).await;
    r.unwrap();
    assert!(!url.contains("code_verifier") && !url.contains(SECRET));
    let posts = posts(&p);
    assert_eq!(posts.len(), 1);
    let (to, basic, body) = &posts[0];
    assert_eq!(to, &format!("{ISS}/oidc/token"));
    // encodeURIComponent before Basic, as the JavaScript module does: ':' in the secret is %3A.
    assert_eq!(
        basic.as_deref(),
        Some(format!("Basic {}", STANDARD.encode("site:s3cr%3Aet")).as_str())
    );
    assert!(
        body.contains("code_verifier=")
            && !body.contains("client_secret")
            && !body.contains("client_id")
    );
    for (_, url, _, _) in p.seen.lock().unwrap().iter() {
        assert!(!url.contains(SECRET), "{url}");
    }
}

#[tokio::test]
async fn a_public_client_sends_its_id_and_no_secret() {
    let p = Arc::new(Provider::new());
    let (_, r) = round(&p, None, &[("code", "the-code")]).await;
    r.unwrap();
    let (_, basic, body) = &posts(&p)[0];
    assert!(basic.is_none());
    assert!(body.contains("client_id=site"));
}

#[tokio::test]
async fn a_wrong_state_is_refused_before_anything_is_sent() {
    let p = Arc::new(Provider::new());
    let (_, r) = round(
        &p,
        Some(SECRET),
        &[("state", "forged"), ("code", "the-code")],
    )
    .await;
    assert_eq!(r.unwrap_err().code, Code::StateMismatch);
    assert!(posts(&p).is_empty());
}

#[tokio::test]
async fn another_issuer_on_the_way_back_is_refused() {
    let p = Arc::new(Provider::new());
    let (_, r) = round(
        &p,
        Some(SECRET),
        &[("code", "the-code"), ("iss", "https://evil.example")],
    )
    .await;
    assert_eq!(r.unwrap_err().code, Code::IssuerMismatch);
    assert!(posts(&p).is_empty());
}

#[tokio::test]
async fn the_provider_saying_no_is_denied() {
    let p = Arc::new(Provider::new());
    let (_, r) = round(&p, Some(SECRET), &[("error", "access_denied")]).await;
    let e = r.unwrap_err();
    assert_eq!((e.code, e.detail.as_str()), (Code::Denied, "access_denied"));
}

#[tokio::test]
async fn a_refused_code_is_token_exchange_failed() {
    let mut p = Provider::new();
    p.mint = Mint::Refuse;
    let p = Arc::new(p);
    let (_, r) = round(&p, Some(SECRET), &[("code", "the-code")]).await;
    let e = r.unwrap_err();
    assert_eq!(
        (e.code, e.detail.as_str()),
        (Code::TokenExchangeFailed, "invalid_grant")
    );
}

#[tokio::test]
async fn a_token_signed_by_another_key_is_refused_after_one_fresh_look() {
    let mut p = Provider::new();
    p.mint = Mint::OtherKey;
    let p = Arc::new(p);
    let (_, r) = round(&p, Some(SECRET), &[("code", "the-code")]).await;
    assert_eq!(r.unwrap_err().code, Code::BadToken);
}

#[tokio::test]
async fn bad_claims_are_refused() {
    for (change, why) in [
        (json!({ "aud": "another-site" }), "aud"),
        (json!({ "aud": [CLIENT, "x"] }), "azp"),
        (json!({ "iss": "https://evil.example" }), "iss"),
        (json!({ "nonce": "wrong" }), "nonce"),
        (json!({ "exp": NOW - 120 }), "expired"),
        (json!({ "sub": "" }), "sub"),
    ] {
        let mut p = Provider::new();
        p.mint = Mint::Claims(change.clone());
        let p = Arc::new(p);
        let (_, r) = round(&p, Some(SECRET), &[("code", "the-code")]).await;
        let e = r.unwrap_err();
        assert_eq!(
            (e.code, e.detail.as_str()),
            (Code::BadToken, why),
            "{change}"
        );
    }
}

#[tokio::test]
async fn a_discovery_document_naming_another_issuer_is_refused() {
    let mut p = Provider::new();
    p.issuer = "https://evil.example".into();
    let p = Arc::new(p);
    let e = rp(&p)
        .begin(ISS, CLIENT, CB, "openid", &[])
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::BadDiscovery);
}

#[tokio::test]
async fn an_unreachable_provider_is_idp_unreachable() {
    let mut p = Provider::new();
    p.reachable = false;
    let p = Arc::new(p);
    let e = rp(&p)
        .begin(ISS, CLIENT, CB, "openid", &[])
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::IdpUnreachable);
}

#[tokio::test]
async fn discovery_is_cached() {
    let p = Arc::new(Provider::new());
    let rp = rp(&p);
    rp.discover(ISS).await.unwrap();
    rp.discover(ISS).await.unwrap();
    assert_eq!(p.seen.lock().unwrap().len(), 1);
}

#[test]
fn pending_round_trips_through_json_for_a_cookie() {
    let p = Pending::new();
    let back: Pending = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(back, p);
}

/// The real transport against a raw socket: one listener, one canned answer (or none).
async fn serve_once(answer: Option<&'static [u8]>) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf).await;
        match answer {
            Some(a) => {
                let _ = sock.write_all(a).await;
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
            None => tokio::time::sleep(std::time::Duration::from_secs(30)).await,
        }
    });
    format!("http://{addr}/x")
}

#[tokio::test]
async fn a_provider_that_never_answers_times_out() {
    use n3xu5_oidc_rp::http::{Reqwest, Transport as _};
    let url = serve_once(None).await;
    let t = Reqwest::with_timeout(std::time::Duration::from_millis(300));
    let started = std::time::Instant::now();
    assert!(t.get_json(&url).await.is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    use n3xu5_oidc_rp::http::{Reqwest, Transport as _};
    let url = serve_once(Some(
        b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: 0\r\n\r\n",
    ))
    .await;
    let e = Reqwest::with_timeout(std::time::Duration::from_secs(2))
        .get_json(&url)
        .await
        .unwrap_err();
    assert!(e.contains("302"), "{e}");
}

#[tokio::test]
async fn an_oversized_answer_is_refused() {
    use n3xu5_oidc_rp::http::{Reqwest, Transport as _};
    let url = serve_once(Some(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 10000000\r\n\r\n{",
    ))
    .await;
    let e = Reqwest::with_timeout(std::time::Duration::from_secs(2))
        .get_json(&url)
        .await
        .unwrap_err();
    assert!(e.contains("too large"), "{e}");
}

#[tokio::test]
async fn an_oversized_chunked_answer_is_refused() {
    use n3xu5_oidc_rp::http::{Reqwest, Transport as _};
    // 300 KiB in one chunk, no Content-Length: the cap counts what arrives.
    static BODY: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
        let n = 300 * 1024;
        let mut v = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{n:x}\r\n"
        )
        .into_bytes();
        v.extend(std::iter::repeat_n(b' ', n));
        v.extend_from_slice(b"\r\n0\r\n\r\n");
        v
    });
    let url = serve_once(Some(BODY.as_slice())).await;
    let e = Reqwest::with_timeout(std::time::Duration::from_secs(5))
        .get_json(&url)
        .await
        .unwrap_err();
    assert!(e.contains("too large"), "{e}");
}
