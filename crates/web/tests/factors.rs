//! RS-22b through the real router: enrol an authenticator app, verify at login, replay and
//! brute-force guards, recovery codes, the crew floor, and that TOTP seeds are sealed at rest.
//! Codes are computed from the secret shown on the enrolment page, as a phone would.

use std::collections::BTreeMap;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use n3xu5_auth::totp;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use regex::Regex;
use tower::ServiceExt;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const HOST: &str = "sso.n3xu5.art";

struct Client {
    app: axum::Router,
    jar: BTreeMap<String, String>,
}

struct Res {
    status: StatusCode,
    location: Option<String>,
    body: String,
}

impl Client {
    /// Flow tests: a high limit, since every step comes from one client IP and enrolment,
    /// verification and login share the auth bucket (that sharing is itself tested below).
    async fn new() -> (Client, AppState) {
        Client::with_limit(1000).await
    }

    /// `rate_limit`: login/verify attempts allowed per minute from the test's single client IP.
    async fn with_limit(rate_limit: u32) -> (Client, AppState) {
        let config = Config::from_toml(&format!(
            r#"
            listen = "127.0.0.1:0"
            static_dir = "{ROOT}/static"
            test_mode = true
            seed = "{seed}"
            [[tenant]]
            domain = "{HOST}"
            kind = "idp"
            "#,
            seed = relaxed_seed(rate_limit).display()
        ))
        .unwrap();
        let state = AppState::build(config).await.unwrap();
        let _ = std::fs::remove_file(relaxed_seed_path(rate_limit)); // read at build; not needed after
        let app = n3xu5_web::router(state.clone());
        (
            Client {
                app,
                jar: BTreeMap::new(),
            },
            state,
        )
    }

    async fn send(&mut self, req: axum::http::request::Builder, body: Body) -> Res {
        let cookies: Vec<_> = self
            .jar
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let mut req = req.header("host", HOST);
        if !cookies.is_empty() {
            req = req.header("cookie", cookies.join("; "));
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        for c in res.headers().get_all("set-cookie") {
            let c = c.to_str().unwrap();
            let (k, v) = c.split(';').next().unwrap().split_once('=').unwrap();
            let v = if c.contains("Max-Age=0") { "" } else { v };
            self.jar.insert(k.to_string(), v.to_string());
        }
        let status = res.status();
        let location = res
            .headers()
            .get("location")
            .map(|l| l.to_str().unwrap().to_string());
        let body =
            String::from_utf8(to_bytes(res.into_body(), 1 << 22).await.unwrap().to_vec()).unwrap();
        // Match on what a person reads: askama HTML-escapes (e.g. "didn't" → "didn&#39;t").
        let body = body
            .replace("&#39;", "'")
            .replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        Res {
            status,
            location,
            body,
        }
    }

    async fn get(&mut self, path: &str) -> Res {
        self.send(Request::get(path), Body::empty()).await
    }

    async fn post(&mut self, path: &str, form: &[(&str, &str)]) -> Res {
        let body: Vec<String> = form
            .iter()
            .map(|(k, v)| format!("{k}={}", enc(v)))
            .collect();
        self.send(
            Request::post(path).header("content-type", "application/x-www-form-urlencoded"),
            Body::from(body.join("&")),
        )
        .await
    }

    async fn login(&mut self, handle: &str, password: &str) -> Res {
        self.post("/login", &[("handle", handle), ("password", password)])
            .await
    }

    /// Enrol an authenticator app; returns (secret, the step used, the recovery codes shown).
    async fn enrol_totp(&mut self) -> (Vec<u8>, u64, Vec<String>) {
        let page = self.get("/factors/totp/new").await;
        assert_eq!(page.status, StatusCode::OK);
        assert!(
            page.body.contains("data:image/svg+xml;base64,"),
            "QR code rendered without JS"
        );
        let secret_b32 = cap(&page.body, r"<code>([A-Z2-7]{16,})</code>");
        let factor_id = cap(&page.body, r#"name="factor_id" value="(\d+)""#);
        let secret = totp::secret_from_base32(&secret_b32).unwrap();

        let wrong = self
            .post(
                "/factors/totp/new",
                &[
                    ("factor_id", &factor_id),
                    ("code", "000000"),
                    ("label", "x"),
                ],
            )
            .await;
        assert!(
            wrong.body.contains("didn't match"),
            "a wrong code doesn't turn it on"
        );

        let now = unix_now();
        let code = totp::code_at(&secret, now);
        let ok = self
            .post(
                "/factors/totp/new",
                &[
                    ("factor_id", &factor_id),
                    ("code", &code),
                    ("label", "my phone"),
                ],
            )
            .await;
        assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
        let codes: Vec<String> =
            Regex::new(r"<code>([0-9a-z]{4}-[0-9a-z]{4}-[0-9a-z]{4}-[0-9a-z]{4})</code>")
                .unwrap()
                .captures_iter(&ok.body)
                .map(|c| c[1].to_string())
                .collect();
        (secret, now / totp::STEP_SECS, codes)
    }
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn cap(body: &str, re: &str) -> String {
    Regex::new(re)
        .unwrap()
        .captures(body)
        .unwrap_or_else(|| panic!("{re} not in page"))[1]
        .to_string()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::test]
async fn enrol_then_sign_in_with_a_code_and_replays_fail() {
    let (mut c, state) = Client::new().await;
    assert_eq!(
        c.login("carol", "correct-horse-battery")
            .await
            .location
            .as_deref(),
        Some("/")
    );
    let (secret, enrol_step, codes) = c.enrol_totp().await;
    assert_eq!(
        codes.len(),
        10,
        "recovery codes shown once, at first enrolment"
    );

    // Sealed at rest: the stored blob doesn't contain the seed and only opens for its own row.
    let db = state.db().await;
    let (id, sealed): (i64, Vec<u8>) =
        sqlx::query_as("SELECT id, secret_sealed FROM user_factors WHERE confirmed = 1")
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(
        !sealed.windows(secret.len()).any(|w| w == secret.as_slice()),
        "seed not in the clear"
    );
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'carol'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(
        state
            .0
            .seal
            .open(&sealed, format!("totp:{uid}:{id}").as_bytes())
            .as_deref(),
        Some(secret.as_slice())
    );
    assert!(
        state
            .0
            .seal
            .open(&sealed, format!("totp:{}:{id}", uid + 1).as_bytes())
            .is_none()
    );

    c.post("/logout", &[]).await;
    let r = c.login("carol", "correct-horse-battery").await;
    assert_eq!(
        r.location.as_deref(),
        Some("/verify"),
        "a member with a factor is asked for it"
    );
    assert_eq!(c.get("/").await.status, StatusCode::OK);
    assert!(
        !c.get("/").await.body.contains("Signed in as"),
        "not signed in yet"
    );

    // The code used to enrol is spent: same step again is a replay.
    let replay = totp::code_at(&secret, enrol_step * totp::STEP_SECS);
    let r = c.post("/verify", &[("code", &replay)]).await;
    assert!(r.body.contains("didn't work"), "replayed code refused");

    // The next step (inside the +1 skew window) is fresh.
    let next = totp::code_at(&secret, (enrol_step + 1) * totp::STEP_SECS);
    let r = c.post("/verify", &[("code", &next)]).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    assert!(c.get("/").await.body.contains("Signed in as"));
    // ...and that code can't be used again either.
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    assert!(
        c.post("/verify", &[("code", &next)])
            .await
            .body
            .contains("didn't work")
    );
}

#[tokio::test]
async fn five_wrong_codes_end_the_half_finished_session() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    c.enrol_totp().await;
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    for i in 1..5 {
        let r = c.post("/verify", &[("code", "000000")]).await;
        assert!(r.body.contains("didn't work"), "attempt {i}");
    }
    let r = c.post("/verify", &[("code", "000000")]).await;
    assert!(r.body.contains("Too many tries"), "5th wrong code");
    assert_eq!(
        c.jar.get("n3xu5_idp").map(String::as_str),
        Some(""),
        "cookie cleared"
    );
    assert_eq!(
        c.get("/verify").await.location.as_deref(),
        Some("/login"),
        "the password is needed again"
    );
}

#[tokio::test]
async fn recovery_codes_work_once_and_are_counted() {
    let (mut c, _) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    let (_, _, codes) = c.enrol_totp().await;
    c.post("/logout", &[]).await;

    c.login("carol", "correct-horse-battery").await;
    let typed = codes[3].to_uppercase().replace('-', " "); // people type them however
    let r = c.post("/verify/recovery", &[("code", &typed)]).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    let home = c.get("/").await.body;
    assert!(
        home.contains("signed in with a recovery code") && home.contains("<b>9</b>"),
        "{home}"
    );

    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    let r = c.post("/verify/recovery", &[("code", &codes[3])]).await;
    assert!(r.body.contains("been used"), "a recovery code works once");
}

#[tokio::test]
async fn crew_enrol_out_of_the_floor_and_cannot_drop_their_only_factor() {
    let (mut c, _) = Client::new().await;
    c.login("dana", "dana-crew-passphrase").await;
    assert!(
        c.get("/").await.body.contains("second factor"),
        "enrol-only"
    );
    c.enrol_totp().await;
    let home = c.get("/").await.body;
    assert!(
        home.contains("Signed in as"),
        "enrolling completes the sign-in"
    );

    let id = cap(&home, r#"action="/factors/(\d+)/delete""#);
    let r = c.post(&format!("/factors/{id}/delete"), &[]).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body.contains("only second factor"));
}

#[tokio::test]
async fn members_can_remove_factors_and_cannot_touch_someone_elses() {
    let (mut dana, state) = Client::new().await;
    dana.login("dana", "dana-crew-passphrase").await;
    let page = dana.get("/factors/totp/new").await;
    let danas_pending = cap(&page.body, r#"name="factor_id" value="(\d+)""#);

    // carol in the same instance (shares state via a second client on the same router)
    let mut carol = Client {
        app: n3xu5_web::router(state.clone()),
        jar: BTreeMap::new(),
    };
    carol.login("carol", "correct-horse-battery").await;
    let r = carol
        .post(
            "/factors/totp/new",
            &[("factor_id", &danas_pending), ("code", "123456")],
        )
        .await;
    assert_eq!(
        r.location.as_deref(),
        Some("/factors/totp/new"),
        "another member's pending factor isn't found"
    );

    carol.enrol_totp().await;
    let home = carol.get("/").await.body;
    let id = cap(&home, r#"action="/factors/(\d+)/delete""#);
    let r = carol
        .post(&format!("/factors/{danas_pending}/delete"), &[])
        .await;
    assert_eq!(
        r.status,
        StatusCode::NOT_FOUND,
        "can't delete someone else's factor"
    );
    let r = carol.post(&format!("/factors/{id}/delete"), &[]).await;
    assert_eq!(
        r.location.as_deref(),
        Some("/"),
        "a plain member may remove their only factor"
    );
    carol.post("/logout", &[]).await;
    assert_eq!(
        carol
            .login("carol", "correct-horse-battery")
            .await
            .location
            .as_deref(),
        Some("/"),
        "no factor, no code asked"
    );
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes rc JOIN users u ON u.id = rc.user_id WHERE u.handle = 'carol'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(left, 0, "recovery codes go with the last factor");
}

/// The shared seed with a different auth rate limit, written to a temp file per test process.
fn relaxed_seed(limit: u32) -> std::path::PathBuf {
    let mut seed: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    seed["rate_limits"]["RL_AUTH"]["limit"] = limit.into();
    let p = std::env::temp_dir().join(format!(
        "n3xu5-factors-seed-{}-{limit}.json",
        std::process::id()
    ));
    std::fs::write(&p, seed.to_string()).unwrap();
    p
}

#[tokio::test]
async fn code_attempts_share_the_login_rate_limit() {
    let (mut c, _) = Client::with_limit(5).await;
    c.login("carol", "correct-horse-battery").await; // 1
    let page = c.get("/factors/totp/new").await;
    let factor_id = cap(&page.body, r#"name="factor_id" value="(\d+)""#);
    for _ in 0..4 {
        c.post(
            "/factors/totp/new",
            &[("factor_id", &factor_id), ("code", "000000")],
        )
        .await; // 2..=5
    }
    let r = c
        .post(
            "/factors/totp/new",
            &[("factor_id", &factor_id), ("code", "000000")],
        )
        .await;
    assert!(
        r.body.contains("slow down"),
        "the 6th auth attempt in a minute is refused, whichever form"
    );
}

fn relaxed_seed_path(limit: u32) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "n3xu5-factors-seed-{}-{limit}.json",
        std::process::id()
    ))
}
