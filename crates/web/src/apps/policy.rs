//! `/terms`, `/privacy` and `/report` (Nova, 2026-11-04: open sign-up needs them). Not in the
//! reference. The two policies are plain HTML in `static-pages/` so they're easy to edit; a
//! report is filed as a support ticket ("abuse report: …"), so it lands in the queue admins
//! already work, and the reporter gets the same private tracking link a ticket gives.
//!
//! The content policy (Vault `standards/content-policy.md`) asks for an abuse-report path and
//! takedown before member content is served; disabling an account already stops its pages.

use std::collections::BTreeMap;

use axum::Extension;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};

use super::{App, esc};
use crate::config::TenantKind;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::Bucket;
use crate::state::AppState;
use crate::{ClientIp, Tenant};

const TERMS: &str = include_str!("../../static-pages/terms.html");
const PRIVACY: &str = include_str!("../../static-pages/privacy.html");

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/terms", get(terms))
        .route("/privacy", get(privacy))
        .route("/report", any(report))
}

fn doc(app: &App, title: &str, body: &str, status: StatusCode) -> Response {
    super::doc(title, body, status, app.session.as_ref(), "")
}

/// The policies are linked from the IdP's join page too, so they render in either shell: the
/// app's on a co-op site, the IdP's on the sign-in host (which has no app site of its own).
#[derive(askama::Template)]
#[template(path = "idp/policy.html")]
struct IdpPolicy<'a> {
    host: &'a str,
    title: &'a str,
    body: &'a str,
}

fn policy(
    state: &AppState,
    tenant: &Tenant,
    app: Result<App, AppError>,
    title: &str,
    body: &str,
) -> Response {
    if tenant.kind == TenantKind::Idp {
        use askama::Template as _;
        // Support, reports and settings live on the co-op site that signs in here.
        let coop = state
            .0
            .config
            .tenants
            .iter()
            .find(|t| {
                t.kind == TenantKind::Coop && t.idp.as_deref() == Some(tenant.domain.as_str())
            })
            .map(|t| t.domain.clone());
        let body = match coop {
            Some(c) => body
                .replace("href=\"/terms\"", "href=\"\u{1}terms\"")
                .replace("href=\"/privacy\"", "href=\"\u{1}privacy\"")
                .replace("href=\"/", &format!("href=\"https://{c}/"))
                .replace("href=\"\u{1}", "href=\"/"),
            None => body.to_string(),
        };
        return crate::idp::page(
            StatusCode::OK,
            IdpPolicy {
                host: tenant.domain.as_str(),
                title,
                body: &body,
            }
            .render(),
        );
    }
    match app {
        Ok(app) => doc(&app, title, body, StatusCode::OK),
        Err(e) => e.into_response(),
    }
}

async fn terms(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    policy(&state, &t, app, "terms", TERMS)
}

async fn privacy(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    policy(&state, &t, app, "privacy", PRIVACY)
}

/// What a report can be about. The first two are the hard exclusions that need the fastest
/// response; the rest map onto the terms.
const KINDS: [(&str, &str); 8] = [
    ("child-abuse", "sexual material involving a child"),
    ("trafficking", "human trafficking"),
    ("violence", "threats, calls to violence, violent extremism"),
    ("harassment", "harassment or someone's private information"),
    ("impersonation", "impersonation"),
    ("malware", "malware, phishing or attacks"),
    ("spam", "spam"),
    ("other", "something else"),
];

fn report_form(app: &App, f: &BTreeMap<String, String>, note: &str) -> Response {
    let v = |k: &str| esc(f.get(k).map_or("", String::as_str));
    let chosen = f.get("kind").map_or("", String::as_str);
    let options: String = KINDS
        .iter()
        .map(|(k, label)| {
            let sel = if *k == chosen { " selected" } else { "" };
            format!("<option value=\"{k}\"{sel}>{label}</option>")
        })
        .collect();
    doc(
        app,
        "report a problem",
        &format!(
            "<h1>report a problem</h1>
{note}
<p class=\"hint\">Tell us what breaks the <a href=\"/terms\">terms</a> and where it is. You don't need an account.</p>
<p class=\"note\"><strong>Never attach or copy abusive images</strong>, of children above all: sending them is a crime in itself. Give us the address and we'll take it from there.</p>
<form method=\"post\" action=\"/report\">
  <label>what is it</label><select name=\"kind\" required><option value=\"\"{none}>choose one</option>{options}</select>
  <label>where (a link, a handle, or a page address)</label><input name=\"where\" required value=\"{}\">
  <label>anything else we should know</label><textarea name=\"details\">{}</textarea>
  <label>contact (optional, if you want to hear back: Signal, an email, whatever you check)</label><input name=\"contact\" value=\"{}\">
  <input type=\"submit\" value=\"send report →\"></form>
<p class=\"hint\">If someone is in danger right now, contact your local emergency services first.</p>",
            v("where"),
            v("details"),
            v("contact"),
            none = if chosen.is_empty() { " selected disabled" } else { " disabled" },
        ),
        StatusCode::OK,
    )
}

async fn report(
    app: App,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let empty = BTreeMap::new();
    if method != Method::POST {
        return Ok(report_form(&app, &empty, ""));
    }
    if !origin_ok(&headers) {
        return Ok(report_form(&app, &empty, "<p class=\"err\">bad origin</p>"));
    }
    if !state.limiters().await.allow(Bucket::Msg, &ip) {
        return Ok(report_form(&app, &empty, "<p class=\"err\">slow down.</p>"));
    }
    let f: BTreeMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    let field = |k: &str| f.get(k).map_or("", String::as_str).trim();
    let Some((kind, label)) = KINDS.iter().find(|(k, _)| *k == field("kind")) else {
        return Ok(report_form(
            &app,
            &f,
            "<p class=\"err\">choose what it is</p>",
        ));
    };
    if field("where").is_empty() {
        return Ok(report_form(
            &app,
            &f,
            "<p class=\"err\">say where it is</p>",
        ));
    }
    let urgent = matches!(*kind, "child-abuse" | "trafficking");
    let subject = format!(
        "abuse report{}: {label}",
        if urgent { " (URGENT)" } else { "" }
    );
    let message = format!(
        "kind: {kind}\nwhere: {}\n\n{}",
        field("where"),
        field("details")
    );
    let token = crate::idp::new_token();
    let db = state.db().await;
    let ticket_id: i64 = sqlx::query_scalar(
        "INSERT INTO tickets (token, user_id, contact, subject) VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(&token)
    .bind(app.session.as_ref().map(|s| s.user_id.0))
    .bind(field("contact"))
    .bind(&subject)
    .fetch_one(&db)
    .await?;
    sqlx::query("INSERT INTO ticket_messages (ticket_id, author, body) VALUES (?, ?, ?)")
        .bind(ticket_id)
        .bind(app.session.as_ref().map_or("guest", |s| s.handle.as_str()))
        .bind(&message)
        .execute(&db)
        .await?;
    Ok(doc(
        &app,
        "report sent",
        &format!(
            "<h1>report sent</h1>
<p class=\"ok\">Thank you. An admin will look at it{}.</p>
<p>Your private link to follow it up (bookmark it; it's the only way back without an account):</p>
<p><a href=\"/support/t/{token}\">/support/t/{token}</a></p>",
            if urgent { " first" } else { "" }
        ),
        StatusCode::OK,
    ))
}
