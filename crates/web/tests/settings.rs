//! RS-81: the settings page lists every setting, and the display preferences are saved here.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use regex::Regex;

fn body_start(body: &str) -> &str {
    let at = body.find("<body>").expect("a body element") + "<body>".len();
    &body[at..]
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
    assert!(
        r.body.contains("<p class=\"err\">bad origin</p>"),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn every_display_allowlist_refuses_an_unknown_value() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    for form in [
        "week_start=7",
        "clock_24h=2",
        "date_format=nope",
        "calendar_system=martian",
        "numerals=roman",
        "time_zone=../../etc",
        "time_zone=Europe%2FBerlin%20x",
    ] {
        let r = post_origin(&mut bob, "/settings", Some("https://n3xu5.art"), form).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{form}");
    }
}

#[tokio::test]
async fn every_week_start_saves_and_shows() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    for start in 0..=6 {
        let r = post_origin(
            &mut bob,
            "/settings",
            Some("https://n3xu5.art"),
            &format!("week_start={start}&clock_24h=1"),
        )
        .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "week_start={start}");
        let stored: i64 = sqlx::query_scalar("SELECT week_start FROM users WHERE handle = 'bob'")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
        assert_eq!(stored, start);
        let r = bob.get("/settings").await;
        let name = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ][start as usize];
        assert!(
            r.body.contains(&format!(
                "<option value=\"{start}\" selected>{name}</option>"
            )),
            "week_start={start} not selected:\n{}",
            r.body
        );
    }
}

#[tokio::test]
async fn the_date_preferences_are_saved_and_exported_in_the_page() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "date_format=long&calendar_system=hebrew&numerals=arab&time_zone=Europe%2FBerlin",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let stored: (String, String, String, String) = sqlx::query_as(
        "SELECT date_format, time_zone, calendar_system, numerals
           FROM users WHERE handle = 'bob'",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(
        stored,
        (
            "long".to_string(),
            "Europe/Berlin".to_string(),
            "hebrew".to_string(),
            "arab".to_string()
        )
    );
    let r = bob.get("/settings").await;
    assert!(
        r.body
            .contains("<option value=\"long\" selected>6 November 2026</option>"),
        "{}",
        r.body
    );
    assert!(
        r.body
            .contains("<option value=\"hebrew\" selected>hebrew</option>"),
        "{}",
        r.body
    );
    assert!(
        r.body.contains("<option selected>Europe/Berlin</option>"),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn return_only_accepts_the_calendar() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");

    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "week_start=1&return=%2Fcal",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location.as_deref(), Some("/cal"));

    // Anything else is ignored (no open redirect).
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "week_start=1&return=https%3A%2F%2Fevil.example",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location.as_deref(), Some("/settings?saved=1"));
}

#[tokio::test]
async fn a_signed_in_page_starts_with_the_skip_link_and_has_one_main() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/settings").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        body_start(&r.body).starts_with("<a class=\"skip\" href=\"#main\">skip to content</a>"),
        "the skip link isn't the first element of the body:\n{}",
        r.body
    );
    assert_eq!(r.body.matches("<main id=\"main\">").count(), 1);
    assert_eq!(r.body.matches("</main>").count(), 1);
}

#[tokio::test]
async fn every_settings_label_points_at_exactly_one_control() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = bob.get("/settings").await;
    assert_eq!(r.status, StatusCode::OK);
    let label = Regex::new(r#"<label for="([^"]+)">"#).unwrap();
    let mut labels = 0;
    for cap in label.captures_iter(&r.body) {
        labels += 1;
        let id = &cap[1];
        let control = format!("id=\"{id}\"");
        assert_eq!(
            r.body.matches(&control).count(),
            1,
            "label for {id} should point at exactly one control:\n{}",
            r.body
        );
    }
    assert!(labels >= 6, "only {labels} labelled controls on /settings");
}

#[tokio::test]
async fn the_idp_login_page_has_the_skip_link_and_a_main() {
    let (mut idp, _state) = Client::new().await;
    let r = idp.get("/login").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        body_start(&r.body).starts_with("<a class=\"skip\" href=\"#main\">skip to content</a>"),
        "the skip link isn't the first element of the IdP body:\n{}",
        r.body
    );
    assert!(
        r.body.contains("<main id=\"main\""),
        "the IdP page has no main landmark:\n{}",
        r.body
    );
}

fn signed_out(state: &n3xu5_web::state::AppState) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c
}

#[tokio::test]
async fn choosing_light_saves_it_and_links_the_stylesheet() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "theme=light",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    let stored: String = sqlx::query_scalar("SELECT theme FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(stored, "light");

    let r = bob.get("/settings").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body
            .contains("<option value=\"light\" selected>light</option>"),
        "{}",
        r.body
    );
    assert_eq!(
        r.body
            .matches("<link rel=\"stylesheet\" href=\"/theme.css?t=light\">")
            .count(),
        1,
        "exactly one theme link:\n{}",
        r.body
    );
}

#[tokio::test]
async fn a_tampered_theme_stores_the_default_and_links_nothing() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "theme=%3Cscript%3E",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);

    let stored: String = sqlx::query_scalar("SELECT theme FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(stored, "", "only a preset name (or nothing) is stored");

    let r = bob.get("/settings").await;
    assert!(!r.body.contains("/theme.css"), "{}", r.body);
    assert!(
        r.body
            .contains("<option value=\"\" selected>site default</option>"),
        "{}",
        r.body
    );
}

#[tokio::test]
async fn a_form_without_theme_keeps_the_stored_choice() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "theme=light",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    // The calendar page's own display form posts this handler, without a theme field.
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "week_start=1",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    let stored: String = sqlx::query_scalar("SELECT theme FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(stored, "light");

    let r = bob.get("/settings").await;
    assert_eq!(
        r.body
            .matches("<link rel=\"stylesheet\" href=\"/theme.css?t=light\">")
            .count(),
        1,
        "{}",
        r.body
    );
}

#[tokio::test]
async fn choosing_large_shows_it_selected_and_links_the_size() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "text_size=l",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    let stored: String = sqlx::query_scalar("SELECT text_size FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(stored, "l");

    let r = bob.get("/settings").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body
            .contains("<option value=\"l\" selected>large</option>"),
        "{}",
        r.body
    );
    assert_eq!(
        r.body
            .matches("<link rel=\"stylesheet\" href=\"/theme.css?t=&s=l\">")
            .count(),
        1,
        "exactly one size link:\n{}",
        r.body
    );
}

#[tokio::test]
async fn theme_css_serves_a_size_with_the_look() {
    let (_, state) = Client::new().await;
    let mut c = signed_out(&state);

    let r = c.get("/theme.css?t=light&s=xl").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body,
        format!(
            "{}{}",
            n3xu5_web::theme::Theme::Light.css(),
            "html{font-size:130%}"
        )
    );
    assert_eq!(
        r.headers.get("cache-control").unwrap().to_str().unwrap(),
        "public, max-age=3600"
    );

    // An unknown size adds nothing; the look is still the default.
    let r = c.get("/theme.css?s=nonsense").await;
    assert_eq!(r.body, n3xu5_web::theme::Theme::Default.css());
}

#[tokio::test]
async fn a_form_without_text_size_keeps_the_stored_size() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "text_size=l",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    // The calendar page's own display form posts this handler, without a text size field.
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "week_start=1",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    let stored: String = sqlx::query_scalar("SELECT text_size FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(stored, "l");

    let r = bob.get("/settings").await;
    assert_eq!(
        r.body
            .matches("<link rel=\"stylesheet\" href=\"/theme.css?t=&s=l\">")
            .count(),
        1,
        "{}",
        r.body
    );
}

#[tokio::test]
async fn theme_css_serves_a_preset_to_anyone() {
    let (_, state) = Client::new().await;
    let mut c = signed_out(&state);

    let r = c.get("/theme.css?t=light").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.headers.get("content-type").unwrap().to_str().unwrap(),
        "text/css; charset=utf-8"
    );
    assert_eq!(
        r.headers.get("cache-control").unwrap().to_str().unwrap(),
        "public, max-age=3600"
    );
    assert_eq!(r.body, n3xu5_web::theme::Theme::Light.css());

    let r = c.get("/theme.css?t=system").await;
    assert_eq!(r.body, n3xu5_web::theme::Theme::System.css());

    let r = c.get("/theme.css?t=nonsense").await;
    assert_eq!(r.body, n3xu5_web::theme::Theme::Default.css());

    let r = c.get("/theme.css").await;
    assert_eq!(r.body, n3xu5_web::theme::Theme::Default.css());
}

#[tokio::test]
async fn a_member_on_the_default_has_no_theme_link_and_a_signed_out_page_has_the_plain_one() {
    let (_, state) = Client::new().await;
    // With the nav, the default member gets no theme link at all (RS-101).
    let mut bob = member(&state, "bob");
    let r = bob.get("/settings").await;
    assert!(!r.body.contains("/theme.css"), "{}", r.body);

    // Without the nav the page links the personal route, which answers with the default for a
    // signed-out visitor (RS-102).
    let mut nobody = signed_out(&state);
    let r = nobody.get("/settings").await;
    assert_eq!(
        r.body
            .matches("<link rel=\"stylesheet\" href=\"/theme.css\">")
            .count(),
        1,
        "{}",
        r.body
    );
    assert!(!r.body.contains("/theme.css?t="), "{}", r.body);
}

#[tokio::test]
async fn theme_css_without_t_is_private_and_follows_the_member() {
    let (_, state) = Client::new().await;

    // Signed out: the default. It may depend on the cookie, so it's private.
    let mut nobody = signed_out(&state);
    let r = nobody.get("/theme.css").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, n3xu5_web::theme::Theme::Default.css());
    assert_eq!(
        r.headers.get("cache-control").unwrap().to_str().unwrap(),
        "private, no-store"
    );
    assert_eq!(r.headers.get("vary").unwrap().to_str().unwrap(), "Cookie");

    // The member chose light: the site's /theme.css without `t` follows them.
    let mut bob = member(&state, "bob");
    let r = post_origin(
        &mut bob,
        "/settings",
        Some("https://n3xu5.art"),
        "theme=light",
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let r = bob.get("/theme.css").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, n3xu5_web::theme::Theme::Light.css());
    assert_eq!(
        r.headers.get("cache-control").unwrap().to_str().unwrap(),
        "private, no-store"
    );

    // A page drawn without the bar carries exactly one plain link, no `?t=`.
    let r = bob.get("/support").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body
            .matches("<link rel=\"stylesheet\" href=\"/theme.css\">")
            .count(),
        1,
        "{}",
        r.body
    );
    assert!(!r.body.contains("/theme.css?t="), "{}", r.body);
}

#[tokio::test]
async fn the_app_can_ask_for_the_display_settings_and_nothing_else() {
    let (mut c, state) = Client::new().await;
    c.host = COOP.into();
    assert_eq!(
        c.get("/api/settings").await.status,
        StatusCode::UNAUTHORIZED
    );
    let mut alice = member(&state, "alice");
    let r = alice.get("/api/settings").await;
    let body: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    let mut names: Vec<&String> = body.as_object().unwrap().keys().collect();
    names.sort();
    assert_eq!(
        names,
        [
            "clock_24h",
            "date_format",
            "text_size",
            "theme",
            "time_zone",
            "week_start"
        ]
    );
}
