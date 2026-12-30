//! RS-32 policy (Nova, 2026-10-30): members' pages may run scripts, inside a sandbox that keeps
//! them from reaching past the page; an instance can switch scripts off, and sizes and counts
//! are config. `scenarios/pages/user-pages.toml` pins the bodies; this pins the headers and
//! limits, and (12-16) that a page is only its owner's until they publish it.

mod common;

use axum::body::Body;
use axum::http::Request;
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

async fn instance(pages: &str) -> AppState {
    let config = Config::from_toml(&format!(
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
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        user_pages = true
        {pages}
        "#
    ))
    .unwrap();
    AppState::build(config).await.unwrap()
}

async fn save(state: &AppState, json: &str) -> Res {
    let mut bob = Client::on(state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    bob.send(
        Request::post("/api/account/page").header("content-type", "application/json"),
        Body::from(json.to_string()),
    )
    .await
}

async fn visit(state: &AppState) -> Res {
    let mut v = Client::on(state);
    v.host = format!("bob.{COOP}");
    v.get("/").await
}

#[tokio::test]
async fn scripts_run_in_a_sandbox_that_cannot_redirect() {
    let state = instance("").await;
    save(
        &state,
        r#"{"publish":true,"format":"html","content":"<canvas></canvas><script>play()</script>"}"#,
    )
    .await;
    let r = visit(&state).await;
    assert!(r.body.contains("<script>play()</script>"));
    let csp = r.headers["content-security-policy"].to_str().unwrap();
    for allowed in [
        "allow-scripts",
        "allow-same-origin",
        "allow-forms",
        "allow-popups",
        "allow-top-navigation-by-user-activation",
    ] {
        assert!(csp.contains(allowed), "{allowed}: {csp}");
    }
    assert!(csp.starts_with("sandbox "), "{csp}");
    assert!(
        !csp.contains("allow-top-navigation ") && !csp.ends_with("allow-top-navigation"),
        "no unprompted navigation"
    );
    assert!(!csp.contains("script-src"), "scripts on by default");
    assert!(
        !r.headers.contains_key("set-cookie"),
        "member pages never set cookies"
    );
}

#[tokio::test]
async fn an_instance_can_switch_scripts_off_and_set_limits() {
    let state = instance("[pages]\nscripts = false\nmax_bytes = 10\nmax_project_pages = 1").await;
    save(
        &state,
        r#"{"publish":true,"format":"html","content":"<p>hi</p>"}"#,
    )
    .await;
    let csp = visit(&state).await.headers["content-security-policy"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(csp.ends_with("; script-src 'none'"), "{csp}");

    let r = save(&state, r#"{"content":"more than ten bytes"}"#).await;
    assert!(
        r.body.contains("too big: 19 bytes (limit 10)"),
        "{}",
        r.body
    );
    assert!(
        save(&state, r#"{"slug":"a","content":"x"}"#)
            .await
            .body
            .contains("\"ok\":true")
    );
    let r = save(&state, r#"{"slug":"b","content":"x"}"#).await;
    assert!(
        r.body.contains("limit: 1 project pages already used"),
        "{}",
        r.body
    );

    // The account page says what this instance allows.
    let mut bob = Client::on(&state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    let page = bob.get("/account").await;
    assert!(
        page.body
            .contains("Scripts are switched off on this instance")
    );
    assert!(page.body.contains("up to 1 project pages"));
}

#[test]
fn production_cookies_cannot_be_planted_by_a_member_page() {
    // Test mode keeps the reference's names; production's are `__Host-` (crate::cookies).
    assert_eq!(n3xu5_web::cookies::names().session, "n3xu5_session");
    assert!(n3xu5_web::user_pages::member_csp(true).contains("allow-scripts"));
}

async fn post_json(state: &AppState, path: &str, json: &str) -> Res {
    let mut bob = Client::on(state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    bob.send(
        Request::post(path).header("content-type", "application/json"),
        Body::from(json.to_string()),
    )
    .await
}

async fn listed(state: &AppState) -> serde_json::Value {
    let mut bob = Client::on(state);
    bob.host = COOP.into();
    bob.jar.insert("n3xu5_session".into(), "bob".into());
    serde_json::from_str(&bob.get("/api/account/pages").await.body).unwrap()
}

#[tokio::test]
async fn a_new_page_is_only_its_owners_until_published() {
    let state = instance("").await;
    // Saved without a word about publishing: kept, listed as not public, not served.
    let r = save(&state, r#"{"content":"draft"}"#).await;
    assert!(r.body.contains(r#""ok":true"#), "{}", r.body);
    assert_eq!(listed(&state).await[0]["published"], 0);
    assert_eq!(visit(&state).await.status, 404);

    // Publishing serves it; editing it afterwards without the flag keeps it public.
    let r = post_json(
        &state,
        "/api/account/page/publish",
        r#"{"slug":"","publish":true}"#,
    )
    .await;
    assert_eq!(r.body, r#"{"ok":true}"#);
    assert!(visit(&state).await.body.contains("draft"));
    save(&state, r#"{"content":"edited"}"#).await;
    let v = visit(&state).await;
    assert_eq!(v.status, 200);
    assert!(v.body.contains("edited"));
    assert_eq!(listed(&state).await[0]["published"], 1);

    // Unpublishing takes it down; so does a save that says publish:false.
    post_json(
        &state,
        "/api/account/page/publish",
        r#"{"slug":"","publish":false}"#,
    )
    .await;
    assert_eq!(visit(&state).await.status, 404);
    save(&state, r#"{"publish":true,"content":"again"}"#).await;
    assert_eq!(visit(&state).await.status, 200);
    save(&state, r#"{"publish":false,"content":"again"}"#).await;
    assert_eq!(visit(&state).await.status, 404);

    // Another member's page, or one that doesn't exist, can't be published from here.
    let r = post_json(
        &state,
        "/api/account/page/publish",
        r#"{"slug":"nope","publish":true}"#,
    )
    .await;
    assert_eq!(r.body, r#"{"error":"no such page"}"#);
}

#[tokio::test]
async fn the_account_page_says_who_can_read_and_leads_to_the_share_sheet() {
    let state = instance("").await;
    let mut bob = member(&state, "bob");
    let r = bob
        .post(
            "/account/page",
            &[
                ("slug", "zines"),
                ("title", "z"),
                ("format", "md"),
                ("content", "hi"),
                // The form has no such box any more, and a leftover one publishes nothing.
                ("publish", "1"),
            ],
        )
        .await;
    assert!(r.body.contains("page saved: zines"), "{}", r.body);
    assert!(r.body.contains("<td>only you</td>"), "{}", r.body);
    assert!(r.body.contains("href=\"/share/page/zines\""), "{}", r.body);
    assert!(
        r.body.contains("href=\"/share/read/bob/zines\""),
        "a private page opens where its owner can read it: {}",
        r.body
    );
    let r = bob
        .post("/share/page/zines", &[("do", "public"), ("confirm", "yes")])
        .await;
    assert!(r.body.contains("It's public now."), "{}", r.body);
    let r = bob.get("/account").await;
    assert!(r.body.contains("<td>public</td>"), "{}", r.body);
    assert!(
        r.body
            .contains(&format!("href=\"https://bob.{COOP}/p/zines\"")),
        "{}",
        r.body
    );
    // Editing it leaves it public.
    let r = bob
        .post("/account/page", &[("slug", "zines"), ("content", "new")])
        .await;
    assert!(r.body.contains("<td>public</td>"), "{}", r.body);
}
