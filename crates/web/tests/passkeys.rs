//! RS-22d through the real router, with a software authenticator written here from the WebAuthn
//! spec (CBOR, COSE key, authenticator data, P-256 signatures), independent of `webauthn-rs`.
//! Covers: add a passkey, sign in with it, a phishing origin, replays and counter regressions,
//! credentials the member doesn't own, and a phishing-resistant project policy met by a passkey.

mod common;

use axum::http::StatusCode;
use base64::Engine as _;
use common::*;
use p256::ecdsa::{DerSignature, SigningKey, signature::Signer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ORIGIN: &str = "https://sso.n3xu5.art";

fn b64u(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}
fn unb64u(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .unwrap()
}

// ── minimal CBOR (RFC 8949): unsigned/negative ints, byte and text strings, maps ─────────

fn head(major: u8, n: u64, out: &mut Vec<u8>) {
    let m = major << 5;
    match n {
        0..=23 => out.push(m | n as u8),
        24..=0xff => out.extend([m | 24, n as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend((n as u16).to_be_bytes());
        }
        _ => {
            out.push(m | 26);
            out.extend((n as u32).to_be_bytes());
        }
    }
}
fn int(i: i64, out: &mut Vec<u8>) {
    if i >= 0 {
        head(0, i as u64, out)
    } else {
        head(1, (-1 - i) as u64, out)
    }
}
fn bytes(b: &[u8], out: &mut Vec<u8>) {
    head(2, b.len() as u64, out);
    out.extend_from_slice(b);
}
fn text(s: &str, out: &mut Vec<u8>) {
    head(3, s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

/// A platform authenticator holding one P-256 credential.
struct Authenticator {
    key: SigningKey,
    cred_id: Vec<u8>,
    counter: u32,
    /// The user handle from registration, returned with assertions.
    user_handle: Vec<u8>,
    /// Where the browser says the page came from.
    origin: String,
}

impl Authenticator {
    fn new() -> Authenticator {
        let mut cred_id = vec![0u8; 16];
        getrandom::getrandom(&mut cred_id).unwrap();
        Authenticator {
            key: SigningKey::random(&mut rand::thread_rng()),
            cred_id,
            counter: 0,
            user_handle: Vec::new(),
            origin: ORIGIN.into(),
        }
    }

    fn rp_id_hash(rp_id: &str) -> Vec<u8> {
        Sha256::digest(rp_id.as_bytes()).to_vec()
    }

    fn client_data(&self, kind: &str, challenge: &str) -> Vec<u8> {
        json!({ "type": kind, "challenge": challenge, "origin": self.origin, "crossOrigin": false })
            .to_string()
            .into_bytes()
    }

    /// `navigator.credentials.create` for the page's options; returns the credential JSON.
    fn create(&mut self, options: &Value) -> String {
        let pk = &options["publicKey"];
        let rp_id = pk["rp"]["id"].as_str().unwrap();
        self.user_handle = unb64u(pk["user"]["id"].as_str().unwrap());
        let point = self.key.verifying_key().to_encoded_point(false);
        let mut cose = Vec::new();
        head(5, 5, &mut cose);
        int(1, &mut cose);
        int(2, &mut cose); // kty: EC2
        int(3, &mut cose);
        int(-7, &mut cose); // alg: ES256
        int(-1, &mut cose);
        int(1, &mut cose); // crv: P-256
        int(-2, &mut cose);
        bytes(point.x().unwrap(), &mut cose);
        int(-3, &mut cose);
        bytes(point.y().unwrap(), &mut cose);

        let mut auth_data = Self::rp_id_hash(rp_id);
        auth_data.push(0x01 | 0x04 | 0x40); // user present, user verified, attested data
        auth_data.extend(self.counter.to_be_bytes());
        auth_data.extend([0u8; 16]); // AAGUID
        auth_data.extend((self.cred_id.len() as u16).to_be_bytes());
        auth_data.extend(&self.cred_id);
        auth_data.extend(&cose);

        let mut att = Vec::new();
        head(5, 3, &mut att);
        text("fmt", &mut att);
        text("none", &mut att);
        text("attStmt", &mut att);
        head(5, 0, &mut att);
        text("authData", &mut att);
        bytes(&auth_data, &mut att);

        let cd = self.client_data("webauthn.create", pk["challenge"].as_str().unwrap());
        json!({
            "id": b64u(&self.cred_id), "rawId": b64u(&self.cred_id), "type": "public-key",
            "extensions": {},
            "response": { "attestationObject": b64u(&att), "clientDataJSON": b64u(&cd) },
        })
        .to_string()
    }

    /// `navigator.credentials.get`: sign with the next counter value.
    fn get(&mut self, options: &Value) -> String {
        self.counter += 1;
        self.sign(options, self.counter)
    }

    fn sign(&self, options: &Value, counter: u32) -> String {
        let pk = &options["publicKey"];
        let rp_id = pk["rpId"].as_str().unwrap();
        let mut auth_data = Self::rp_id_hash(rp_id);
        auth_data.push(0x01 | 0x04);
        auth_data.extend(counter.to_be_bytes());
        let cd = self.client_data("webauthn.get", pk["challenge"].as_str().unwrap());
        let mut msg = auth_data.clone();
        msg.extend(Sha256::digest(&cd));
        let sig: DerSignature = self.key.sign(&msg);
        json!({
            "id": b64u(&self.cred_id), "rawId": b64u(&self.cred_id), "type": "public-key",
            "extensions": {},
            "response": {
                "authenticatorData": b64u(&auth_data), "clientDataJSON": b64u(&cd),
                "signature": b64u(sig.as_bytes()), "userHandle": b64u(&self.user_handle),
            },
        })
        .to_string()
    }
}

/// The options a ceremony page carries (the test client has already decoded entities).
fn options_on(body: &str) -> Value {
    let json = cap(body, r#"id="passkey-options" value="(\{.*?\})">"#);
    serde_json::from_str(&json).unwrap()
}

impl Client {
    async fn add_passkey(&mut self, a: &mut Authenticator) -> Res {
        let page = self.get("/factors/passkey/new").await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        assert!(page.body.contains(r#"src="/idp/passkey.mjs""#));
        let cred = a.create(&options_on(&page.body));
        self.post(
            "/factors/passkey/new",
            &[("credential", &cred), ("label", "my laptop")],
        )
        .await
    }

    /// From a fresh password login with a passkey: run the sign-in ceremony with `a`.
    async fn passkey_sign_in(&mut self, a: &mut Authenticator) -> Res {
        let v = self.get("/verify").await;
        assert!(v.body.contains("Use your passkey"), "{}", v.body);
        let page = self.get("/verify/passkey").await;
        let cred = a.get(&options_on(&page.body));
        self.post("/verify/passkey", &[("credential", &cred)]).await
    }
}

async fn fresh_login(c: &mut Client) {
    c.post("/logout", &[]).await;
    let l = c.login("carol", "correct-horse-battery").await;
    assert_eq!(l.location.as_deref(), Some("/verify"));
}

#[tokio::test]
async fn add_a_passkey_then_sign_in_with_it() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let mut a = Authenticator::new();
    let added = c.add_passkey(&mut a).await;
    assert!(
        added.body.contains("Save your recovery codes"),
        "{}",
        added.body
    );
    let home = c.get("/").await;
    assert!(
        home.body.contains("Passkey</b>: my laptop"),
        "{}",
        home.body
    );

    // The user handle is a random UUID, never the member's id or handle.
    let handle: String = sqlx::query_scalar("SELECT webauthn_id FROM users WHERE handle = 'carol'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(
        a.user_handle,
        uuid::Uuid::parse_str(&handle).unwrap().as_bytes()
    );

    fresh_login(&mut c).await;
    let done = c.passkey_sign_in(&mut a).await;
    assert_eq!(done.next().as_deref(), Some("/"), "{}", done.body);
    assert!(c.get("/").await.body.contains("Signed in as"));
    let used: String = sqlx::query_scalar("SELECT factors_used FROM idp_sessions")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(used, "passkey");
}

#[tokio::test]
async fn a_look_alike_origin_gets_nothing() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let mut phished = Authenticator::new();
    phished.origin = "https://sso.n3xu5.art.evil.example".into();
    let r = c.add_passkey(&mut phished).await;
    assert!(r.body.contains("couldn't be added"), "{}", r.body);

    let mut a = Authenticator::new();
    c.add_passkey(&mut a).await;
    fresh_login(&mut c).await;
    a.origin = "https://sso-n3xu5.art".into();
    let r = c.passkey_sign_in(&mut a).await;
    assert!(r.body.contains("didn't work"), "{}", r.body);
    assert!(!c.get("/").await.body.contains("Signed in as"));
}

#[tokio::test]
async fn replays_counter_rollback_and_foreign_keys_are_refused() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let mut a = Authenticator::new();
    c.add_passkey(&mut a).await;

    fresh_login(&mut c).await;
    let page = c.get("/verify/passkey").await;
    let options = options_on(&page.body);
    a.counter = 4;
    let good = a.get(&options); // counter 5
    let ok = c.post("/verify/passkey", &[("credential", &good)]).await;
    assert_eq!(ok.next().as_deref(), Some("/"));

    // Replaying the same assertion: its challenge is spent.
    fresh_login(&mut c).await;
    c.get("/verify/passkey").await;
    let r = c.post("/verify/passkey", &[("credential", &good)]).await;
    assert!(r.body.contains("didn't work"), "{}", r.body);

    // A fresh challenge signed with an older counter: a cloned authenticator.
    let page = c.get("/verify/passkey").await;
    let rolled_back = a.sign(&options_on(&page.body), 3);
    let r = c
        .post("/verify/passkey", &[("credential", &rolled_back)])
        .await;
    assert!(r.body.contains("didn't work"), "{}", r.body);

    // Someone else's key, presenting carol's credential id.
    let page = c.get("/verify/passkey").await;
    let mut other = Authenticator::new();
    other.cred_id = a.cred_id.clone();
    other.user_handle = a.user_handle.clone();
    other.counter = 50;
    let forged = other.get(&options_on(&page.body));
    let r = c.post("/verify/passkey", &[("credential", &forged)]).await;
    assert!(r.body.contains("didn't work"), "{}", r.body);

    // Without a ceremony started, nothing is accepted.
    let r = c.post("/verify/passkey", &[("credential", &good)]).await;
    assert!(!r.body.contains("Signed in as"));
    assert!(!c.get("/").await.body.contains("Signed in as"));

    // Control: the real authenticator, moving its counter on, still works.
    let page = c.get("/verify/passkey").await;
    let next = a.get(&options_on(&page.body)); // counter 6
    let r = c.post("/verify/passkey", &[("credential", &next)]).await;
    assert_eq!(r.next().as_deref(), Some("/"), "{}", r.body);
}

#[tokio::test]
async fn a_phishing_resistant_project_is_satisfied_by_a_passkey() {
    let (mut c, state) = Client::new().await;
    let db = state.db().await;
    sqlx::query("INSERT INTO grants (user_id, scope) SELECT id, 'crew:git' FROM users WHERE handle = 'carol'")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO security_policies (scope, second_factor, allowed, max_session_secs)
         VALUES ('crew:git', 'phishing_resistant', 'passkey,totp', 86400)",
    )
    .execute(&db)
    .await
    .unwrap();
    c.login("carol", "correct-horse-battery").await;
    let mut a = Authenticator::new();
    c.add_passkey(&mut a).await;
    // Signed in without using it: the project asks for it.
    sqlx::query("UPDATE idp_sessions SET factors_used = ''")
        .execute(&db)
        .await
        .unwrap();
    let challenge = b64u(&Sha256::digest(
        b"a-verifier-that-is-long-enough-for-pkce-0123456789",
    ));
    let url = format!(
        "/oidc/authorize?response_type=code&client_id=crewgit&redirect_uri=https%3A%2F%2Fgit.example%2Fcallback&scope=openid&code_challenge={challenge}&code_challenge_method=S256"
    );
    assert_eq!(c.get(&url).await.location.as_deref(), Some("/verify"));
    let v = c.get("/verify").await;
    assert!(v.body.contains("Use your passkey"));
    assert!(
        !v.body.contains("authenticator app"),
        "TOTP doesn't qualify"
    );
    let page = c.get("/verify/passkey").await;
    assert!(
        page.body
            .contains("Crew Git</b> needs you to confirm it's you with a passkey")
    );
    let cred = a.get(&options_on(&page.body));
    let done = c.post("/verify/passkey", &[("credential", &cred)]).await;
    let back = done.next().unwrap();
    let r = c.get(&back).await;
    assert!(
        r.location
            .as_deref()
            .is_some_and(|l| l.starts_with("https://git.example/callback?code=")),
        "{:?} {}",
        r.location,
        r.body
    );
}

#[tokio::test]
async fn the_script_is_served_from_the_idp() {
    let (mut c, _) = Client::new().await;
    let r = c.get("/idp/passkey.mjs").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.headers.get("content-type").unwrap(),
        "text/javascript; charset=utf-8"
    );
    assert!(r.body.contains("navigator.credentials"));
}
