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
        .route("/canary", get(canary))
        .route("/canary.asc", get(canary_signed))
        .route("/canary/key.asc", get(canary_key))
        .route("/.well-known/security.txt", get(security_txt))
}

/// RFC 9116 `security.txt`, from the operator's settings: `SECURITY_CONTACT` (one or more
/// `mailto:`, `https:` or `tel:` URIs, comma-separated, required), and optionally
/// `SECURITY_ENCRYPTION` and `SECURITY_POLICY` (each one `https:` URI). `404` until a valid
/// contact is set, so no tenant publishes an address it didn't choose. `Expires` is always 180 days
/// ahead, which RFC 9116 §2.5.5 allows (under a year).
fn security_txt_body(get: impl Fn(&str) -> String, now: i64) -> Option<String> {
    let uri_ok = |u: &str, schemes: &[&str]| {
        (8..=300).contains(&u.len())
            && schemes.iter().any(|s| u.starts_with(s))
            && !u.chars().any(|c| c.is_whitespace() || c.is_control())
    };
    let contact = get("SECURITY_CONTACT");
    let contacts: Vec<&str> = contact
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    if contacts.is_empty()
        || !contacts
            .iter()
            .all(|c| uri_ok(c, &["mailto:", "https://", "tel:"]))
    {
        return None;
    }
    let mut out = String::new();
    for c in contacts {
        out.push_str(&format!("Contact: {c}\n"));
    }
    let p = super::jsdate::parts(now + 180 * 86_400);
    out.push_str(&format!(
        "Expires: {:04}-{:02}-{:02}T00:00:00Z\n",
        p.year,
        p.month0 + 1,
        p.day
    ));
    for (key, field) in [
        ("SECURITY_ENCRYPTION", "Encryption"),
        ("SECURITY_POLICY", "Policy"),
    ] {
        let v = get(key);
        let v = v.trim();
        if uri_ok(v, &["https://"]) {
            out.push_str(&format!("{field}: {v}\n"));
        }
    }
    out.push_str("Preferred-Languages: en\n");
    Some(out)
}

async fn security_txt(State(state): State<AppState>) -> Response {
    let env = &state.0.env;
    let get = |k: &str| env.get(k).cloned().unwrap_or_default();
    match security_txt_body(get, crate::idp::now_secs() as i64) {
        Some(body) => (
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            body,
        )
            .into_response(),
        None => AppError::not_found().into_response(),
    }
}

/// What the canary page says, from the files and the clock. Every failure is shown, never hidden.
fn canary_body(cfg: &crate::config::CanaryConfig, now: i64) -> String {
    let fmt = |t: i64| {
        let p = super::jsdate::parts(t);
        format!("{:04}-{:02}-{:02}", p.year, p.month0 + 1, p.day)
    };
    let verify_help = "<p class=\"hint\">Check it yourself: download <a href=\"/canary.asc\">the signed canary</a> and <a href=\"/canary/key.asc\">the signing key</a>, then <code>gpg --import key.asc</code> and <code>gpg --verify canary.asc</code>. Compare the key's fingerprint with one you got another way.</p>";
    let warn = |msg: &str| {
        format!(
            "<h1>canary</h1>\n<p class=\"err\" role=\"alert\"><strong>{msg}</strong></p>\n<p>Draw your own conclusions. This page doesn't hide a failed or late canary.</p>\n{verify_help}"
        )
    };
    let (Ok(signed), Ok(key)) = (
        std::fs::read_to_string(&cfg.signed),
        std::fs::read_to_string(&cfg.signer),
    ) else {
        return warn("The canary can't be read right now.");
    };
    let Ok(cert) = n3xu5_pgp::Cert::from_armored(&key) else {
        return warn("The canary's signing key can't be read right now.");
    };
    let Ok(v) = cert.verify_clearsigned(&signed, now) else {
        return warn("The canary's signature does not verify.");
    };
    let due = v.signed_at + cfg.every_days * 86_400;
    let state = if now > due {
        format!(
            "<p class=\"err\" role=\"alert\"><strong>Overdue.</strong> It was due by {}. Draw your own conclusions.</p>",
            fmt(due)
        )
    } else {
        format!(
            "<p class=\"ok\">Current. The next one is due by {}.</p>",
            fmt(due)
        )
    };
    format!(
        "<h1>canary</h1>\n{state}\n<p class=\"hint\">Signed {} by the key <code>{}</code>; the signature was checked just now. It's re-signed every {} days. If it goes stale, disappears, or stops verifying, assume we can't tell you why.</p>\n<pre style=\"white-space:pre-wrap\">{}</pre>\n{verify_help}",
        fmt(v.signed_at),
        esc(&cert.fingerprint()),
        cfg.every_days,
        esc(&v.text)
    )
}

async fn canary(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    let Some(cfg) = state.0.config.canary.as_ref() else {
        return AppError::not_found().into_response();
    };
    let body = canary_body(cfg, crate::idp::now_secs() as i64);
    policy(&state, &t, app, "canary", &body)
}

fn plain_file(path: &std::path::Path) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => (
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            bytes,
        )
            .into_response(),
        Err(_) => AppError::not_found().into_response(),
    }
}

async fn canary_signed(State(state): State<AppState>) -> Response {
    match state.0.config.canary.as_ref() {
        Some(c) => plain_file(&c.signed),
        None => AppError::not_found().into_response(),
    }
}

async fn canary_key(State(state): State<AppState>) -> Response {
    match state.0.config.canary.as_ref() {
        Some(c) => plain_file(&c.signer),
        None => AppError::not_found().into_response(),
    }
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

async fn credits(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    policy(&state, &t, app, "credits", CREDITS)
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

/// The subject of the ticket a report becomes.
fn report_subject(kind: &str, label: &str) -> String {
    let urgent = matches!(kind, "child-abuse" | "trafficking");
    format!(
        "abuse report{}: {label}",
        if urgent { " (URGENT)" } else { "" }
    )
}

/// Whether a ticket's subject is exactly one that `/report` writes, so none of it is a person's
/// words.
pub(super) fn is_report(subject: &str) -> bool {
    KINDS
        .iter()
        .any(|(kind, label)| report_subject(kind, label) == subject)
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
    let f: BTreeMap<String, String> = crate::util::form_pairs(&body).into_iter().collect();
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

#[cfg(test)]
mod tests {
    use super::security_txt_body;

    fn with(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| n == k)
                .map_or_else(String::new, |(_, v)| v.clone())
        }
    }

    #[test]
    fn security_txt_needs_a_valid_contact() {
        assert!(security_txt_body(with(&[]), 0).is_none());
        assert!(
            security_txt_body(with(&[("SECURITY_CONTACT", "security@example.org")]), 0).is_none()
        );
        assert!(
            security_txt_body(
                with(&[("SECURITY_CONTACT", "mailto:a@example.org, javascript:x")]),
                0
            )
            .is_none()
        );
        assert!(
            security_txt_body(with(&[("SECURITY_CONTACT", "mailto:a b@example.org")]), 0).is_none()
        );
    }

    #[test]
    fn security_txt_lists_contacts_expiry_and_options() {
        // 2026-12-23T00:00:00Z; 180 days on is 2027-06-21.
        let now = 1_797_984_000;
        let body = security_txt_body(
            with(&[
                (
                    "SECURITY_CONTACT",
                    "mailto:security@example.org, https://example.org/report",
                ),
                ("SECURITY_POLICY", "https://example.org/security"),
                ("SECURITY_ENCRYPTION", "http://not-https.example.org/key"),
            ]),
            now,
        )
        .unwrap();
        assert_eq!(
            body,
            "Contact: mailto:security@example.org\nContact: https://example.org/report\nExpires: 2027-06-21T00:00:00Z\nPolicy: https://example.org/security\nPreferred-Languages: en\n"
        );
    }
}
