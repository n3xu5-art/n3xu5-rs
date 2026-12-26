//! The JMAP API endpoint and downloads (RFC 8620 §3 and §6.2, `docs/design/JMAP.md` §5).
//!
//! - `POST /jmap/api`: a JMAP request, read with a JMAP token. Request-level errors are RFC 7807
//!   problem JSON (`notJSON`, `notRequest`, `unknownCapability`, `limit`). Method calls run in
//!   order. Back-references (`#name` with `resultOf`, `name` and `path`, RFC 8620 §3.7) are
//!   resolved against the earlier responses, `*` in a path included.
//! - `GET /jmap/download/{accountId}/{blobId}/{name}?accept=<type>`: the message the builder
//!   makes (`m<id>`) or one of its parts (`m<id>_<partId>`). Never cached.
//! - Both carry the office CORS headers (`session::cors`), and answer `OPTIONS`.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use n3xu5_store::{Key, Namespace};
use serde_json::{Map, Value, json};

use super::mail::{self, Ctx, Fail};
use super::message::{self, Chunks};
use super::session::{self, CORE, MAIL};
use super::token;
use crate::Tenant;
use crate::error::AppError;
use crate::state::AppState;

pub const API_PATH: &str = "/jmap/api";
pub const DOWNLOAD_PATH: &str = "/jmap/download/{account}/{blob}/{name}";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(API_PATH, post(api).options(session::preflight))
        .route(DOWNLOAD_PATH, get(download).options(session::preflight))
}

/// A stored mail object, by its storage key.
pub(crate) async fn object(state: &AppState, key: &str) -> Result<Option<Bytes>, AppError> {
    let Ok(k) = Key::parse(key) else {
        return Ok(None);
    };
    state
        .store()
        .await
        .get(Namespace::Mail, &k)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))
}

fn problem(kind: &str, detail: &str, limit: Option<&str>) -> Response {
    let mut body = json!({
        "type": format!("urn:ietf:params:jmap:error:{kind}"),
        "status": 400,
        "detail": detail,
    });
    if let Some(l) = limit {
        body["limit"] = l.into();
    }
    (
        StatusCode::BAD_REQUEST,
        [(CONTENT_TYPE, "application/problem+json")],
        body.to_string(),
    )
        .into_response()
}

/// The caller and their account, or the answer refusing them.
async fn caller(
    state: &AppState,
    t: &Tenant,
    headers: &axum::http::HeaderMap,
) -> Result<Result<Ctx, Response>, AppError> {
    let Some(user) = token::verify(&state.db().await, headers).await? else {
        return Ok(Err(token::unauthorized()));
    };
    Ok(Ok(Ctx {
        user,
        account: session::account_id(user),
        domain: session::mail_domain(state, t),
        limits: state.0.config.limits.jmap.clone(),
    }))
}

async fn api(State(state): State<AppState>, req: Request) -> Result<Response, AppError> {
    let Some(t) = session::coop(&req) else {
        return Err(AppError::not_found());
    };
    let req_headers = req.headers().clone();
    let mut r = match caller(&state, &t, &req_headers).await? {
        Err(r) => r,
        Ok(ctx) => match state.jmap_permit(ctx.user.0) {
            // RFC 8620 §3.6.1: past `maxConcurrentRequests` the request is refused.
            None => problem(
                "limit",
                "too many requests at once for this account",
                Some("maxConcurrentRequests"),
            ),
            Some(_permit) => run(&state, &t, &ctx, req).await?,
        },
    };
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    session::cors(&state, &t, &req_headers, r.headers_mut());
    Ok(r)
}

async fn run(state: &AppState, t: &Tenant, ctx: &Ctx, req: Request) -> Result<Response, AppError> {
    let json_type = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
    if !json_type {
        return Ok(problem(
            "notJSON",
            "Content-Type must be application/json",
            None,
        ));
    }
    let l = &state.0.config.limits.jmap;
    let max_size = usize::try_from(l.max_size_request).unwrap_or(usize::MAX);
    let Ok(body) = axum::body::to_bytes(req.into_body(), max_size).await else {
        return Ok(problem(
            "limit",
            "the request is too large",
            Some("maxSizeRequest"),
        ));
    };
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return Ok(problem("notJSON", "the body is not JSON", None));
    };
    let Some((using, calls)) = parse_request(&v) else {
        return Ok(problem("notRequest", "not a JMAP Request object", None));
    };
    if let Some(u) = using.iter().find(|u| **u != CORE && **u != MAIL) {
        return Ok(problem(
            "unknownCapability",
            &format!("unknown capability {u}"),
            None,
        ));
    }
    if calls.len() as u64 > l.max_calls_in_request {
        return Ok(problem(
            "limit",
            "too many method calls",
            Some("maxCallsInRequest"),
        ));
    }
    let mut done: Vec<(String, Value, String)> = vec![];
    for (name, args, call_id) in calls {
        let out = match resolve(args, &done) {
            Err(e) => Err(e),
            Ok(args) => dispatch(state, ctx, &using, &name, &args).await,
        };
        match out {
            Ok(v) => done.push((name, v, call_id)),
            Err(Fail::Method(kind, description)) => {
                let mut e = json!({ "type": kind });
                if !description.is_empty() {
                    e["description"] = description.into();
                }
                done.push(("error".into(), e, call_id));
            }
            Err(Fail::App(e)) => return Err(e),
        }
    }
    let session_state = session::object_for(state, t, ctx.user)
        .await?
        .and_then(|o| o.get("state").cloned())
        .unwrap_or(Value::Null);
    let responses: Vec<Value> = done.into_iter().map(|(n, v, c)| json!([n, v, c])).collect();
    let body = json!({ "methodResponses": responses, "sessionState": session_state });
    Ok(crate::util::json(StatusCode::OK, body.to_string()))
}

/// `using` and `methodCalls` as `(name, arguments, callId)`, if `v` is a Request object.
#[allow(clippy::type_complexity)]
fn parse_request(v: &Value) -> Option<(Vec<String>, Vec<(String, Map<String, Value>, String)>)> {
    let using = v
        .get("using")?
        .as_array()?
        .iter()
        .map(|u| u.as_str().map(str::to_string))
        .collect::<Option<Vec<_>>>()?;
    let calls = v
        .get("methodCalls")?
        .as_array()?
        .iter()
        .map(|c| {
            let c = c.as_array()?;
            if c.len() != 3 {
                return None;
            }
            Some((
                c[0].as_str()?.to_string(),
                c[1].as_object()?.clone(),
                c[2].as_str()?.to_string(),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((using, calls))
}

/// Replace each `#name` argument by what its reference points at (RFC 8620 §3.7).
fn resolve(
    args: Map<String, Value>,
    done: &[(String, Value, String)],
) -> Result<Map<String, Value>, Fail> {
    let bad = |d: &str| Fail::Method("invalidResultReference", d.to_string());
    let mut out = Map::new();
    for (k, v) in &args {
        let Some(name) = k.strip_prefix('#') else {
            if !out.contains_key(k) {
                out.insert(k.clone(), v.clone());
            }
            continue;
        };
        if args.contains_key(name) {
            return Err(Fail::Method(
                "invalidArguments",
                format!("both {name} and #{name}"),
            ));
        }
        let (Some(of), Some(rname), Some(path)) = (
            v.get("resultOf").and_then(Value::as_str),
            v.get("name").and_then(Value::as_str),
            v.get("path").and_then(Value::as_str),
        ) else {
            return Err(bad("a reference needs resultOf, name and path"));
        };
        let Some((n, result, _)) = done.iter().find(|(_, _, c)| c == of) else {
            return Err(bad("no such result"));
        };
        if n != rname {
            return Err(bad("the result has another name"));
        }
        let value = pointer(result, path).ok_or_else(|| bad("the path matches nothing"))?;
        out.insert(name.to_string(), value);
    }
    Ok(out)
}

/// A JSON Pointer with RFC 8620's `*` (map over an array, flattening arrays it yields).
fn pointer(v: &Value, path: &str) -> Option<Value> {
    if path.is_empty() {
        return Some(v.clone());
    }
    let rest = path.strip_prefix('/')?;
    let (token, tail) = match rest.split_once('/') {
        Some((t, r)) => (t, format!("/{r}")),
        None => (rest, String::new()),
    };
    let token = token.replace("~1", "/").replace("~0", "~");
    match v {
        Value::Array(items) if token == "*" => {
            let mut out = vec![];
            for item in items {
                match pointer(item, &tail)? {
                    Value::Array(a) => out.extend(a),
                    x => out.push(x),
                }
            }
            Some(Value::Array(out))
        }
        Value::Array(items) => pointer(items.get(token.parse::<usize>().ok()?)?, &tail),
        Value::Object(m) => pointer(m.get(&token)?, &tail),
        _ => None,
    }
}

async fn dispatch(
    state: &AppState,
    ctx: &Ctx,
    using: &[String],
    name: &str,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
    let mail = using.iter().any(|u| u == MAIL);
    let db = state.db().await;
    match name {
        "Core/echo" => Ok(Value::Object(args.clone())),
        _ if !mail => Err(Fail::Method(
            "unknownMethod",
            format!("{name} needs {MAIL}"),
        )),
        "Mailbox/get" => mail::mailbox_get(&db, ctx, args).await,
        "Mailbox/query" => mail::mailbox_query(&db, ctx, args).await,
        "Email/get" => mail::email_get(state, &db, ctx, args).await,
        "Email/query" => mail::email_query(&db, ctx, args).await,
        "Email/set" => mail::email_set(&db, ctx, args).await,
        "Thread/get" => mail::thread_get(&db, ctx, args).await,
        "Mailbox/changes"
        | "Mailbox/queryChanges"
        | "Email/changes"
        | "Email/queryChanges"
        | "Thread/changes" => mail::changes(ctx, args),
        _ => Err(Fail::Method("unknownMethod", name.to_string())),
    }
}

// ── downloads ────────────────────────────────────────────────────────────────────────────

/// A media type that is safe to echo: `type/subtype`, token characters only.
fn media_type(t: &str) -> Option<&str> {
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    let (a, b) = t.split_once('/')?;
    (ok(a) && ok(b) && t.len() <= 100).then_some(t)
}

/// A filename that is safe in `Content-Disposition`.
fn file_name(n: &str) -> String {
    let clean: String = n
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(100)
        .collect();
    if clean.is_empty() || clean.starts_with('.') {
        "message.eml".into()
    } else {
        clean
    }
}

async fn download(
    State(state): State<AppState>,
    Path((account, blob, name)): Path<(String, String, String)>,
    Query(q): Query<Vec<(String, String)>>,
    req: Request,
) -> Result<Response, AppError> {
    let Some(t) = session::coop(&req) else {
        return Err(AppError::not_found());
    };
    let req_headers = req.headers().clone();
    drop(req);
    let mut r = match caller(&state, &t, &req_headers).await? {
        Err(r) => r,
        Ok(ctx) if ctx.account != account => AppError::not_found().into_response(),
        Ok(ctx) => {
            let accept = q
                .iter()
                .find(|(k, _)| k == "accept")
                .and_then(|(_, v)| media_type(v))
                .map(str::to_string);
            match blob_stream(&state, &ctx, &blob).await? {
                None => AppError::not_found().into_response(),
                Some((size, stream, default_type)) => {
                    let ty = accept.unwrap_or_else(|| default_type.to_string());
                    let disposition = format!("attachment; filename=\"{}\"", file_name(&name));
                    let mut r =
                        (StatusCode::OK, axum::body::Body::from_stream(stream)).into_response();
                    let h = r.headers_mut();
                    h.insert(CONTENT_LENGTH, HeaderValue::from(size));
                    if let Ok(v) = HeaderValue::from_str(&ty) {
                        h.insert(CONTENT_TYPE, v);
                    }
                    if let Ok(v) = HeaderValue::from_str(&disposition) {
                        h.insert(CONTENT_DISPOSITION, v);
                    }
                    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
                    r
                }
            }
        }
    };
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    session::cors(&state, &t, &req_headers, r.headers_mut());
    Ok(r)
}

/// A stored object as a stream and its size, or `None` if it is gone.
async fn open(state: &AppState, key: &str) -> Result<Option<(u64, Chunks)>, AppError> {
    let Ok(k) = Key::parse(key) else {
        return Ok(None);
    };
    state
        .store()
        .await
        .get_stream(Namespace::Mail, &k)
        .await
        .map_err(|e| AppError::Internal(format!("store: {e}")))
}

/// `m<id>` (the whole message) or `m<id>_<part>` as a stream: its length, the bytes (read from
/// the store as they are sent, never held whole), and the default type.
async fn blob_stream(
    state: &AppState,
    ctx: &Ctx,
    blob: &str,
) -> Result<Option<(u64, Chunks, &'static str)>, AppError> {
    let Some(rest) = blob.strip_prefix('m') else {
        return Ok(None);
    };
    let (id, part) = match rest.split_once('_') {
        Some((id, p)) => (id, Some(p)),
        None => (rest, None),
    };
    let rows = mail::rows(&state.db().await, ctx.user).await?;
    let Some(row) = rows.into_iter().find(|r| r.id == id) else {
        return Ok(None);
    };
    match part {
        Some("1") => {
            let Some((n, body)) = open(state, &row.key).await? else {
                return Ok(None);
            };
            let n = usize::try_from(n).unwrap_or(usize::MAX);
            Ok(Some((
                message::armored_len(n) as u64,
                message::armor_stream(body),
                "text/plain",
            )))
        }
        Some(p) => {
            let Some(n) = p.parse::<usize>().ok().filter(|n| *n >= 2) else {
                return Ok(None);
            };
            let Some((key, _)) = row.attachments.get(n - 2) else {
                return Ok(None);
            };
            Ok(open(state, key)
                .await?
                .map(|(size, s)| (size, s, "application/octet-stream")))
        }
        None => {
            let Some((body_len, body)) = open(state, &row.key).await? else {
                return Ok(None);
            };
            let mut meta = row.meta(&ctx.domain);
            meta.body_len = usize::try_from(body_len).unwrap_or(usize::MAX);
            let mut atts = vec![];
            for (i, (k, _)) in row.attachments.iter().enumerate() {
                let Some((len, s)) = open(state, k).await? else {
                    return Ok(None);
                };
                // The length sent is the one of the objects as they are now.
                meta.attachment_lens[i] = usize::try_from(len).unwrap_or(usize::MAX);
                atts.push(s);
            }
            let size = message::Layout::new(&meta).size as u64;
            Ok(Some((
                size,
                message::build_stream(&meta, body, atts),
                "message/rfc822",
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers_follow_rfc_8620_including_star() {
        let v = json!({"ids": ["a", "b"], "list": [{"t": ["x"]}, {"t": ["y", "z"]}]});
        assert_eq!(pointer(&v, "/ids"), Some(json!(["a", "b"])));
        assert_eq!(pointer(&v, "/ids/1"), Some(json!("b")));
        assert_eq!(pointer(&v, "/list/*/t"), Some(json!(["x", "y", "z"])));
        assert_eq!(pointer(&v, "/nope"), None);
    }

    #[test]
    fn references_resolve_against_earlier_results_by_call_id_and_name() {
        let done = vec![(
            "Email/query".to_string(),
            json!({"ids": ["a"]}),
            "0".to_string(),
        )];
        let args = json!({"accountId": "x", "#ids": {"resultOf": "0", "name": "Email/query", "path": "/ids"}});
        let out = resolve(args.as_object().unwrap().clone(), &done).unwrap();
        assert_eq!(out["ids"], json!(["a"]));
        assert!(!out.contains_key("#ids"));
        for bad in [
            json!({"#ids": {"resultOf": "9", "name": "Email/query", "path": "/ids"}}),
            json!({"#ids": {"resultOf": "0", "name": "Mailbox/get", "path": "/ids"}}),
            json!({"#ids": {"resultOf": "0", "name": "Email/query", "path": "/x"}}),
            json!({"ids": [], "#ids": {"resultOf": "0", "name": "Email/query", "path": "/ids"}}),
        ] {
            assert!(
                resolve(bad.as_object().unwrap().clone(), &done).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn downloads_echo_only_safe_types_and_names() {
        assert_eq!(media_type("message/rfc822"), Some("message/rfc822"));
        assert_eq!(media_type("text/html\r\nX: y"), None);
        assert_eq!(media_type("text"), None);
        assert_eq!(file_name("a b\"/../x.eml"), "ab..x.eml");
        assert_eq!(file_name("..."), "message.eml");
        assert_eq!(file_name(""), "message.eml");
    }
}
