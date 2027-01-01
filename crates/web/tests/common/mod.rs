//! Shared by the IdP integration tests: a cookie-jar client over the real router.
#![allow(dead_code)] // each test binary uses a different subset

use std::collections::BTreeMap;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use n3xu5_auth::totp;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use regex::Regex;
use tower::ServiceExt;

pub mod friends;
pub mod node;
pub mod on_disk;
pub mod pgp_key;
#[allow(unused_imports)] // only the tests that make keys use them
pub use pgp_key::{TestKey, test_key};

pub const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
pub const HOST: &str = "sso.n3xu5.art";
/// The co-op site, a first-party relying party of the IdP.
pub const COOP: &str = "n3xu5.art";

pub struct Client {
    app: axum::Router,
    /// The `Host` requests go to (default: the IdP).
    pub host: String,
    pub jar: BTreeMap<String, String>,
}

pub struct Res {
    pub status: StatusCode,
    pub location: Option<String>,
    pub headers: axum::http::HeaderMap,
    pub body: String,
}

impl Res {
    /// Where the browser goes next: a redirect's `Location`, or a continue page's meta refresh.
    pub fn next(&self) -> Option<String> {
        self.location.clone().or_else(|| {
            Regex::new(r#"http-equiv="refresh" content="0;url=([^"]+)""#)
                .unwrap()
                .captures(&self.body)
                .map(|c| c[1].to_string())
        })
    }
}

impl Client {
    /// Flow tests: a high limit, since every step comes from one client IP and enrolment,
    /// verification and login share the auth bucket (that sharing is itself tested below).
    pub async fn new() -> (Client, AppState) {
        Client::with_limit(1000).await
    }

    /// `rate_limit`: login/verify attempts allowed per minute from the test's single client IP.
    pub async fn with_limit(rate_limit: u32) -> (Client, AppState) {
        Client::with_limits(rate_limit, None).await
    }

    /// As `with_limit`, and `token`: OIDC redemptions allowed per minute per confidential
    /// client (`RL_TOKEN`; the config's default when `None`).
    pub async fn with_limits(rate_limit: u32, token: Option<u32>) -> (Client, AppState) {
        Client::with_top(rate_limit, token, "", "").await
    }

    /// As `new`, with more of the server's settings: whole tables, `[limits.sneakernet]` say.
    pub async fn with_settings(tables: &str) -> (Client, AppState) {
        Client::with_top(1000, None, "", tables).await
    }

    /// With the password split switched on.
    pub async fn split() -> (Client, AppState) {
        Client::split_with_limit(1000).await
    }

    /// With the password split switched on and old accounts' passwords past their date.
    pub async fn split_v0_closed() -> (Client, AppState) {
        Client::with_top(
            1000,
            None,
            "password_split = true\npassword_v0_until = 1",
            "[join]\nopen = true",
        )
        .await
    }

    /// With the password split switched on, old accounts' passwords before their date (in 2100), and `rate_limit` for
    /// `RL_AUTH`.
    pub async fn split_with_limit(rate_limit: u32) -> (Client, AppState) {
        Client::with_top(
            rate_limit,
            None,
            "password_split = true\npassword_v0_until = 4102444800",
            "[join]\nopen = true",
        )
        .await
    }

    /// With `tail` at the end of the config: tables such as `[limits.games]`.
    pub async fn with_tables(tail: &str) -> (Client, AppState) {
        Client::with_top(1000, None, "", tail).await
    }

    async fn with_top(
        rate_limit: u32,
        token: Option<u32>,
        top: &str,
        tail: &str,
    ) -> (Client, AppState) {
        let seed = relaxed_seed_with(rate_limit, token);
        let config = Config::from_toml(&format!(
            r#"
            {top}
            listen = "127.0.0.1:0"
            static_dir = "{ROOT}/static"
            test_mode = true
            seed = "{seed}"
            [[tenant]]
            domain = "{HOST}"
            kind = "idp"
            email_domain = "n3xu5.art"
            [[tenant]]
            domain = "{COOP}"
            kind = "coop"
            idp = "{HOST}"
            sso_client = "n3xu5-apex"
            forum = "https://forum.n3xu5.art"
            {tail}
            "#,
            seed = seed.display()
        ))
        .unwrap();
        let state = AppState::build(config).await.unwrap();
        let _ = std::fs::remove_file(&seed); // read at build; this call's own file, so no other test reads it
        let app = n3xu5_web::router(state.clone());
        (
            Client {
                app,
                host: HOST.into(),
                jar: BTreeMap::new(),
            },
            state,
        )
    }

    /// A second client (its own cookie jar) on the same instance.
    pub fn on(state: &AppState) -> Client {
        Client {
            app: n3xu5_web::router(state.clone()),
            host: HOST.into(),
            jar: BTreeMap::new(),
        }
    }

    pub async fn send(&mut self, req: axum::http::request::Builder, body: Body) -> Res {
        let cookies: Vec<_> = self
            .jar
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let mut req = req.header("host", self.host.as_str());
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
        let headers = res.headers().clone();
        let location = res
            .headers()
            .get("location")
            .map(|l| l.to_str().unwrap().to_string());
        let body =
            String::from_utf8(to_bytes(res.into_body(), 1 << 22).await.unwrap().to_vec()).unwrap();
        // Match on what a person reads: askama HTML-escapes (e.g. "didn't" → "didn&#39;t").
        let body = body
            .replace("&#39;", "'")
            .replace("&#34;", "\"")
            .replace("&#60;", "<")
            .replace("&#62;", ">")
            .replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
            .replace("&#38;", "&");
        Res {
            status,
            location,
            headers,
            body,
        }
    }

    pub async fn get(&mut self, path: &str) -> Res {
        self.send(Request::get(path), Body::empty()).await
    }

    pub async fn post(&mut self, path: &str, form: &[(&str, &str)]) -> Res {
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

    pub async fn login(&mut self, handle: &str, password: &str) -> Res {
        self.post("/login", &[("handle", handle), ("password", password)])
            .await
    }

    /// Enrol an authenticator app; returns (secret, the step used, the recovery codes shown).
    pub async fn enrol_totp(&mut self) -> (Vec<u8>, u64, Vec<String>) {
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

pub fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn cap(body: &str, re: &str) -> String {
    Regex::new(re)
        .unwrap()
        .captures(body)
        .unwrap_or_else(|| panic!("{re} not in page"))[1]
        .to_string()
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// `RL_GAME` in the flow tests' seed: room for a whole game played through links.
pub const GAME_LIMIT: u32 = 10_000;

/// The shared seed with different auth and (optionally) token limits, in a temp file.
pub fn relaxed_seed_with(limit: u32, token: Option<u32>) -> std::path::PathBuf {
    let mut seed: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    seed["rate_limits"]["RL_AUTH"]["limit"] = limit.into();
    // Every request comes from one client IP, and some tests play whole games through links.
    seed["rate_limits"]["RL_GAME"] = serde_json::json!({ "limit": GAME_LIMIT, "period": 60 });
    if let Some(token) = token {
        seed["rate_limits"]["RL_TOKEN"] = serde_json::json!({ "limit": token, "period": 60 });
    }
    let p = relaxed_seed_with_path(limit, token);
    std::fs::write(&p, seed.to_string()).unwrap();
    p
}

/// A path no other call shares: tests in one process run side by side, and one removes its seed
/// file once its server is built, so two calls must never write the same file.
pub fn relaxed_seed_with_path(limit: u32, token: Option<u32>) -> std::path::PathBuf {
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "n3xu5-idp-seed-{}-{}-{limit}-{}-{n}.json",
        env!("CARGO_CRATE_NAME"),
        std::process::id(),
        token.map_or_else(|| "default".to_string(), |t| t.to_string())
    ))
}

/// The shared seed with a different auth rate limit, written to a temp file per test process.
pub fn relaxed_seed(limit: u32) -> std::path::PathBuf {
    let mut seed: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    seed["rate_limits"]["RL_AUTH"]["limit"] = limit.into();
    let p = std::env::temp_dir().join(format!(
        "n3xu5-idp-seed-{}-{}-{limit}.json",
        env!("CARGO_CRATE_NAME"),
        std::process::id()
    ));
    std::fs::write(&p, seed.to_string()).unwrap();
    p
}

pub fn relaxed_seed_path(limit: u32) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "n3xu5-idp-seed-{}-{}-{limit}.json",
        env!("CARGO_CRATE_NAME"),
        std::process::id()
    ))
}

/// A client on the co-op site signed in as `handle` (the seed's session cookie is the handle).
pub fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

/// Do something on a share sheet that asks first, and say yes.
pub async fn share(c: &mut Client, thing: &str, form: &[(&str, &str)]) -> Res {
    let mut sure = form.to_vec();
    sure.push(("confirm", "yes"));
    c.post(&format!("/share/{thing}"), &sure).await
}

/// A new private calendar feed link for this member: its secret.
pub async fn feed_link(c: &mut Client) -> String {
    let made = share(c, "feed/me", &[("do", "link"), ("days", "365")]).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    cap(&made.body, r"/cal/me/([a-z2-7]{26})\.ics")
}

/// A visitor, signed out, on the co-op site of a fresh server.
pub async fn coop_guest() -> Client {
    let (_, state) = Client::new().await;
    let mut c = Client::on(&state);
    c.host = COOP.into();
    c
}

/// A JSON POST to the API, and its status and JSON answer (`null` when the answer isn't JSON).
pub async fn api_post(
    c: &mut Client,
    path: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let req = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    let res = c.send(req, Body::from(body.to_string())).await;
    (
        res.status,
        serde_json::from_str(&res.body).unwrap_or(serde_json::Value::Null),
    )
}

/// A form as a browser posts it with files chosen in the input named `file_field`, ending with an
/// empty second file input, as browsers send when nothing was chosen in it.
pub fn multipart(
    fields: &[(&str, &str)],
    file_field: &str,
    files: &[(&str, &[u8])],
) -> (String, Vec<u8>) {
    let boundary = "----n3xu5test7MA4YWxkTrZu0gW";
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    for (filename, bytes) in files {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    // An empty file input, as browsers send when nothing was chosen in a second picker.
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"\"\r\nContent-Type: application/octet-stream\r\n\r\n\r\n--{boundary}--\r\n").as_bytes(),
    );
    (format!("multipart/form-data; boundary={boundary}"), body)
}

impl Client {
    /// A GET whose answer is bytes, not text: `(status, headers, body)`.
    pub async fn get_bytes(&mut self, path: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let cookies: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let mut req = Request::get(path).header("host", self.host.as_str());
        if !cookies.is_empty() {
            req = req.header("cookie", cookies.join("; "));
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let body = to_bytes(res.into_body(), 1 << 26).await.unwrap().to_vec();
        (status, headers, body)
    }
}

/// Put a signed-in admin on a project's crew, as they do it themselves: being an admin doesn't
/// open its calendar.
#[allow(dead_code)]
pub async fn join_crew(root: &mut Client) {
    let r = root
        .send(
            Request::post("/auth/grant").header("content-type", "application/json"),
            Body::from(r#"{"handle":"root","scope":"crew:savannah-underground","level":"write"}"#),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

/// Everything the database holds, as one text.
#[allow(dead_code)]
pub async fn everything(state: &AppState) -> String {
    let db = state.db().await;
    let mut all = String::new();
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(&db)
            .await
            .unwrap();
    for t in tables {
        let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
            .bind(&t)
            .fetch_all(&db)
            .await
            .unwrap();
        for c in columns {
            let sql = format!("SELECT COALESCE(CAST(\"{c}\" AS BLOB), x'') FROM \"{t}\"");
            let cells: Vec<Vec<u8>> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_all(&db)
                .await
                .unwrap();
            for cell in cells {
                all.push_str(&String::from_utf8_lossy(&cell));
                all.push('\n');
            }
        }
    }
    all
}
