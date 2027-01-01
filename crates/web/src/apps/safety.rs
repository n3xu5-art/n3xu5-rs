//! Content policy CP-11 (Vault `standards/content-policy.md` 0.2.0; Nova, 2026-11-12): a report
//! of suspected child sexual abuse material is handled by machine, and no person views the
//! content.
//!
//! On a `/report` of kind `child-abuse`:
//! 1. **hold**: every member page, member site or draft whose **address** the report's "where"
//!    gives stops being served at once (HTTP 451) and is kept unchanged: the member can't edit or
//!    delete it, or delete their account, while the hold stands (18 U.S.C. § 2258A(h)
//!    preservation). An address holds exactly what it serves and never more (D-55): a page's
//!    address that page, a site's address that site, a draft's that draft. A member named only
//!    by handle or mail address, or by an address that serves nothing, is **not** held, only
//!    listed for the operator, who holds them from `/admin/safety` if the report is real (Nova,
//!    12-01 and 12-02: otherwise anyone could freeze anyone). A report naming more than
//!    `limits.abuse.max_auto_holds` things holds none of them and lists them all, and a second report of
//!    something already held adds to the record, not a second hold;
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

// More distinct things than `limits.abuse.max_auto_holds` in one report and none is held
// automatically: all are listed for the operator (D-55). A real report rarely names more; a
// long list is the abuse case.

/// A member page a report points at: the member's handle and the page slug (`""` the homepage,
/// `"*"` the member as a whole, which only a listed target names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub handle: String,
    pub slug: String,
    /// Named by a page address, which a CSAM report holds at once; `false` for a bare handle,
    /// which only alerts.
    pub by_address: bool,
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
            .trim_matches(|c| matches!(c, '<' | '>' | '(' | ')' | '"' | '\'' | '.'));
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
                by_address: false,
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
                // D-55: an address holds exactly the page it serves. `/` is the member's top page,
                // `/p/<slug>/…` that page (anything under it belongs to it); any other path serves
                // no page, so it only lists the member, as a bare handle does.
                let path = u.path().trim_end_matches('/');
                let page = if path.is_empty() {
                    Some(String::new())
                } else {
                    path.strip_prefix("/p/")
                        .and_then(|rest| rest.split('/').next())
                        .filter(|s| {
                            (1..=32).contains(&s.len())
                                && s.bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        })
                        .map(str::to_lowercase)
                };
                Some(match page {
                    Some(slug) => Target {
                        handle: label.to_string(),
                        slug,
                        by_address: true,
                    },
                    None => Target {
                        handle: label.to_string(),
                        slug: "*".into(),
                        by_address: false,
                    },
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
/// member as a whole, which is what a handle or a mail address names). Unknown names are left
/// out.
pub async fn named_members(
    state: &AppState,
    db: &SqlitePool,
    where_: &str,
) -> Result<Vec<(i64, String)>, AppError> {
    Ok(named(state, db, where_)
        .await?
        .into_iter()
        .map(|(u, s, _)| (u, s))
        .collect())
}

/// [`named_members`], each with whether it was named by an address (a member page, a member site
/// or a draft: held at once by a CSAM report) or only by handle or mail address (listed, not
/// held). A site or draft address gives the slug [`site_hold_slug`] on the site's host.
pub async fn named(
    state: &AppState,
    db: &SqlitePool,
    where_: &str,
) -> Result<Vec<(i64, String, bool)>, AppError> {
    let domains: Vec<String> = state
        .0
        .user_pages
        .iter()
        .map(|d| d.as_str().to_string())
        .collect();
    let mut found: Vec<(i64, String, bool)> = Vec::new();
    let mut add = |item: (i64, String, bool)| {
        // An address wins over the same member named by handle.
        if let Some(e) = found
            .iter_mut()
            .find(|(u, s, _)| *u == item.0 && *s == item.1)
        {
            e.2 |= item.2;
        } else {
            found.push(item);
        }
    };
    for t in resolve(&domains, where_) {
        let uid: Option<i64> =
            sqlx::query_scalar("SELECT id FROM users WHERE handle = ? COLLATE NOCASE")
                .bind(&t.handle)
                .fetch_optional(db)
                .await?;
        if let Some(uid) = uid {
            // An address that serves no page holds nothing: it lists the member (D-55).
            let serves = t.by_address
                && sqlx::query_scalar::<_, i64>(
                    "SELECT 1 FROM user_pages WHERE user_id = ? AND slug = ?",
                )
                .bind(uid)
                .bind(&t.slug)
                .fetch_optional(db)
                .await?
                .is_some();
            if serves {
                add((uid, t.slug, true));
            } else {
                add((uid, "*".to_string(), false));
            }
        }
    }
    for page in linked_pages(db, where_).await? {
        add((page.0, page.1, true));
    }
    for at in site_addresses(state, db, where_).await? {
        add((at.host, site_hold_slug(at.site), true));
    }
    for a in addresses(where_) {
        if let Some((uid, ..)) = crate::mail_bridge::resolve(state, db, &a).await? {
            add((uid, "*".to_string(), false));
        }
    }
    Ok(found)
}

/// Member pages and files in Drive whose private links the "where" gives (`https://bob.n3xu5.art/s/<secret>`,
/// `https://n3xu5.art/s/<secret>`): a link holds what it opens, ended or not, while its share is kept. One that
/// was stopped is gone: the address of a page then only lists the member ([`resolve`]), and that of a file names
/// nothing. A file gives the slug [`file_hold_slug`].
pub(super) async fn linked_pages(
    db: &SqlitePool,
    where_: &str,
) -> Result<Vec<(i64, String)>, AppError> {
    let mut out = Vec::new();
    for raw in where_.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let secret: String = match raw.split_once("/s/") {
            Some((_, rest)) => rest
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect(),
            None => continue,
        };
        let hash = crate::session::sha256_hex(&secret);
        let page = crate::access::link_named(db, crate::access::Kind::Page, &hash).await?;
        if let Some((user, slug)) = page.as_deref().and_then(|p| p.split_once(':'))
            && let Ok(user) = user.parse()
        {
            out.push((user, slug.to_string()));
        }
        let file = crate::access::link_named(db, crate::access::Kind::DriveFile, &hash).await?;
        if let Some(id) = file.and_then(|f| f.parse::<i64>().ok()) {
            let owner: Option<i64> =
                sqlx::query_scalar("SELECT user_id FROM user_files WHERE id = ?")
                    .bind(id)
                    .fetch_optional(db)
                    .await?;
            out.extend(owner.map(|user| (user, file_hold_slug(id))));
        }
    }
    Ok(out)
}

/// An address on a member site or a draft.
#[derive(PartialEq, Eq)]
pub(super) struct SiteAt {
    /// The member who hosts the site.
    pub host: i64,
    pub site: i64,
    /// The version that answers there.
    pub version: Option<i64>,
    /// As the address has it, still encoded.
    pub path: String,
}

/// Member sites and drafts whose addresses the "where" gives (`shop.bob.n3xu5.art`,
/// `https://<secret>.drafts.n3xu5.art/x`). A draft is found by its
/// secret while the link's share is kept, so an ended link still finds its site. One that was
/// stopped or closed is gone.
pub(super) async fn site_addresses(
    state: &AppState,
    db: &SqlitePool,
    where_: &str,
) -> Result<Vec<SiteAt>, AppError> {
    let mut out = Vec::new();
    for raw in where_.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let tok = raw.trim_matches(|c| matches!(c, '<' | '>' | '(' | ')' | '"' | '\'' | '.'));
        if tok.is_empty() || tok.contains('@') {
            continue;
        }
        let with_scheme = if tok.contains("://") {
            tok.to_string()
        } else {
            format!("https://{tok}")
        };
        let Ok(url) = url::Url::parse(&with_scheme) else {
            continue;
        };
        let Some(host) = url.host_str().map(str::to_lowercase) else {
            continue;
        };
        let Ok(domain) = n3xu5_core::Domain::parse(&host) else {
            continue;
        };
        let site: Option<(i64, i64, Option<i64>)> = match crate::apps::site_hosts::site_host(state, &domain) {
            Some(crate::apps::site_hosts::SiteHost::Live { name, handle }) => {
                sqlx::query_as(
                    "SELECT s.host_user, s.id, s.live_version FROM sites s JOIN users u ON u.id = s.host_user
                      WHERE u.handle = ? COLLATE NOCASE AND s.name = ?",
                )
                .bind(handle)
                .bind(name)
                .fetch_optional(db)
                .await?
            }
            Some(crate::apps::site_hosts::SiteHost::Draft { secret, .. }) => {
                let version = crate::access::link_named(
                    db,
                    crate::access::Kind::SiteVersion,
                    &crate::session::sha256_hex(&secret),
                )
                .await?;
                match version {
                    Some(v) => {
                        sqlx::query_as(
                            "SELECT s.host_user, s.id, v.id FROM site_versions v
                                   JOIN sites s ON s.id = v.site_id WHERE v.id = ?",
                        )
                        .bind(v)
                        .fetch_optional(db)
                        .await?
                    }
                    None => None,
                }
            }
            None => None,
        };
        if let Some((host, site, version)) = site {
            let found = SiteAt {
                host,
                site,
                version,
                path: url.path().to_string(),
            };
            if !out.contains(&found) {
                out.push(found);
            }
        }
    }
    Ok(out)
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

/// The same for one file in Drive, `file:<id>`. A held file opens through no link, and its owner can neither
/// change it nor delete it. Only its links are hidden: its owner still opens it.
pub fn file_hold_slug(file_id: i64) -> String {
    format!("file:{file_id}")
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

/// Whether this page, or this site ([`site_hold_slug`]), is hidden after a report: by an admin, or by
/// machine ([`super::intimate`]). Its owner can still change or delete it.
pub async fn hidden(db: &SqlitePool, user_id: i64, slug: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM hidden_now WHERE user_id = ? AND slug = ?)")
        .bind(user_id)
        .bind(slug)
        .fetch_one(db)
        .await
}

/// [`hidden`], for a site.
pub async fn site_hidden(db: &SqlitePool, site_id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM hidden_now WHERE slug = ?)")
        .bind(site_hold_slug(site_id))
        .fetch_one(db)
        .await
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
    let found = named(state, db, where_).await?;
    let by_address: Vec<&(i64, String, bool)> = found.iter().filter(|(_, _, a)| *a).collect();
    // D-55: past the cap nothing is held automatically; every member named is listed instead.
    let most = state.0.config.limits.abuse.max_auto_holds;
    let over_cap = by_address.len() > most;
    let held: Vec<&(i64, String, bool)> = if over_cap { Vec::new() } else { by_address };
    let mut named_only: Vec<i64> = Vec::new();
    for (u, _, a) in &found {
        if (over_cap || !*a) && !named_only.contains(u) {
            named_only.push(*u);
        }
    }
    // `page:<user>:<slug>` is held; `named:<user>` was named by handle or address, or by more
    // addresses than one report may hold, and isn't.
    let items = held
        .iter()
        .map(|(u, s, _)| format!("page:{u}:{s}"))
        .chain(named_only.iter().map(|u| format!("named:{u}")))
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
    for (uid, slug, _) in &held {
        // Already held (itself, or everything of the member's): this event is on the record in
        // `items`; no second hold row (D-55).
        sqlx::query(
            "INSERT INTO content_holds (user_id, slug, event_id)
             SELECT ?1, ?2, ?3 WHERE NOT EXISTS (SELECT 1 FROM content_holds
               WHERE user_id = ?1 AND (slug = ?2 OR slug = '*') AND lifted_at IS NULL)",
        )
        .bind(uid)
        .bind(slug)
        .bind(event_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if let Some(media) = &state.0.media {
        for (uid, _, _) in held.iter().filter(|(_, slug, _)| slug == "*") {
            media.cut_member(db, *uid).await?;
        }
    }
    let named_note = if over_cap {
        format!(
            " The report named more than {most} things, so none was held automatically: {} member(s) listed on /admin/safety.",
            named_only.len()
        )
    } else if named_only.is_empty() {
        String::new()
    } else {
        format!(
            " {} member(s) named only by handle or address: not held; hold them from /admin/safety if the report is real.",
            named_only.len()
        )
    };
    crate::alerts::notify(
        state,
        "n3xu5: safety event",
        format!(
            "Safety event #{event_id}: a report of suspected child sexual abuse material. {} item(s) held automatically; nothing was viewed.{named_note} What n3xu5 holds for the CyberTipline report, without content: /admin/safety",
            held.len()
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
        // `hold=<event>:<member>`: hold everything of a member a report named only by handle or
        // address (CP-11, Nova 12-01: those alert rather than hold by themselves).
        let place: Option<(i64, i64)> = f
            .iter()
            .find(|(k, _)| k == "hold")
            .and_then(|(_, v)| v.split_once(':'))
            .and_then(|(e, u)| Some((e.parse().ok()?, u.parse().ok()?)));
        if let Some((event, uid)) = place {
            let items: Option<String> = sqlx::query_scalar(
                "SELECT items FROM safety_events WHERE id = ? AND category = 'csam-report'",
            )
            .bind(event)
            .fetch_optional(&db)
            .await?;
            let named = items.is_some_and(|i| i.split(' ').any(|w| w == format!("named:{uid}")));
            if named {
                super::admin_tickets::record(&db, sess, &format!("hold member {uid}")).await?;
                sqlx::query(
                    "INSERT INTO content_holds (user_id, slug, event_id)
                     SELECT ?1, '*', ?2 WHERE NOT EXISTS (SELECT 1 FROM content_holds
                       WHERE user_id = ?1 AND slug = '*' AND event_id = ?2 AND lifted_at IS NULL)",
                )
                .bind(uid)
                .bind(event)
                .execute(&db)
                .await?;
                if let Some(media) = &state.0.media {
                    media.cut_member(&db, uid).await?;
                }
                note = "<p class=\"ok\">held: everything of that member's.</p>".into();
            }
        }
        let show = f
            .iter()
            .find(|(k, _)| k == "show")
            .and_then(|(_, v)| v.split_once(':'))
            .and_then(|(u, slug)| Some((u.parse::<i64>().ok()?, slug)));
        if let Some((uid, slug)) = show {
            let did = format!("show a page of member {uid} again");
            super::admin_tickets::record(&db, sess, &did).await?;
            sqlx::query("DELETE FROM hidden_pages WHERE user_id = ? AND slug = ?")
                .bind(uid)
                .bind(slug)
                .execute(&db)
                .await?;
            super::notices::tell_now(&state).await;
            note = "<p class=\"ok\">shown again.</p>".into();
        }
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
                sqlx::query("INSERT INTO admin_log (admin, did) VALUES (?, ?)")
                    .bind(&sess.handle)
                    .bind(format!("lift a hold on member {uid}"))
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "INSERT INTO safety_events (category, items) VALUES ('hold-lifted', ?)",
                )
                .bind(format!("page:{uid}:{slug} by:{}", sess.user_id.0))
                .execute(&mut *tx)
                .await?;
                note = "<p class=\"ok\">hold lifted and logged.</p>".into();
            }
            tx.commit().await?;
            super::notices::tell_now(&state).await;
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
    let hidden: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT h.user_id, u.handle, h.slug, h.at FROM hidden_pages h JOIN users u ON u.id = h.user_id ORDER BY h.at DESC",
    )
    .fetch_all(&db)
    .await?;
    if !hidden.is_empty() {
        html.push_str("<h2>hidden after a report</h2>\n<ul>\n");
        for (uid, handle, slug, at) in &hidden {
            html.push_str(&format!(
                "<li><strong>{}</strong>: {}, since {} <form method=\"post\" action=\"/admin/safety\" style=\"display:inline\"><button name=\"show\" value=\"{uid}:{}\">show it again</button></form></li>\n",
                esc(handle),
                super::admin_tickets::place(slug),
                fmt_time(Some(*at)),
                esc(slug)
            ));
        }
        html.push_str("</ul>\n");
    }
    html.push_str(&super::intimate::all(&db).await?);
    html.push_str(&super::results::count(&db).await?);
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
        // Members the report named only by handle or address: listed, not held until an admin
        // says so.
        for uid in items
            .split(' ')
            .filter_map(|w| w.strip_prefix("named:"))
            .filter_map(|u| u.parse::<i64>().ok())
        {
            let handle: Option<String> =
                sqlx::query_scalar("SELECT handle FROM users WHERE id = ?")
                    .bind(uid)
                    .fetch_optional(&db)
                    .await?;
            let held_whole = holds
                .iter()
                .any(|(_, u, s, lifted)| *u == uid && s == "*" && lifted.is_none());
            html.push_str(&format!(
                "<li><strong>{}</strong> (member #{uid}) was named by handle or address only, so nothing was held automatically.{}</li>\n",
                esc(handle.as_deref().unwrap_or("account deleted")),
                if held_whole || handle.is_none() {
                    String::new()
                } else {
                    format!(" <form method=\"post\" action=\"/admin/safety\"><button name=\"hold\" value=\"{id}:{uid}\">hold everything of theirs</button></form>")
                }
            ));
        }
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
                    format!("{}/", state.own_origin(&format!("{handle}.{domain}")))
                } else {
                    format!("{}/p/{s}", state.own_origin(&format!("{handle}.{domain}")))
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
                if slug == "*" {
                    "everything of theirs".to_string()
                } else if let Some(site) = slug.strip_prefix("site:") {
                    format!("their site #{}", esc(site))
                } else if slug.contains(':') {
                    super::admin_tickets::place(&slug)
                } else {
                    format!("<code>{}</code>", esc(&addr(&slug)))
                },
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
            by_address: true,
        }
    }

    /// A member named by handle alone.
    fn th(h: &str) -> Target {
        Target {
            handle: h.into(),
            slug: "*".into(),
            by_address: false,
        }
    }

    #[test]
    fn resolve_finds_member_pages_and_handles_only() {
        let d = vec!["n3xu5.art".to_string()];
        assert_eq!(resolve(&d, "https://bob.n3xu5.art/"), vec![t("bob", "")]);
        assert_eq!(resolve(&d, "bob.n3xu5.art/p/Zine/"), vec![t("bob", "zine")]);
        assert_eq!(
            resolve(&d, "see @Carol, and bob.n3xu5.art/other"),
            vec![th("carol"), th("bob")],
            "a path that serves no page lists the member, never holds everything (D-55)"
        );
        assert_eq!(
            resolve(&d, "https://bob.n3xu5.art/p/zine/images/a.png"),
            vec![t("bob", "zine")],
            "anything under a page belongs to that page"
        );
        assert_eq!(resolve(&d, "bob.n3xu5.art/x"), vec![th("bob")]);
        assert_eq!(
            resolve(&d, "https://evil.example/x evil.example a.b.n3xu5.art"),
            vec![]
        );
        assert_eq!(
            resolve(&d, "(https://bob.n3xu5.art/p/a) bob.n3xu5.art/p/a"),
            vec![t("bob", "a")]
        );
        assert_eq!(
            resolve(&d, "It is at (https://bob.n3xu5.art/p/a)."),
            vec![t("bob", "a")],
            "the end of a sentence isn't part of the address"
        );
        assert!(resolve(&d, "x").is_empty(), "one letter isn't a handle");
        assert_eq!(resolve(&d, "bob"), vec![th("bob")], "a lone handle");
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
