//! n3xu5 mail as JMAP objects (`docs/design/JMAP.md` §5): two mailboxes (`inbox`, `trash`),
//! each top-level `mail_objects` row an Email in a Thread of its own, and the methods MailCraft
//! calls. Everything comes from the rows and the stored sizes; only `bodyValues` and downloads
//! read an object, and nothing is decrypted.
//!
//! - **Ids:** an Email's id is the UUID in its storage key (`<user>/<uuid>`), so ids say nothing
//!   about the server's row counter. A row whose key has no such UUID isn't shown.
//! - **State:** one string for Mailbox, Email and Thread, a digest of an aggregate of the
//!   member's rows. `*/changes` and `*/queryChanges` answer `cannotCalculateChanges`, which RFC
//!   8620 §5.2 obliges every client to handle by reading again.
//! - **Writes:** `Email/set` updates `$seen` and moves between inbox and trash, the two marks
//!   `/mail` already stores. Every other change, each create and each destroy is refused per
//!   item, with what isn't supported yet.
//!
//! Every method reads the member's rows whole. That's fine at today's mailbox sizes; a real
//! change log (step 4) is where it stops being needed.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use sqlx::SqlitePool;

use super::message::{self, Layout, Meta, Part, SUBJECT};
use crate::error::AppError;
use n3xu5_core::UserId;

pub const INBOX: &str = "inbox";
pub const TRASH: &str = "trash";

/// A method-level failure: an RFC 8620 §3.6.2 error type and a description.
#[derive(Debug)]
pub enum Fail {
    Method(&'static str, String),
    App(AppError),
}

impl From<sqlx::Error> for Fail {
    fn from(e: sqlx::Error) -> Fail {
        Fail::App(e.into())
    }
}

impl From<AppError> for Fail {
    fn from(e: AppError) -> Fail {
        Fail::App(e)
    }
}

fn invalid(what: impl Into<String>) -> Fail {
    Fail::Method("invalidArguments", what.into())
}

/// Who a request is for.
pub struct Ctx {
    pub user: UserId,
    pub account: String,
    /// The domain in Message-IDs.
    pub domain: String,
    /// The operator's JMAP limits (`limits.jmap`).
    pub limits: crate::limits::JmapLimits,
}

/// One stored message and its attachments.
#[derive(Debug, Clone)]
pub struct Row {
    pub rowid: i64,
    pub id: String,
    pub key: String,
    pub size: i64,
    pub received_at: i64,
    pub read: bool,
    pub deleted_at: Option<i64>,
    /// `(storage key, size)` of each attachment, in row order.
    pub attachments: Vec<(String, i64)>,
}

impl Row {
    pub fn mailbox(&self) -> &'static str {
        if self.deleted_at.is_some() {
            TRASH
        } else {
            INBOX
        }
    }

    pub fn meta<'a>(&'a self, domain: &'a str) -> Meta<'a> {
        Meta {
            id: &self.id,
            domain,
            received_at: self.received_at,
            body_len: usize::try_from(self.size).unwrap_or(0),
            attachment_lens: self
                .attachments
                .iter()
                .map(|(_, n)| usize::try_from(*n).unwrap_or(0))
                .collect(),
        }
    }
}

/// The UUID in a storage key `<user>/<uuid>`, if it is one.
fn id_of(key: &str) -> Option<&str> {
    let (_, id) = key.rsplit_once('/')?;
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .then_some(id)
}

/// The member's messages, newest first.
pub async fn rows(db: &SqlitePool, user: UserId) -> Result<Vec<Row>, sqlx::Error> {
    let parents: Vec<(i64, String, i64, i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT id, r2_key, size, received_at, read, deleted_at FROM mail_objects
         WHERE user_id = ? AND parent_id IS NULL ORDER BY received_at DESC, id DESC",
    )
    .bind(user.0)
    .fetch_all(db)
    .await?;
    let children: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT parent_id, r2_key, size FROM mail_objects
         WHERE user_id = ? AND parent_id IS NOT NULL ORDER BY id",
    )
    .bind(user.0)
    .fetch_all(db)
    .await?;
    let mut by_parent: BTreeMap<i64, Vec<(String, i64)>> = BTreeMap::new();
    for (p, k, n) in children {
        by_parent.entry(p).or_default().push((k, n));
    }
    Ok(parents
        .into_iter()
        .filter_map(|(rowid, key, size, received_at, read, deleted_at)| {
            let id = id_of(&key)?.to_string();
            Some(Row {
                rowid,
                attachments: by_parent.remove(&rowid).unwrap_or_default(),
                id,
                key,
                size,
                received_at,
                read: read != 0,
                deleted_at,
            })
        })
        .collect())
}

/// The state string for Mailbox, Email and Thread.
pub fn state_of(rows: &[Row]) -> String {
    let n = rows.len();
    let max_id = rows.iter().map(|r| r.rowid).max().unwrap_or(0);
    let read = rows.iter().filter(|r| r.read).count();
    let trashed = rows.iter().filter(|r| r.deleted_at.is_some()).count();
    let last_trash = rows.iter().filter_map(|r| r.deleted_at).max().unwrap_or(0);
    let d = crate::session::sha256_hex(&format!("{n}:{max_id}:{read}:{trashed}:{last_trash}"));
    d[..16].to_string()
}

/// `accountId` is present and is this member's.
fn check_account(args: &Map<String, Value>, ctx: &Ctx) -> Result<(), Fail> {
    match args.get("accountId").and_then(Value::as_str) {
        None => Err(invalid("accountId is required")),
        Some(a) if a == ctx.account => Ok(()),
        Some(_) => Err(Fail::Method("accountNotFound", String::new())),
    }
}

fn utc(t: i64) -> String {
    let p = crate::apps::jsdate::parts(t);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        p.year,
        p.month0 + 1,
        p.day,
        p.hour,
        p.minute,
        p.second
    )
}

/// `ids`: `null` (all of `all`) or a list of strings, at most `MAX_OBJECTS_IN_GET`.
fn ids_arg(
    args: &Map<String, Value>,
    max: u64,
    all: impl FnOnce() -> Vec<String>,
) -> Result<Vec<String>, Fail> {
    let ids = match args.get("ids") {
        None | Some(Value::Null) => all(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| invalid("ids must be strings"))?,
        Some(_) => return Err(invalid("ids must be a list or null")),
    };
    if ids.len() as u64 > max {
        return Err(Fail::Method("requestTooLarge", String::new()));
    }
    Ok(ids)
}

/// `properties`: `null` (the defaults) or a list, each passing `known`.
fn props_arg(
    args: &Map<String, Value>,
    key: &str,
    defaults: &[&str],
    known: impl Fn(&str) -> bool,
) -> Result<Vec<String>, Fail> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(defaults.iter().map(|s| s.to_string()).collect()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| match v.as_str() {
                Some(p) if known(p) => Ok(p.to_string()),
                _ => Err(invalid(format!("unknown {key}: {v}"))),
            })
            .collect(),
        Some(_) => Err(invalid(format!("{key} must be a list or null"))),
    }
}

fn pick(full: Map<String, Value>, props: &[String]) -> Value {
    let mut out = Map::new();
    if let Some(id) = full.get("id") {
        out.insert("id".into(), id.clone());
    }
    for p in props {
        if let Some(v) = full.get(p) {
            out.insert(p.clone(), v.clone());
        }
    }
    Value::Object(out)
}

fn bool_arg(args: &Map<String, Value>, key: &str) -> Result<bool, Fail> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(invalid(format!("{key} must be a boolean"))),
    }
}

fn int_arg(args: &Map<String, Value>, key: &str) -> Result<Option<i64>, Fail> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| invalid(format!("{key} must be an integer"))),
    }
}

/// `position`, `anchor`, `anchorOffset` and `limit` over `ids` (RFC 8620 §5.5).
fn page(args: &Map<String, Value>, max: u64, ids: &[String]) -> Result<Value, Fail> {
    let total = ids.len() as i64;
    let start = if let Some(anchor) = args.get("anchor").filter(|v| !v.is_null()) {
        let a = anchor
            .as_str()
            .ok_or_else(|| invalid("anchor must be a string"))?;
        let at = ids
            .iter()
            .position(|i| i == a)
            .ok_or(Fail::Method("anchorNotFound", String::new()))? as i64;
        (at + int_arg(args, "anchorOffset")?.unwrap_or(0)).max(0)
    } else {
        let p = int_arg(args, "position")?.unwrap_or(0);
        if p < 0 { (total + p).max(0) } else { p }
    };
    let cap = i64::try_from(max).unwrap_or(i64::MAX);
    let asked = int_arg(args, "limit")?;
    if asked.is_some_and(|l| l < 0) {
        return Err(invalid("limit must not be negative"));
    }
    let limit = asked.unwrap_or(cap).min(cap);
    let start = start.min(total);
    let end = (start + limit).min(total);
    let mut out = json!({
        "position": start,
        "ids": ids[start as usize..end as usize],
    });
    if bool_arg(args, "calculateTotal")? {
        out["total"] = total.into();
    }
    if asked.is_none_or(|l| l > cap) && total - start > cap {
        out["limit"] = cap.into();
    }
    Ok(out)
}

// ── Mailbox ──────────────────────────────────────────────────────────────────────────────

const MAILBOX_PROPS: &[&str] = &[
    "id",
    "name",
    "parentId",
    "role",
    "sortOrder",
    "totalEmails",
    "unreadEmails",
    "totalThreads",
    "unreadThreads",
    "myRights",
    "isSubscribed",
];

fn mailbox(id: &str, rows: &[Row]) -> Option<Map<String, Value>> {
    let (name, order) = match id {
        INBOX => ("Inbox", 0),
        TRASH => ("Trash", 1),
        _ => return None,
    };
    let here: Vec<&Row> = rows.iter().filter(|r| r.mailbox() == id).collect();
    let total = here.len();
    let unread = here.iter().filter(|r| !r.read).count();
    let v = json!({
        "id": id,
        "name": name,
        "parentId": null,
        "role": id,
        "sortOrder": order,
        "totalEmails": total,
        "unreadEmails": unread,
        "totalThreads": total,
        "unreadThreads": unread,
        "myRights": {
            "mayReadItems": true,
            "mayAddItems": true,
            "mayRemoveItems": true,
            "maySetSeen": true,
            "maySetKeywords": false,
            "mayCreateChild": false,
            "mayRename": false,
            "mayDelete": false,
            "maySubmit": false,
        },
        "isSubscribed": true,
    });
    v.as_object().cloned()
}

pub async fn mailbox_get(
    db: &SqlitePool,
    ctx: &Ctx,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
    check_account(args, ctx)?;
    let ids = ids_arg(args, ctx.limits.max_objects_in_get, || {
        vec![INBOX.into(), TRASH.into()]
    })?;
    let props = props_arg(args, "properties", MAILBOX_PROPS, |p| {
        MAILBOX_PROPS.contains(&p)
    })?;
    let rows = rows(db, ctx.user).await?;
    let (mut list, mut not_found) = (vec![], vec![]);
    for id in ids {
        match mailbox(&id, &rows) {
            Some(m) => list.push(pick(m, &props)),
            None => not_found.push(Value::String(id)),
        }
    }
    Ok(json!({
        "accountId": ctx.account,
        "state": state_of(&rows),
        "list": list,
        "notFound": not_found,
    }))
}

pub async fn mailbox_query(
    db: &SqlitePool,
    ctx: &Ctx,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
    check_account(args, ctx)?;
    let mut ids: Vec<String> = vec![INBOX.into(), TRASH.into()];
    match args.get("filter") {
        None | Some(Value::Null) => {}
        Some(Value::Object(f)) => {
            for (k, v) in f {
                match (k.as_str(), v) {
                    ("role", Value::String(r)) => ids.retain(|i| i == r),
                    ("role", Value::Null) => ids.clear(),
                    ("parentId", Value::Null) => {}
                    ("parentId", _) => ids.clear(),
                    ("hasAnyRole", Value::Bool(b)) => {
                        if !b {
                            ids.clear()
                        }
                    }
                    ("isSubscribed", Value::Bool(b)) => {
                        if !b {
                            ids.clear()
                        }
                    }
                    _ => return Err(Fail::Method("unsupportedFilter", k.clone())),
                }
            }
        }
        Some(_) => return Err(Fail::Method("unsupportedFilter", String::new())),
    }
    if let Some(sort) = args.get("sort").filter(|v| !v.is_null()) {
        let ok = sort.as_array().is_some_and(|a| {
            a.iter().all(|c| {
                matches!(
                    c.get("property").and_then(Value::as_str),
                    Some("sortOrder" | "name")
                )
            })
        });
        if !ok {
            return Err(Fail::Method("unsupportedSort", String::new()));
        }
        let desc = sort
            .get(0)
            .and_then(|c| c.get("isAscending"))
            .and_then(Value::as_bool)
            == Some(false);
        if desc {
            ids.reverse();
        }
    }
    let rows = rows(db, ctx.user).await?;
    let mut out = page(args, ctx.limits.max_objects_in_get, &ids)?;
    out["accountId"] = ctx.account.clone().into();
    out["queryState"] = state_of(&rows).into();
    out["canCalculateChanges"] = false.into();
    Ok(out)
}

// ── Email ────────────────────────────────────────────────────────────────────────────────

const EMAIL_DEFAULT: &[&str] = &[
    "id",
    "blobId",
    "threadId",
    "mailboxIds",
    "keywords",
    "size",
    "receivedAt",
    "messageId",
    "inReplyTo",
    "references",
    "sender",
    "from",
    "to",
    "cc",
    "bcc",
    "replyTo",
    "subject",
    "sentAt",
    "hasAttachment",
    "preview",
    "bodyValues",
    "textBody",
    "htmlBody",
    "attachments",
];
const EMAIL_EXTRA: &[&str] = &["headers", "bodyStructure"];
const BODY_DEFAULT: &[&str] = &[
    "partId",
    "blobId",
    "size",
    "name",
    "type",
    "charset",
    "disposition",
    "cid",
    "language",
    "location",
];
const BODY_EXTRA: &[&str] = &["headers", "subParts"];

fn known_email_prop(p: &str) -> bool {
    EMAIL_DEFAULT.contains(&p) || EMAIL_EXTRA.contains(&p) || p.starts_with("header:")
}

fn known_body_prop(p: &str) -> bool {
    BODY_DEFAULT.contains(&p) || BODY_EXTRA.contains(&p) || p.starts_with("header:")
}

/// The top-level headers the builder writes, as `(name, raw value)`.
fn top_headers(r: &Row, domain: &str) -> Vec<(&'static str, String)> {
    let built = message::build(&r.meta(domain), &[], &vec![&[][..]; r.attachments.len()]);
    let text = String::from_utf8_lossy(&built);
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    let mut out = vec![];
    for line in head.split("\r\n") {
        if let Some((name, value)) = line.split_once(':') {
            let name: &'static str = match name {
                "Date" => "Date",
                "From" => "From",
                "Subject" => "Subject",
                "Message-ID" => "Message-ID",
                "MIME-Version" => "MIME-Version",
                "Content-Type" => "Content-Type",
                "Content-Transfer-Encoding" => "Content-Transfer-Encoding",
                _ => continue,
            };
            out.push((name, value.to_string()));
        }
    }
    out
}

/// `header:<name>[:as<Form>][:all]` against `headers` (RFC 8621 §4.1.3), for what we write.
fn header_prop(prop: &str, headers: &[(&'static str, String)]) -> Value {
    let mut parts: Vec<&str> = prop.split(':').skip(1).collect();
    let all = parts.last() == Some(&"all");
    if all {
        parts.pop();
    }
    let name = parts.first().copied().unwrap_or("");
    let form = parts.get(1).copied().unwrap_or("asRaw");
    let values: Vec<Value> = headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(n, raw)| match form {
            "asRaw" => Value::String(raw.clone()),
            "asText" => Value::String(raw.trim().to_string()),
            "asAddresses" if *n == "From" => json!([]),
            "asGroupedAddresses" if *n == "From" => json!([{"name": "Encrypted", "addresses": []}]),
            "asMessageIds" if *n == "Message-ID" => {
                json!([raw.trim().trim_start_matches('<').trim_end_matches('>')])
            }
            _ => Value::Null,
        })
        .collect();
    if all {
        Value::Array(values)
    } else {
        values.into_iter().last().unwrap_or(Value::Null)
    }
}

fn part_json(p: &Part, email_id: &str, props: &[String]) -> Value {
    let mut headers = vec![(
        "Content-Type",
        match (p.charset, &p.name) {
            (Some(c), _) => format!(" {}; charset={c}", p.content_type),
            (None, Some(n)) => format!(" {}; name=\"{n}\"", p.content_type),
            (None, None) => format!(" {}", p.content_type),
        },
    )];
    if let Some(n) = &p.name {
        headers.push((
            "Content-Disposition",
            format!(" attachment; filename=\"{n}\""),
        ));
    }
    headers.push((
        "Content-Transfer-Encoding",
        if p.charset.is_some() {
            " 7bit".into()
        } else {
            " base64".into()
        },
    ));
    let mut full = Map::new();
    full.insert("partId".into(), p.part_id.clone().into());
    full.insert("blobId".into(), format!("m{email_id}_{}", p.part_id).into());
    full.insert("size".into(), p.size.into());
    full.insert("name".into(), p.name.clone().into());
    full.insert("type".into(), p.content_type.into());
    full.insert("charset".into(), p.charset.into());
    full.insert("disposition".into(), p.disposition.into());
    for k in ["cid", "language", "location", "subParts"] {
        full.insert(k.into(), Value::Null);
    }
    full.insert(
        "headers".into(),
        headers
            .iter()
            .map(|(n, v)| json!({"name": n, "value": v}))
            .collect::<Vec<_>>()
            .into(),
    );
    let mut out = Map::new();
    for prop in props {
        let v = if prop.starts_with("header:") {
            header_prop(prop, &headers)
        } else {
            full.get(prop).cloned().unwrap_or(Value::Null)
        };
        out.insert(prop.clone(), v);
    }
    Value::Object(out)
}

// The most body-value bytes one `Email/get` response carries is
// `limits.jmap.max_body_values_bytes` (RS-135).

pub async fn email_get(
    state: &crate::state::AppState,
    db: &SqlitePool,
    ctx: &Ctx,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
    check_account(args, ctx)?;
    let rows = rows(db, ctx.user).await?;
    let ids = ids_arg(args, ctx.limits.max_objects_in_get, || {
        rows.iter().map(|r| r.id.clone()).collect()
    })?;
    let props = props_arg(args, "properties", EMAIL_DEFAULT, known_email_prop)?;
    let body_props = props_arg(args, "bodyProperties", BODY_DEFAULT, known_body_prop)?;
    let fetch_text = bool_arg(args, "fetchTextBodyValues")?
        || bool_arg(args, "fetchHTMLBodyValues")?
        || bool_arg(args, "fetchAllBodyValues")?;
    let max_bytes = int_arg(args, "maxBodyValueBytes")?.unwrap_or(0);
    if max_bytes < 0 {
        return Err(invalid("maxBodyValueBytes must not be negative"));
    }
    let wants_values = fetch_text && props.iter().any(|p| p == "bodyValues");
    let by_id: BTreeMap<&str, &Row> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
    if wants_values {
        // RS-135: what the response would carry is known from the stored sizes, so refuse
        // before reading a single body. RFC 8620 §5.1: `requestTooLarge` is the method error
        // for a /get that asks for more than the server will process in one call.
        let cap = |len: usize| match usize::try_from(max_bytes) {
            Ok(m) if m > 0 => len.min(m),
            _ => len,
        };
        let total: usize = ids
            .iter()
            .filter_map(|id| by_id.get(id.as_str()))
            .map(|r| cap(message::armored_len(usize::try_from(r.size).unwrap_or(0))))
            .fold(0, usize::saturating_add);
        if total > ctx.limits.max_body_values_bytes {
            return Err(Fail::Method(
                "requestTooLarge",
                format!(
                    "the body values would be {total} bytes; at most {} per response: ask for fewer ids or set maxBodyValueBytes",
                    ctx.limits.max_body_values_bytes
                ),
            ));
        }
    }
    let (mut list, mut not_found) = (vec![], vec![]);
    for id in ids {
        let Some(r) = by_id.get(id.as_str()) else {
            not_found.push(Value::String(id));
            continue;
        };
        let meta = r.meta(&ctx.domain);
        let layout = Layout::new(&meta);
        let headers = top_headers(r, &ctx.domain);
        let text = part_json(&layout.text, &r.id, &body_props);
        let atts: Vec<Value> = layout
            .attachments
            .iter()
            .map(|p| part_json(p, &r.id, &body_props))
            .collect();
        let structure = if atts.is_empty() {
            text.clone()
        } else {
            let mut subs = vec![text.clone()];
            subs.extend(atts.iter().cloned());
            let mut m = Map::new();
            for p in &body_props {
                let v = match p.as_str() {
                    "type" => "multipart/mixed".into(),
                    "size" => 0.into(),
                    "subParts" => subs.clone().into(),
                    _ => Value::Null,
                };
                m.insert(p.clone(), v);
            }
            if !m.contains_key("subParts") {
                m.insert("subParts".into(), subs.into());
            }
            Value::Object(m)
        };
        let mut values = Map::new();
        if wants_values && let Some(body) = super::api::object(state, &r.key).await? {
            let mut armored = message::armor(&body);
            let truncated = max_bytes > 0 && armored.len() as i64 > max_bytes;
            if truncated {
                armored.truncate(max_bytes as usize);
            }
            values.insert(
                "1".into(),
                json!({"value": armored, "isEncodingProblem": false, "isTruncated": truncated}),
            );
        }
        let mut full = Map::new();
        let at = utc(r.received_at);
        let pairs: Vec<(&str, Value)> = vec![
            ("id", r.id.clone().into()),
            ("blobId", format!("m{}", r.id).into()),
            ("threadId", r.id.clone().into()),
            ("mailboxIds", json!({ r.mailbox(): true })),
            (
                "keywords",
                if r.read {
                    json!({"$seen": true})
                } else {
                    json!({})
                },
            ),
            ("size", layout.size.into()),
            ("receivedAt", at.clone().into()),
            ("messageId", json!([format!("{}@{}", r.id, ctx.domain)])),
            ("inReplyTo", Value::Null),
            ("references", Value::Null),
            ("sender", Value::Null),
            ("from", json!([])),
            ("to", Value::Null),
            ("cc", Value::Null),
            ("bcc", Value::Null),
            ("replyTo", Value::Null),
            ("subject", SUBJECT.into()),
            ("sentAt", at.into()),
            ("hasAttachment", (!r.attachments.is_empty()).into()),
            ("preview", "".into()),
            ("bodyValues", Value::Object(values)),
            ("textBody", json!([text])),
            ("htmlBody", json!([text])),
            ("attachments", atts.into()),
            ("bodyStructure", structure),
            (
                "headers",
                headers
                    .iter()
                    .map(|(n, v)| json!({"name": n, "value": v}))
                    .collect::<Vec<_>>()
                    .into(),
            ),
        ];
        for (k, v) in pairs {
            full.insert(k.into(), v);
        }
        for p in props.iter().filter(|p| p.starts_with("header:")) {
            full.insert(p.clone(), header_prop(p, &headers));
        }
        list.push(pick(full, &props));
    }
    Ok(json!({
        "accountId": ctx.account,
        "state": state_of(&rows),
        "list": list,
        "notFound": not_found,
    }))
}

pub async fn email_query(
    db: &SqlitePool,
    ctx: &Ctx,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
    check_account(args, ctx)?;
    let rows = rows(db, ctx.user).await?;
    let mut keep: Option<String> = None;
    match args.get("filter") {
        None | Some(Value::Null) => {}
        Some(Value::Object(f)) => {
            for (k, v) in f {
                match (k.as_str(), v) {
                    ("inMailbox", Value::String(m)) => keep = Some(m.clone()),
                    _ => return Err(Fail::Method("unsupportedFilter", k.clone())),
                }
            }
        }
        Some(_) => return Err(Fail::Method("unsupportedFilter", String::new())),
    }
    let mut ascending = false;
    if let Some(sort) = args.get("sort").filter(|v| !v.is_null()) {
        let a = sort
            .as_array()
            .ok_or(Fail::Method("unsupportedSort", String::new()))?;
        for c in a {
            if c.get("property").and_then(Value::as_str) != Some("receivedAt") {
                return Err(Fail::Method("unsupportedSort", c.to_string()));
            }
        }
        ascending = a
            .first()
            .and_then(|c| c.get("isAscending"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
    }
    let mut ids: Vec<String> = rows
        .iter()
        .filter(|r| keep.as_deref().is_none_or(|m| r.mailbox() == m))
        .map(|r| r.id.clone())
        .collect();
    if ascending {
        ids.reverse();
    }
    let mut out = page(args, ctx.limits.max_objects_in_get, &ids)?;
    out["accountId"] = ctx.account.clone().into();
    out["queryState"] = state_of(&rows).into();
    out["canCalculateChanges"] = false.into();
    Ok(out)
}

pub async fn thread_get(
    db: &SqlitePool,
    ctx: &Ctx,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
    check_account(args, ctx)?;
    let rows = rows(db, ctx.user).await?;
    let ids = ids_arg(args, ctx.limits.max_objects_in_get, || {
        rows.iter().map(|r| r.id.clone()).collect()
    })?;
    let (mut list, mut not_found) = (vec![], vec![]);
    for id in ids {
        if rows.iter().any(|r| r.id == id) {
            list.push(json!({"id": id, "emailIds": [id]}));
        } else {
            not_found.push(Value::String(id));
        }
    }
    Ok(json!({
        "accountId": ctx.account,
        "state": state_of(&rows),
        "list": list,
        "notFound": not_found,
    }))
}

/// `*/changes` and `*/queryChanges`: no change log yet.
pub fn changes(ctx: &Ctx, args: &Map<String, Value>) -> Result<Value, Fail> {
    check_account(args, ctx)?;
    Err(Fail::Method(
        "cannotCalculateChanges",
        "no change log yet: read again".into(),
    ))
}

fn set_error(kind: &str, description: &str) -> Value {
    json!({"type": kind, "description": description})
}

/// The `(mailbox, seen)` a patch leaves `r` in, or the SetError refusing it.
fn apply_patch(r: &Row, patch: &Map<String, Value>) -> Result<(&'static str, bool), Value> {
    let mut boxes: BTreeMap<String, bool> = BTreeMap::from([(r.mailbox().to_string(), true)]);
    let mut seen = r.read;
    let bad = |p: &str| json!({"type": "invalidProperties", "properties": [p], "description": "not a valid change"});
    for (path, v) in patch {
        match path.as_str() {
            "keywords" => {
                let o = v.as_object().ok_or_else(|| bad(path))?;
                if o.keys().any(|k| k != "$seen") {
                    return Err(set_error("forbidden", "only $seen is stored for now"));
                }
                seen = o.get("$seen") == Some(&Value::Bool(true));
            }
            "keywords/$seen" => match v {
                Value::Bool(true) => seen = true,
                Value::Null | Value::Bool(false) => seen = false,
                _ => return Err(bad(path)),
            },
            p if p.starts_with("keywords/") => {
                return Err(set_error("forbidden", "only $seen is stored for now"));
            }
            "mailboxIds" => {
                let o = v.as_object().ok_or_else(|| bad(path))?;
                boxes = o
                    .iter()
                    .filter(|(_, v)| **v == Value::Bool(true))
                    .map(|(k, _)| (k.clone(), true))
                    .collect();
            }
            p if p.starts_with("mailboxIds/") => {
                let m = &p["mailboxIds/".len()..];
                match v {
                    Value::Bool(true) => {
                        boxes.insert(m.to_string(), true);
                    }
                    Value::Null | Value::Bool(false) => {
                        boxes.remove(m);
                    }
                    _ => return Err(bad(path)),
                }
            }
            _ => return Err(bad(path)),
        }
    }
    let mailbox = match boxes
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [INBOX] => INBOX,
        [TRASH] => TRASH,
        _ => {
            return Err(json!({
                "type": "invalidProperties",
                "properties": ["mailboxIds"],
                "description": "an email is in exactly one of inbox and trash",
            }));
        }
    };
    Ok((mailbox, seen))
}

pub async fn email_set(
    db: &SqlitePool,
    ctx: &Ctx,
    args: &Map<String, Value>,
) -> Result<Value, Fail> {
    check_account(args, ctx)?;
    let rows = rows(db, ctx.user).await?;
    let old = state_of(&rows);
    if let Some(want) = args.get("ifInState").and_then(Value::as_str)
        && want != old
    {
        return Err(Fail::Method("stateMismatch", String::new()));
    }
    let obj = |k: &str| -> Result<Map<String, Value>, Fail> {
        match args.get(k) {
            None | Some(Value::Null) => Ok(Map::new()),
            Some(Value::Object(m)) => Ok(m.clone()),
            Some(_) => Err(invalid(format!("{k} must be an object or null"))),
        }
    };
    let create = obj("create")?;
    let update = obj("update")?;
    let destroy: Vec<String> = match args.get("destroy") {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect::<Option<_>>()
            .ok_or_else(|| invalid("destroy must be a list of ids"))?,
        Some(_) => return Err(invalid("destroy must be a list or null")),
    };
    if (create.len() + update.len() + destroy.len()) as u64 > ctx.limits.max_objects_in_set {
        return Err(Fail::Method("requestTooLarge", String::new()));
    }
    let mut not_created = Map::new();
    for k in create.keys() {
        not_created.insert(
            k.clone(),
            set_error(
                "forbidden",
                "creating mail through JMAP isn't supported yet",
            ),
        );
    }
    let mut not_destroyed = Map::new();
    for id in destroy {
        not_destroyed.insert(
            id,
            set_error(
                "forbidden",
                "deleting for good isn't supported yet: move it to trash",
            ),
        );
    }
    let (mut updated, mut not_updated) = (Map::new(), Map::new());
    for (id, patch) in &update {
        let Some(r) = rows.iter().find(|r| &r.id == id) else {
            not_updated.insert(id.clone(), set_error("notFound", ""));
            continue;
        };
        let Some(patch) = patch.as_object() else {
            not_updated.insert(
                id.clone(),
                set_error("invalidPatch", "a patch is an object"),
            );
            continue;
        };
        match apply_patch(r, patch) {
            Err(e) => {
                not_updated.insert(id.clone(), e);
            }
            Ok((mailbox, seen)) => {
                sqlx::query(
                    "UPDATE mail_objects SET read = ?,
                       deleted_at = CASE WHEN ? THEN COALESCE(deleted_at, unixepoch()) ELSE NULL END
                     WHERE id = ? AND user_id = ?",
                )
                .bind(i64::from(seen))
                .bind(mailbox == TRASH)
                .bind(r.rowid)
                .bind(ctx.user.0)
                .execute(db)
                .await?;
                updated.insert(id.clone(), Value::Null);
            }
        }
    }
    let new = state_of(&self::rows(db, ctx.user).await?);
    let or_null = |m: Map<String, Value>| {
        if m.is_empty() {
            Value::Null
        } else {
            Value::Object(m)
        }
    };
    Ok(json!({
        "accountId": ctx.account,
        "oldState": old,
        "newState": new,
        "created": null,
        "updated": or_null(updated),
        "destroyed": null,
        "notCreated": or_null(not_created),
        "notUpdated": or_null(not_updated),
        "notDestroyed": or_null(not_destroyed),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(read: bool, trashed: bool) -> Row {
        Row {
            rowid: 1,
            id: "u1".into(),
            key: "1/u1".into(),
            size: 10,
            received_at: 0,
            read,
            deleted_at: trashed.then_some(5),
            attachments: vec![],
        }
    }

    fn patch(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn ids_come_from_the_storage_key_only_when_it_holds_a_uuid() {
        assert_eq!(id_of("5/0b6e4c1e-6f1a"), Some("0b6e4c1e-6f1a"));
        for bad in ["nokey", "5/", "5/a b", "5/a/b\"", "5/x.y"] {
            assert_eq!(id_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn patches_set_seen_and_move_between_inbox_and_trash_only() {
        let r = row(false, false);
        assert_eq!(
            apply_patch(&r, &patch(json!({"keywords/$seen": true}))).unwrap(),
            (INBOX, true)
        );
        assert_eq!(
            apply_patch(
                &r,
                &patch(json!({"mailboxIds/inbox": null, "mailboxIds/trash": true}))
            )
            .unwrap(),
            (TRASH, false)
        );
        assert_eq!(
            apply_patch(
                &row(true, true),
                &patch(json!({"mailboxIds": {"inbox": true}}))
            )
            .unwrap(),
            (INBOX, true)
        );
        for p in [
            json!({"keywords/$flagged": true}),
            json!({"keywords": {"$seen": true, "$answered": true}}),
            json!({"mailboxIds/trash": true}),
            json!({"mailboxIds/inbox": null}),
            json!({"subject": "x"}),
        ] {
            assert!(apply_patch(&r, &patch(p.clone())).is_err(), "{p}");
        }
    }

    #[test]
    fn paging_follows_rfc_8620_section_5_5() {
        let ids: Vec<String> = (0..10).map(|i| i.to_string()).collect();
        let a = |v: Value| v.as_object().unwrap().clone();
        let p = page(
            &a(json!({"position": 2, "limit": 3, "calculateTotal": true})),
            500,
            &ids,
        )
        .unwrap();
        assert_eq!(p["ids"], json!(["2", "3", "4"]));
        assert_eq!(p["total"], 10);
        let p = page(&a(json!({"position": -2})), 500, &ids).unwrap();
        assert_eq!(p["ids"], json!(["8", "9"]));
        let p = page(
            &a(json!({"anchor": "5", "anchorOffset": -1, "limit": 2})),
            500,
            &ids,
        )
        .unwrap();
        assert_eq!(
            (p["position"].as_i64(), p["ids"].clone()),
            (Some(4), json!(["4", "5"]))
        );
        assert!(matches!(
            page(&a(json!({"anchor": "x"})), 500, &ids),
            Err(Fail::Method("anchorNotFound", _))
        ));
    }

    #[test]
    fn header_properties_answer_for_what_we_write() {
        let h = vec![
            ("From", " Encrypted:;".to_string()),
            ("Message-ID", " <u1@n3xu5.art>".to_string()),
        ];
        assert_eq!(header_prop("header:From:asText", &h), "Encrypted:;");
        assert_eq!(header_prop("header:from:asAddresses", &h), json!([]));
        assert_eq!(
            header_prop("header:Message-ID:asMessageIds", &h),
            json!(["u1@n3xu5.art"])
        );
        assert_eq!(header_prop("header:List-Id", &h), Value::Null);
        assert_eq!(header_prop("header:List-Id:all", &h), json!([]));
    }
}
