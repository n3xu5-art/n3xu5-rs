//! RS-22g through the real router: an app's `…/login` on the co-op site sends the browser to
//! the IdP, and the OIDC code comes back to `/auth/callback`, which starts the site's own
//! session. Also: no password is ever read off the IdP, the callback only completes in the
//! browser that started it, and it's single-use.

mod common;

use axum::http::{HeaderMap, StatusCode};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::session::{Stage, lookup};
use n3xu5_web::state::AppState;

/// Split an absolute URL into (host, path + query).
fn split(url: &str) -> (String, String) {
    let u = url::Url::parse(url).unwrap();
    let path = match u.query() {
        Some(q) => format!("{}?{q}", u.path()),
        None => u.path().to_string(),
    };
    (u.host_str().unwrap().to_string(), path)
}

impl Client {
    /// GET an absolute URL (switching `Host`), or a path on the current host.
    async fn visit(&mut self, url: &str) -> Res {
        if url.starts_with("https://") {
            let (host, path) = split(url);
            self.host = host;
            self.get(&path).await
        } else {
            self.get(url).await
        }
    }

    /// From `/<app>/login` on the co-op site to the callback URL the IdP sends back, signing
    /// in as `handle` on the way. Returns the callback URL.
    async fn through_idp(&mut self, app: &str, handle: &str, password: &str) -> String {
        self.host = COOP.into();
        let start = self.get(&format!("/{app}/login")).await;
        assert_eq!(start.status, StatusCode::SEE_OTHER, "{}", start.body);
        let authorize = start.location.unwrap();
        assert!(
            authorize.starts_with("https://sso.n3xu5.art/oidc/authorize?"),
            "{authorize}"
        );
        assert!(authorize.contains("client_id=n3xu5-apex"));
        let to_login = self.visit(&authorize).await.location.unwrap();
        if to_login.starts_with("https://n3xu5.art/auth/callback?") {
            return to_login; // already signed in at the IdP: no login page this time
        }
        let page = self.get(&to_login).await;
        assert!(
            page.body.contains("<b>n3xu5</b> wants you to sign in"),
            "{}",
            page.body
        );
        let return_to = cap(&page.body, r#"name="return_to" value="([^"]+)""#);
        let signed_in = self
            .post(
                "/login",
                &[
                    ("handle", handle),
                    ("password", password),
                    ("return_to", &return_to),
                ],
            )
            .await;
        let back = self.get(&signed_in.next().unwrap()).await;
        let callback = back.location.unwrap();
        assert!(
            callback.starts_with("https://n3xu5.art/auth/callback?code="),
            "{callback}"
        );
        callback
    }
}

/// The co-op session `cookie` belongs to, via the same lookup every app handler uses.
async fn whose(state: &AppState, cookie: &str) -> Option<String> {
    let mut h = HeaderMap::new();
    h.insert("cookie", format!("n3xu5_session={cookie}").parse().unwrap());
    lookup(&state.db().await, &h, "n3xu5_session", Stage::Full)
        .await
        .unwrap()
        .map(|s| s.handle)
}

#[tokio::test]
async fn app_login_goes_through_the_idp_and_comes_back_with_a_session() {
    let (mut c, state) = Client::new().await;
    let callback = c
        .through_idp("mail", "carol", "correct-horse-battery")
        .await;

    let done = c.visit(&callback).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(
        done.next().as_deref(),
        Some("/mail"),
        "back to the app it started from"
    );
    let set: Vec<String> = done
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    let session_cookie = set
        .iter()
        .find(|c| c.starts_with("n3xu5_session=") && !c.contains("Max-Age=0"))
        .expect("a session cookie");
    for attr in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(session_cookie.contains(attr), "{attr}: {session_cookie}");
    }
    assert!(
        !session_cookie.contains("Domain"),
        "host-only: {session_cookie}"
    );
    assert!(
        set.iter().any(|c| c.starts_with("n3xu5_rp=;")),
        "the state cookie is cleared"
    );
    let token = c.jar["n3xu5_session"].clone();
    assert_eq!(whose(&state, &token).await.as_deref(), Some("carol"));

    // The same callback again does nothing.
    let again = c.visit(&callback).await;
    assert_eq!(again.status, StatusCode::BAD_REQUEST);

    // Logout ends this site's session and lands on /sso, which always exists, and that page
    // offers signing out at the IdP too (its session may still be open).
    let out = c.get("/mail/logout").await;
    assert_eq!(out.location.as_deref(), Some("/sso?signed_out=1"));
    assert_eq!(whose(&state, &token).await, None);
    let landing = c.get("/sso?signed_out=1").await;
    assert!(
        landing.body.contains("signed out of this site"),
        "{}",
        landing.body
    );
    assert!(
        landing
            .body
            .contains(r#"href="https://sso.n3xu5.art/">Sign out there too"#)
    );
    assert!(
        !c.get("/sso").await.body.contains("signed out of this site"),
        "only right after"
    );
}

#[tokio::test]
async fn app_login_is_rate_limited() {
    let (mut c, _) = Client::with_limit(5).await;
    c.host = COOP.into();
    for _ in 0..5 {
        assert_eq!(c.get("/mail/login").await.status, StatusCode::SEE_OTHER);
    }
    let r = c.get("/mail/login").await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(r.body.contains("slow down"), "{}", r.body);
}

#[tokio::test]
async fn app_logins_never_take_a_password() {
    let (mut c, state) = Client::new().await;
    c.host = COOP.into();
    for (app, password) in [("mail", "correct-horse-battery"), ("board", "wrong")] {
        let r = c
            .post(
                &format!("/{app}/login"),
                &[("handle", "carol"), ("password", password)],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
        assert!(
            r.location
                .unwrap()
                .starts_with("https://sso.n3xu5.art/oidc/authorize?")
        );
        assert!(
            !c.jar.contains_key("n3xu5_session"),
            "no session from a password"
        );
    }
    let sessions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sessions s JOIN users u ON u.id = s.user_id WHERE u.handle = 'carol'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(sessions, 0);
    // The IdP host has no app logins, and app logins don't exist where no IdP is configured.
    c.host = HOST.into();
    assert_eq!(c.get("/mail/login").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_callback_only_finishes_in_the_browser_that_started() {
    let (mut victim, state) = Client::new().await;
    // An attacker signs in as themself and hands their callback URL to a victim.
    let mut attacker = Client::on(&state);
    let callback = attacker
        .through_idp("mail", "carol", "correct-horse-battery")
        .await;
    let r = victim.visit(&callback).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert!(r.body.contains("wasn't started in this browser"));
    assert!(!victim.jar.contains_key("n3xu5_session"));
    // A started sign-in in the victim's own browser doesn't help either: the state differs.
    victim.host = COOP.into();
    victim.get("/mail/login").await;
    let r = victim.visit(&callback).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_callback_checks_the_issuer_and_reports_refusals() {
    let (mut c, _) = Client::new().await;
    let callback = c
        .through_idp("board", "carol", "correct-horse-battery")
        .await;
    let forged = callback.replace(
        "iss=https%3A%2F%2Fsso.n3xu5.art",
        "iss=https%3A%2F%2Fevil.example",
    );
    assert_ne!(forged, callback);
    let r = c.visit(&forged).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("wrong place"), "{}", r.body);
    assert!(!c.jar.contains_key("n3xu5_session"));

    // The IdP refusing (e.g. an error redirect) ends in a message, not a session.
    c.host = COOP.into();
    let start = c.get("/cal/login").await.location.unwrap();
    let st = url::Url::parse(&start)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let r = c
        .get(&format!(
            "/auth/callback?error=access_denied&state={st}&iss=https%3A%2F%2Fsso.n3xu5.art"
        ))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("cancelled or refused"));
}

#[tokio::test]
async fn startup_refuses_an_idp_that_is_not_an_idp_tenant() {
    let bad = |extra: &str| {
        Config::from_toml(&format!(
            r#"
            listen = "127.0.0.1:0"
            static_dir = "{ROOT}/static"
            test_mode = true
            seed = "{ROOT}/scenarios/seed.json"
            [[tenant]]
            domain = "n3xu5.art"
            kind = "coop"
            {extra}
            [[tenant]]
            domain = "sso.n3xu5.art"
            kind = "idp"
            "#
        ))
        .unwrap()
    };
    for extra in [
        r#"idp = "n3xu5.art"
            sso_client = "x""#,
        r#"idp = "elsewhere.example"
            sso_client = "x""#,
        r#"idp = "sso.n3xu5.art""#,
    ] {
        assert!(AppState::build(bad(extra)).await.is_err(), "{extra}");
    }
    assert!(
        AppState::build(bad(r#"idp = "sso.n3xu5.art"
            sso_client = "n3xu5-apex""#))
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn a_stale_or_mismatched_pending_sign_in_starts_no_session() {
    let (mut c, state) = Client::new().await;
    let callback = c
        .through_idp("files", "carol", "correct-horse-battery")
        .await;
    sqlx::query("UPDATE rp_logins SET expires_at = unixepoch() - 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = c.visit(&callback).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "expired");
    assert!(!c.jar.contains_key("n3xu5_session"));

    // An ID token whose nonce isn't the one this browser's sign-in sent is refused.
    let callback = c
        .through_idp("files", "carol", "correct-horse-battery")
        .await;
    sqlx::query("UPDATE rp_logins SET nonce = 'not-the-one-sent'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = c.visit(&callback).await;
    assert_ne!(r.status, StatusCode::OK);
    assert!(!c.jar.contains_key("n3xu5_session"));
}

/// Each page of a site, signed out, from the list of routes: if it offers to sign in, the link
/// works, and it brings the member back to that page.
#[tokio::test]
async fn every_sign_in_link_works_and_comes_back() {
    let (mut c, state) = Client::new().await;
    c.host = COOP.into();
    let db = state.db().await;
    let routes = std::fs::read_to_string(format!("{ROOT}/docs/ROUTES-RS.md")).unwrap();
    let line =
        regex::Regex::new(r"(?m)^\| (?:GET|ANY) \| `([^`]+)` .*\| (?:site|any) \|$").unwrap();
    let link = regex::Regex::new(r#"href="([^"]*/login[^"]*)">sign in"#).unwrap();
    let part = regex::Regex::new(r"\{[^}]*\}").unwrap();
    let mut offer = Vec::new();
    for route in line.captures_iter(&routes) {
        let path = part.replace_all(&route[1], "1").to_string();
        // The first signs out; `/finances` asks other servers.
        if path.contains("/logout") || path.starts_with("/__") || path == "/finances" {
            continue;
        }
        let r = c.get(&path).await;
        let Some(to) = link.captures(&r.body).map(|m| m[1].to_string()) else {
            continue;
        };
        let r = c.get(&to).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{path} leads to {to}");
        assert!(r.location.unwrap().starts_with("https://sso.n3xu5.art/"));
        let back: String =
            sqlx::query_scalar("SELECT return_to FROM rp_logins ORDER BY rowid DESC LIMIT 1")
                .fetch_one(&db)
                .await
                .unwrap();
        offer.push((path, back));
    }
    // The list isn't empty by mistake, and these pages come back to themselves.
    assert!(offer.len() > 20, "{offer:?}");
    for page in [
        "/mail",
        "/settings",
        "/drive",
        "/apps",
        "/cal/sealed",
        "/sneakernet/inbox",
        "/spaces/1",
    ] {
        assert!(
            offer.contains(&(page.into(), page.into())),
            "{page}: {offer:?}"
        );
    }
}
