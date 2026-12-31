//! Admin levers the reference never had (review round, Nova 2026-10-30): a member directory
//! with disable/enable and "sign out everywhere", and the invite list with revoke. Linked from
//! `/admin`. Everything shown is metadata: handles, roles, dates, which kinds of second factor
//! are set up, never a secret or anything a member wrote.
//!
//! - **Disable** sets `users.disabled` (every session check, login and the OIDC provider already
//!   refuse a disabled member) and signs them out everywhere. An admin can't disable
//!   themselves, so there's always an enabled admin left.
//! - **Sign out everywhere** ends the member's IdP sessions and every app session, so each
//!   device has to sign in again.
//! - **Recovery link** makes a one-time password-reset link (`crate::recover`), only for a
//!   member who allows admin recovery and whose projects don't forbid it.
//! - **Revoke** expires an unused invite now; used and expired ones stay listed as a record.
//!
//! Forms are Origin-checked and redirect back with a flash, like the rest of `/admin`.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use n3xu5_core::Role;
use sqlx::SqlitePool;

use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/members", get(members))
        .route("/admin/members/act", post(member_act))
        .route("/admin/upgrades", get(upgrades).post(upgrade_grant))
        .route("/admin/invites", get(invites))
        .route("/admin/invites/revoke", post(invite_revoke))
}

pub(super) fn date(t: Option<i64>) -> String {
    t.filter(|&t| t > 0)
        .map(|t| super::mail::minute(t)[..10].to_string())
        .unwrap_or_else(|| "—".into())
}

fn flash(uri: &axum::http::Uri) -> String {
    crate::util::query_pairs(uri)
        .into_iter()
        .find(|(k, _)| k == "msg")
        .map(|(_, v)| format!("<p class=\"ok\">{}</p>", esc(&v)))
        .unwrap_or_default()
}

/// The admin, or the response to give anyone else.
pub(super) fn admin(app: &App) -> Result<&Session, Box<Response>> {
    match app.session.as_ref() {
        None => Err(Box::new(super::sign_in(&app.site, "/admin"))),
        Some(s) if s.role != Role::Admin => Err(Box::new(super::doc(
            "admin",
            "<h1>admin</h1><p class=\"err\">admin only.</p> <a href=\"/admin/logout\">logout</a>",
            StatusCode::FORBIDDEN,
            None,
            "",
        ))),
        Some(s) => Ok(s),
    }
}

fn back(path: &str, msg: &str) -> Response {
    super::redirect(&format!("{path}?msg={}", super::encode_uri_component(msg)))
}

pub(super) fn nav() -> &'static str {
    "<p class=\"hint\"><a href=\"/admin\">← admin</a> · <a href=\"/admin/members\">members</a> · <a href=\"/admin/upgrades\">upgrades</a> · <a href=\"/admin/invites\">invites</a> · <a href=\"/admin/inbox\">inbox</a> · <a href=\"/admin/log\">what admins did</a></p>"
}

// ── the member directory ────────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct Member {
    id: i64,
    handle: String,
    role: String,
    created_at: i64,
    last_sign_in: Option<i64>,
    disabled: i64,
    has_key: i64,
    factors: Option<String>,
    codes_left: i64,
    address: Option<String>,
    grants: i64,
}

async fn members(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let me = match admin(&app) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let rows: Vec<Member> = sqlx::query_as(
        "SELECT u.id, u.handle, u.role, u.created_at, u.last_sign_in, u.disabled,
                (u.pgp_pubkey IS NOT NULL AND u.pgp_pubkey != '') AS has_key,
                (SELECT group_concat(DISTINCT f.method) FROM user_factors f
                  WHERE f.user_id = u.id AND f.confirmed = 1) AS factors,
                (SELECT COUNT(*) FROM recovery_codes r WHERE r.user_id = u.id AND r.used_at IS NULL) AS codes_left,
                (SELECT address FROM crew_emails c WHERE c.user_id = u.id LIMIT 1) AS address,
                (SELECT COUNT(*) FROM grants g WHERE g.user_id = u.id) AS grants
           FROM users u ORDER BY u.disabled, (u.role = 'admin') DESC, (u.role = 'crew') DESC, u.handle COLLATE NOCASE",
    )
    .fetch_all(&state.db().await)
    .await?;
    let enabled = rows.iter().filter(|m| m.disabled == 0).count();
    let db = state.db().await;
    let mut reports: Vec<(i64, i64, Vec<i64>)> = Vec::new();
    let abuse = &state.0.config.limits.abuse;
    for (uid, n) in crate::abuse::all_reporters(&db, abuse).await? {
        reports.push((uid, n, crate::abuse::tickets(&db, abuse, uid).await?));
    }
    let list: String = rows
        .iter()
        .map(|m| {
            let mut second: Vec<String> = m
                .factors
                .as_deref()
                .unwrap_or("")
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|f| f.replace('_', " "))
                .collect();
            if m.codes_left > 0 {
                second.push(format!("{} recovery codes", m.codes_left));
            }
            let second = if second.is_empty() { "none".to_string() } else { esc(&second.join(", ")) };
            let toggle = if m.id == me.user_id.0 {
                "<span class=\"hint\">you</span>".to_string()
            } else {
                let (act, label) = if m.disabled == 0 { ("disable", "disable") } else { ("enable", "enable") };
                format!(
                    "<form method=\"post\" action=\"/admin/members/act\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><input type=\"hidden\" name=\"action\" value=\"{act}\"><input type=\"submit\" value=\"{label}\"></form>",
                    id = m.id
                )
            };
            let reported = reports
                .iter()
                .find(|(uid, ..)| *uid == m.id)
                .map(|(_, n, tickets)| {
                    let links: String = tickets
                        .iter()
                        .map(|t| format!(" <a href=\"/admin/ticket/{t}\">#{t}</a>"))
                        .collect();
                    let act = |action: &str, label: &str| {
                        format!(
                            "<form method=\"post\" action=\"/admin/members/act\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"action\" value=\"{action}\"><input type=\"submit\" value=\"{label}\"></form>",
                            m.id
                        )
                    };
                    format!(
                        "<br><span class=\"{cls}\">{state} by reports from {n} member{s}</span>:{links} {clear} {uphold}",
                        cls = if *n >= abuse.reporters { "err" } else { "hint" },
                        state = if *n >= abuse.reporters { "slowed" } else { "reported" },
                        s = if *n == 1 { "" } else { "s" },
                        clear = act("reports-clear", "clear reports"),
                        uphold = act("reports-uphold", "uphold reports"),
                    )
                })
                .unwrap_or_default();
            format!(
                "<tr{cls}><td><strong>{handle}</strong>{addr}{reported}</td><td>{role}{off}</td><td>{joined}</td><td>{last}</td><td>{key}</td><td>{second}</td><td>{grants}</td><td>{toggle} <form method=\"post\" action=\"/admin/members/act\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><input type=\"hidden\" name=\"action\" value=\"signout\"><input type=\"submit\" value=\"sign out everywhere\"></form> <form method=\"post\" action=\"/admin/members/act\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><input type=\"hidden\" name=\"action\" value=\"resetlink\"><input type=\"submit\" value=\"recovery link\"></form></td></tr>",
                cls = if m.disabled != 0 { " class=\"dim\"" } else { "" },
                handle = esc(&m.handle),
                addr = m.address.as_deref().map(|a| format!("<br><span class=\"hint\">{}</span>", esc(a))).unwrap_or_default(),
                role = if m.id == me.user_id.0 {
                    esc(&m.role)
                } else {
                    let option = |r: &str| {
                        format!(
                            "<option{}>{r}</option>",
                            if m.role == r { " selected" } else { "" }
                        )
                    };
                    format!(
                        "<form method=\"post\" action=\"/admin/members/act\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{id}\"><input type=\"hidden\" name=\"action\" value=\"role\"><select aria-label=\"role of {name}\" name=\"role\">{user}{crew}{admin}</select> <input type=\"submit\" value=\"set\"></form>",
                        id = m.id,
                        name = esc(&m.handle),
                        user = option("user"),
                        crew = option("crew"),
                        admin = option("admin"),
                    )
                },
                off = if m.disabled != 0 { " <span class=\"err\">disabled</span>" } else { "" },
                joined = date(Some(m.created_at)),
                last = date(m.last_sign_in),
                key = if m.has_key != 0 { "yes" } else { "—" },
                grants = m.grants,
                id = m.id,
            )
        })
        .collect();
    let body = format!(
        "<h1>members</h1>
{flash}{nav}
<p class=\"summary\">{n} members · {enabled} enabled</p>
<p class=\"hint\">What's shown is metadata: who, which role, when, and which <em>kinds</em> of second factor are set up. Nothing a member wrote, and no secret. <strong>Disable</strong> stops every sign-in and session at once; <strong>sign out everywhere</strong> ends every session but leaves the account usable; <strong>recovery link</strong> makes a one-time password-reset link, only for members who allow that. A member reported by {reporters} or more members (signed in, accounts {min_age} days old) is <strong>slowed</strong> to {slowed}: <strong>clear reports</strong> lifts that, <strong>uphold reports</strong> keeps it until cleared.</p>
<table class=\"stack\"><tr><th>member</th><th>role</th><th>joined</th><th>last sign-in</th><th>pgp key</th><th>second factor</th><th>grants</th><th></th></tr>{list}</table>",
        flash = flash(&uri),
        nav = nav(),
        n = rows.len(),
        reporters = abuse.reporters,
        min_age = abuse.reporter_min_age_days,
        slowed = crate::abuse::slowed_rate(state.0.rate_limits.slowed),
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(me), ""))
}

async fn sign_out_everywhere(db: &SqlitePool, id: i64) -> Result<u64, AppError> {
    let a = sqlx::query("DELETE FROM idp_sessions WHERE user_id = ?")
        .bind(id)
        .execute(db)
        .await?;
    let b = sqlx::query("DELETE FROM sessions WHERE user_id = ?")
        .bind(id)
        .execute(db)
        .await?;
    // Connectors' refresh tokens too, or one would stay connected for a month.
    let c = sqlx::query("DELETE FROM oidc_refresh WHERE user_id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(a.rows_affected() + b.rows_affected() + c.rows_affected())
}

async fn member_act(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = match admin(&app) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let f: Vec<(String, String)> = crate::util::form_pairs(&body);
    let get = |k: &str| {
        f.iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    };
    let db = state.db().await;
    let target: Option<(i64, String, i64)> =
        sqlx::query_as("SELECT id, handle, disabled FROM users WHERE id = ?")
            .bind(get("id"))
            .fetch_optional(&db)
            .await?;
    let Some((id, handle, disabled)) = target else {
        return Ok(back("/admin/members", "error: no such member"));
    };
    // Written down once it's sure to happen, just before it does.
    let note = async |what: &str| {
        super::admin_tickets::record(&db, me, &format!("{what} member {id}")).await
    };
    let msg = match get("action") {
        "signout" => {
            note("sign out").await?;
            let n = sign_out_everywhere(&db, id).await?;
            format!(
                "{handle}: {n} session{} ended",
                if n == 1 { "" } else { "s" }
            )
        }
        "role" if id == me.user_id.0 => "error: you can't change your own role".into(),
        // The acting admin stays an admin, so an admin always remains. A session reads the role
        // from the account on every request, so this applies at once.
        "role" => match get("role") {
            new @ ("user" | "crew" | "admin") => {
                if new != "user" {
                    let key: String = sqlx::query_scalar(
                        "SELECT COALESCE(pgp_pubkey, '') FROM users WHERE id = ?",
                    )
                    .bind(id)
                    .fetch_one(&db)
                    .await?;
                    if key.is_empty() {
                        return Ok(back(
                            "/admin/members",
                            "error: user has no pgp key on file — required for crew",
                        ));
                    }
                }
                note(&format!("make {new}:")).await?;
                sqlx::query("UPDATE users SET role = ? WHERE id = ?")
                    .bind(new)
                    .bind(id)
                    .execute(&db)
                    .await?;
                format!("{handle} is now {new}")
            }
            _ => "error: choose user, crew or admin".into(),
        },
        "disable" if id == me.user_id.0 => "error: you can't disable yourself".into(),
        "disable" if disabled != 0 => format!("{handle} is already disabled"),
        // The acting admin is enabled and isn't the target, so an enabled admin always remains.
        "disable" => {
            note("disable").await?;
            sqlx::query("UPDATE users SET disabled = 1 WHERE id = ?")
                .bind(id)
                .execute(&db)
                .await?;
            sign_out_everywhere(&db, id).await?;
            if let Some(media) = &state.0.media {
                media.cut_member(&db, id).await?;
            }
            format!("{handle} disabled and signed out everywhere")
        }
        "resetlink" => {
            let idp = app.site.idp_domain().to_string();
            let link = crate::recover::issue_admin_link(&db, &state.origin(&idp), id, me.user_id.0)
                .await?;
            if link.is_some() {
                note("make a recovery link for").await?;
            }
            return Ok(match link {
                Some(link) => super::doc(
                    "admin",
                    &format!(
                        "<h1>recovery link for {h}</h1>{nav}
<p class=\"ok\">Give this to <strong>{h}</strong> over a channel you trust (Signal, in person). It works once, for 24 hours, and lets whoever opens it set a new password. It isn't shown again.</p>
<pre>{l}</pre>",
                        h = esc(&handle),
                        l = esc(&link),
                        nav = nav(),
                    ),
                    StatusCode::OK,
                    Some(me),
                    "",
                ),
                None => back(
                    "/admin/members",
                    &format!("error: {handle} hasn't allowed admin recovery links (their choice, or a project's)"),
                ),
            });
        }
        // D-52: an admin decides on the reports that slow a member (crate::abuse).
        "reports-clear" => {
            note("clear reports on").await?;
            let n = crate::abuse::decide(&db, id, me.user_id.0, false).await?;
            format!(
                "{handle}: {n} report{} cleared; not slowed by them",
                if n == 1 { "" } else { "s" }
            )
        }
        "reports-uphold" => {
            note("uphold reports on").await?;
            let n = crate::abuse::decide(&db, id, me.user_id.0, true).await?;
            format!(
                "{handle}: {n} report{} upheld; slowed until cleared",
                if n == 1 { "" } else { "s" }
            )
        }
        "enable" => {
            note("enable").await?;
            sqlx::query("UPDATE users SET disabled = 0 WHERE id = ?")
                .bind(id)
                .execute(&db)
                .await?;
            format!("{handle} enabled")
        }
        _ => "error: unknown action".into(),
    };
    Ok(back("/admin/members", &msg))
}

// ── invites ─────────────────────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct InviteRow {
    rowid: i64,
    role: String,
    scope: Option<String>,
    group_name: Option<String>,
    created_by: Option<String>,
    created_at: i64,
    expires_at: Option<i64>,
    used_by: Option<String>,
}

// ── upgrades given by hand ────────────────────────────────────────────────────

const GIB: f64 = 1_073_741_824.0;

#[derive(sqlx::FromRow)]
struct Upgrade {
    handle: Option<String>,
    granted_by: String,
    kind: String,
    storage_bytes: Option<i64>,
    project_pages: Option<i64>,
    amount: String,
    reference: String,
    note: String,
    created_at: i64,
}

#[derive(sqlx::FromRow)]
struct Upgraded {
    id: i64,
    handle: String,
    files_quota: Option<i64>,
    max_project_pages: Option<i64>,
}

/// A new limit as the log shows it.
fn limit(v: Option<i64>, show: impl Fn(i64) -> String) -> String {
    match v {
        None => "—".to_string(),
        Some(0) => "default".to_string(),
        Some(n) => show(n),
    }
}

pub(super) fn gib(bytes: i64) -> String {
    format!("{:.1} GiB", bytes as f64 / GIB)
}

/// `/admin/upgrades`: more storage or project pages for a member, after a donation the admin has
/// checked themself, or as a gift. Nothing here reads a payment: the admin confirms it, and the
/// row records what they did.
async fn upgrades(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let me = match admin(&app) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let handles: Vec<String> = sqlx::query_scalar(
        "SELECT handle FROM users WHERE disabled = 0 ORDER BY handle COLLATE NOCASE",
    )
    .fetch_all(&db)
    .await?;
    let handles: String = handles
        .iter()
        .map(|h| format!("<option value=\"{}\">", esc(h)))
        .collect();
    let current: Vec<Upgraded> = sqlx::query_as(
        "SELECT id, handle, files_quota, max_project_pages FROM users
          WHERE id IN (SELECT user_id FROM upgrades) ORDER BY handle COLLATE NOCASE",
    )
    .fetch_all(&db)
    .await?;
    let defaults = &state.0.config;
    let mut upgraded = String::new();
    for u in &current {
        upgraded += &format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&u.handle),
            super::files::months(&super::files::measured(&db, u.id).await?),
            gib(u
                .files_quota
                .filter(|&q| q > 0)
                .unwrap_or(defaults.files.default_quota)),
            u.max_project_pages
                .filter(|&n| n > 0)
                .unwrap_or(defaults.pages.max_project_pages),
        );
    }
    let log: Vec<Upgrade> = sqlx::query_as(
        "SELECT u.handle, g.granted_by, g.kind, g.storage_bytes, g.project_pages, g.amount,
                g.reference, g.note, g.created_at
           FROM upgrades g LEFT JOIN users u ON u.id = g.user_id ORDER BY g.id DESC LIMIT 200",
    )
    .fetch_all(&db)
    .await?;
    let log: String = log
        .iter()
        .map(|g| {
            format!(
                "<tr><td>{when}</td><td><strong>{who}</strong></td><td>{kind}</td><td>{storage}</td><td>{pages}</td><td>{amount}</td><td><code>{reference}</code></td><td>{note}</td><td>{by}</td></tr>",
                when = date(Some(g.created_at)),
                who = esc(g.handle.as_deref().unwrap_or("?")),
                kind = esc(&g.kind),
                storage = limit(g.storage_bytes, gib),
                pages = limit(g.project_pages, |n| n.to_string()),
                amount = esc(&g.amount),
                reference = esc(&g.reference),
                note = esc(&g.note),
                by = esc(&g.granted_by),
            )
        })
        .collect();
    let body = format!(
        "<h1>upgrades</h1>
{flash}{nav}
<p class=\"hint\">Give a member more storage or project pages, after a donation you've checked yourself, or as a gift. Nothing here reads a payment: confirm it first in your wallet or on a block explorer, then record it here. To show a donation on the public ledger, add it at <a href=\"/admin\">admin</a> as well, without saying who gave it.</p>
<form method=\"post\" action=\"/admin/upgrades\">
  <label>member</label><input aria-label=\"member\" name=\"handle\" list=\"members\" required autocomplete=\"off\"><datalist id=\"members\">{handles}</datalist>
  <label>why</label><select aria-label=\"why\" name=\"kind\"><option value=\"gift\">gift, no payment</option><option value=\"donation\">donation, checked</option></select>
  <label>storage, in GiB (blank: no change, 0: back to the default of {storage})</label><input aria-label=\"storage in GiB\" name=\"storage_gib\" type=\"number\" min=\"0\" max=\"10000\" step=\"0.5\">
  <label>project pages (blank: no change, 0: back to the default of {pages})</label><input aria-label=\"project pages\" name=\"project_pages\" type=\"number\" min=\"0\" max=\"1000\" step=\"1\">
  <label>amount (optional)</label><input aria-label=\"amount\" name=\"amount\" maxlength=\"100\" placeholder=\"0.05 XMR\">
  <label>transaction id (optional)</label><input aria-label=\"transaction id\" name=\"reference\" maxlength=\"200\">
  <label>note (optional)</label><input aria-label=\"note\" name=\"note\" maxlength=\"500\">
  <input type=\"submit\" value=\"give upgrade →\"></form>
<p class=\"hint\">Giving project pages also lets an account made without an invite publish pages, so only give them to people you trust. A donation that gives storage also adds up how much they store, once a day, so you both see the month's average. This record is in the member's own data export, and linking a transaction to a handle is what an anonymous donor may not want: leave it out unless you need it.</p>
<h2>members with upgrades</h2>
<table class=\"stack\"><tr><th>member</th><th>stored, if they pay</th><th>limit</th><th>project pages</th></tr>{upgraded}</table>
<h2>every upgrade</h2>
<table class=\"stack\"><tr><th>when</th><th>member</th><th>why</th><th>storage</th><th>pages</th><th>amount</th><th>transaction</th><th>note</th><th>by</th></tr>{log}</table>",
        flash = flash(&uri),
        nav = nav(),
        storage = gib(defaults.files.default_quota),
        pages = defaults.pages.max_project_pages,
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(me), ""))
}

async fn upgrade_grant(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = match admin(&app) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let f: Vec<(String, String)> = crate::util::form_pairs(&body);
    let get = |k: &str| f.iter().find(|(n, _)| n == k).map_or("", |(_, v)| v.trim());
    let here = "/admin/upgrades";
    let kind = get("kind");
    if !matches!(kind, "gift" | "donation") {
        return Ok(back(here, "choose why: a gift or a donation"));
    }
    let storage = match get("storage_gib") {
        "" => None,
        v => match v.parse::<f64>() {
            Ok(g) if g.is_finite() && (0.0..=10_000.0).contains(&g) => Some((g * GIB) as i64),
            _ => return Ok(back(here, "storage must be between 0 and 10000 GiB")),
        },
    };
    let pages = match get("project_pages") {
        "" => None,
        v => match v.parse::<i64>() {
            Ok(n) if (0..=1000).contains(&n) => Some(n),
            _ => return Ok(back(here, "project pages must be between 0 and 1000")),
        },
    };
    if storage.is_none() && pages.is_none() {
        return Ok(back(here, "nothing to give: set storage or project pages"));
    }
    if get("amount").len() > 100 || get("reference").len() > 200 || get("note").len() > 500 {
        return Ok(back(here, "amount, transaction id or note is too long"));
    }
    let db = state.db().await;
    let handle = get("handle").strip_prefix('@').unwrap_or(get("handle"));
    let id: Option<i64> =
        sqlx::query_scalar("SELECT id FROM users WHERE handle = ? COLLATE NOCASE")
            .bind(handle)
            .fetch_optional(&db)
            .await?;
    let Some(id) = id else {
        return Ok(back(here, "no member has that handle"));
    };
    super::admin_tickets::record(&db, me, &format!("change the limits of member {id}")).await?;
    let mut tx = db.begin().await?;
    if let Some(bytes) = storage {
        sqlx::query("UPDATE users SET files_quota = ? WHERE id = ?")
            .bind(Some(bytes).filter(|&b| b > 0))
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(n) = pages {
        // A handed-out page allowance is also the admin's say-so that this account may publish.
        sqlx::query(
            "UPDATE users SET max_project_pages = ?, joined_open = CASE WHEN ? > 0 THEN 0 ELSE joined_open END WHERE id = ?",
        )
        .bind(Some(n).filter(|&n| n > 0))
        .bind(n)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "INSERT INTO upgrades (user_id, granted_by, kind, storage_bytes, project_pages, amount, reference, note)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(&me.handle)
    .bind(kind)
    .bind(storage)
    .bind(pages)
    .bind(get("amount"))
    .bind(get("reference"))
    .bind(get("note"))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(back(here, &format!("upgrade given to {handle}")))
}

async fn invites(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    let me = match admin(&app) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let rows: Vec<InviteRow> = sqlx::query_as(
        "SELECT i.rowid AS rowid, i.role, i.scope, g.name AS group_name, c.handle AS created_by,
                i.created_at, i.expires_at, u.handle AS used_by
           FROM invites i
           LEFT JOIN mail_groups g ON g.id = i.group_id
           LEFT JOIN users c ON c.id = i.created_by
           LEFT JOIN users u ON u.id = i.used_by
          ORDER BY (i.used_by IS NULL AND (i.expires_at IS NULL OR i.expires_at > unixepoch())) DESC,
                   i.created_at DESC
          LIMIT 300",
    )
    .fetch_all(&state.db().await)
    .await?;
    let now = crate::idp::now_secs() as i64;
    let list: String = rows
        .iter()
        .map(|i| {
            let live = i.used_by.is_none() && i.expires_at.is_none_or(|e| e > now);
            let status = match (&i.used_by, live) {
                (Some(u), _) => format!("used by <strong>{}</strong>", esc(u)),
                (None, true) => "open".into(),
                (None, false) => "expired".into(),
            };
            let action = if live {
                format!(
                    "<form method=\"post\" action=\"/admin/invites/revoke\" style=\"display:inline\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"submit\" value=\"revoke\"></form>",
                    i.rowid
                )
            } else {
                String::new()
            };
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{status}</td><td>{action}</td></tr>",
                esc(&i.role),
                esc(i.scope.as_deref().filter(|s| !s.is_empty()).unwrap_or("—")),
                esc(i.group_name.as_deref().unwrap_or("—")),
                esc(i.created_by.as_deref().unwrap_or("—")),
                date(Some(i.created_at)),
                i.expires_at.map(|e| date(Some(e))).unwrap_or_else(|| "never".into()),
            )
        })
        .collect();
    let open = rows
        .iter()
        .filter(|i| i.used_by.is_none() && i.expires_at.is_none_or(|e| e > now))
        .count();
    let table = if rows.is_empty() {
        "<p class=\"hint\">no invites yet — mint one on the <a href=\"/admin\">admin page</a>.</p>"
            .to_string()
    } else {
        format!(
            "<table class=\"stack\"><tr><th>role</th><th>scope</th><th>group</th><th>by</th><th>made</th><th>expires</th><th>status</th><th></th></tr>{list}</table>"
        )
    };
    let body = format!(
        "<h1>invites</h1>
{flash}{nav}
<p class=\"summary\">{open} open · {total} in all</p>
<p class=\"hint\">The codes themselves aren't stored (only a hash), so a lost link can't be shown again: revoke it and mint another.</p>
{table}",
        flash = flash(&uri),
        nav = nav(),
        total = rows.len(),
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(me), ""))
}

async fn invite_revoke(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if let Err(r) = admin(&app) {
        return Ok(*r);
    }
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let id = crate::util::form_pairs(&body)
        .into_iter()
        .find(|(k, _)| k == "id")
        .map(|(_, v)| v)
        .unwrap_or_default();
    let r = sqlx::query(
        "UPDATE invites SET expires_at = unixepoch() - 1
          WHERE rowid = ? AND used_by IS NULL AND (expires_at IS NULL OR expires_at > unixepoch())",
    )
    .bind(&id)
    .execute(&state.db().await)
    .await?;
    let msg = if r.rows_affected() == 1 {
        "invite revoked"
    } else {
        "error: that invite isn't open"
    };
    Ok(back("/admin/invites", msg))
}
