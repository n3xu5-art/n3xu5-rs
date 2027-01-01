//! Links to files in My Drive (RS-145 step 5, `docs/design/SHARING.md` §4.3): `/s/{secret}#k=<key>`.
//!
//! The server stores the sealed file, the file's key sealed with the link's key, and the SHA-256 of the
//! link's secret. The link's key is in the fragment, which a browser does not send, so nothing here can open
//! the file or its name. A member's own device makes the secret, both keys and the seals
//! (`static-pages/link-keys.mjs`).
//!
//! - `GET /api/drive/links`: the member's own links, each as sealed by their device.
//! - `POST /api/drive/links`, `/api/drive/links/stop`: make one, stop one.
//! - `GET /s/{secret}` (from [`super::share`]): the page. `/s/{secret}/info` and `/s/{secret}/file` are what
//!   its script asks for.
//!
//! `/share/file/{id}` is the sheet of one file, which also stops links with scripts off.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::TryStreamExt as _;
use serde_json::{Map, Value, json as j};
use sqlx::SqlitePool;

use super::files::b64url_ok;
use super::groups::{gate, num};
use super::{App, account, safety, site_hosts};
use crate::ClientIp;
use crate::access::{self, NewLink, ObjectRef, Opened, Role, SealedLink};
use crate::error::AppError;
use crate::ratelimit::Bucket;
use crate::session::sha256_hex;
use crate::state::AppState;
use crate::util::json;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/drive/links", get(api_list).post(api_make))
        .route("/api/drive/links/stop", post(api_stop))
        .route("/s/{secret}/info", get(info))
        .route("/s/{secret}/file", get(file))
        .route("/link.mjs", get(page_module))
        .route("/link-keys.mjs", get(keys_module))
}

const DAY: i64 = 86_400;
/// A sealed 32-byte key: IV, key and tag (60 bytes) in base64url.
const SEALED_KEY: usize = 80;
/// The maker's own copy has the secret, the link's key and a name.
const MOST_OWN: usize = 2048;

/// A key as a device seals it. The server knows its size and nothing else.
pub(super) fn sealed_key_ok(s: &str) -> bool {
    s.len() == SEALED_KEY && b64url_ok(s)
}

async fn keys_module() -> Response {
    module(include_str!("../../static-pages/link-keys.mjs"))
}

async fn page_module() -> Response {
    module(include_str!("../../static-pages/link.mjs"))
}

fn module(text: &'static str) -> Response {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        text,
    )
        .into_response()
}

/// What a person wrote, without the keys of links. People copy a whole address into a report or a ticket, and the
/// server must not have a link's key beside its secret.
pub(crate) fn without_keys(text: &str) -> String {
    let mut parts = text.split("#k=");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let key = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        out.push_str(part.trim_start_matches(key));
    }
    out
}

/// A form that a person sent, with [`without_keys`] for each answer.
pub(super) fn form_without_keys(body: &[u8]) -> BTreeMap<String, String> {
    crate::util::form_pairs(body)
        .into_iter()
        .map(|(k, v)| (k, without_keys(&v)))
        .collect()
}

// ── the owner's side ─────────────────────────────────────────────────────────────────────

async fn api_list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let (db, me) = (state.db().await, sess.user_id.0);
    let links: Vec<Value> =
        access::file_links(&db, me, access::now())
            .await?
            .iter()
            .map(|l| {
                j!({"token": l.token, "file": l.file, "expires_at": l.expires_at, "owner_ct": l.owner_ct})
            })
            .collect();
    let no = refused(&state, &db, me).await?;
    Ok(json(
        StatusCode::OK,
        j!({ "links": links, "no": no }).to_string(),
    ))
}

/// Why this member cannot make one more link now. The device asks before it gives a file a key of its own.
async fn refused(state: &AppState, db: &SqlitePool, me: i64) -> Result<Option<String>, AppError> {
    if !account::may_publish(state, db, me).await? {
        return Ok(Some(NOT_OPEN.into()));
    }
    let most = state.0.config.limits.shares.links_per_member;
    let has = access::links_of(db, me, access::now()).await?;
    Ok((has >= most).then(|| format!("One member can have {most} links at most. Stop one first.")))
}

async fn api_make(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let me = sess.user_id.0;
    let text = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or_default();
    let refuse = |status, why: &'static str| Ok(AppError::new(status, why).into_response());
    let hash = text("secret_hash");
    let sealed = SealedLink {
        key_wrapped: text("key_wrapped"),
        owner_ct: text("owner_ct"),
        item_key: text("key_ct"),
    };
    let hex = |c: u8| c.is_ascii_digit() || matches!(c, b'a'..=b'f');
    if hash.len() != 64
        || !hash.bytes().all(hex)
        || !sealed_key_ok(sealed.key_wrapped)
        || !sealed_key_ok(sealed.item_key)
        || !(16..=MOST_OWN).contains(&sealed.owner_ct.len())
        || !b64url_ok(sealed.owner_ct)
    {
        return refuse(
            StatusCode::BAD_REQUEST,
            "secret_hash, key_wrapped, owner_ct and key_ct required",
        );
    }
    let Some(days) = num(&b, "days").filter(|d| super::share::lasts(*d)) else {
        return refuse(StatusCode::BAD_REQUEST, "days: 1, 7, 30, 90 or 365");
    };
    let db = state.db().await;
    let Some(id) = own_file(&db, me, &b).await? else {
        return Ok(AppError::not_found().into_response());
    };
    if !account::may_publish(&state, &db, me).await? {
        return refuse(StatusCode::FORBIDDEN, NOT_OPEN);
    }
    if safety::held(&db, me, &safety::file_hold_slug(id)).await? {
        return refuse(
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            super::share::STUCK,
        );
    }
    let now = access::now();
    let expires_at = now + days * DAY;
    let link = NewLink {
        hash,
        label: "",
        role: Role::Read,
        expires_at,
        by: me,
        sealed: Some(sealed),
    };
    let limits = &state.0.config.limits.shares;
    let obj = ObjectRef::DriveFile(id);
    let made = access::add_link(&mut *db.acquire().await?, &obj, &link, limits, now).await?;
    if made {
        let said = j!({"ok": true, "expires_at": expires_at});
        return Ok(json(StatusCode::OK, said.to_string()));
    }
    // Why not: the file changed or went in between, or there are too many.
    let key: Option<Option<String>> =
        sqlx::query_scalar("SELECT key_ct FROM user_files WHERE id = ? AND deleted_at IS NULL")
            .bind(id)
            .fetch_optional(&db)
            .await?;
    if key.flatten().as_deref() != Some(sealed.item_key) {
        return refuse(StatusCode::CONFLICT, "stale key");
    }
    Ok(AppError::new(
        StatusCode::CONFLICT,
        format!(
            "There are too many links: {} to one file and {} of yours in all. Stop one first.",
            limits.links_per_object, limits.links_per_member
        ),
    )
    .into_response())
}

/// The refusal for an account made without an invite, as for public pages: nobody can look into a sealed file.
const NOT_OPEN: &str = "Links to files are not open yet to accounts made without an invite. Write to support, and we can open them for you.";

/// The member's own file that a request names, in the trash too.
async fn own_file(
    db: &SqlitePool,
    me: i64,
    b: &Map<String, Value>,
) -> Result<Option<i64>, AppError> {
    let Some(id) = num(b, "file") else {
        return Ok(None);
    };
    let (who, obj) = (access::Caller::Member(me), ObjectRef::DriveFile(id));
    let mine = access::can(db, who, &obj, Role::Manage, access::now()).await?;
    Ok(mine.then_some(id))
}

async fn api_stop(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let (sess, b) = try_r!(gate(&app, &headers, &body));
    let db = state.db().await;
    let Some(id) = own_file(&db, sess.user_id.0, &b).await? else {
        return Ok(AppError::not_found().into_response());
    };
    let token = b.get("token").and_then(Value::as_str).unwrap_or_default();
    let obj = ObjectRef::DriveFile(id);
    let share = access::shares_on(&db, &obj).await?;
    // One that is gone already is stopped.
    if let Some(share) = share.iter().find(|s| s.token() == token) {
        access::revoke(&mut *db.acquire().await?, &obj, share).await?;
    }
    Ok(json(StatusCode::OK, super::drive::OK.into()))
}

// ── what a link opens ────────────────────────────────────────────────────────────────────

/// The file behind a link, or the answer that there is none.
struct Behind {
    link: Opened,
    owner: i64,
    name_ct: String,
    size: i64,
    r2_key: String,
}

const GONE: &str =
    "This link does not work. It ended, or the person who sent it stopped it or deleted the file.";
const HELD: &str = "This file is not available, because of a report about it.";

async fn behind(state: &AppState, hash: &str) -> Result<Behind, AppError> {
    let db = state.db().await;
    let gone = || AppError::new(StatusCode::NOT_FOUND, GONE);
    let link = access::linked_file(&db, hash, access::now())
        .await?
        .ok_or_else(gone)?;
    let row: Option<(i64, String, i64, String)> = sqlx::query_as(
        "SELECT user_id, name_ct, size, r2_key FROM user_files WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(link.id)
    .fetch_optional(&db)
    .await?;
    let (owner, name_ct, size, r2_key) = row.ok_or_else(gone)?;
    let slug = safety::file_hold_slug(link.id);
    if safety::held(&db, owner, &slug).await? || safety::hidden(&db, owner, &slug).await? {
        return Err(AppError::new(
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            HELD,
        ));
    }
    Ok(Behind {
        link,
        owner,
        name_ct,
        size,
        r2_key,
    })
}

/// The page of a link to a file, or `None` if no link to a file has this secret. The caller counts the
/// request and puts the headers of a link on the answer.
pub(super) async fn page(state: &AppState, secret: &str) -> Result<Option<Response>, AppError> {
    let (text, status) = match behind(state, &sha256_hex(secret)).await {
        Ok(_) => (None, StatusCode::OK),
        Err(AppError::Status(StatusCode::NOT_FOUND, _)) => return Ok(None),
        Err(AppError::Status(status, why)) => (Some(why), status),
        Err(e) => return Err(e),
    };
    let body = match text {
        Some(why) => format!("<h1>a file for you</h1><p class=\"err\">{}</p>", super::esc(&why)),
        None => "<h1>a file for you</h1>
<noscript><p class=\"err\">This page opens the file in your browser, so it needs JavaScript. Turn JavaScript on and load the page again.</p></noscript>
<div id=\"linked\"><p id=\"linked-name\" class=\"linked-name\" dir=\"auto\"></p>
<p id=\"linked-about\" class=\"hint\"></p>
<p><button id=\"linked-get\" type=\"button\" hidden>download</button></p>
<p id=\"linked-status\" role=\"status\"></p></div>
<p class=\"hint\">Somebody sent you this file with a private link. Open it only if you know who sent it. n3xu5 cannot see what is in it, and did not check it. <a id=\"linked-report\" href=\"/report\">Report this file</a></p>
<script src=\"/link.mjs\" type=\"module\"></script>"
            .into(),
    };
    Ok(Some(super::doc("a file for you", &body, status, None, "")))
}

/// Answered with the headers of a link, whatever the answer.
fn through_a_link(r: Result<Response, AppError>) -> Response {
    let mut r = r.unwrap_or_else(IntoResponse::into_response);
    site_hosts::draft_headers(r.headers_mut());
    r
}

async fn allow(state: &AppState, ip: &str) -> Result<(), AppError> {
    if state.limiters().await.allow(Bucket::SiteRead, ip) {
        return Ok(());
    }
    Err(AppError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many requests. Wait one minute and try again.",
    ))
}

async fn info(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(secret): Path<String>,
) -> Response {
    through_a_link(
        async {
            allow(&state, &ip).await?;
            let b = behind(&state, &sha256_hex(&secret)).await?;
            let said = j!({"name_ct": b.name_ct, "size": b.size, "key_wrapped": b.link.key_wrapped,
                           "expires_at": b.link.expires_at});
            Ok(json(StatusCode::OK, said.to_string()))
        }
        .await,
    )
}

async fn file(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(secret): Path<String>,
) -> Response {
    through_a_link(
        async {
            allow(&state, &ip).await?;
            let b = behind(&state, &sha256_hex(&secret)).await?;
            let limiters = state.limiters().await;
            if !limiters.link_open(b.owner) {
                return Err(AppError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "Many people opened this link today. Try again tomorrow.",
                ));
            }
            let sent = super::files::send_object(&state, &b.r2_key).await?;
            Ok(sent.map(|body| {
                let counted = body.into_data_stream().inspect_ok(move |bytes| {
                    limiters.link_sent(b.owner, bytes.len());
                });
                Body::from_stream(counted)
            }))
        }
        .await,
    )
}
