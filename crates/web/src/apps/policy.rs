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
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};

use n3xu5_core::policy::js_len;

use super::{App, esc};
use crate::config::TenantKind;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::Bucket;
use crate::state::AppState;
use crate::{ClientIp, Tenant};

const TERMS: &str = include_str!("../../static-pages/terms.html");
const PRIVACY: &str = include_str!("../../static-pages/privacy.html");
/// What the page says of Backblaze B2 while it has only our backups, and once `[files.remote]` sends
/// members' files there: the page says so from the same start on that the files may go.
const BACKUPS_ONLY: &str =
    "<li><strong>Backblaze B2</strong> stores our nightly backups. We encrypt them before they leave the server, with
a key that is not on the server.";
const FILES_TOO: &str = include_str!("../../static-pages/privacy-bucket.html");
const CREDITS: &str = concat!(
    include_str!("../../static-pages/credits.html"),
    include_str!("../../static-pages/credits-rust.html"),
);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/terms", get(terms))
        .route("/privacy", get(privacy))
        .route("/credits", get(credits))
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

/// The terms and the privacy page are long text, so their paragraphs and lists get space. The look has none.
const SPACE: &str = "<style>.wrap p:not(.brand,.fine),.wrap li{margin:0 0 .6rem}.wrap ul{margin:.4rem 0;margin-inline-start:1.2rem}</style>";

pub(super) fn policy(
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
    policy(&state, &t, app, "terms", &[SPACE, TERMS].concat())
}

async fn privacy(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    let page = match state.0.config.files.remote {
        Some(_) => PRIVACY.replace(BACKUPS_ONLY, FILES_TOO),
        None => PRIVACY.to_string(),
    };
    policy(&state, &t, app, "privacy", &[SPACE, &page].concat())
}

async fn credits(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    policy(&state, &t, app, "credits", CREDITS)
}

/// An intimate image that the person in it did not permit. It has a page and a limit of 48 hours of its own
/// ([`super::intimate`]).
pub(super) const INTIMATE: (&str, &str) = (
    super::intimate::KIND,
    "an intimate image that the person in it did not permit, real or made by a computer",
);

/// What a report can be about. The first three need the fastest response; the rest map onto the
/// terms.
const KINDS: [(&str, &str); 9] = [
    ("child-abuse", "sexual material involving a child"),
    INTIMATE,
    ("trafficking", "human trafficking"),
    ("violence", "threats, calls to violence, violent extremism"),
    ("harassment", "harassment or someone's private information"),
    ("impersonation", "impersonation"),
    ("malware", "malware, phishing or attacks"),
    ("spam", "spam"),
    ("other", "something else"),
];

/// The subject of the ticket a report becomes.
pub(super) fn report_subject(kind: &str, label: &str) -> String {
    let urgent = matches!(kind, "child-abuse" | "trafficking") || kind == INTIMATE.0;
    format!(
        "abuse report{}: {label}",
        if urgent { " (URGENT)" } else { "" }
    )
}

/// The kind of report whose ticket has this subject. It is exactly one that `/report` writes, so none
/// of it is a person's words.
pub(super) fn kind_of(subject: &str) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(kind, label)| report_subject(kind, label) == subject)
        .map(|(kind, _)| *kind)
}

pub(super) fn is_report(subject: &str) -> bool {
    kind_of(subject).is_some()
}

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
<p class=\"note\"><strong>Did someone publish an intimate image of you, real or made by a computer?</strong> <a href=\"/report/intimate\">Report it here</a>. We hide it, and we remove it in 48 hours.</p>
<p class=\"note\"><strong>Never attach or copy abusive images</strong>, of children above all: sending them is a crime in itself. Give us the address and we'll take it from there.</p>
<form method=\"post\" action=\"/report\">
  <label>what is it</label><select aria-label=\"what is it\" name=\"kind\" required><option value=\"\"{none}>choose one</option>{options}</select>
  <label>where (a link, a handle, or a page address)</label><input aria-label=\"where (a link, a handle, or a page address)\" name=\"where\" required value=\"{}\">
  <label>anything else we should know</label><textarea aria-label=\"anything else we should know\" name=\"details\">{}</textarea>
  <label>contact (optional, if you want to hear back: Signal, an email, whatever you check)</label><input aria-label=\"contact (optional, if you want to hear back: Signal, an email, whatever you check)\" name=\"contact\" value=\"{}\">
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
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let empty = BTreeMap::new();
    if method != Method::POST {
        // A page can say where the report is about (`/report?where=…`). The rest is the person's.
        let known = crate::util::query_pairs(&uri).into_iter();
        let known = known.filter(|(k, _)| k == "where").collect();
        return Ok(report_form(&app, &known, ""));
    }
    if !origin_ok(&headers) {
        return Ok(report_form(&app, &empty, "<p class=\"err\">bad origin</p>"));
    }
    if !state.limiters().await.allow(Bucket::Msg, &ip) {
        return Ok(report_form(&app, &empty, "<p class=\"err\">slow down.</p>"));
    }
    let f: BTreeMap<String, String> = crate::util::form_pairs(&body).into_iter().collect();
    let field = |k: &str| f.get(k).map_or("", String::as_str).trim();
    let Some((kind, label)) = KINDS.iter().find(|(k, _)| *k == field("kind")) else {
        return Ok(report_form(
            &app,
            &f,
            "<p class=\"err\">choose what it is</p>",
        ));
    };
    if *kind == INTIMATE.0 {
        // Its own questions, with what they wrote so far. Nothing is sent yet.
        let mut f = f.clone();
        f.insert("about".into(), field("details").to_string());
        let note = "<p class=\"err\" role=\"alert\">Your report is not sent yet. Please answer these questions too.</p>";
        return Ok(super::intimate::form(&app, &state, &f, note));
    }
    if field("where").is_empty() {
        return Ok(report_form(
            &app,
            &f,
            "<p class=\"err\">say where it is</p>",
        ));
    }
    if ["where", "details", "contact"]
        .iter()
        .any(|k| js_len(field(k)) > state.0.config.limits.mail.guest_message_max_chars)
    {
        return Ok(report_form(
            &app,
            &f,
            &super::support::too_long_note(&state),
        ));
    }
    let urgent = matches!(*kind, "child-abuse" | "trafficking");
    let subject = report_subject(kind, label);
    let message = format!(
        "kind: {kind}\nwhere: {}\n\n{}",
        field("where"),
        field("details")
    );
    let db = state.db().await;
    let new = crate::ticket_seal::New {
        subject: &subject,
        ours: true,
        contact: field("contact"),
        body: &message,
    };
    let made = crate::ticket_seal::create(&db, app.session.as_ref(), new).await?;
    let ticket_id = made.id;
    if let Some(s) = app.session.as_ref() {
        // D-52: signed-in members' reports add up; enough of them slow the member named.
        crate::abuse::record(&state, &db, ticket_id, s.user_id.0, field("where")).await?;
    }
    if *kind == "child-abuse" {
        // CP-11: hold, log and alert by machine; nobody views it. Its own alert names no one.
        crate::apps::safety::on_csam_report(&state, &db, ticket_id, field("where")).await?;
    } else if urgent {
        crate::alerts::notify(
            &state,
            "n3xu5: urgent abuse report",
            format!(
                "An urgent report ({label}) is waiting as support ticket #{ticket_id}. Open the support queue at /admin."
            ),
        );
    }
    super::admin_tickets::keep_names(&state, &db, ticket_id, field("where")).await?;
    Ok(doc(
        &app,
        "report sent",
        &format!(
            "<h1>report sent</h1>
<p class=\"ok\">Thank you. An admin will look at it{}.</p>
<p>{}</p>
<p><a href=\"/support/t/{token}\">/support/t/{token}</a></p>",
            if urgent { " first" } else { "" },
            if made.sealed {
                made.keep_it()
            } else {
                "Your private link to follow it up (bookmark it; it's the only way back without an account):"
            },
            token = made.token
        ),
        StatusCode::OK,
    ))
}
