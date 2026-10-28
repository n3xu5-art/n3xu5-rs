//! RS-22f through the real router: a project's managers set its security requirements at the
//! IdP (only ever tighter than the instance floor), and signing in to the project's app
//! (`crewgit`, `require_scope = "crew:git"` in the seed) enforces them by step-up.

mod common;

use axum::http::StatusCode;
use base64::Engine as _;
use common::*;
use n3xu5_auth::totp;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use sha2::{Digest, Sha256};

const GIT_CB: &str = "https://git.example/callback";

async fn grant(state: &AppState, handle: &str, level: &str) {
    sqlx::query(
        "INSERT INTO grants (user_id, scope, level) SELECT id, 'crew:git', ? FROM users WHERE handle = ?",
    )
    .bind(level)
    .bind(handle)
    .execute(&state.db().await)
    .await
    .unwrap();
}

/// Store a policy for crew:git through the manager's form.
async fn set_policy(c: &mut Client, fields: &[(&str, &str)]) -> Res {
    let mut f = vec![("scope", "crew:git")];
    f.extend_from_slice(fields);
    c.post("/security/policy", &f).await
}

fn authorize_url() -> String {
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(
        b"a-verifier-that-is-long-enough-for-pkce-0123456789",
    ));
    format!(
        "/oidc/authorize?response_type=code&client_id=crewgit&redirect_uri=https%3A%2F%2Fgit.example%2Fcallback&scope=openid&state=s&code_challenge={challenge}&code_challenge_method=S256"
    )
}

fn got_code(r: &Res) -> bool {
    r.location
        .as_deref()
        .is_some_and(|l| l.starts_with(&format!("{GIT_CB}?code=")))
}

/// carol signed in (no factor used), member of crew:git, with an authenticator app enrolled
/// afterwards. Returns the TOTP secret.
async fn carol_with_totp(c: &mut Client, state: &AppState) -> Vec<u8> {
    grant(state, "carol", "read").await;
    c.login("carol", "correct-horse-battery").await;
    let (secret, _, _) = c.enrol_totp().await;
    // Enrolment used this step; forget it so the step-up can use the current code.
    sqlx::query("UPDATE user_factors SET last_used_step = last_used_step - 2")
        .execute(&state.db().await)
        .await
        .unwrap();
    secret
}

async fn policy(state: &AppState, second_factor: &str, allowed: &str, reauth: Option<i64>) {
    sqlx::query(
        "INSERT INTO security_policies (scope, second_factor, allowed, max_session_secs, reauth_within_secs)
         VALUES ('crew:git', ?, ?, 86400, ?)",
    )
    .bind(second_factor)
    .bind(allowed)
    .bind(reauth)
    .execute(&state.db().await)
    .await
    .unwrap();
}

#[tokio::test]
async fn managers_set_requirements_that_only_tighten_the_floor() {
    let (mut c, state) = Client::new().await;
    grant(&state, "carol", "manage").await;
    c.login("carol", "correct-horse-battery").await;
    assert!(
        c.get("/")
            .await
            .body
            .contains("Security requirements for your projects")
    );
    assert!(c.get("/security").await.body.contains("crew:git"));
    let page = c.get("/security/policy?scope=crew%3Agit").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains("Members need no second factor; sessions last at most 24 h")
    );
    // facts: 1 manager, 1 client bound to the scope → advice, never enforced
    assert!(
        page.body.contains("Ask managers to use passkeys"),
        "{}",
        page.body
    );
    assert!(page.body.contains("outside app(s) sign members in"));

    let weaker = set_policy(
        &mut c,
        &[
            ("second_factor", "required"),
            ("allow_totp", "on"),
            ("max_session_hours", "48"),
        ],
    )
    .await;
    assert_eq!(weaker.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        weaker.body.contains("sessions can't last longer"),
        "{}",
        weaker.body
    );
    let none: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM security_policies")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(none, 0, "nothing saved");

    let ok = set_policy(
        &mut c,
        &[
            ("second_factor", "required"),
            ("allow_totp", "on"),
            ("allow_pgp_challenge", "on"),
            ("max_session_hours", "12"),
            ("reauth_minutes", "30"),
        ],
    )
    .await;
    assert_eq!(ok.status, StatusCode::SEE_OTHER, "{}", ok.body);
    let row: (String, String, i64, Option<i64>) = sqlx::query_as(
        "SELECT second_factor, allowed, max_session_secs, reauth_within_secs FROM security_policies WHERE scope = 'crew:git'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            "required".into(),
            "passkey,totp,pgp_challenge".into(),
            12 * 3600,
            Some(1800)
        ),
        "passkeys are always allowed"
    );
    let reload = c.get("/security/policy?scope=crew%3Agit&saved=1").await;
    assert!(reload.body.contains("Saved."));
}

#[tokio::test]
async fn only_managers_and_admins_edit() {
    let (mut c, state) = Client::new().await;
    grant(&state, "carol", "read").await;
    c.login("carol", "correct-horse-battery").await;
    assert!(
        !c.get("/")
            .await
            .body
            .contains("Security requirements for your projects")
    );
    assert!(
        c.get("/security")
            .await
            .body
            .contains("You don't manage any projects")
    );
    assert_eq!(
        c.get("/security/policy?scope=crew%3Agit").await.status,
        StatusCode::NOT_FOUND
    );
    let r = set_policy(
        &mut c,
        &[("second_factor", "required"), ("max_session_hours", "1")],
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // An admin may edit any scope the instance knows, and nothing else.
    sqlx::query("UPDATE users SET pass_hash = ? WHERE handle = 'root'")
        .bind(n3xu5_auth::password::hash("root-test-passphrase"))
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut admin = Client::on(&state);
    admin.login("root", "root-test-passphrase").await;
    // The crew floor puts a factorless admin into enrol-only first.
    admin.enrol_totp().await;
    let page = admin.get("/security/policy?scope=crew%3Agit").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert_eq!(
        admin.get("/security/policy?scope=made%3Aup").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn signing_in_to_the_projects_app_steps_up_to_its_requirement() {
    let (mut c, state) = Client::new().await;
    let secret = carol_with_totp(&mut c, &state).await;
    // Without a policy, the members' floor lets carol straight in.
    assert!(got_code(&c.get(&authorize_url()).await));

    policy(&state, "required", "passkey,totp", None).await;
    let r = c.get(&authorize_url()).await;
    assert_eq!(r.location.as_deref(), Some("/verify"), "{}", r.body);
    let v = c.get("/verify").await;
    assert!(
        v.body.contains("Crew Git</b> needs you to confirm"),
        "{}",
        v.body
    );
    assert!(
        !v.body.contains("recovery code"),
        "not allowed by this policy"
    );
    assert!(v.body.contains("Not now"));
    let done = c
        .post("/verify", &[("code", &totp::code_at(&secret, unix_now()))])
        .await;
    let back = done.next().unwrap();
    assert!(back.starts_with("/oidc/authorize?"), "{back}");
    assert!(got_code(&c.get(&back).await), "satisfied now");
}

#[tokio::test]
async fn a_method_the_step_up_does_not_accept_is_refused_and_not_spent() {
    let (mut c, state) = Client::new().await;
    c.login("carol", "correct-horse-battery").await;
    grant(&state, "carol", "read").await;
    let (_, _, codes) = c.enrol_totp().await;
    policy(&state, "required", "passkey,totp", None).await;
    c.get(&authorize_url()).await;
    let r = c.post("/verify/recovery", &[("code", &codes[0])]).await;
    assert!(r.body.contains("isn't accepted here"), "{}", r.body);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes WHERE used_at IS NULL")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(left, 10, "the code wasn't used up");
}

#[tokio::test]
async fn members_without_a_qualifying_factor_enrol_one_then_continue() {
    let (mut c, state) = Client::new().await;
    grant(&state, "carol", "read").await;
    c.login("carol", "correct-horse-battery").await;
    policy(&state, "required", "passkey,totp", None).await;
    let r = c.get(&authorize_url()).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    let home = c.get("/").await;
    assert!(
        home.body.contains("Crew Git</b> needs a second factor"),
        "{}",
        home.body
    );
    assert!(home.body.contains("Add an authenticator app"));
    assert!(
        !home.body.contains("Add a PGP key"),
        "PGP isn't allowed by this policy"
    );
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
    assert!(got_code(&c.get(&next).await));
}

#[tokio::test]
async fn not_now_undoes_a_step_up_but_never_skips_the_login_factor() {
    let (mut c, state) = Client::new().await;
    let _ = carol_with_totp(&mut c, &state).await;
    policy(&state, "required", "passkey,totp", None).await;
    c.get(&authorize_url()).await;
    let r = c.post("/step-up/cancel", &[]).await;
    assert_eq!(r.location.as_deref(), Some("/"));
    assert!(
        c.get("/").await.body.contains("Signed in as"),
        "back to the full session"
    );

    // A fresh login with a factor owes it; "Not now" can't skip that.
    c.post("/logout", &[]).await;
    c.login("carol", "correct-horse-battery").await;
    c.post("/step-up/cancel", &[]).await;
    let home = c.get("/").await;
    assert!(!home.body.contains("Signed in as"), "{}", home.body);
    assert!(home.body.contains("Confirm it's you"));
}

#[tokio::test]
async fn stale_logins_sign_in_again_and_passkey_only_means_adding_one() {
    let (mut c, state) = Client::new().await;
    let _ = carol_with_totp(&mut c, &state).await;
    policy(
        &state,
        "optional",
        "passkey,totp,recovery_code,email_code,pgp_challenge",
        Some(60),
    )
    .await;
    sqlx::query("UPDATE idp_sessions SET auth_time = unixepoch() - 120")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = c.get(&authorize_url()).await;
    assert!(
        r.location
            .as_deref()
            .is_some_and(|l| l.starts_with("/login?return_to=")),
        "{:?}",
        r.location
    );
    assert_eq!(
        c.get("/").await.location.as_deref(),
        Some("/login"),
        "IdP session ended"
    );

    sqlx::query("UPDATE security_policies SET second_factor = 'phishing_resistant', reauth_within_secs = NULL")
        .execute(&state.db().await)
        .await
        .unwrap();
    c.login("carol", "correct-horse-battery").await;
    let secret_owed = c.get("/verify").await;
    assert_eq!(secret_owed.status, StatusCode::OK);
    // carol has TOTP, so login asks for it first; then the app needs a passkey.
    sqlx::query("UPDATE idp_sessions SET stage = 'full', factors_used = 'totp'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = c.get(&authorize_url()).await;
    assert_eq!(r.location.as_deref(), Some("/"), "{}", r.body);
    let home = c.get("/").await;
    assert!(
        home.body.contains("Crew Git</b> needs a passkey"),
        "{}",
        home.body
    );
    assert!(home.body.contains("Add a passkey"));
    assert!(
        !home.body.contains("Add an authenticator app"),
        "TOTP doesn't qualify"
    );
}

#[tokio::test]
async fn the_floor_is_config() {
    let config = |security: &str| {
        Config::from_toml(&format!(
            r#"
            listen = "127.0.0.1:0"
            static_dir = "{ROOT}/static"
            test_mode = true
            seed = "{ROOT}/scenarios/seed.json"
            {security}
            [[tenant]]
            domain = "{HOST}"
            kind = "idp"
            "#
        ))
        .unwrap()
    };
    assert!(
        AppState::build(config("[security.members]\nsecond_factor = \"strong\""))
            .await
            .is_err()
    );
    assert!(
        AppState::build(config(
            "[security.crew]\nsecond_factor = \"required\"\nallowed = [\"sms\"]"
        ))
        .await
        .is_err()
    );
    // Relax the crew floor: crew without a factor are then signed straight in.
    let state = AppState::build(config("[security.crew]\nsecond_factor = \"optional\""))
        .await
        .unwrap();
    let mut c = Client::on(&state);
    let r = c.login("dana", "dana-crew-passphrase").await;
    assert_eq!(r.location.as_deref(), Some("/"));
    assert!(c.get("/").await.body.contains("Signed in as"));
}
