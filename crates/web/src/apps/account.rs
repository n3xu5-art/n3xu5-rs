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
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{any, get, post};
use n3xu5_pgp::{Cert, Format, Payload};
use n3xu5_store::{Key, Namespace};
use sqlx::SqlitePool;

use super::{App, esc};
use crate::access::{self, Caller, ObjectRef};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;
use crate::util::{is_form, now_secs};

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
        .route("/api/account/page/publish", post(api::page_publish))
        .route(
            "/api/account/keyless",
            get(api::keyless_get).post(api::keyless_post),
        )
        .route("/api/account/login-wrapper", post(api::login_wrapper))
        .route("/api/account/session-key", get(api::session_key_get))
        .route(
            "/api/account/session-key/forget",
            post(api::session_key_forget),
        )
}

fn now() -> i64 {
    i64::try_from(now_secs()).unwrap_or(i64::MAX)
}

/// Signed in at the IdP within [`FRESH_SECS`]. A session with no recorded time never is.
pub fn fresh(s: &Session) -> bool {
    s.auth_time.is_some_and(|t| now() - t <= FRESH_SECS)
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
            return Ok(super::bad_origin("account", None));
        }
        if !is_form(&headers) {
            return Err(AppError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "send this as a form",
            ));
        }
        let f: BTreeMap<String, String> = crate::util::form_pairs(&body).into_iter().collect();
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
                return Ok(super::redirect(&format!(
                    "{}/password",
                    ctx.state.origin(&idp)
                )));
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
            "/account/delete" => {
                if !fresh(&sess) {
                    return account_page(&ctx, &sess, NOT_FRESH).await;
                }
                if field("confirm").trim() != sess.handle {
                    return account_page(
                        &ctx,
                        &sess,
                        "error: type your handle exactly to confirm; nothing was deleted",
                    )
                    .await;
                }
                return match delete_account(&state, &db, &sess).await? {
                    Err(e) => account_page(&ctx, &sess, &format!("error: {e}")).await,
                    Ok(()) => Ok(super::doc(
                        "account deleted",
                        "<h1>account deleted</h1>
<p class=\"ok\">Your account and its data are gone, and your handle is retired.</p>
<p class=\"hint\">Copies inside our encrypted backups disappear as those backups age out. Thank you for being here.</p>
<p><a href=\"/\">home</a></p>",
                        StatusCode::OK,
                        None,
                        "",
                    )),
                };
            }
            "/account/key/verify" => {
                if !fresh(&sess) {
                    return account_page(&ctx, &sess, NOT_FRESH).await;
                }
                match commit_rotation(&db, &sess, &field("nonce")).await? {
                    Err(e) => return account_page(&ctx, &sess, &format!("error: {e}")).await,
                    Ok(fpr) => {
                        sess.pgp_fpr = Some(fpr.clone());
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
            "/account/page" => {
                // An edit changes nothing about who sees the page: its share sheet does that.
                let msg = match save_page(
                    &ctx,
                    sess.user_id.0,
                    &field("slug"),
                    &field("title"),
                    &field("format"),
                    &field("content"),
                    None,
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
    let msg = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "msg")
        .map(|(_, v)| v)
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

// ── deleting your own account (PLAN-2026-11 §1.1) ─────────────────────────────────────────

/// Delete a member and their data. Removed: the account, sessions and second factors (by
/// cascade), files, mail, pages (rows and stored objects), calendar events, crew-board posts,
/// the invites they made, calendar shares. Forum posts are marked deleted and emptied, and the
/// threads they started stay for the other people in them, credited to "deleted". Support
/// tickets stay, detached. The handle is retired (`deleted_handles`). The last admin can't
/// delete themselves.
pub(super) async fn delete_account(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
) -> Result<Result<(), &'static str>, AppError> {
    let uid = sess.user_id.0;
    if crate::apps::safety::any_held(db, uid).await? {
        // CP-11: held material is preserved; the account goes once the hold is resolved.
        return Ok(Err(
            "your account can't be deleted right now; contact support",
        ));
    }
    if sess.role == n3xu5_core::Role::Admin {
        let admins: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = 'admin' AND disabled = 0")
                .fetch_one(db)
                .await?;
        if admins <= 1 {
            return Ok(Err("you're the last admin: make someone else admin first"));
        }
    }
    // Stored objects first collected, deleted once the rows are gone (so a failure part-way
    // leaves unreachable ciphertext, never rows pointing at nothing).
    let mut objects: Vec<(Namespace, String)> = Vec::new();
    for (ns, sql) in [
        (
            Namespace::Files,
            "SELECT r2_key FROM user_files WHERE user_id = ?",
        ),
        (
            Namespace::Mail,
            "SELECT r2_key FROM mail_objects WHERE user_id = ?",
        ),
        (
            Namespace::Pages,
            "SELECT r2_key FROM user_pages WHERE user_id = ?",
        ),
        // RS-90: the stored documents of the groups this member owns (the rows cascade with
        // the group; the objects go after, like the member's own).
        (
            Namespace::Files,
            "SELECT gf.r2_key FROM group_files gf JOIN groups g ON g.id = gf.group_id WHERE g.owner_id = ?",
        ),
    ] {
        let keys: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(uid)
            .fetch_all(db)
            .await?;
        objects.extend(keys.into_iter().map(|k| (ns, k)));
    }
    let leaving = match &state.0.media {
        Some(_) => Some(crate::media::Leaving::of(state, db, uid).await?),
        None => None,
    };
    let mut tx = db.begin().await?;
    // A guest's session (`Stage::Watch`) may delete a guest's account and no other. Whoever invited
    // them can hold one, and may have sent this before the account was finished. As the first thing
    // written it also takes the lock, so nothing finishes it from here on.
    let same =
        sqlx::query("UPDATE users SET unfinished = unfinished WHERE id = ? AND unfinished = ?")
            .bind(uid)
            .bind(sess.unfinished)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if same == 0 {
        return Ok(Err(
            "this account has changed since you opened that page: sign in again",
        ));
    }
    for sql in [
        // Rows that point at the member without a delete rule of their own.
        "DELETE FROM board_posts WHERE author_id = ?",
        "DELETE FROM calendar_shares WHERE shared_by = ?1 OR shared_with = ?1",
        "DELETE FROM events WHERE created_by = ?",
        "DELETE FROM invites WHERE created_by = ?",
        "UPDATE invites SET used_by = NULL WHERE used_by = ?",
        "UPDATE users SET invited_by = NULL WHERE invited_by = ?",
        "UPDATE grants SET granted_by = NULL WHERE granted_by = ?",
        "UPDATE financials_ledger SET created_by = NULL WHERE created_by = ?",
        "UPDATE tickets SET user_id = NULL WHERE user_id = ?",
        // The forum keeps its threads readable for everyone else.
        "UPDATE forum_posts SET body = '', deleted_at = COALESCE(deleted_at, unixepoch()), author_id = NULL, author_handle = 'deleted' WHERE author_id = ?",
        "UPDATE forum_threads SET author_id = NULL, author_handle = 'deleted' WHERE author_id = ?",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(uid)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE forum_threads SET last_post_handle = 'deleted' WHERE last_post_handle = ? COLLATE NOCASE")
        .bind(&sess.handle)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT OR IGNORE INTO deleted_handles (handle) VALUES (?)")
        .bind(&sess.handle)
        .execute(&mut *tx)
        .await?;
    // Other addresses that were theirs: mail to them must not go to the admins (`crate::role_mail`).
    sqlx::query(
        "INSERT OR IGNORE INTO deleted_handles (handle)
         SELECT substr(address, 1, instr(address, '@') - 1) FROM crew_emails WHERE user_id = ? AND instr(address, '@') > 1",
    )
    .bind(uid)
    .execute(&mut *tx)
    .await?;
    // Their own calendar goes with them: deleting the project takes its events.
    sqlx::query("DELETE FROM projects WHERE id = ?")
        .bind(format!("me:{uid}"))
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    if let Some(leaving) = leaving {
        // Not waited for: a Jellyfin that is off takes a while to say so.
        let state = state.clone();
        tokio::spawn(async move {
            if let Some(media) = &state.0.media {
                leaving.go(&state, media).await;
            }
        });
    }
    let store = state.store().await;
    // SN-4b: the member's Sneakernet inbox. No rows point at it, so it is listed after the rows
    // are gone: a bundle a post was storing as the account went is caught too.
    match store
        .list(Namespace::Sneakernet, &super::sneakernet::inbox_prefix(uid))
        .await
    {
        Ok(inbox) => objects.extend(
            inbox
                .into_iter()
                .map(|(k, _)| (Namespace::Sneakernet, k.as_str().to_string())),
        ),
        Err(e) => {
            tracing::warn!(error = %e, "account deletion: a Sneakernet inbox stays (unreachable)")
        }
    }
    for (ns, key) in objects {
        if let Ok(k) = Key::parse(&key)
            && let Err(e) = store.delete(ns, &k).await
        {
            tracing::warn!(error = %e, "account deletion: a stored object stays (unreachable)");
        }
    }
    Ok(Ok(()))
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
    if state.reserved_handle(new_handle) || state.retired_handle(new_handle).await? {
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
    let mut tx = db.begin().await?;
    match sqlx::query("UPDATE users SET handle = ? WHERE id = ?")
        .bind(new_handle)
        .bind(sess.user_id.0)
        .execute(&mut *tx)
        .await
    {
        Ok(_) => {}
        Err(e) if e.to_string().contains("UNIQUE") => return Ok(Err("handle taken")),
        Err(_) => return Ok(Err("rename failed")),
    }
    sqlx::query("INSERT OR IGNORE INTO deleted_handles (handle) VALUES (?)")
        .bind(&old)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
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

/// Whether a member may publish (pages by request, 11-06): an account made without an invite
/// can't while `[pages] open_signup_publish` is off. Member pages and member sites (MEMBER-SITES
/// §10) both ask this.
pub(crate) async fn may_publish(
    state: &AppState,
    db: &SqlitePool,
    user_id: i64,
) -> Result<bool, AppError> {
    if state.0.config.pages.open_signup_publish {
        return Ok(true);
    }
    let open: i64 = sqlx::query_scalar("SELECT joined_open FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await?;
    Ok(open == 0)
}

/// `savePage`. A new page starts private, so nothing goes public until its owner says so;
/// `publish` says it for the JSON API (`None` keeps an existing page as it was). Answers the slug.
async fn save_page(
    ctx: &Ctx<'_>,
    user_id: i64,
    slug: &str,
    title: &str,
    format: &str,
    content: &str,
    publish: Option<bool>,
) -> Result<Result<String, String>, AppError> {
    if !may_publish(ctx.state, ctx.db, user_id).await? {
        return Ok(Err(
            "public pages aren't open yet to accounts made without an invite: they open once automated abuse-image checks are in place (see /terms)".into(),
        ));
    }
    let slug = slug.trim().to_lowercase();
    if crate::apps::safety::held(ctx.db, user_id, &slug).await? {
        // CP-11: a held page is kept unchanged (preservation, 18 U.S.C. § 2258A(h)).
        return Ok(Err(
            "this page can't be changed right now; contact support".into()
        ));
    }
    let slug_ok = (1..=32).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if !slug.is_empty() && !slug_ok {
        return Ok(Err("slug: lowercase, 1-32 chars, a-z 0-9 _ -".into()));
    }
    if slug == "_home" {
        return Ok(Err(
            "slug: lowercase, 1-32 chars, a-z 0-9 _ - (reserved)".into()
        ));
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
        let max_pages = page_limit(ctx, user_id).await?;
        if count >= max_pages {
            return Ok(Err(format!(
                "limit: {max_pages} project pages already used"
            )));
        }
    }
    if crate::disk::refuse(ctx.state, content.len() as u64).is_some() {
        return Ok(Err(
            "the server is nearly full, so saving pages is paused for now; please try again later"
                .into(),
        ));
    }
    let key = n3xu5_store::keys::page(user_id, (!slug.is_empty()).then_some(slug.as_str()))?;
    ctx.state
        .store()
        .await
        .put(Namespace::Pages, &key, Bytes::from(content.to_string()))
        .await?;
    // The column's default (1, from the reference) is never relied on: a new row says 0, and an
    // edit doesn't name the column.
    let mut tx = ctx.db.begin().await?;
    sqlx::query(
        "INSERT INTO user_pages (user_id, slug, title, r2_key, format, bytes, published, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, 0, unixepoch())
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
    .execute(&mut *tx)
    .await?;
    if let Some(on) = publish {
        let page = ObjectRef::Page {
            user: user_id,
            slug: slug.clone(),
        };
        access::set_public(&mut tx, &page, on, user_id).await?;
    }
    tx.commit().await?;
    Ok(Ok(slug))
}

/// Make a saved page public, or stop that (the JSON API; the share sheet does the same). Publishing
/// asks the same question as saving (pages by request); a page held under CP-11 stays as it is.
async fn publish_page(
    ctx: &Ctx<'_>,
    user_id: i64,
    slug: &str,
    publish: bool,
) -> Result<Result<(), &'static str>, AppError> {
    if publish && !may_publish(ctx.state, ctx.db, user_id).await? {
        return Ok(Err(
            "public pages aren't open yet to accounts made without an invite: they open once automated abuse-image checks are in place (see /terms)",
        ));
    }
    let slug = slug.trim().to_lowercase();
    if crate::apps::safety::held(ctx.db, user_id, &slug).await? {
        return Ok(Err("this page can't be changed right now; contact support"));
    }
    let page = ObjectRef::Page {
        user: user_id,
        slug,
    };
    let caller = Caller::Member(user_id);
    if access::role(ctx.db, caller, &page, access::now())
        .await?
        .is_none()
    {
        return Ok(Err("no such page"));
    }
    let mut tx = ctx.db.begin().await?;
    access::set_public(&mut tx, &page, publish, user_id).await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// `deletePage`.
async fn delete_page(
    ctx: &Ctx<'_>,
    user_id: i64,
    slug: &str,
) -> Result<Result<(), &'static str>, AppError> {
    if crate::apps::safety::held(ctx.db, user_id, slug).await? {
        return Ok(Err("this page can't be changed right now; contact support"));
    }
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

/// The member's encryption (D-27, D-32). There's nothing to set up: this says so, and points
/// at the opt-in choices. Replaces the reference's `udkSection`, which took a data key wrapped
/// to a PGP key by hand.
fn udk_section(_sess: &Session) -> String {
    "<h2>your encryption</h2>
<p class=\"ok\">on. Your files and mail are encrypted with a key only you can open.</p>
<p class=\"hint\">Save a recovery phrase, choose your own passphrase, or take your keys off this browser: <a href=\"/mail/keys\">your encryption →</a></p>"
        .to_string()
}

#[derive(sqlx::FromRow)]
struct PageRow {
    slug: String,
    bytes: i64,
    hidden: bool,
}

/// The "sign in again first" line shown in place of a form that needs a fresh sign-in.
fn confirm_first() -> &'static str {
    "<p class=\"hint\">For your safety this needs a recent sign-in. <a href=\"/account/login?fresh=1\">Sign in again →</a> (it stays open for 10 minutes).</p>"
}

/// `accountPage(env, sess, msg)`, with the identity changes described at the top.
/// How many project pages a member may have: a given upgrade (`/admin/upgrades`), else the default.
async fn page_limit(ctx: &Ctx<'_>, user_id: i64) -> Result<i64, AppError> {
    let own: Option<i64> = sqlx::query_scalar("SELECT max_project_pages FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(ctx.db)
        .await?;
    Ok(own
        .filter(|&n| n > 0)
        .unwrap_or(ctx.state.0.config.pages.max_project_pages))
}

async fn account_page(ctx: &Ctx<'_>, sess: &Session, msg: &str) -> Result<Response, AppError> {
    let pages: Vec<PageRow> = sqlx::query_as(
        "SELECT slug, bytes,
                EXISTS (SELECT 1 FROM hidden_now h
                         WHERE h.user_id = user_pages.user_id AND h.slug = user_pages.slug) AS hidden
           FROM user_pages WHERE user_id = ? ORDER BY slug",
    )
    .bind(sess.user_id.0)
    .fetch_all(ctx.db)
    .await?;
    let projects = pages.iter().filter(|p| !p.slug.is_empty()).count() as i64;
    let base = format!("{}.{}", sess.handle, ctx.site);
    let mut rows = String::new();
    for p in &pages {
        let (name, id, path) = if p.slug.is_empty() {
            ("(homepage)".to_string(), "_home".to_string(), String::new())
        } else {
            let slug = esc(&p.slug);
            (slug.clone(), slug.clone(), format!("/p/{slug}"))
        };
        let page = ObjectRef::Page {
            user: sess.user_id.0,
            slug: p.slug.clone(),
        };
        let shares = access::shares_on(ctx.db, &page).await?;
        let public = shares.iter().any(|s| s.grantee == "anyone");
        // Only a public page answers at its address; its owner reads any other here.
        let href = if public {
            format!("https://{base}{path}")
        } else {
            format!("/share/read/{}/{id}", esc(&sess.handle))
        };
        let hidden = p.hidden
            || crate::user_pages::shows_removed(ctx.state, ctx.db, sess.user_id.0, &p.slug).await?;
        let state = if hidden {
            "nobody: it is hidden after a report. If the report is wrong, <a href=\"/support\">write to us</a>"
                .to_string()
        } else {
            esc(&super::share::audience(&shares, access::now(), "only you"))
        };
        rows.push_str(&format!(
            "<tr><td>{name}</td>
    <td><a href=\"{href}\">{base}{path}</a></td>
    <td>{}b</td>
    <td>{state}</td>
    <td><a href=\"/share/page/{id}\">share</a>
    <form method=\"post\" action=\"/account/page/delete\" style=\"display:inline\"><input type=\"hidden\" name=\"slug\" value=\"{slug}\"><input type=\"submit\" value=\"delete\"></form></td></tr>",
            p.bytes,
            slug = esc(&p.slug)
        ));
    }
    let table = if pages.is_empty() {
        "<p class=\"hint\">no pages yet.</p>".to_string()
    } else {
        format!(
            "<table><tr><th>page</th><th>url</th><th>size</th><th>who can read it</th><th></th></tr>{rows}</table>"
        )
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
  <label>new handle</label><input aria-label=\"new handle\" name=\"new_handle\" required placeholder=\"2-32 chars, a-z 0-9 _ -\">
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
  <label>new PGP public key (armored)</label><textarea aria-label=\"new PGP public key (armored)\" name=\"new_pubkey\" required placeholder=\"-----BEGIN PGP PUBLIC KEY BLOCK-----\"></textarea>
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
    let max_pages = page_limit(ctx, sess.user_id.0).await?;
    let slug_placeholder = if projects >= max_pages {
        "project slots full — edit an existing one"
    } else {
        "zines"
    };
    let stored = super::files::measured(ctx.db, sess.user_id.0).await?;
    let stored = if stored.is_empty() {
        String::new()
    } else {
        format!(
            "<h2>your storage</h2>
<p>{}</p>
<p class=\"hint\">How much you store, as an average for each month, because you pay for storage. Our admins see the same numbers. We keep them for two months.</p>
",
            super::files::months(&stored)
        )
    };
    let notices = super::notices::panel(ctx.db, sess.user_id.0).await?;
    let body = format!(
        "<h1>account — {handle}</h1>
{note}
{notices}<p class=\"hint\">role: {role}{key}</p>
<p class=\"hint\">Every setting in one place, including display and sign-in: <a href=\"/settings\">settings →</a></p>
{udk}
{stored}<h2>my pages</h2>
<p class=\"hint\">One homepage at <code>{base}</code>, plus up to {max_pages} project pages at <code>{base}/p/&lt;slug&gt;</code>. Markdown or raw HTML, {kb}KB each. A new page is only yours until you share it.</p>
{scripts_note}
{table}
<form method=\"post\" action=\"/account/page\">
  <label>slug (blank = homepage, else 1-32 chars a-z 0-9 _ -)</label><input aria-label=\"slug (blank = homepage, else 1-32 chars a-z 0-9 _ -)\" name=\"slug\" placeholder=\"{slug_placeholder}\">
  <label>title</label><input aria-label=\"title\" name=\"title\">
  <label>format</label><select aria-label=\"format\" name=\"format\"><option value=\"md\">markdown</option><option value=\"html\">raw html</option></select>
  <label>content</label><textarea aria-label=\"content\" name=\"content\" placeholder=\"# hello\"></textarea>
  <input type=\"submit\" value=\"save page →\"></form>
<h2>change password</h2>
<p class=\"hint\">Change your password at <a href=\"https://{idp}/password\">{idp}</a>.</p>
<h2>change handle</h2>
<p class=\"hint\">Any @-address that matches your <em>old</em> handle renames with you automatically; mail to the old address stops working the instant you do this. Custom addresses are untouched. Posts and calendar entries you already made keep your old name attached — same as a git commit. Your pages above follow your handle automatically too, since their URL is derived from it live.</p>
{handle_form}
<h2>JavaScript</h2>
<p class=\"hint\">Enable inline reading and live delivery on <a href=\"/mail\">mail</a> and <a href=\"/chat\">chat</a>, powered by self-hosted openpgp.js (same origin, no third-party requests). Your data key is unlocked with your passphrase in this browser and is never sent to us.</p>
<form method=\"post\" action=\"/account/js\">
  <input type=\"hidden\" name=\"value\" value=\"{js_value}\">
  <input type=\"submit\" value=\"{js_label}\">
</form>{rotate}
<h2>export your data</h2>
<p class=\"hint\">One archive with everything we hold about you: your account and settings, your files and mail (still encrypted, with your locked keys so your passphrase opens them anywhere), your pages, calendar, forum and crew-board posts, and support tickets. A README inside explains each part. It needs a recent sign-in.</p>
<p><a href=\"/account/export\">download everything (.tar) →</a></p>
<h2>delete your account</h2>
<p class=\"hint\">This deletes your account, files, mail, pages, calendar entries and crew-board posts, and retires your handle so nobody can take it. Your forum posts are emptied and marked deleted; threads you started stay for the others in them. It can't be undone. Copies in our encrypted backups disappear as those backups age out. Export your data first if you want to keep it.</p>
<form method=\"post\" action=\"/account/delete\">
  <label for=\"delete-confirm\">type your handle, <code>{handle}</code>, to confirm</label><input id=\"delete-confirm\" name=\"confirm\" autocomplete=\"off\" required>
  <input type=\"submit\" value=\"delete my account forever\"></form>
<p class=\"hint\">It needs a recent sign-in: if it asks, sign in again and come back within 10 minutes.</p>",
        handle = esc(&sess.handle),
        role = esc(sess.role.as_str()),
        udk = udk_section(sess),
        kb = pages_cfg.max_bytes / 1024,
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
  <label>nonce</label><input aria-label=\"nonce\" name=\"nonce\" autocomplete=\"off\" required>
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

/// The account JSON API (`/api/account/*`, for C2-Panel and the browser modules), with the
/// page's rules: no password is typed here. `password` points at the IdP; a handle change or
/// a key rotation needs a sign-in proven at the IdP in the last [`FRESH_SECS`] (the reference
/// took the current password in the body, which is ignored). Everything else is the
/// reference's: the user data key and the keyless-unlock blobs are stored, shape-checked, and
/// never opened.
mod api {
    use axum::Extension;
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::response::{IntoResponse, Response};
    use serde_json::Value;

    use super::super::admin::{raw, text, truthy};
    use super::super::rows::{json_str, rows_json};
    use super::{Ctx, fresh};
    use crate::ClientIp;
    use crate::apps::App;
    use crate::apps::groups::{gate, session};
    use crate::error::AppError;
    use crate::ratelimit::Bucket;
    use crate::session::sha256_hex;
    use crate::state::AppState;
    use crate::util::json;

    /// `{"error": …}` with 200, as the reference's self-service ops answer.
    fn refusal(msg: &str) -> Response {
        json(StatusCode::OK, format!("{{\"error\":{}}}", json_str(msg)))
    }

    const NOT_FRESH: &str =
        "confirm it's you first: sign in again at the IdP, then try again within 10 minutes";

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
                Ok((old, new)) => json(
                    StatusCode::OK,
                    format!(
                        "{{\"ok\":true,\"handle\":{},\"oldHandle\":{}}}",
                        json_str(&new),
                        json_str(&old)
                    ),
                ),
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
                Ok((challenge, fpr)) => json(
                    StatusCode::OK,
                    format!(
                        "{{\"ok\":true,\"challenge\":{},\"fpr\":{}}}",
                        json_str(&challenge),
                        json_str(&fpr)
                    ),
                ),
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
            Ok(fpr) => json(
                StatusCode::OK,
                format!("{{\"ok\":true,\"fpr\":{}}}", json_str(&fpr)),
            ),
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
        Ok(json(
            StatusCode::OK,
            format!(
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
            ),
        ))
    }

    pub async fn pages(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
        let sess = try_r!(session(&app));
        let rows = sqlx::query(
            "SELECT slug, title, format, bytes, updated_at, published FROM user_pages WHERE user_id = ? ORDER BY slug",
        )
        .bind(sess.user_id.0)
        .fetch_all(&state.db().await)
        .await?;
        Ok(json(StatusCode::OK, rows_json(&rows)))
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
        // Absent keeps the page as it was (a new one starts unpublished).
        let publish = b
            .get("publish")
            .filter(|v| !v.is_null())
            .map(|v| truthy(Some(v)));
        let r = super::save_page(
            &ctx(&state, &db, &app),
            sess.user_id.0,
            &or_empty(b.get("slug")),
            &or_empty(b.get("title")),
            &format,
            &or_empty(b.get("content")),
            publish,
        )
        .await?;
        Ok(match r {
            // The reference's reply, unchanged; `published` lives in the page list.
            Ok(slug) => json(
                StatusCode::OK,
                format!("{{\"ok\":true,\"slug\":{}}}", json_str(&slug)),
            ),
            Err(e) => refusal(&e),
        })
    }

    pub async fn page_publish(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        let db = state.db().await;
        Ok(
            match super::publish_page(
                &ctx(&state, &db, &app),
                sess.user_id.0,
                &text(b.get("slug")),
                truthy(b.get("publish")),
            )
            .await?
            {
                Ok(()) => json(StatusCode::OK, "{\"ok\":true}".into()),
                Err(e) => refusal(e),
            },
        )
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
                Ok(()) => json(StatusCode::OK, "{\"ok\":true}".into()),
                Err(e) => refusal(e),
            },
        )
    }

    fn opt_str(v: Option<&str>) -> String {
        v.filter(|s| !s.is_empty())
            .map_or_else(|| "null".into(), json_str)
    }

    pub async fn keyless_get(
        app: App,
        State(state): State<AppState>,
    ) -> Result<Response, AppError> {
        let sess = try_r!(session(&app));
        let row: KeylessRow = sqlx::query_as(
            "SELECT udk_pass_kdf, udk_pass_wrapped, data_pubkey, data_privkey_wrapped,
                    udk_recovery_kdf, udk_recovery_wrapped, udk_login_kdf, udk_login_wrapped,
                    udk_login_for, pass_hash, auth_salt, auth_v FROM users WHERE id = ?",
        )
        .bind(sess.user_id.0)
        .fetch_one(&state.db().await)
        .await?;
        // `JSON.parse(kdf)`, re-serialized: the column holds `JSON.stringify` output already,
        // so a value that parses is written back as stored (keeping its key order).
        let parsed = |k: Option<String>| {
            k.filter(|k| !k.is_empty() && serde_json::from_str::<Value>(k).is_ok())
                .unwrap_or_else(|| "null".into())
        };
        // D-27: the recovery wrapper is listed only once set, so every response the reference
        // could give stays byte-identical.
        let recovery = match (row.udk_recovery_kdf, row.udk_recovery_wrapped.as_deref()) {
            (Some(k), Some(w)) if !w.is_empty() => format!(
                ",\"recovery_kdf\":{},\"udk_recovery_wrapped\":{}",
                parsed(Some(k)),
                opt_str(Some(w))
            ),
            _ => String::new(),
        };
        // The same for the password wrapper; `login_stale` means the password has since changed.
        let login = match (row.udk_login_kdf, row.udk_login_wrapped.as_deref()) {
            (Some(k), Some(w)) if !w.is_empty() => format!(
                ",\"login_kdf\":{},\"udk_login_wrapped\":{},\"login_stale\":{}",
                parsed(Some(k)),
                opt_str(Some(w)),
                row.udk_login_for.as_deref() != Some(sha256_hex(&row.pass_hash).as_str())
            ),
            _ => String::new(),
        };
        // On the password split, what a new wrapper needs. Absent otherwise, as for the rest.
        let split = match (row.auth_v, row.auth_salt.as_deref()) {
            (1, Some(salt)) => format!(",\"auth_salt\":{}", opt_str(Some(salt))),
            _ => String::new(),
        };
        // An account made through a provider has no password to wrap the keys under (RS-127):
        // the page offers a recovery phrase instead. Absent for everyone else.
        let no_password = if row.pass_hash == crate::split::NO_PASSWORD {
            ",\"no_password\":true"
        } else {
            ""
        };
        let login = format!("{login}{split}{no_password}");
        Ok(json(
            StatusCode::OK,
            format!(
                "{{\"kdf\":{},\"udk_pass_wrapped\":{},\"data_pubkey\":{},\"data_privkey_wrapped\":{}{recovery}{login}}}",
                parsed(row.udk_pass_kdf),
                opt_str(row.udk_pass_wrapped.as_deref()),
                opt_str(row.data_pubkey.as_deref()),
                opt_str(row.data_privkey_wrapped.as_deref())
            ),
        ))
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
        let Some(stored) = stored_kdf(b.get("kdf")) else {
            return Ok(bad(KDF_RULE));
        };
        for n in ["udk_pass_wrapped", "data_privkey_wrapped"] {
            if !wrapped_ok(b.get(n)) {
                return Ok(bad(&format!("{n}: not a plausible wrapped blob")));
            }
        }
        // D-27: an optional second wrapper of the data key, under the recovery phrase or file.
        let recovery = match (b.get("recovery_kdf"), b.get("udk_recovery_wrapped")) {
            (None, None) => None,
            (k, w) => match stored_kdf(k) {
                Some(k) if wrapped_ok(w) => Some((k, text(w))),
                Some(_) => return Ok(bad("udk_recovery_wrapped: not a plausible wrapped blob")),
                None => return Ok(bad(&format!("recovery_{KDF_RULE}"))),
            },
        };
        let verifier = match b.get("verifier") {
            None => None,
            Some(Value::String(v)) if b64(v) && v.len() == 44 => Some(sha256_hex(v)),
            Some(_) => return Ok(bad("verifier: base64 of 32 bytes")),
        };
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
        let (current, held): (Option<String>, Option<String>) =
            sqlx::query_as("SELECT data_pubkey, udk_verifier FROM users WHERE id = ?")
                .bind(sess.user_id.0)
                .fetch_one(&db)
                .await?;
        // Once a verifier is on file, only someone who has unwrapped the data key can replace
        // its wrappers (a stolen session alone can't lock the member out of their data).
        if let Some(held) = held.as_deref().filter(|h| !h.is_empty()) {
            let shown = verifier.as_deref().unwrap_or("");
            if !n3xu5_auth::ct_eq(held.as_bytes(), shown.as_bytes()) {
                return Ok(AppError::new(
                    StatusCode::FORBIDDEN,
                    "unlock your data key first: changing how it's protected needs proof you hold it",
                )
                .into_response());
            }
        }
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
        let (rec_kdf, rec_wrapped) = recovery.unzip();
        sqlx::query(
            "UPDATE users SET udk_pass_kdf = ?, udk_pass_wrapped = ?, data_pubkey = ?, data_privkey_wrapped = ?,
                    udk_recovery_kdf = COALESCE(?, udk_recovery_kdf),
                    udk_recovery_wrapped = COALESCE(?, udk_recovery_wrapped),
                    udk_verifier = COALESCE(udk_verifier, ?)
              WHERE id = ?",
        )
        .bind(stored)
        .bind(text(b.get("udk_pass_wrapped")))
        .bind(pubkey)
        .bind(text(b.get("data_privkey_wrapped")))
        .bind(rec_kdf)
        .bind(rec_wrapped)
        .bind(verifier)
        .bind(sess.user_id.0)
        .execute(&db)
        .await?;
        Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
    }

    #[derive(sqlx::FromRow)]
    struct KeylessRow {
        udk_pass_kdf: Option<String>,
        udk_pass_wrapped: Option<String>,
        data_pubkey: Option<String>,
        data_privkey_wrapped: Option<String>,
        udk_recovery_kdf: Option<String>,
        udk_recovery_wrapped: Option<String>,
        udk_login_kdf: Option<String>,
        udk_login_wrapped: Option<String>,
        udk_login_for: Option<String>,
        auth_salt: Option<String>,
        auth_v: i64,
        pass_hash: String,
    }

    /// D-32, one password: add, replace or remove the wrapper of the data key under the sign-in
    /// password. Made in the browser; the password comes along only to be checked, so a mistyped
    /// one can't leave a wrapper nothing opens, and is never stored. Proof of holding the data
    /// key is needed as for any other wrapper. Removing it needs a recovery phrase on file, or
    /// the member would have no way in from a new device.
    pub async fn login_wrapper(
        app: App,
        State(state): State<AppState>,
        ip: Option<Extension<ClientIp>>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, b) = try_r!(gate(&app, &headers, &body));
        let ip = ip.map(|Extension(c)| c.0).unwrap_or_default();
        if !state.limiters().await.allow(Bucket::Auth, &ip) {
            return Ok(AppError::new(StatusCode::TOO_MANY_REQUESTS, "slow down").into_response());
        }
        let shown = match b.get("verifier") {
            Some(Value::String(v)) if b64(v) && v.len() == 44 => sha256_hex(v),
            _ => return Ok(forbidden_without_key()),
        };
        let db = state.db().await;
        let row: (Option<String>, String, Option<String>, Option<String>, i64) = sqlx::query_as(
            "SELECT udk_verifier, pass_hash, udk_recovery_wrapped, auth_salt, auth_v
               FROM users WHERE id = ?",
        )
        .bind(sess.user_id.0)
        .fetch_one(&db)
        .await?;
        let (held, pass_hash, recovery, auth_salt, auth_v) = row;
        {
            let held = held.unwrap_or_default();
            if held.is_empty() || !n3xu5_auth::ct_eq(held.as_bytes(), shown.as_bytes()) {
                return Ok(forbidden_without_key());
            }
        }
        if b.get("remove") == Some(&Value::Bool(true)) {
            if recovery.as_deref().is_none_or(str::is_empty) {
                return Ok(AppError::new(
                    StatusCode::CONFLICT,
                    "save a recovery phrase first: it would be your only way in from a new device",
                )
                .into_response());
            }
            sqlx::query(
                "UPDATE users SET udk_login_kdf = NULL, udk_login_wrapped = NULL,
                        udk_login_for = NULL WHERE id = ?",
            )
            .bind(sess.user_id.0)
            .execute(&db)
            .await?;
            return Ok(json(StatusCode::OK, "{\"ok\":true}".into()));
        }
        let password = match b.get("password") {
            Some(Value::String(p)) if !p.is_empty() => p,
            _ => return Ok(wrong_password()),
        };
        let Some(stored) = stored_kdf(b.get("kdf")) else {
            return Ok(AppError::new(StatusCode::BAD_REQUEST, KDF_RULE).into_response());
        };
        if !wrapped_ok(b.get("udk_login_wrapped")) {
            return Ok(AppError::new(
                StatusCode::BAD_REQUEST,
                "udk_login_wrapped: not a plausible wrapped blob",
            )
            .into_response());
        }
        if !crate::split::verify(&state, password, &pass_hash, auth_salt.as_deref(), auth_v) {
            return Ok(wrong_password());
        }
        sqlx::query(
            "UPDATE users SET udk_login_kdf = ?, udk_login_wrapped = ?, udk_login_for = ?
              WHERE id = ?",
        )
        .bind(stored)
        .bind(text(b.get("udk_login_wrapped")))
        .bind(sha256_hex(&pass_hash))
        .bind(sess.user_id.0)
        .execute(&db)
        .await?;
        Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
    }

    fn wrong_password() -> Response {
        AppError::new(StatusCode::FORBIDDEN, "that isn't your password").into_response()
    }

    fn forbidden_without_key() -> Response {
        AppError::new(
            StatusCode::FORBIDDEN,
            "unlock your data key first: changing how it's protected needs proof you hold it",
        )
        .into_response()
    }

    const KDF_RULE: &str =
        "kdf: argon2id with t 2-10, m 19456-262144 KiB, p 1-4 and a >=16-byte salt required";

    /// A keyless KDF object checked the reference's way, re-serialized for storage.
    fn stored_kdf(v: Option<&Value>) -> Option<String> {
        let kdf = v.and_then(Value::as_object);
        let k = |f: &str| kdf.and_then(|o| o.get(f));
        let in_range = |f: &str, lo: f64, hi: f64| {
            let x = num(k(f));
            x >= lo && x <= hi
        };
        let salt_ok =
            matches!(k("salt"), Some(Value::String(s)) if b64(s) && (20..=64).contains(&s.len()));
        let ok = truthy(v)
            && k("alg") == Some(&Value::String("argon2id".into()))
            && in_range("t", 2.0, 10.0)
            && in_range("m", 19_456.0, 262_144.0)
            && in_range("p", 1.0, 4.0)
            && salt_ok;
        let null = Value::Null;
        ok.then(|| {
            // `v: 2` marks a wrapper under the unlock half of the password split.
            let v = if k("v").and_then(Value::as_i64) == Some(2) {
                ",\"v\":2"
            } else {
                ""
            };
            format!(
                "{{\"alg\":\"argon2id\",\"t\":{},\"m\":{},\"p\":{},\"salt\":{}{v}}}",
                raw(k("t").unwrap_or(&null)),
                raw(k("m").unwrap_or(&null)),
                raw(k("p").unwrap_or(&null)),
                raw(k("salt").unwrap_or(&null))
            )
        })
    }

    fn wrapped_ok(v: Option<&Value>) -> bool {
        matches!(v, Some(Value::String(v)) if b64(v) && (40..=32 * 1024).contains(&v.len()))
    }

    /// D-27, "unlock once per session": the server half of the key that keeps this session's
    /// unlocked data key in the browser. Made on first request, returned only to this
    /// session, gone with the session row (sign-out, expiry, "sign out everywhere").
    pub async fn session_key_get(
        app: App,
        State(state): State<AppState>,
    ) -> Result<Response, AppError> {
        let sess = try_r!(session(&app));
        let db = state.db().await;
        sqlx::query(
            "UPDATE sessions SET client_key = ? WHERE token_hash = ? AND client_key IS NULL",
        )
        .bind(crate::idp::new_token())
        .bind(&sess.token_hash)
        .execute(&db)
        .await?;
        let key: Option<String> =
            sqlx::query_scalar("SELECT client_key FROM sessions WHERE token_hash = ?")
                .bind(&sess.token_hash)
                .fetch_one(&db)
                .await?;
        let mut r = json(
            StatusCode::OK,
            format!("{{\"key\":{}}}", opt_str(key.as_deref())),
        );
        r.headers_mut().insert(
            header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        );
        Ok(r)
    }

    /// "Lock now": forget this session's key, so any copy of the data key the browser kept for
    /// this session (other tabs included) can no longer be opened.
    pub async fn session_key_forget(
        app: App,
        State(state): State<AppState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Response, AppError> {
        let (sess, _) = try_r!(gate(&app, &headers, &body));
        sqlx::query("UPDATE sessions SET client_key = NULL WHERE token_hash = ?")
            .bind(&sess.token_hash)
            .execute(&state.db().await)
            .await?;
        Ok(json(StatusCode::OK, "{\"ok\":true}".into()))
    }
}
