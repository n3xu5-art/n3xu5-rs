//! RS-23: invites are redeemed at the IdP's `/join`, the only place a new member's password is
//! typed. An admin mints the invite on the co-op site (RS-31); its link, and the co-op site's
//! own `/join`, lead to the IdP. The reference's `doRegister` rules are kept: handle and
//! password rules, single-use unexpired invites, a PGP key with an encryption subkey for crew,
//! the invite's scope as a grant and its group as a membership.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

const PASSWORD: &str = "a long new password";

/// The seeded admin on the co-op site.
fn admin(state: &AppState) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), "root".into());
    c
}

/// Mint an invite with the admin JSON API; returns its link.
async fn invite(state: &AppState, json: &str) -> String {
    let r = admin(state)
        .send(
            Request::post("/auth/invite").header("content-type", "application/json"),
            Body::from(json.to_string()),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    cap(&r.body, r#""link":"([^"]+)""#)
}

fn code_of(link: &str) -> String {
    let prefix = "https://sso.n3xu5.art/join?code=";
    assert!(link.starts_with(prefix), "the link goes to the IdP: {link}");
    link[prefix.len()..].to_string()
}

async fn join(c: &mut Client, code: &str, handle: &str, password: &str, key: &str) -> Res {
    c.post(
        "/join",
        &[
            ("invite", code),
            ("handle", handle),
            ("password", password),
            ("pgp_pubkey", key),
        ],
    )
    .await
}

fn public_key(encryption_subkey: bool) -> String {
    let subkeys = if encryption_subkey {
        vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .build()
                .unwrap(),
        ]
    } else {
        vec![]
    };
    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("erin <erin@example.invalid>".into())
        .subkeys(subkeys)
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    SignedPublicKey::from(sk)
        .to_armored_string(ArmorOptions::default())
        .unwrap()
}

#[tokio::test]
async fn a_member_joins_at_the_idp_and_signs_in_there() {
    let (mut idp, state) = Client::new().await;
    let r = admin(&state)
        .post("/auth/group", &[("name", "zines")])
        .await;
    assert_eq!(r.location.as_deref(), Some("/admin?msg=zines"));
    let link = invite(
        &state,
        r#"{"role":"user","group":"zines","scope":"zines:read"}"#,
    )
    .await;
    let code = code_of(&link);

    let form = idp.get(&format!("/join?code={code}")).await;
    assert_eq!(form.status, StatusCode::OK);
    assert!(
        form.body.contains(&format!("value=\"{code}\"")),
        "prefilled"
    );
    assert!(form.body.contains("type=\"password\""));

    let r = join(&mut idp, &code, "erin", PASSWORD, "").await;
    assert!(r.body.contains("Welcome, erin"), "{}", r.body);
    assert!(r.body.contains("<b>user</b>"));

    let db = state.db().await;
    let (role, fpr): (String, Option<String>) =
        sqlx::query_as("SELECT role, pgp_fpr FROM users WHERE handle = 'erin'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!((role.as_str(), fpr), ("user", None));
    let member: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_members gm JOIN users u ON u.id = gm.user_id
          JOIN mail_groups g ON g.id = gm.group_id WHERE u.handle = 'erin' AND g.name = 'zines'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(member, 1, "the invite's group");
    let grant: String = sqlx::query_scalar(
        "SELECT level FROM grants g JOIN users u ON u.id = g.user_id WHERE u.handle = 'erin' AND scope = 'zines:read'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(grant, "read", "the invite's scope");

    let again = join(&mut Client::on(&state), &code, "erin2", PASSWORD, "").await;
    assert!(again.body.contains("invalid or used invite"), "single use");

    let login = Client::on(&state).login("erin", PASSWORD).await;
    assert_eq!(login.status, StatusCode::SEE_OTHER, "{}", login.body);
    let wrong = Client::on(&state).login("erin", "not the password!").await;
    assert_ne!(wrong.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn crew_need_a_key_that_can_encrypt() {
    let (mut idp, state) = Client::new().await;
    let code = code_of(&invite(&state, r#"{"role":"crew"}"#).await);

    let r = join(&mut idp, &code, "erin", PASSWORD, "").await;
    assert!(
        r.body.contains("crew invites require a pgp public key"),
        "{}",
        r.body
    );
    let r = join(&mut idp, &code, "erin", PASSWORD, "not a key").await;
    assert!(r.body.contains("unreadable pgp key"));
    let r = join(&mut idp, &code, "erin", PASSWORD, &public_key(false)).await;
    assert!(r.body.contains("no encryption subkey"), "{}", r.body);
    assert!(
        r.body.contains(&format!("value=\"{code}\"")),
        "the code is kept"
    );

    let r = join(&mut idp, &code, "erin", PASSWORD, &public_key(true)).await;
    assert!(r.body.contains("<b>crew</b>"), "{}", r.body);
    let fpr: Option<String> = sqlx::query_scalar("SELECT pgp_fpr FROM users WHERE handle = 'erin'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert!(fpr.is_some_and(|f| f.len() == 40));
}

#[tokio::test]
async fn the_reference_rules_and_a_dead_invite() {
    let (mut idp, state) = Client::new().await;
    let code = code_of(&invite(&state, r#"{"role":"user"}"#).await);
    for (handle, password, why) in [
        ("e", PASSWORD, "handle: 2-32 chars"),
        ("erin!", PASSWORD, "handle: 2-32 chars"),
        ("erin", "short", "password: 12+ chars"),
        ("BOB", PASSWORD, "handle taken"),
        ("", PASSWORD, "invite, handle, password required"),
    ] {
        let r = join(&mut idp, &code, handle, password, "").await;
        assert!(r.body.contains(why), "{handle}: {}", r.body);
    }
    let r = join(&mut idp, "made-up", "erin", PASSWORD, "").await;
    assert!(r.body.contains("invalid or used invite"));

    // The code survived every refusal above, until it expires.
    sqlx::query("UPDATE invites SET expires_at = unixepoch() - 1")
        .execute(&state.db().await)
        .await
        .unwrap();
    let r = join(&mut idp, &code, "erin", PASSWORD, "").await;
    assert!(r.body.contains("invalid or used invite"), "expired");

    let mut cross = Client::on(&state);
    let r = cross
        .send(
            Request::post("/join")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", "https://evil.example"),
            Body::from("invite=x&handle=erin&password=aaaaaaaaaaaaaa"),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "origin-checked");
}

#[tokio::test]
async fn the_coop_site_sends_joins_to_the_idp_and_admins_get_the_link() {
    let (_, state) = Client::new().await;
    let mut coop = Client::on(&state);
    coop.host = COOP.into();
    let r = coop.get("/join?code=abc_123").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(
        r.location.as_deref(),
        Some("https://sso.n3xu5.art/join?code=abc_123")
    );
    let r = coop.get("/join").await;
    assert_eq!(r.location.as_deref(), Some("https://sso.n3xu5.art/join"));

    // The admin page's invite form flashes the link.
    let r = admin(&state)
        .post(
            "/auth/invite",
            &[("role", "user"), ("group", ""), ("scope", "")],
        )
        .await;
    let loc = r.location.unwrap();
    assert!(
        loc.starts_with("/admin?msg=https%3A%2F%2Fsso.n3xu5.art%2Fjoin%3Fcode%3D"),
        "{loc}"
    );
    // Form fields arrive as strings: an empty scope or group isn't one.
    let row: (Option<String>, Option<i64>) = sqlx::query_as("SELECT scope, group_id FROM invites")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(row.1, None);
    assert_eq!(row.0.as_deref(), Some(""), "as the reference stores it");
}

#[tokio::test]
async fn reserved_handles_are_refused_at_join_and_on_rename() {
    let (mut idp, state) = Client::new().await;
    let code = code_of(&invite(&state, r#"{"role":"user"}"#).await);
    for handle in ["admin", "WWW", "sso", "postmaster"] {
        let r = join(&mut idp, &code, handle, PASSWORD, "").await;
        assert!(
            r.body.contains("that handle is reserved"),
            "{handle}: {}",
            r.body
        );
    }
    // The invite survived the refusals.
    let r = join(&mut idp, &code, "erin", PASSWORD, "").await;
    assert!(r.body.contains("Welcome, erin"), "{}", r.body);

    // Renaming into one is refused too (a fresh sign-in, so only the name stops it).
    sqlx::query("UPDATE sessions SET auth_time = unixepoch() WHERE user_id = (SELECT id FROM users WHERE handle = 'bob')")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = Client::on(&state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    let r = bob
        .post("/account/handle", &[("new_handle", "Matrix")])
        .await;
    assert!(r.body.contains("that handle is reserved"), "{}", r.body);
}

#[tokio::test]
async fn a_configured_site_under_member_pages_reserves_its_label() {
    let config = n3xu5_web::config::Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        user_pages = true
        [[tenant]]
        domain = "studio.{COOP}"
        kind = "persona"
        "#
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    assert!(state.reserved_handle("Studio"), "a real site's label");
    assert!(!state.reserved_handle("studios"));
    assert!(state.reserved_handle("sso"), "the fixed list");
}

async fn open_state(per_hour: i64) -> AppState {
    let config = n3xu5_web::config::Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [join]
        open = true
        open_per_hour = {per_hour}
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        "#
    ))
    .unwrap();
    AppState::build(config).await.unwrap()
}

#[tokio::test]
async fn open_sign_up_makes_plain_members_and_invites_still_make_crew() {
    let state = open_state(60).await;
    let mut idp = Client::on(&state);
    let page = idp.get("/join").await;
    assert!(
        page.body.contains("Invite code (if you have one)")
            && !page.body.contains("required autocomplete=\"off\""),
        "the invite is optional: {}",
        page.body
    );

    let r = join(&mut idp, "", "newcomer", PASSWORD, "").await;
    assert!(r.body.contains("You're in as <b>user</b>"), "{}", r.body);
    let (role, invited_by): (String, Option<i64>) =
        sqlx::query_as("SELECT role, invited_by FROM users WHERE handle = 'newcomer'")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!((role.as_str(), invited_by), ("user", None));
    // D-32: encryption needs nothing from a new member, so in-browser decryption starts on.
    let js: i64 = sqlx::query_scalar("SELECT js_enabled FROM users WHERE handle = 'newcomer'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(js, 1);

    // The ordinary rules still hold without an invite.
    let r = join(&mut idp, "", "newcomer", PASSWORD, "").await;
    assert!(r.body.contains("handle taken"), "{}", r.body);
    let r = join(&mut idp, "", "short-pw", "too short", "").await;
    assert!(r.body.contains("password: 12+ chars"), "{}", r.body);
    let r = join(&mut idp, "", "admin", PASSWORD, "").await;
    assert!(r.body.contains("that handle is reserved"), "{}", r.body);

    // An invite still carries its role.
    let link = invite(&state, r#"{"role":"crew"}"#).await;
    let r = join(
        &mut idp,
        &code_of(&link),
        "crewmate",
        PASSWORD,
        &public_key(true),
    )
    .await;
    assert!(r.body.contains("You're in as <b>crew</b>"), "{}", r.body);
    let js: i64 = sqlx::query_scalar("SELECT js_enabled FROM users WHERE handle = 'crewmate'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(js, 1);
}

#[tokio::test]
async fn open_sign_up_is_capped_per_hour_and_off_by_default() {
    let state = open_state(2).await;
    let mut idp = Client::on(&state);
    for h in ["first-one", "second-one"] {
        let r = join(&mut idp, "", h, PASSWORD, "").await;
        assert!(r.body.contains("You're in"), "{h}: {}", r.body);
    }
    let r = join(&mut idp, "", "third-one", PASSWORD, "").await;
    assert!(r.body.contains("try again in an hour"), "{}", r.body);

    // The default config is invite-only, as the reference was.
    let (mut closed, _) = Client::new().await;
    let r = join(&mut closed, "", "nobody-here", PASSWORD, "").await;
    assert!(
        r.body.contains("invite, handle, password required"),
        "{}",
        r.body
    );
}
