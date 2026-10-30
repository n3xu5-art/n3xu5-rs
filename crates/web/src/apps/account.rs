//! `/account` (RS-24): the reference's `accountPage` and its POSTs, with the identity decision
//! applied (`tasks/00-RESTACK.md` § Identity): **no password is typed on an app**.
//!
//! - **Change password** is a link to the IdP's `/password` page, the only place it happens.
//! - **Change handle** and **rotate PGP key** asked for the current password in the reference,
//!   as proof it's really the member. Here they need a sign-in proven at the IdP within the
//!   last [`FRESH_SECS`] (`sessions.auth_time`). Without one, the page offers "sign in again"
//!   (`/account/login?fresh=1`, OIDC `prompt=login`), and the POST is refused. That's checked
//!   server-side, not just hidden in the form.
//! - Rotating the PGP key changes the key mail is encrypted to. It no longer changes 2FA: the
//!   PGP sign-in factor is separate, at the IdP (RS-22c).
//!
//! Everything else (personal pages, the JavaScript switch, the user data key) is the reference's
//! page and behaviour as-is. The JSON `/api/account/*` routes aren't ported yet.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::any;
use n3xu5_pgp::{Cert, Format, Payload};
use n3xu5_store::{Key, Namespace};
use sqlx::SqlitePool;

use super::{App, esc};
use crate::error::AppError;
use crate::idp::{now_secs, origin_ok};
use crate::session::{Session, sha256_hex};
use crate::state::AppState;

/// How recent a sign-in must be for a handle change or a key rotation.
pub const FRESH_SECS: i64 = 600;
const PAGE_QUOTA_BYTES: usize = 200 * 1024;
const MAX_PROJECT_PAGES: i64 = 3;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/account", any(account))
        .route("/account/", any(account))
        .route("/account/{*rest}", any(account))
}

fn now() -> i64 {
    i64::try_from(now_secs()).unwrap_or(i64::MAX)
}

/// Signed in at the IdP within [`FRESH_SECS`]. A session with no recorded time never is.
pub fn fresh(s: &Session) -> bool {
    s.auth_time.is_some_and(|t| now() - t <= FRESH_SECS)
}

fn is_form(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.contains("application/x-www-form-urlencoded") || ct.contains("multipart/form-data")
        })
}

async fn account(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(mut sess) = app.session else {
        return Ok(super::sign_in(&app.site, "/account"));
    };
    let path = uri.path();
    let site = app.site.domain().to_string();
    let idp = app.site.idp_domain().to_string();
    let db = state.db().await;
    if method == Method::POST {
        if !origin_ok(&headers) {
            return Ok(super::doc(
                "account",
                "<p class=\"err\">bad origin</p>",
                StatusCode::FORBIDDEN,
                None,
                "",
            ));
        }
        if !is_form(&headers) {
            return Err(AppError::Internal(
                "account POST without a form body".into(),
            ));
        }
        let f: BTreeMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
        let field = |k: &str| f.get(k).map_or("", String::as_str).to_string();
        let ctx = Ctx {
            state: &state,
            db: &db,
            site: &site,
            idp: &idp,
        };
        match path {
            // The password lives at the IdP now; an old form posting here is sent there.
            "/account/password" => {
                return Ok(super::redirect(&format!("https://{idp}/password")));
            }
            "/account/key" => {
                let msg = if fresh(&sess) {
                    match start_rotation(&ctx, &sess, &field("new_pubkey")).await? {
                        Ok((challenge, fpr)) => return Ok(key_challenge_page(&challenge, &fpr)),
                        Err(e) => format!("error: {e}"),
                    }
                } else {
                    NOT_FRESH.into()
                };
                return account_page(&ctx, &sess, &msg).await;
            }
            "/account/key/verify" => {
                if !fresh(&sess) {
                    return account_page(&ctx, &sess, NOT_FRESH).await;
                }
                match commit_rotation(&db, &sess, &field("nonce")).await? {
                    Err(e) => return account_page(&ctx, &sess, &format!("error: {e}")).await,
                    Ok(fpr) => {
                        sess.pgp_fpr = Some(fpr.clone());
                        if sess.udk_wrapped.is_some() {
                            return Ok(udk_rewrap_page(&sess, &fpr));
                        }
                        let short: String = fpr.chars().take(16).collect();
                        return account_page(&ctx, &sess, &format!("new key active ({short}…)."))
                            .await;
                    }
                }
            }
            "/account/handle" => {
                if !fresh(&sess) {
                    return account_page(&ctx, &sess, NOT_FRESH).await;
                }
                let msg = match change_handle(&db, &sess, &field("new_handle")).await? {
                    Ok((old, new)) => {
                        sess.handle = new.clone();
                        format!(
                            "handle changed: {} → {}. matching @-addresses moved with you.",
                            esc(&old),
                            esc(&new)
                        )
                    }
                    Err(e) => format!("error: {e}"),
                };
                return account_page(&ctx, &sess, &msg).await;
            }
            "/account/js" => {
                let val = i64::from(field("value") == "1");
                sqlx::query("UPDATE users SET js_enabled = ? WHERE id = ?")
                    .bind(val)
                    .bind(sess.user_id.0)
                    .execute(&db)
                    .await?;
                sess.js_enabled = val == 1;
                let word = if val == 1 { "enabled" } else { "disabled" };
                return account_page(&ctx, &sess, &format!("JavaScript {word}.")).await;
            }
            "/account/udk" => {
                let blob = field("udk_wrapped");
                if let Some(bad) = udk_problem(&blob) {
                    return account_page(&ctx, &sess, &format!("error: {bad}")).await;
                }
                sqlx::query(
                    "UPDATE users SET udk_wrapped = ?, udk_created_at = COALESCE(udk_created_at, unixepoch()) WHERE id = ?",
                )
                .bind(&blob)
                .bind(sess.user_id.0)
                .execute(&db)
                .await?;
                sess.udk_wrapped = Some(blob);
                if sess.udk_created_at.is_none() {
                    sess.udk_created_at = Some(now());
                }
                return account_page(
                    &ctx,
                    &sess,
                    "user data key stored. it is wrapped to your PGP key and cannot be opened by the server.",
                )
                .await;
            }
            "/account/page" => {
                let msg = match save_page(
                    &ctx,
                    sess.user_id.0,
                    &field("slug"),
                    &field("title"),
                    &field("format"),
                    &field("content"),
                )
                .await?
                {
                    Ok(slug) => format!(
                        "page saved: {}",
                        if slug.is_empty() { "(homepage)" } else { &slug }
                    ),
                    Err(e) => format!("error: {e}"),
                };
                return account_page(&ctx, &sess, &msg).await;
            }
            "/account/page/delete" => {
                let msg = match delete_page(&ctx, sess.user_id.0, &field("slug")).await? {
                    Ok(()) => "page deleted.".to_string(),
                    Err(e) => format!("error: {e}"),
                };
                return account_page(&ctx, &sess, &msg).await;
            }
            _ => {}
        }
    }
    let msg = url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
        .find(|(k, _)| k == "msg")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let ctx = Ctx {
        state: &state,
        db: &db,
        site: &site,
        idp: &idp,
    };
    account_page(&ctx, &sess, &msg).await
}

const NOT_FRESH: &str =
    "error: confirm it's you first: sign in again (link below), then try again within 10 minutes.";

struct Ctx<'a> {
    state: &'a AppState,
    db: &'a SqlitePool,
    site: &'a str,
    idp: &'a str,
}

// ── the reference's helpers ─────────────────────────────────────────────────────────────

/// `doChangeHandle`, without its password check (a fresh sign-in replaces it).
async fn change_handle(
    db: &SqlitePool,
    sess: &Session,
    new_handle: &str,
) -> Result<Result<(String, String), &'static str>, AppError> {
    let new_handle = new_handle.trim();
    let ok_chars = new_handle
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !(2..=32).contains(&new_handle.len()) || !ok_chars {
        return Ok(Err("handle: 2-32 chars, alnum/_/-"));
    }
    let old: String = sqlx::query_scalar("SELECT handle FROM users WHERE id = ?")
        .bind(sess.user_id.0)
        .fetch_one(db)
        .await?;
    if new_handle.eq_ignore_ascii_case(&old) {
        return Ok(Err("that is already your handle"));
    }
    let taken: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM users WHERE handle = ? COLLATE NOCASE")
            .bind(new_handle)
            .fetch_optional(db)
            .await?;
    if taken.is_some() {
        return Ok(Err("handle taken"));
    }
    match sqlx::query("UPDATE users SET handle = ? WHERE id = ?")
        .bind(new_handle)
        .bind(sess.user_id.0)
        .execute(db)
        .await
    {
        Ok(_) => {}
        Err(e) if e.to_string().contains("UNIQUE") => return Ok(Err("handle taken")),
        Err(_) => return Ok(Err("rename failed")),
    }
    let addresses: Vec<String> =
        sqlx::query_scalar("SELECT address FROM crew_emails WHERE user_id = ?")
            .bind(sess.user_id.0)
            .fetch_all(db)
            .await?;
    for address in addresses {
        let Some(at) = address.find('@') else {
            continue;
        };
        let (local, domain) = address.split_at(at);
        if local.eq_ignore_ascii_case(&old) {
            // If someone else already has the new address, the old one stays in place.
            let _ = sqlx::query("UPDATE crew_emails SET address = ? WHERE address = ?")
                .bind(format!("{new_handle}{domain}"))
                .bind(&address)
                .execute(db)
                .await;
        }
    }
    Ok(Ok((old, new_handle.to_string())))
}

/// `startKeyRotation`, without its password check: validate the new key and challenge it.
async fn start_rotation(
    ctx: &Ctx<'_>,
    sess: &Session,
    new_pubkey: &str,
) -> Result<Result<(String, String), &'static str>, AppError> {
    if !sess.role.is_crew() {
        return Ok(Err("this account has no PGP key to rotate"));
    }
    if new_pubkey.is_empty() {
        return Ok(Err("paste your new PGP public key"));
    }
    let Ok(cert) = Cert::from_armored(new_pubkey) else {
        return Ok(Err("unreadable pgp key"));
    };
    let fpr = cert.fingerprint();
    let nonce = crate::idp::new_token();
    let Ok(ct) = n3xu5_pgp::encrypt(&[&cert], Payload::Text(&nonce), Format::Armored, now()) else {
        return Ok(Err(
            "could not encrypt to that key (it needs an encryption subkey)",
        ));
    };
    let challenge = String::from_utf8(ct).map_err(|e| AppError::Internal(format!("armor: {e}")))?;
    let ttl_m: i64 = ctx
        .state
        .0
        .env
        .get("PGP_CHALLENGE_TTL_M")
        .and_then(|m| m.parse().ok())
        .unwrap_or(10);
    let mut tx = ctx.db.begin().await?;
    sqlx::query("DELETE FROM key_rotations WHERE user_id = ?")
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO key_rotations (user_id, new_pubkey, new_fpr, nonce_hash, expires_at)
         VALUES (?, ?, ?, ?, unixepoch() + ?)",
    )
    .bind(sess.user_id.0)
    .bind(new_pubkey)
    .bind(&fpr)
    .bind(sha256_hex(&nonce))
    .bind(60 * ttl_m)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Ok((challenge, fpr)))
}

/// `commitKeyRotation`: they decrypted the challenge with the new key, so it becomes theirs.
async fn commit_rotation(
    db: &SqlitePool,
    sess: &Session,
    nonce: &str,
) -> Result<Result<String, &'static str>, AppError> {
    if nonce.is_empty() {
        return Ok(Err("nonce required"));
    }
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT new_pubkey, new_fpr, nonce_hash FROM key_rotations
          WHERE user_id = ? AND expires_at > unixepoch()",
    )
    .bind(sess.user_id.0)
    .fetch_optional(db)
    .await?;
    let Some((pubkey, fpr, hash)) = row else {
        return Ok(Err("no pending key change — start again"));
    };
    if sha256_hex(nonce.trim()) != hash {
        return Ok(Err("wrong nonce"));
    }
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE users SET pgp_pubkey = ?, pgp_fpr = ? WHERE id = ?")
        .bind(&pubkey)
        .bind(&fpr)
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM key_rotations WHERE user_id = ?")
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok(fpr))
}

/// `validateUdkBlob`: a shape check only; the server never parses or opens the blob.
fn udk_problem(b: &str) -> Option<&'static str> {
    if b.is_empty() {
        return Some("udk_wrapped (armored PGP message) required");
    }
    let len = b.encode_utf16().count();
    if !(64..=64 * 1024).contains(&len) {
        return Some("udk_wrapped: not a plausible armored PGP message");
    }
    if !b.trim().starts_with("-----BEGIN PGP MESSAGE-----") {
        return Some("udk_wrapped must be an armored PGP message");
    }
    None
}

/// `savePage`.
async fn save_page(
    ctx: &Ctx<'_>,
    user_id: i64,
    slug: &str,
    title: &str,
    format: &str,
    content: &str,
) -> Result<Result<String, String>, AppError> {
    let slug = slug.trim().to_lowercase();
    let slug_ok = (1..=32).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if !slug.is_empty() && !slug_ok {
        return Ok(Err("slug: lowercase, 1-32 chars, a-z 0-9 _ -".into()));
    }
    let format = if format == "md" || format == "html" {
        format
    } else {
        "md"
    };
    let bytes = content.len();
    if bytes > PAGE_QUOTA_BYTES {
        return Ok(Err(format!(
            "too big: {bytes} bytes (limit {PAGE_QUOTA_BYTES})"
        )));
    }
    let existing: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM user_pages WHERE user_id = ? AND slug = ?")
            .bind(user_id)
            .bind(&slug)
            .fetch_optional(ctx.db)
            .await?;
    if !slug.is_empty() && existing.is_none() {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM user_pages WHERE user_id = ? AND slug != ''")
                .bind(user_id)
                .fetch_one(ctx.db)
                .await?;
        if count >= MAX_PROJECT_PAGES {
            return Ok(Err(format!(
                "limit: {MAX_PROJECT_PAGES} project pages already used"
            )));
        }
    }
    let key = n3xu5_store::keys::page(user_id, (!slug.is_empty()).then_some(slug.as_str()))?;
    ctx.state
        .store()
        .await
        .put(Namespace::Pages, &key, Bytes::from(content.to_string()))
        .await?;
    sqlx::query(
        "INSERT INTO user_pages (user_id, slug, title, r2_key, format, bytes, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, unixepoch())
         ON CONFLICT(user_id, slug) DO UPDATE SET
           title = excluded.title, r2_key = excluded.r2_key, format = excluded.format,
           bytes = excluded.bytes, updated_at = unixepoch()",
    )
    .bind(user_id)
    .bind(&slug)
    .bind(title)
    .bind(key.as_str())
    .bind(format)
    .bind(i64::try_from(bytes).unwrap_or(i64::MAX))
    .execute(ctx.db)
    .await?;
    Ok(Ok(slug))
}

/// `deletePage`.
async fn delete_page(
    ctx: &Ctx<'_>,
    user_id: i64,
    slug: &str,
) -> Result<Result<(), &'static str>, AppError> {
    let key: Option<String> =
        sqlx::query_scalar("SELECT r2_key FROM user_pages WHERE user_id = ? AND slug = ?")
            .bind(user_id)
            .bind(slug)
            .fetch_optional(ctx.db)
            .await?;
    let Some(key) = key else {
        return Ok(Err("no such page"));
    };
    if let Ok(k) = Key::parse(&key) {
        ctx.state.store().await.delete(Namespace::Pages, &k).await?;
    }
    sqlx::query("DELETE FROM user_pages WHERE user_id = ? AND slug = ?")
        .bind(user_id)
        .bind(slug)
        .execute(ctx.db)
        .await?;
    Ok(Ok(()))
}

// ── pages ────────────────────────────────────────────────────────────────────────────────

/// `new Date(t * 1000).toISOString().slice(0, 10)`.
fn day(t: i64) -> String {
    let days = t.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `udkSection(sess)`.
fn udk_section(sess: &Session) -> String {
    let has = sess.udk_wrapped.is_some();
    let paste = format!(
        "<form method=\"post\" action=\"/account/udk\">
  <label>wrapped user data key (armored PGP message)</label>
  <textarea name=\"udk_wrapped\" required placeholder=\"-----BEGIN PGP MESSAGE-----\"></textarea>
  <input type=\"submit\" value=\"{}\"></form>",
        if has {
            "store re-wrapped key →"
        } else {
            "store wrapped key →"
        }
    );
    if has {
        let created = sess
            .udk_created_at
            .map_or_else(|| "an unknown date".to_string(), day);
        return format!(
            "<h2>user data key</h2>
<p class=\"hint\">One random key per member, generated in your browser and wrapped to your PGP public key. It is the single primitive your private data encrypts to — the server holds only the wrapped blob and cannot open it. Rotating your PGP key <em>re-wraps</em> this blob instead of regenerating it, so existing encrypted data stays readable.</p>
<p class=\"ok\">set on {created}.</p>
<p class=\"hint\">Re-wrapping (e.g. after a key rotation you did with JavaScript off):</p>
{paste}"
        );
    }
    if sess.pgp_pubkey.is_none() {
        let who = if sess.role.is_crew() {
            "Crew accounts require one (rotate form below)."
        } else {
            "Ask an admin to register one for you."
        };
        return format!(
            "<h2>user data key</h2>
<p class=\"hint\">A user data key is generated in your browser and wrapped to your PGP public key — and you have no public key on file, so there is nothing to wrap it to. {who}</p>"
        );
    }
    format!(
        "<h2>user data key</h2>
<p class=\"hint\">One random key per member, generated in your browser and wrapped to your PGP public key — the server only ever sees the wrapped blob and cannot open it. You have not created one yet.</p>
<p class=\"hint\">With JavaScript on, visiting <a href=\"/mail\">webmail</a> creates and unlocks it automatically. Without JavaScript, wrap 32 random bytes to your own PGP key and paste the armored result here:</p>
<p class=\"hint\"><code>head -c 32 /dev/urandom | gpg --armor --encrypt --recipient {}</code></p>
{paste}",
        esc(sess.pgp_fpr.as_deref().unwrap_or(""))
    )
}

#[derive(sqlx::FromRow)]
struct PageRow {
    slug: String,
    bytes: i64,
}

/// The "sign in again first" line shown in place of a form that needs a fresh sign-in.
fn confirm_first() -> &'static str {
    "<p class=\"hint\">For your safety this needs a recent sign-in. <a href=\"/account/login?fresh=1\">Sign in again →</a> (it stays open for 10 minutes).</p>"
}

/// `accountPage(env, sess, msg)`, with the identity changes described at the top.
async fn account_page(ctx: &Ctx<'_>, sess: &Session, msg: &str) -> Result<Response, AppError> {
    let pages: Vec<PageRow> =
        sqlx::query_as("SELECT slug, bytes FROM user_pages WHERE user_id = ? ORDER BY slug")
            .bind(sess.user_id.0)
            .fetch_all(ctx.db)
            .await?;
    let projects = pages.iter().filter(|p| !p.slug.is_empty()).count() as i64;
    let base = format!("{}.{}", sess.handle, ctx.site);
    let rows: String = pages
        .iter()
        .map(|p| {
            let (name, path) = if p.slug.is_empty() {
                ("(homepage)".to_string(), String::new())
            } else {
                (esc(&p.slug), format!("/p/{}", esc(&p.slug)))
            };
            format!(
                "<tr><td>{name}</td>
    <td><a href=\"https://{base}{path}\">{base}{path}</a></td>
    <td>{}b</td>
    <td><form method=\"post\" action=\"/account/page/delete\" style=\"display:inline\"><input type=\"hidden\" name=\"slug\" value=\"{}\"><input type=\"submit\" value=\"delete\"></form></td></tr>",
                p.bytes,
                esc(&p.slug)
            )
        })
        .collect();
    let table = if pages.is_empty() {
        "<p class=\"hint\">no pages yet.</p>".to_string()
    } else {
        format!("<table><tr><th>page</th><th>url</th><th>size</th><th></th></tr>{rows}</table>")
    };
    let note = if msg.is_empty() {
        String::new()
    } else {
        format!("<p class=\"ok\">{}</p>", esc(msg))
    };
    let key = sess.pgp_fpr.as_deref().map_or(String::new(), |f| {
        format!(" · key {}…", esc(&f.chars().take(16).collect::<String>()))
    });
    let is_fresh = fresh(sess);
    let handle_form = if is_fresh {
        "<form method=\"post\" action=\"/account/handle\">
  <label>new handle</label><input name=\"new_handle\" required placeholder=\"2-32 chars, a-z 0-9 _ -\">
  <input type=\"submit\" value=\"change handle →\"></form>"
    } else {
        confirm_first()
    };
    let (js_value, js_label) = if sess.js_enabled {
        (0, "disable JavaScript ✕")
    } else {
        (1, "enable JavaScript →")
    };
    let rotate = if sess.role.is_crew() {
        let form = if is_fresh {
            "<form method=\"post\" action=\"/account/key\">
  <label>new PGP public key (armored)</label><textarea name=\"new_pubkey\" required placeholder=\"-----BEGIN PGP PUBLIC KEY BLOCK-----\"></textarea>
  <input type=\"submit\" value=\"stage new key →\"></form>"
        } else {
            confirm_first()
        };
        format!(
            "
<h2>rotate PGP key</h2>
<p class=\"hint\">This changes the key your mail is encrypted to. (Signing in with a PGP key is a separate second factor, managed at <a href=\"https://{idp}/\">{idp}</a>.) You'll decrypt a one-time challenge with the <strong>new</strong> key to prove you control it — nothing changes until you do, so a bad paste can't lock you out. Mail already in your inbox stays encrypted to the old key, so keep the old private key to read history.</p>
{form}",
            idp = esc(ctx.idp)
        )
    } else {
        String::new()
    };
    let slug_placeholder = if projects >= MAX_PROJECT_PAGES {
        "project slots full — edit an existing one"
    } else {
        "zines"
    };
    let body = format!(
        "<h1>account — {handle}</h1>
{note}
<p class=\"hint\">role: {role}{key}</p>
{udk}
<h2>my pages</h2>
<p class=\"hint\">One homepage at <code>{base}</code>, plus up to {MAX_PROJECT_PAGES} project pages at <code>{base}/p/&lt;slug&gt;</code>. Markdown or raw HTML, {kb}KB each, no JS/trackers allowed — this is the whole federation's house style.</p>
{table}
<form method=\"post\" action=\"/account/page\">
  <label>slug (blank = homepage, else 1-32 chars a-z 0-9 _ -)</label><input name=\"slug\" placeholder=\"{slug_placeholder}\">
  <label>title</label><input name=\"title\">
  <label>format</label><select name=\"format\"><option value=\"md\">markdown</option><option value=\"html\">raw html</option></select>
  <label>content</label><textarea name=\"content\" placeholder=\"# hello\"></textarea>
  <input type=\"submit\" value=\"save page →\"></form>
<h2>change password</h2>
<p class=\"hint\">Your password is only ever typed at <a href=\"https://{idp}/password\">{idp}</a>, never on this site. Change it there.</p>
<h2>change handle</h2>
<p class=\"hint\">Any @-address that matches your <em>old</em> handle renames with you automatically; mail to the old address stops working the instant you do this. Custom addresses are untouched. Posts and calendar entries you already made keep your old name attached — same as a git commit. Your pages above follow your handle automatically too, since their URL is derived from it live.</p>
{handle_form}
<h2>JavaScript</h2>
<p class=\"hint\">Enable inline reading and live delivery on <a href=\"/mail\">mail</a> and <a href=\"/chat\">chat</a>, powered by self-hosted openpgp.js (same origin, no third-party requests). Your private key stays in browser memory only — never sent or stored.</p>
<form method=\"post\" action=\"/account/js\">
  <input type=\"hidden\" name=\"value\" value=\"{js_value}\">
  <input type=\"submit\" value=\"{js_label}\">
</form>{rotate}",
        handle = esc(&sess.handle),
        role = esc(sess.role.as_str()),
        udk = udk_section(sess),
        kb = PAGE_QUOTA_BYTES / 1024,
        idp = esc(ctx.idp),
    );
    Ok(super::doc("account", &body, StatusCode::OK, Some(sess), ""))
}

/// `keyChallengePage(challenge, fpr)`.
fn key_challenge_page(challenge: &str, fpr: &str) -> Response {
    super::doc(
        "account — confirm key",
        &format!(
            "<h1>confirm your new key</h1>
<p class=\"sub\">new fingerprint: <code>{}</code></p>
<p>Decrypt this with your <strong>new</strong> private key (<code>gpg -d</code>) and paste the nonce to activate it. Until then, your old key still works.</p>
<textarea class=\"challenge\" readonly rows=\"12\" aria-label=\"PGP challenge — select all and copy\">{}</textarea>
<form method=\"post\" action=\"/account/key/verify\">
  <label>nonce</label><input name=\"nonce\" autocomplete=\"off\" required>
  <input type=\"submit\" value=\"activate new key →\"></form>
<p class=\"hint\"><a href=\"/account\">← cancel</a></p>",
            esc(fpr),
            esc(challenge)
        ),
        StatusCode::OK,
        None,
        "",
    )
}

/// `udkRewrapPage(sess)`: the data key is still wrapped to the old key; re-wrap it in the
/// browser (`/rewrap.mjs`) or by hand with gpg.
fn udk_rewrap_page(sess: &Session, fpr: &str) -> Response {
    let fpr_e = esc(fpr);
    let scripts = if sess.js_enabled {
        "<script src=\"/rewrap.mjs\" type=\"module\"></script>".to_string()
    } else {
        format!(
            "<p class=\"note\">Inline re-wrapping needs JavaScript (it runs in your browser with your key in memory only — the server never sees either). With it off, do it by hand: decrypt your data key with your <em>old</em> key (<code>gpg -d &lt; blob &gt; &gt; /tmp/udk.bin</code>), re-encrypt the bytes to your new key (<code>gpg --armor --encrypt --recipient {fpr_e} /tmp/udk.bin</code>), then paste the result into the form at <a href=\"/account\">/account</a>.</p>"
        )
    };
    let short = esc(&fpr.chars().take(16).collect::<String>());
    super::doc(
        "account — re-wrap data key",
        &format!(
            "<h1>re-wrap your data key</h1>
<p class=\"ok\">new key active ({short}…).</p>
<p class=\"hint\">Your <strong>user data key</strong> is still wrapped to your <em>previous</em> PGP key. Private data encrypts to the UDK, so the UDK itself must now be re-wrapped to your new key — this is what keeps your existing encrypted data readable after rotation. Unwrapping happens in your browser with your old private key, which stays in memory and is never sent anywhere.</p>
<div class=\"panel\" id=\"udk-rewrap\">
<label>previous private key (in memory only, never sent)</label>
<textarea id=\"udk-rewrap-key\" autocomplete=\"off\" rows=\"4\" placeholder=\"-----BEGIN PGP PRIVATE KEY BLOCK-----\n…\n-----END PGP PRIVATE KEY BLOCK-----\"></textarea>
<label>passphrase (leave blank if your key is not passphrase-protected)</label>
<input type=\"password\" id=\"udk-rewrap-pass\" autocomplete=\"off\" placeholder=\"key passphrase\">
<button id=\"udk-rewrap-go\" type=\"button\">re-wrap data key →</button>
<span id=\"udk-rewrap-status\" class=\"hint\"></span>
</div>
{scripts}
<p class=\"hint\"><a href=\"/account\">continue to account →</a> — you can also do this later.</p>"
        ),
        StatusCode::OK,
        Some(sess),
        "",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_matches_to_iso_string_date() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(951_782_400), "2000-02-29");
    }

    #[test]
    fn udk_blob_shape_check() {
        assert!(udk_problem("").is_some());
        assert!(
            udk_problem("-----BEGIN PGP MESSAGE-----").is_some(),
            "too short"
        );
        let ok = format!("-----BEGIN PGP MESSAGE-----\n{}", "a".repeat(80));
        assert_eq!(udk_problem(&ok), None);
        assert!(udk_problem(&"x".repeat(100)).is_some(), "not armored");
    }
}
