//! RS-32: the management portal, now signed into through the IdP (the reference used one
//! shared Basic-auth password). A grant (or admin) opens it; static pages resolve like
//! Cloudflare's assets; `/media/*` streams from the store with the reference's range rules.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::{Key, Namespace};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

const PORTAL: &str = "management.n0v4-n3xu5.art";

fn assets() -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("portal-assets");
    std::fs::create_dir_all(dir.join("viewer")).unwrap();
    std::fs::write(dir.join("index.html"), "<p>index</p>").unwrap();
    std::fs::write(dir.join("brand.html"), "<p>brand</p>").unwrap();
    std::fs::write(dir.join("viewer/statement.html"), "<p>statement</p>").unwrap();
    std::fs::write(dir.join("style.css"), "p{}").unwrap();
    dir
}

fn config(portal_tenant: &str) -> Config {
    Config::from_toml(&format!(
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
        {portal_tenant}
        "#
    ))
    .unwrap()
}

async fn portal_state() -> AppState {
    AppState::build(config(&format!(
        r#"[[tenant]]
        domain = "{PORTAL}"
        kind = "persona"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        [tenant.portal]
        assets = "{}""#,
        assets().display()
    )))
    .await
    .unwrap()
}

fn on_portal(state: &AppState, session: Option<&str>) -> Client {
    let mut c = Client::on(state);
    c.host = PORTAL.into();
    if let Some(s) = session {
        c.jar.insert("n3xu5_session".into(), s.into());
    }
    c
}

async fn grant(state: &AppState, handle: &str) {
    sqlx::query("INSERT INTO grants (user_id, scope, level) SELECT id, 'portal:management', 'read' FROM users WHERE handle = ?")
        .bind(handle)
        .execute(&state.db().await)
        .await
        .unwrap();
}

#[tokio::test]
async fn sign_in_goes_through_the_idp_and_a_grant_opens_it() {
    let state = portal_state().await;

    let mut nobody = on_portal(&state, None);
    let r = nobody.get("/").await;
    assert!(r.body.contains("href=\"/portal/login\""), "{}", r.body);
    assert!(
        !r.body.contains("type=\"password\""),
        "never a password field here"
    );
    let r = nobody.get("/portal/login").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(
        r.location
            .unwrap()
            .starts_with("https://sso.n3xu5.art/oidc/authorize?")
    );

    let mut bob = on_portal(&state, Some("bob"));
    assert_eq!(
        bob.get("/").await.status,
        StatusCode::FORBIDDEN,
        "no grant yet"
    );
    grant(&state, "bob").await;
    for (path, want) in [
        ("/", "<p>index</p>"),
        ("/index.html", "<p>index</p>"),
        ("/brand", "<p>brand</p>"),
        ("/brand.html", "<p>brand</p>"),
        ("/viewer/statement", "<p>statement</p>"),
    ] {
        let r = bob.get(path).await;
        assert_eq!(
            (r.status, r.body.as_str()),
            (StatusCode::OK, want),
            "{path}"
        );
    }
    let css = bob.get("/style.css").await;
    assert_eq!(css.headers["content-type"], "text/css; charset=utf-8");
    for path in [
        "/missing",
        "/../Cargo.toml",
        "/viewer/%2e%2e/%2e%2e/Cargo.toml",
        "/board",
    ] {
        assert_eq!(bob.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
    // After sign-in the round trip lands on /portal.
    assert_eq!(bob.get("/portal").await.location.as_deref(), Some("/"));

    // Admins always can; another member's grant elsewhere doesn't count.
    assert_eq!(
        on_portal(&state, Some("root")).get("/").await.status,
        StatusCode::OK
    );
    assert_eq!(
        on_portal(&state, Some("alice")).get("/").await.status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn media_streams_with_the_reference_range_rules() {
    let state = portal_state().await;
    grant(&state, "bob").await;
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 90 + 33) as u8).collect();
    state
        .store()
        .await
        .put(
            Namespace::Media,
            &Key::parse("clips/a.mp4").unwrap(),
            bytes.clone().into(),
        )
        .await
        .unwrap();
    let mut bob = on_portal(&state, Some("bob"));

    let mut range = async |h: &str| {
        bob.send(
            Request::get("/media/clips/a.mp4").header("range", h),
            Body::empty(),
        )
        .await
    };
    let r = range("bytes=10-19").await;
    assert_eq!(r.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(r.headers["content-range"], "bytes 10-19/1000");
    assert_eq!(r.headers["content-length"], "10");
    assert_eq!(r.body.as_bytes(), &bytes[10..20]);
    let r = range("bytes=-100").await;
    assert_eq!(r.headers["content-range"], "bytes 900-999/1000");
    let r = range("bytes=990-5000").await;
    assert_eq!(r.headers["content-range"], "bytes 990-999/1000");
    assert_eq!(
        range("bytes=0-1,5-6").await.status,
        StatusCode::RANGE_NOT_SATISFIABLE
    );

    let r = bob.get("/media/clips/a.mp4").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers["content-type"], "video/mp4");
    assert_eq!(r.headers["accept-ranges"], "bytes");
    assert_eq!(r.headers["content-length"], "1000");
    assert!(!r.headers.contains_key("content-disposition"));
    let r = bob.get("/media/clips/a.mp4?download").await;
    assert_eq!(
        r.headers["content-disposition"],
        "attachment; filename=\"clips/a.mp4\""
    );
    assert_eq!(
        bob.get("/media/nope.mp4").await.status,
        StatusCode::NOT_FOUND
    );

    // Media is behind the same gate.
    assert_eq!(
        on_portal(&state, Some("alice"))
            .get("/media/clips/a.mp4")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn a_portal_must_be_a_persona_relying_party() {
    let dir = assets();
    for bad in [
        format!(
            "[[tenant]]\ndomain = \"{PORTAL}\"\nkind = \"persona\"\n[tenant.portal]\nassets = \"{}\"",
            dir.display()
        ),
        format!(
            "[[tenant]]\ndomain = \"{PORTAL}\"\nkind = \"persona\"\nidp = \"{HOST}\"\nsso_client = \"x\"\n[tenant.portal]\nassets = \"/no/such/dir\""
        ),
    ] {
        assert!(AppState::build(config(&bad)).await.is_err(), "{bad}");
    }
}
