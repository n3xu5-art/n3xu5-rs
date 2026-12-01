//! Content policy CP-11 (Vault `standards/content-policy.md` 0.2.0; Nova, 2026-11-12): a report
//! of suspected child sexual abuse material is handled by machine, and no person views the
//! content.
//!
//! On a `/report` of kind `child-abuse`:
//! 1. **hold**: every member page the report's "where" points at stops being served at once
//!    (HTTP 451) and is kept unchanged: the member can't edit or delete it, or delete their
//!    account, while the hold stands (18 U.S.C. § 2258A(h) preservation);
//! 2. **log**: a `safety_events` row with the category, the ticket, the item ids and the time,
//!    never content and never the reporter's words;
//! 3. **alert**: the operator is notified with the event number only (the alert channel may be a
//!    third-party push service, so no member is named in it);
//! 4. **draft**: `/admin/safety` shows, per event, what n3xu5 holds about each held item for a
//!    CyberTipline report (§ 2258A(b): only what the provider holds), never the content and never
//!    a link to it. Until n3xu5 is registered with NCMEC, the operator sends that report by hand.
//!
//! An admin can lift a hold (logged as `hold-lifted`). Final removal is CP-06's M-of-N step and
//! isn't here. Hash matching (`csam-hash`) needs a hash list n3xu5 doesn't have yet.

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use n3xu5_core::Role;
use sqlx::SqlitePool;

use crate::apps::{App, esc};

/// handle, home domain, account created, last sign-in
type Who = (String, Option<String>, Option<i64>, Option<i64>);
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::state::AppState;

/// A member page a report points at: the member's handle and the page slug (`""` the homepage,
/// `"*"` the whole site).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub handle: String,
    pub slug: String,
}

fn handle_like(s: &str) -> bool {
    (2..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// What a report's free-text "where" points at among member pages: page addresses on a members'
/// domain (`bob.n3xu5.art`, `https://bob.n3xu5.art/p/zine`) and bare handles (`bob`, `@bob`).
/// Anything else (other sites, unknown shapes) points at nothing here.
pub fn resolve(member_domains: &[String], where_: &str) -> Vec<Target> {
    let mut out = Vec::new();
    let tokens: Vec<&str> = where_
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|t| !t.trim().is_empty())
        .collect();
    for raw in &tokens {
        let tok = raw
            .trim()
            .trim_matches(|c| matches!(c, '<' | '>' | '(' | ')' | '"' | '\''));
        if tok.is_empty() {
            continue;
        }
        let bare = tok.strip_prefix('@').unwrap_or(tok);
        if bare.contains('@') && !bare.contains('/') {
            // A mail address, read by [`addresses`]. As a URL, `bob@x.n3xu5.art` would name a
            // member called `x`.
            continue;
        }
        let target = if !bare.contains('.') && !bare.contains('/') {
            // A bare word is a handle only as `@name`, or when it is the whole "where":
            // in a sentence, "see" or "and" must not hold a member called that.
            (handle_like(bare) && (tok.starts_with('@') || tokens.len() == 1)).then(|| Target {
                handle: bare.to_lowercase(),
                slug: "*".into(),
            })
        } else {
            let with_scheme = if tok.contains("://") {
                tok.to_string()
            } else {
                format!("https://{tok}")
            };
            url::Url::parse(&with_scheme).ok().and_then(|u| {
                let host = u.host_str()?.to_lowercase();
                let label = member_domains
                    .iter()
                    .find_map(|d| host.strip_suffix(&format!(".{d}")))?;
                if !handle_like(label) {
                    return None;
                }
                let path = u.path().trim_end_matches('/');
                let slug = if path.is_empty() {
                    String::new()
                } else if let Some(s) = path.strip_prefix("/p/").filter(|s| {
                    (1..=32).contains(&s.len())
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                }) {
                    s.to_lowercase()
                } else {
                    "*".into()
                };
                Some(Target {
                    handle: label.to_string(),
                    slug,
                })
            })
        };
        if let Some(t) = target
            && !out.contains(&t)
        {
            out.push(t);
        }
    }
    out
}

/// The mail addresses in a report's free-text "where": `bob@example.org`, `<bob@…>`,
/// `mailto:bob@…`. Who owns them is [`crate::mail_bridge::resolve`]'s question.
pub fn addresses(where_: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in where_.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let tok = raw.trim_matches(|c| matches!(c, '<' | '>' | '(' | ')' | '"' | '\'' | '.'));
        let tok = tok
            .strip_prefix("mailto:")
            .or_else(|| tok.strip_prefix("MAILTO:"))
            .unwrap_or(tok);
        let tok = tok.split('?').next().unwrap_or("");
        let Some((local, domain)) = tok.rsplit_once('@') else {
            continue;
        };
        if local.is_empty() || local.contains('@') || !domain.contains('.') || tok.contains('/') {
            continue;
        }
        let a = tok.to_lowercase();
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// The members a report's "where" names, with the page slug each points at (`"*"` for a
/// member as a whole, which is what a mail address names). Unknown names are left out.
pub async fn named_members(
    state: &AppState,
    db: &SqlitePool,
    where_: &str,
) -> Result<Vec<(i64, String)>, AppError> {
    let domains: Vec<String> = state
        .0
        .user_pages
        .iter()
        .map(|d| d.as_str().to_string())
        .collect();
    let mut found: Vec<(i64, String)> = Vec::new();
    for t in resolve(&domains, where_) {
        let uid: Option<i64> =
            sqlx::query_scalar("SELECT id FROM users WHERE handle = ? COLLATE NOCASE")
                .bind(&t.handle)
                .fetch_optional(db)
                .await?;
        if let Some(uid) = uid
            && !found.contains(&(uid, t.slug.clone()))
        {
            found.push((uid, t.slug));
        }
    }
    for a in addresses(where_) {
        if let Some((uid, ..)) = crate::mail_bridge::resolve(state, db, &a).await? {
            let t = (uid, "*".to_string());
            if !found.contains(&t) {
                found.push(t);
            }
        }
    }
    Ok(found)
}

/// Whether a member's page is held (a hold on the page itself or on the whole site).
pub async fn held(db: &SqlitePool, user_id: i64, slug: &str) -> Result<bool, AppError> {
    let n: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM content_holds WHERE user_id = ? AND (slug = ? OR slug = '*') AND lifted_at IS NULL LIMIT 1",
    )
    .bind(user_id)
    .bind(slug)
    .fetch_optional(db)
    .await?;
    Ok(n.is_some())
}

/// The `content_holds.slug` that holds one member site: `site:<id>`. A page slug never has a
/// `:`, so the two can't be confused.
pub fn site_hold_slug(site_id: i64) -> String {
    format!("site:{site_id}")
}

/// Whether a member site is held (CP-11, MEMBER-SITES.md §10): a hold on the site itself, or on
/// everything of its host's (`*`). A held site serves `451` and nothing on it changes.
pub async fn site_held(db: &SqlitePool, site_id: i64) -> Result<bool, AppError> {
    let n: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM content_holds h JOIN sites s ON s.host_user = h.user_id
          WHERE s.id = ?1 AND (h.slug = ?2 OR h.slug = '*') AND h.lifted_at IS NULL LIMIT 1",
    )
    .bind(site_id)
    .bind(site_hold_slug(site_id))
    .fetch_optional(db)
    .await?;
    Ok(n.is_some())
}

/// Whether anything of this member's is held (blocks deleting the account).
pub async fn any_held(db: &SqlitePool, user_id: i64) -> Result<bool, AppError> {
    let n: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM content_holds WHERE user_id = ? AND lifted_at IS NULL LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(n.is_some())
}

/// CP-11 for a `/report` of kind `child-abuse` that became ticket `ticket_id`: hold, log, alert.
/// Returns the event id.
pub async fn on_csam_report(
    state: &AppState,
    db: &SqlitePool,
    ticket_id: i64,
    where_: &str,
) -> Result<i64, AppError> {
    let found = named_members(state, db, where_).await?;
    let items = found
        .iter()
        .map(|(u, s)| format!("page:{u}:{s}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut tx = db.begin().await?;
    let event_id: i64 = sqlx::query_scalar(
        "INSERT INTO safety_events (category, ticket_id, items) VALUES ('csam-report', ?, ?) RETURNING id",
    )
    .bind(ticket_id)
    .bind(&items)
    .fetch_one(&mut *tx)
    .await?;
    for (uid, slug) in &found {
        sqlx::query("INSERT INTO content_holds (user_id, slug, event_id) VALUES (?, ?, ?)")
            .bind(uid)
            .bind(slug)
            .bind(event_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    crate::alerts::notify(
        state,
        "n3xu5: safety event",
        format!(
            "Safety event #{event_id}: a report of suspected child sexual abuse material. {} item(s) held automatically; nothing was viewed. What n3xu5 holds for the CyberTipline report, without content: /admin/safety",
            found.len()
        ),
    );
    Ok(event_id)
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/safety", any(page))
}

fn fmt_time(t: Option<i64>) -> String {
    t.map_or_else(
        || "—".into(),
        |t| {
            let p = crate::apps::jsdate::parts(t);
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02} UTC",
                p.year,
                p.month0 + 1,
                p.day,
                p.hour,
                p.minute
            )
        },
    )
}

async fn page(
    app: App,
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref().filter(|s| s.role == Role::Admin) else {
        return Ok(AppError::not_found().into_response());
    };
    let db = state.db().await;
    let mut note = String::new();
    if method == Method::POST {
        if !origin_ok(&headers) {
            return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
        }
        let f = crate::util::form_pairs(&body);
        let hold: Option<i64> = f
            .iter()
            .find(|(k, _)| k == "lift")
            .and_then(|(_, v)| v.parse().ok());
        if let Some(hold) = hold {
            let mut tx = db.begin().await?;
            let row: Option<(i64, String)> = sqlx::query_as(
                "UPDATE content_holds SET lifted_at = unixepoch(), lifted_by = ? WHERE id = ? AND lifted_at IS NULL RETURNING user_id, slug",
            )
            .bind(sess.user_id.0)
            .bind(hold)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((uid, slug)) = row {
                sqlx::query(
                    "INSERT INTO safety_events (category, items) VALUES ('hold-lifted', ?)",
                )
                .bind(format!("page:{uid}:{slug} by:{}", sess.user_id.0))
                .execute(&mut *tx)
                .await?;
                note = "<p class=\"ok\">hold lifted and logged.</p>".into();
            }
            tx.commit().await?;
        }
    }
    let events: Vec<(i64, String, Option<i64>, String, i64)> = sqlx::query_as(
        "SELECT id, category, ticket_id, items, created_at FROM safety_events ORDER BY id DESC LIMIT 200",
    )
    .fetch_all(&db)
    .await?;
    let domain = app.site.domain().to_string();
    let mut html = format!(
        "<h1>safety</h1>\n{note}<p class=\"hint\">Content policy CP-11. Nothing here shows or links to reported content. Each held item lists what n3xu5 holds about it for a CyberTipline report (18 U.S.C. § 2258A(b) covers only what the provider holds). Until n3xu5 is registered with NCMEC, send the report by hand at report.cybertip.org.</p>\n"
    );
    if events.is_empty() {
        html.push_str("<p>No events.</p>");
    }
    for (id, category, ticket, items, at) in &events {
        html.push_str(&format!(
            "<h2>event #{id}: {}</h2>\n<p>{} · support ticket {}</p>\n",
            esc(category),
            fmt_time(Some(*at)),
            ticket.map_or_else(|| "—".into(), |t| format!("#{t}"))
        ));
        if category != "csam-report" {
            html.push_str(&format!("<p class=\"hint\">{}</p>\n", esc(items)));
            continue;
        }
        if items.is_empty() {
            html.push_str("<p class=\"err\">The report's \"where\" didn't point at a member page here, so nothing was held. Read the ticket's \"where\" (an address, not content) and act on it.</p>\n");
            continue;
        }
        let holds: Vec<(i64, i64, String, Option<i64>)> = sqlx::query_as(
            "SELECT id, user_id, slug, lifted_at FROM content_holds WHERE event_id = ? ORDER BY id",
        )
        .bind(id)
        .fetch_all(&db)
        .await?;
        html.push_str("<ul>\n");
        for (hold_id, uid, slug, lifted) in holds {
            let who: Option<Who> = sqlx::query_as(
                "SELECT handle, home_domain, created_at, last_sign_in FROM users WHERE id = ?",
            )
            .bind(uid)
            .fetch_optional(&db)
            .await?;
            let Some((handle, home, created, last)) = who else {
                html.push_str("<li>account deleted</li>\n");
                continue;
            };
            let pages: Vec<(String, String, i64, i64)> = sqlx::query_as(
                "SELECT slug, format, bytes, updated_at FROM user_pages WHERE user_id = ? AND (slug = ? OR ? = '*') ORDER BY slug",
            )
            .bind(uid)
            .bind(&slug)
            .bind(&slug)
            .fetch_all(&db)
            .await?;
            let addr = |s: &str| {
                if s.is_empty() {
                    format!("https://{handle}.{domain}/")
                } else {
                    format!("https://{handle}.{domain}/p/{s}")
                }
            };
            let page_lines: String = pages
                .iter()
                .map(|(s, f, b, u)| {
                    format!(
                        "<li><code>{}</code> · {f}, {b} bytes · last changed {}</li>",
                        esc(&addr(s)),
                        fmt_time(Some(*u))
                    )
                })
                .collect();
            html.push_str(&format!(
                "<li><strong>{}</strong> (member #{uid}, address {}@{}) · account created {} · last sign-in {} · held: {}{}\n<ul>{}</ul>\n{}</li>\n",
                esc(&handle),
                esc(&handle),
                esc(home.as_deref().unwrap_or(&domain)),
                fmt_time(created),
                fmt_time(last),
                if slug == "*" { "the whole site".to_string() } else { format!("<code>{}</code>", esc(&addr(&slug))) },
                lifted.map_or_else(String::new, |t| format!(" · lifted {}", fmt_time(Some(t)))),
                page_lines,
                if lifted.is_none() {
                    format!("<form method=\"post\" action=\"/admin/safety\"><button name=\"lift\" value=\"{hold_id}\">lift this hold</button></form>")
                } else {
                    String::new()
                },
            ));
        }
        html.push_str("</ul>\n");
    }
    Ok(crate::apps::doc(
        "safety",
        &html,
        StatusCode::OK,
        Some(sess),
        "",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: &str, s: &str) -> Target {
        Target {
            handle: h.into(),
            slug: s.into(),
        }
    }

    #[test]
    fn resolve_finds_member_pages_and_handles_only() {
        let d = vec!["n3xu5.art".to_string()];
        assert_eq!(resolve(&d, "https://bob.n3xu5.art/"), vec![t("bob", "")]);
        assert_eq!(resolve(&d, "bob.n3xu5.art/p/Zine/"), vec![t("bob", "zine")]);
        assert_eq!(
            resolve(&d, "see @Carol, and bob.n3xu5.art/other"),
            vec![t("carol", "*"), t("bob", "*")]
        );
        assert_eq!(
            resolve(&d, "https://evil.example/x evil.example a.b.n3xu5.art"),
            vec![]
        );
        assert_eq!(
            resolve(&d, "(https://bob.n3xu5.art/p/a) bob.n3xu5.art/p/a"),
            vec![t("bob", "a")]
        );
        assert!(resolve(&d, "x").is_empty(), "one letter isn't a handle");
        assert_eq!(resolve(&d, "bob"), vec![t("bob", "*")], "a lone handle");
        assert_eq!(
            resolve(&d, "the user bob posted it"),
            vec![],
            "words in a sentence aren't handles"
        );
        assert!(
            resolve(&d, "bob@mail.n3xu5.art").is_empty(),
            "an address isn't a page on `mail`"
        );
    }

    #[test]
    fn addresses_reads_mail_addresses_in_any_wrapping() {
        assert_eq!(
            addresses("from <Bob@N3xu5.art>, mailto:carol@n3xu5.art?subject=x and @dave"),
            vec!["bob@n3xu5.art", "carol@n3xu5.art"]
        );
        assert_eq!(addresses("spam from bob@n3xu5.art."), vec!["bob@n3xu5.art"]);
        assert!(addresses("@bob https://x.example/a@b bob@localhost").is_empty());
    }
}
