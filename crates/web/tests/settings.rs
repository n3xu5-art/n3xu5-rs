//! RS-81: the settings page lists every setting, and the display preferences are saved here.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_web::state::AppState;

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn post_origin(c: &mut Client, path: &str, origin: Option<&str>, form: &str) -> Res {
    let mut req = Request::post(path).header("content-type", "application/x-www-form-urlencoded");
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    c.send(req, Body::from(form.to_string())).await
}

#[tokio::test]
async fn signed_out_the_page_offers_sign_in() {
    let (_, state) = Client::new().await;
    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    let r = nobody.get("/settings").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body.contains("href=\"/settings/login\""),
        "signed out: sign in at the IdP"
    );
}

#[tokio::test]
async fn the_page_lists_every_section_and_the_idp_links() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/settings").await;
    assert_eq!(r.status, StatusCode::OK);
    for part in [
        "<h1>settings</h1>",
        "<h2>account</h2>",
        "<h2>sign-in and security</h2>",
        "<h2>display</h2>",
        "<h2>chat</h2>",
        "href=\"/account\"",
        "href=\"/chat\"",
        "href=\"https://sso.n3xu5.art/security\"",
        "href=\"https://sso.n3xu5.art/recovery\"",
        "href=\"https://sso.n3xu5.art/password\"",
    ] {
        assert!(r.body.contains(part), "{part} not in page:\n{}", r.body);
    }
}

#[tokio::test]
async fn a_good_post_saves_the_display_settings() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");

    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "week_start=1&clock_24h=0",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location.as_deref(), Some("/settings?saved=1"));

    let stored: (i64, i64) =
        sqlx::query_as("SELECT week_start, clock_24h FROM users WHERE handle = 'bob'")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(stored, (1, 0));

    let r = bob.get("/settings?saved=1").await;
    assert!(r.body.contains("<p class=\"ok\">saved.</p>"), "{}", r.body);
    assert!(
        r.body
            .contains("<option value=\"1\" selected>Monday</option>"),
        "{}",
        r.body
    );
    assert!(
        r.body
            .contains("<option value=\"0\" selected>12-hour (2:30 pm)</option>"),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn an_out_of_range_value_is_a_bad_request() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "week_start=7&clock_24h=1",
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_post_from_another_origin_is_forbidden() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    // No Origin at all passes, like every other form on the site (`origin_ok`).
    let r = post_origin(&mut bob, "/settings", None, "week_start=1&clock_24h=1").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://evil.example"),
        "week_start=1&clock_24h=1",
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}
