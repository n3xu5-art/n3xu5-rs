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
use axum::routing::{any, get, post};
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

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/account", any(account))
        .route("/account/", any(account))
        .route("/account/{*rest}", any(account))
        .route("/auth/session", get(api::whoami))
        .route("/api/account/password", post(api::password))
        .route("/api/account/handle", post(api::handle))
        .route("/api/account/key", post(api::key))
        .route("/api/account/key/verify", post(api::key_verify))
        .route("/api/account/pages", get(api::pages))
        .route("/api/account/page", post(api::page))
        .route("/api/account/page/delete", post(api::page_delete))
        .route("/api/account/udk", get(api::udk_get).post(api::udk_post))
        .route(
            "/api/account/keyless",
            get(api::keyless_get).post(api::keyless_post),
        )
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
                let msg = match change_handle(&state, &db, &sess, &field("new_handle")).await? {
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
    state: &AppState,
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
    if state.reserved_handle(new_handle) {
        return Ok(Err("that handle is reserved"));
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
    let max_bytes = ctx.state.0.config.pages.max_bytes;
    if bytes > max_bytes {
        return Ok(Err(format!("too big: {bytes} bytes (limit {max_bytes})")));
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
        let max_pages = ctx.state.0.config.pages.max_project_pages;
        if count >= max_pages {
            return Ok(Err(format!(
                "limit: {max_pages} project pages already used"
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
    let pages_cfg = &ctx.state.0.config.pages;
    let slug_placeholder = if projects >= pages_cfg.max_project_pages {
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
<p class=\"hint\">One homepage at <code>{base}</code>, plus up to {max_pages} project pages at <code>{base}/p/&lt;slug&gt;</code>. Markdown or raw HTML, {kb}KB each.</p>
{scripts_note}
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
        kb = pages_cfg.max_bytes / 1024,
        max_pages = pages_cfg.max_project_pages,
        scripts_note = if pages_cfg.scripts { SCRIPTS_ON } else { SCRIPTS_OFF },
        idp = esc(ctx.idp),
    );
    Ok(super::doc("account", &body, StatusCode::OK, Some(sess), ""))
}

/// What members' pages may do, on the account page (`crate::user_pages` has the details).
const SCRIPTS_ON: &str = "<p class=\"hint\"><strong>Scripts are welcome</strong>: games, toys, generative art. Your pages run in a sandbox that keeps them from acting as you or as your visitors: a page can't read anyone's n3xu5 sign-in, can't act on the co-op's apps, and can't send visitors elsewhere unless they click. Everything else is yours, including storage for game saves. Please don't track your visitors. Want no limits at all? Run your own n3xu5 instance: it's the same free software, and there your pages follow your rules, not the co-op's.</p>";
const SCRIPTS_OFF: &str = "<p class=\"hint\">Scripts are switched off on this instance, so HTML pages show without them. On your own n3xu5 instance (the same free software) you can turn them on.</p>";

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

/// The account JSON API (`/api/account/*`, for C2-Panel and the browser modules), with the
/// page's rules: no password is typed here. `password` points at the IdP; a handle change or
/// a key rotation needs a sign-in proven at the IdP in the last [`FRESH_SECS`] (the reference
/// took the current password in the body, which is ignored). Everything else is the
/// reference's: the user data key and the keyless-unlock blobs are stored, shape-checked, and
/// never opened.
mod api {
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::response::{IntoResponse, Response};
    use serde_json::{Map, Value};

    use super::super::admin::{raw, text, truthy};
    use super::super::rows::{json_str, rows_json};
    use super::{Ctx, fresh};
    use crate::apps::App;
    use crate::error::AppError;
    use crate::session::Session;
    use crate::state::AppState;

    fn json(body: String) -> Response {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            body,
        )
            .into_response()
    }

    /// `{"error": …}` with 200, as the reference's self-service ops answer.
    fn refusal(msg: &str) -> Response {
        json(format!("{{\"error\":{}}}", json_str(msg)))
    }

    const NOT_FRESH: &str =
        "confirm it's you first: sign in again at the IdP, then try again within 10 minutes";

    /// The JSON-only gate, the session, and the body (`{}` if it isn't a JSON object).
    fn gate(
        app: &App,
        headers: &HeaderMap,
        body: &Bytes,
    ) -> Result<(Session, Map<String, Value>), Box<Response>> {
        if let Some(r) = super::super::json_only(headers) {
            return Err(Box::new(r));
        }
        let Some(sess) = app.session.clone() else {
            return Err(Box::new(
                AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response(),
            ));
        };
        Ok((sess, serde_json::from_slice(body).unwrap_or_default()))
    }

    fn session(app: &App) -> Result<Session, Box<Response>> {
        app.session.clone().ok_or_else(|| {
            Box::new(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response())
        })
    }

    macro_rules! try_r {
        ($e:expr) => {
            match $e {
                Ok(v) => v,
                Err(r) => return Ok(*r),
            }
        };
    }

    fn ctx<'a>(state: &'a AppState, db: &'a sqlx::SqlitePool, app: &'a App) -> Ctx<'a> {
        Ctx {
            state,
            db,
            site: app.site.domain(),
            idp: app.site.idp_domain(),
        }
    }

    pub async fn password(app: App, headers: HeaderMap, body: Bytes) -> Result<Response, AppError> {
        let _ = try_r!(gate(&app, &headers, &body));
        Ok(refusal(&format!(
            "passwords are changed at https://{}/password",
            app.site.idp_domain()
        )))
    }

    pub async fn handle(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        if !fresh(&sess) {
            return Ok(refusal(NOT_FRESH));
        }
        let db = state.db().await;
        Ok(
            match super::change_handle(&state, &db, &sess, &text(b.get("new_handle"))).await? {
                Ok((old, new)) => json(format!(
                    "{{\"ok\":true,\"handle\":{},\"oldHandle\":{}}}",
                    json_str(&new),
                    json_str(&old)
                )),
                Err(e) => refusal(e),
            },
        )
    }

    pub async fn key(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        if !fresh(&sess) {
            return Ok(refusal(NOT_FRESH));
        }
        let db = state.db().await;
        let pubkey = if truthy(b.get("new_pubkey")) {
            text(b.get("new_pubkey"))
        } else {
            String::new()
        };
        Ok(
            match super::start_rotation(&ctx(&state, &db, &app), &sess, &pubkey).await? {
                Ok((challenge, fpr)) => json(format!(
                    "{{\"ok\":true,\"challenge\":{},\"fpr\":{}}}",
                    json_str(&challenge),
                    json_str(&fpr)
                )),
                Err(e) => refusal(e),
            },
        )
    }

    pub async fn key_verify(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        if !fresh(&sess) {
            return Ok(refusal(NOT_FRESH));
        }
        let db = state.db().await;
        let nonce = if truthy(b.get("nonce")) {
            text(b.get("nonce"))
        } else {
            String::new()
        };
        Ok(match super::commit_rotation(&db, &sess, &nonce).await? {
            Ok(fpr) => json(format!("{{\"ok\":true,\"fpr\":{}}}", json_str(&fpr))),
            Err(e) => refusal(e),
        })
    }

    /// `whoami`: the member's own session, as the browser modules read it (`files.mjs`,
    /// `mail.mjs` and `keys.mjs` fetch it while unlocking the user data key).
    pub async fn whoami(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
        let sess = try_r!(session(&app));
        let grants = sqlx::query("SELECT scope, level FROM grants WHERE user_id = ?")
            .bind(sess.user_id.0)
            .fetch_all(&state.db().await)
            .await?;
        let opt = |v: Option<&str>| {
            v.filter(|s| !s.is_empty())
                .map_or_else(|| "null".into(), json_str)
        };
        Ok(json(format!(
            "{{\"handle\":{},\"role\":{},\"pgp_fpr\":{},\"pgp_pubkey\":{},\"udk_created_at\":{},\"has_data_key\":{},\"grants\":{}}}",
            json_str(&sess.handle),
            json_str(sess.role.as_str()),
            sess.pgp_fpr
                .as_deref()
                .map_or_else(|| "null".into(), json_str),
            opt(sess.pgp_pubkey.as_deref()),
            sess.udk_created_at
                .filter(|&t| t != 0)
                .map_or_else(|| "null".into(), |t| t.to_string()),
            sess.data_pubkey.as_deref().is_some_and(|k| !k.is_empty()),
            rows_json(&grants)
        )))
    }

    pub async fn pages(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
        let sess = try_r!(session(&app));
        let rows = sqlx::query(
            "SELECT slug, title, format, bytes, updated_at FROM user_pages WHERE user_id = ? ORDER BY slug",
        )
        .bind(sess.user_id.0)
        .fetch_all(&state.db().await)
        .await?;
        Ok(json(rows_json(&rows)))
    }

    /// `x || ''` as a string.
    fn or_empty(v: Option<&Value>) -> String {
        if truthy(v) { text(v) } else { String::new() }
    }

    pub async fn page(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        let db = state.db().await;
        let format = match b.get("format") {
            Some(Value::String(f)) => f.clone(),
            _ => String::new(),
        };
        let r = super::save_page(
            &ctx(&state, &db, &app),
            sess.user_id.0,
            &or_empty(b.get("slug")),
            &or_empty(b.get("title")),
            &format,
            &or_empty(b.get("content")),
        )
        .await?;
        Ok(match r {
            Ok(slug) => json(format!("{{\"ok\":true,\"slug\":{}}}", json_str(&slug))),
            Err(e) => refusal(&e),
        })
    }

    pub async fn page_delete(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        let db = state.db().await;
        Ok(
            match super::delete_page(
                &ctx(&state, &db, &app),
                sess.user_id.0,
                &text(b.get("slug")),
            )
            .await?
            {
                Ok(()) => json("{\"ok\":true}".into()),
                Err(e) => refusal(e),
            },
        )
    }

    fn opt_str(v: Option<&str>) -> String {
        v.filter(|s| !s.is_empty())
            .map_or_else(|| "null".into(), json_str)
    }

    pub async fn udk_get(app: App) -> Result<Response, AppError> {
        let sess = try_r!(session(&app));
        Ok(json(format!(
            "{{\"udk_wrapped\":{},\"udk_created_at\":{},\"has_pgp\":{}}}",
            opt_str(sess.udk_wrapped.as_deref()),
            sess.udk_created_at
                .filter(|&t| t != 0)
                .map_or_else(|| "null".into(), |t| t.to_string()),
            sess.pgp_pubkey.as_deref().is_some_and(|k| !k.is_empty())
        )))
    }

    pub async fn udk_post(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        let blob = match b.get("udk_wrapped") {
            Some(Value::String(s)) => s.as_str(),
            _ => "",
        };
        if let Some(bad) = super::udk_problem(blob) {
            return Ok(AppError::new(StatusCode::BAD_REQUEST, bad).into_response());
        }
        sqlx::query("UPDATE users SET udk_wrapped = ?, udk_created_at = COALESCE(udk_created_at, unixepoch()) WHERE id = ?")
            .bind(blob)
            .bind(sess.user_id.0)
            .execute(&state.db().await)
            .await?;
        Ok(json("{\"ok\":true}".into()))
    }

    pub async fn keyless_get(
        app: App,
        State(state): State<AppState>,
    ) -> Result<Response, AppError> {
        let sess = try_r!(session(&app));
        let (kdf, udk, data_pub, data_priv): (Option<String>, Option<String>, Option<String>, Option<String>) =
            sqlx::query_as(
                "SELECT udk_pass_kdf, udk_pass_wrapped, data_pubkey, data_privkey_wrapped FROM users WHERE id = ?",
            )
            .bind(sess.user_id.0)
            .fetch_one(&state.db().await)
            .await?;
        // `JSON.parse(kdf)`, re-serialized: the column holds `JSON.stringify` output already,
        // so a value that parses is written back as stored (keeping its key order).
        let kdf = kdf
            .filter(|k| !k.is_empty() && serde_json::from_str::<Value>(k).is_ok())
            .unwrap_or_else(|| "null".into());
        Ok(json(format!(
            "{{\"kdf\":{kdf},\"udk_pass_wrapped\":{},\"data_pubkey\":{},\"data_privkey_wrapped\":{}}}",
            opt_str(udk.as_deref()),
            opt_str(data_pub.as_deref()),
            opt_str(data_priv.as_deref())
        )))
    }

    /// The reference's `B64_RE`: `^[A-Za-z0-9+/]+={0,2}$`.
    fn b64(s: &str) -> bool {
        let body = s.trim_end_matches('=');
        s.len() - body.len() <= 2
            && !body.is_empty()
            && body
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
    }

    /// JS `>=`/`<=` against a number: `ToNumber(v)` (strings that read as numbers count).
    fn num(v: Option<&Value>) -> f64 {
        match v {
            Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
            Some(Value::String(s)) if s.trim().is_empty() => 0.0,
            Some(Value::String(s)) => s.trim().parse().unwrap_or(f64::NAN),
            Some(Value::Bool(b)) => f64::from(u8::from(*b)),
            Some(Value::Null) => 0.0,
            _ => f64::NAN,
        }
    }

    pub async fn keyless_post(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        let bad = |m: &str| AppError::new(StatusCode::BAD_REQUEST, m).into_response();
        let kdf = b.get("kdf").and_then(Value::as_object);
        let k = |f: &str| kdf.and_then(|o| o.get(f));
        let in_range = |f: &str, lo: f64, hi: f64| {
            let x = num(k(f));
            x >= lo && x <= hi
        };
        let salt_ok =
            matches!(k("salt"), Some(Value::String(s)) if b64(s) && (20..=64).contains(&s.len()));
        let kdf_ok = truthy(b.get("kdf"))
            && k("alg") == Some(&Value::String("argon2id".into()))
            && in_range("t", 2.0, 10.0)
            && in_range("m", 19_456.0, 262_144.0)
            && in_range("p", 1.0, 4.0)
            && salt_ok;
        if !kdf_ok {
            return Ok(bad(
                "kdf: argon2id with t 2-10, m 19456-262144 KiB, p 1-4 and a >=16-byte salt required",
            ));
        }
        for n in ["udk_pass_wrapped", "data_privkey_wrapped"] {
            let ok = matches!(b.get(n), Some(Value::String(v)) if b64(v) && (40..=32 * 1024).contains(&v.len()));
            if !ok {
                return Ok(bad(&format!("{n}: not a plausible wrapped blob")));
            }
        }
        let pubkey = match b.get("data_pubkey") {
            Some(Value::String(p))
                if p.starts_with("-----BEGIN PGP PUBLIC KEY BLOCK-----")
                    && p.encode_utf16().count() <= 16 * 1024 =>
            {
                p
            }
            _ => return Ok(bad("data_pubkey: armored PGP PUBLIC key required")),
        };
        let encryptable = n3xu5_pgp::Cert::from_armored(pubkey)
            .is_ok_and(|c| c.can_encrypt(crate::idp::now_secs() as i64));
        if !encryptable {
            return Ok(bad("data_pubkey: unreadable or has no encryption subkey"));
        }
        let db = state.db().await;
        let current: Option<String> =
            sqlx::query_scalar("SELECT data_pubkey FROM users WHERE id = ?")
                .bind(sess.user_id.0)
                .fetch_one(&db)
                .await?;
        if current
            .as_deref()
            .is_some_and(|c| !c.is_empty() && c != pubkey)
        {
            return Ok(AppError::new(
                StatusCode::CONFLICT,
                "data key already set — it cannot be replaced",
            )
            .into_response());
        }
        let null = Value::Null;
        let stored = format!(
            "{{\"alg\":\"argon2id\",\"t\":{},\"m\":{},\"p\":{},\"salt\":{}}}",
            raw(k("t").unwrap_or(&null)),
            raw(k("m").unwrap_or(&null)),
            raw(k("p").unwrap_or(&null)),
            raw(k("salt").unwrap_or(&null))
        );
        sqlx::query(
            "UPDATE users SET udk_pass_kdf = ?, udk_pass_wrapped = ?, data_pubkey = ?, data_privkey_wrapped = ? WHERE id = ?",
        )
        .bind(stored)
        .bind(text(b.get("udk_pass_wrapped")))
        .bind(pubkey)
        .bind(text(b.get("data_privkey_wrapped")))
        .bind(sess.user_id.0)
        .execute(&db)
        .await?;
        Ok(json("{\"ok\":true}".into()))
    }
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
