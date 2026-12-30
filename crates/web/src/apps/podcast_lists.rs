//! `/api/podcasts/records`: a member's podcast lists, sealed in their browser (`/podcast-lists.mjs`,
//! docs/design/PODCASTS.md §6; the format: docs/formats/podcast-lists). The server sees names, sizes
//! and which key sealed a record, and keeps the devices of one member from losing each other's work:
//!
//! - A save names the version that it read of each record. If one is different now, nothing is saved.
//! - Each request says whose keys the browser has. After somebody else signed in, in another tab,
//!   the old page can't put lists into their account that they can't open.
//! - All records under the podcast key always have the same key. A new key comes in one save with all
//!   of them, sealed again, or not at all.

use std::collections::{HashMap, HashSet};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use serde::Deserialize;
use serde_json::json;

use super::App;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::Bucket;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/podcast-lists.mjs", get(module))
        .route("/api/podcasts/records", put(save))
        .route("/api/podcasts/records/{name}", get(read))
}

/// The podcast key, sealed with the member's data key.
const KEY: &str = "key";
/// Also under the data key: private shows, whose addresses are passwords, and settings.
const PRIVATE: &str = "private";
/// Under the podcast key, so that a member can give a plugin these and nothing else.
const UNDER_KEY: [&str; 4] = ["library", "favorites", "places", "heard"];

/// As the table names them, which has room for the records of other pages.
fn row_name(name: &str) -> Option<String> {
    (name == KEY || name == PRIVATE || UNDER_KEY.contains(&name))
        .then(|| format!("podcasts-{name}"))
}

async fn module(State(state): State<AppState>) -> Result<Response, AppError> {
    if state.0.podcasts.is_none() {
        return Err(AppError::not_found());
    }
    Ok((
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../static-pages/podcast-lists.mjs"),
    )
        .into_response())
}

fn said(status: StatusCode, v: &serde_json::Value) -> Response {
    let mut r = crate::util::json(status, v.to_string());
    let no = HeaderValue::from_static("no-store");
    r.headers_mut().insert(header::CACHE_CONTROL, no);
    r
}

fn conflict() -> AppError {
    AppError::new(
        StatusCode::CONFLICT,
        "your lists changed on another device: read them again",
    )
}

/// `X-Keys-Of`: the SHA-256 of the public key that belongs to the data key of the page (`keysOf` in
/// `/udk.mjs`).
fn same_keys(sess: &Session, headers: &HeaderMap) -> Result<(), AppError> {
    let mine = match sess.data_pubkey.as_deref() {
        None | Some("") => {
            let why = "you have no encryption keys yet";
            return Err(AppError::new(StatusCode::BAD_REQUEST, why));
        }
        Some(key) => sha256_hex(key),
    };
    if headers.get("x-keys-of").is_some_and(|h| h == mine.as_str()) {
        return Ok(());
    }
    Err(AppError::new(
        StatusCode::FORBIDDEN,
        "this page was opened with other keys than yours: open it again",
    ))
}

/// `{body, version, key_no}`, all `null` if there is no such record.
async fn read(
    app: App,
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "no session"));
    };
    let (Some(row), true) = (row_name(&name), state.0.podcasts.is_some()) else {
        return Err(AppError::not_found());
    };
    same_keys(sess, &headers)?;
    let found: Option<(String, i64)> =
        sqlx::query_as("SELECT body, key_no FROM sealed_records WHERE user_id = ? AND name = ?")
            .bind(sess.user_id.0)
            .bind(row)
            .fetch_optional(&state.db().await)
            .await?;
    let version = found.as_ref().map(|(body, _)| sha256_hex(body));
    let (body, key_no) = found.unzip();
    Ok(said(
        StatusCode::OK,
        &json!({ "body": body, "version": version, "key_no": key_no }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    /// The podcast key that the device knows: 0 before there is one.
    key_no: i64,
    records: Vec<Record>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    name: String,
    /// The version that the device read; `null` if there was none.
    was: Option<String>,
    body: String,
}

/// Saves all records of the request, or none.
async fn save(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let (Some(limits), Some(podcasts)) = (&state.0.config.podcasts, &state.0.podcasts) else {
        return Err(AppError::not_found());
    };
    if !origin_ok(&headers) {
        return Err(AppError::new(StatusCode::FORBIDDEN, "bad origin"));
    }
    let uid = sess.user_id.0;
    same_keys(sess, &headers)?;

    let soon = state
        .limiters()
        .await
        .allow(Bucket::Podcasts, &format!("saves-{uid}"));
    // Before the body: a few of them at a time, however slowly they come.
    let (true, Some(_waits)) = (soon, podcasts.wait(&uid.to_string(), "saves")) else {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many saves at a time: wait a moment",
        ));
    };
    let bad = |why| AppError::new(StatusCode::BAD_REQUEST, why);
    let full = || {
        AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "your lists are too large to save: remove some",
        )
    };
    // Room for the names and versions of all records.
    let most = limits.lists_max_bytes;
    let body = to_bytes(body, most + 4096).await.map_err(|_| full())?;
    let asked: Save = serde_json::from_slice(&body).map_err(|_| bad("not a save of lists"))?;

    let mut new: HashMap<String, Record> = HashMap::new();
    for r in asked.records {
        let row = row_name(&r.name).ok_or_else(|| bad("no such record"))?;
        if r.body.len() < 40 || !super::files::b64url_ok(&r.body) {
            return Err(bad("body: a sealed record"));
        }
        if new.insert(row, r).is_some() {
            return Err(bad("the same record two times"));
        }
    }

    // Takes the right to write before it reads, so two devices can't cross.
    let mut tx = state.db().await.begin_with("BEGIN IMMEDIATE").await?;
    let old: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT name, key_no, body FROM sealed_records WHERE user_id = ? AND name LIKE 'podcasts-%'",
    )
    .bind(uid)
    .fetch_all(&mut *tx)
    .await?;
    let under_key: HashSet<String> = UNDER_KEY.iter().filter_map(|n| row_name(n)).collect();
    let key_row = format!("podcasts-{KEY}");
    let key_no = old.iter().find(|o| o.0 == key_row).map_or(0, |o| o.1);
    let versions: HashMap<&str, String> = (old.iter())
        .map(|(name, _, body)| (name.as_str(), sha256_hex(body)))
        .collect();
    let same = new
        .iter()
        .all(|(row, r)| versions.get(row.as_str()) == r.was.as_ref());
    if !same || asked.key_no != key_no {
        return Err(conflict());
    }
    let new_key = new.contains_key(&key_row);
    if new_key {
        // None may stay behind under the old key. Another device can have made one a moment ago.
        let left = (old.iter()).any(|(n, ..)| under_key.contains(n) && !new.contains_key(n));
        if left {
            return Err(conflict());
        }
    }
    let key_no = key_no + i64::from(new_key);
    if key_no == 0 && new.keys().any(|n| under_key.contains(n)) {
        return Err(bad("there is no podcast key yet"));
    }
    let kept = (old.iter()).filter(|(n, ..)| !new.contains_key(n));
    let size = kept.map(|(_, _, b)| b.len()).sum::<usize>()
        + new.values().map(|r| r.body.len()).sum::<usize>();
    // Lists that were larger before the operator made the limit smaller can still shrink.
    if size > most && size >= old.iter().map(|(_, _, b)| b.len()).sum() {
        return Err(full());
    }
    let mut now = serde_json::Map::new();
    for (row, r) in &new {
        sqlx::query(
            "INSERT INTO sealed_records (user_id, name, key_no, body) VALUES (?, ?, ?, ?)
             ON CONFLICT (user_id, name) DO UPDATE SET key_no = excluded.key_no, body = excluded.body",
        )
        .bind(uid)
        .bind(row)
        .bind(if r.name == PRIVATE { 0 } else { key_no })
        .bind(&r.body)
        .execute(&mut *tx)
        .await?;
        now.insert(r.name.clone(), sha256_hex(&r.body).into());
    }
    tx.commit().await?;
    Ok(said(
        StatusCode::OK,
        &json!({ "key_no": key_no, "versions": now }),
    ))
}
