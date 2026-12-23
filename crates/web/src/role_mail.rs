//! Mail to the co-op's role addresses (`docs/design/ROLE-MAILBOXES.md`): abuse@, security@,
//! webmaster@ and postmaster@ on the email domain, as `[mail_bridge] role_addresses` lists them.
//!
//! - **In:** `email-gate` asks `/internal/mail/rcpt` as for any address; for a role address the
//!   answer is `{"role": "<address>"}` instead of a member. It then POSTs the message's text,
//!   signed like every bridge request, to `/internal/mail/role`. Attachments are never sent, only
//!   counted.
//! - **Not encrypted.** Role mail is addressed to the co-op, not to a member, and admins (and
//!   Claude, through `/mcp` with the `inbox` scope) read it on the server. That's the trade
//!   Nova chose on 2026-12-23. It's kept for `role_mail_days` (90 by default), then swept.
//! - **Out:** [`list`] and [`get`], for the MCP tools. Links in what they return are defanged
//!   (`hxxps://example[.]org`), because abuse reports can point at material nobody should open
//!   by accident (the same care `alerts.rs` takes).

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::AppError;
use crate::mail_bridge::{email_domain, signed_body};
use crate::state::AppState;
use crate::util::json;

use crate::mail_bridge::ROLE_PATH as PATH;
/// Longest text part kept; a longer one is cut there with a note.
const MAX_TEXT: usize = 256 * 1024;
const MAX_SUBJECT: usize = 998;
const MAX_SENDER: usize = 320;

/// `address` as a role address on the email domain, lower-cased, or `None`.
pub(crate) fn role_address(state: &AppState, address: &str) -> Option<String> {
    let cfg = state.0.config.mail_bridge.as_ref()?;
    let (local, domain) = address.trim().rsplit_once('@')?;
    let ours = email_domain(state)?;
    if !ours.eq_ignore_ascii_case(domain) {
        return None;
    }
    cfg.role_addresses
        .iter()
        .any(|r| r.eq_ignore_ascii_case(local))
        .then(|| {
            format!(
                "{}@{}",
                local.to_ascii_lowercase(),
                ours.to_ascii_lowercase()
            )
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleDelivery {
    /// `role/<uuid v4>`, made by `email-gate`; a second delivery with it is a duplicate.
    key: String,
    to: String,
    from: String,
    subject: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    auth: String,
    text: String,
    #[serde(default)]
    attachments: i64,
}

pub(crate) async fn receive(
    State(state): State<AppState>,
    req: Request,
) -> Result<Response, AppError> {
    let body = signed_body(&state, req, PATH).await?;
    store(&state, &body).await
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn one_line(s: &str, max: usize) -> String {
    clip(
        &s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>(),
        max,
    )
}

async fn store(state: &AppState, body: &Bytes) -> Result<Response, AppError> {
    let bad = |m: &'static str| Err(AppError::new(StatusCode::BAD_REQUEST, m));
    let Ok(d) = serde_json::from_slice::<RoleDelivery>(body) else {
        return bad("body: {key, to, from, subject, text}");
    };
    let key_ok = d.key.strip_prefix("role/").is_some_and(|suffix| {
        uuid::Uuid::parse_str(suffix)
            .is_ok_and(|u| u.get_version_num() == 4 && u.hyphenated().to_string() == suffix)
    });
    if !key_ok {
        return bad("key: role/<uuid v4>");
    }
    let Some(address) = role_address(state, &d.to) else {
        return Err(AppError::new(StatusCode::NOT_FOUND, "not a role address"));
    };
    let mut text = clip(&d.text, MAX_TEXT);
    if text.len() < d.text.len() {
        text.push_str("\n\n[cut: the message was longer than 256 KiB]");
    }
    let db = state.db().await;
    let done = sqlx::query(
        "INSERT OR IGNORE INTO role_mail
           (msg_key, address, sender, subject, sent_at, received_at, auth, body, attachments)
         VALUES (?, ?, ?, ?, ?, unixepoch(), ?, ?, ?)",
    )
    .bind(&d.key)
    .bind(&address)
    .bind(one_line(&d.from, MAX_SENDER))
    .bind(one_line(&d.subject, MAX_SUBJECT))
    .bind(one_line(&d.date, 100))
    .bind(one_line(&d.auth, 200))
    .bind(&text)
    .bind(d.attachments.clamp(0, 1000))
    .execute(&db)
    .await?;
    let answer = if done.rows_affected() == 0 {
        "{\"ok\":true,\"duplicate\":true}"
    } else {
        "{\"ok\":true}"
    };
    Ok(json(StatusCode::OK, answer.to_string()))
}

/// Delete role mail older than `[mail_bridge] role_mail_days`. `n3xu5d` calls it hourly.
pub async fn purge(state: &AppState) -> Result<u64, sqlx::Error> {
    let Some(cfg) = state.0.config.mail_bridge.as_ref() else {
        return Ok(0);
    };
    let db = state.db().await;
    Ok(
        sqlx::query("DELETE FROM role_mail WHERE received_at < unixepoch() - ? * 86400")
            .bind(cfg.role_mail_days.max(1))
            .execute(&db)
            .await?
            .rows_affected(),
    )
}

/// Links made unclickable: `https://` → `hxxps://`, and every `.` in what follows → `[.]`
/// up to the next space. Plain text otherwise as sent.
pub fn defang(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut rest = s;
    loop {
        let lower = rest.to_ascii_lowercase();
        let next = ["https://", "http://", "ftp://", "www."]
            .iter()
            .filter_map(|p| lower.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i);
        let Some((i, prefix)) = next else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i]);
        let link_end = rest[i..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .map_or(rest.len(), |e| i + e);
        let link = &rest[i..link_end];
        let (scheme, tail) = match prefix {
            "www." => ("", link),
            p => (&link[..p.len()], &link[p.len()..]),
        };
        out.push_str(&scheme.replacen("tt", "xx", 1).replacen("TT", "XX", 1));
        out.push_str(&tail.replace('.', "[.]"));
        rest = &rest[link_end..];
    }
}

/// One message as the MCP tools show it.
#[derive(sqlx::FromRow)]
pub struct RoleMail {
    pub id: i64,
    pub address: String,
    pub sender: String,
    pub subject: String,
    pub sent_at: String,
    pub received_at: i64,
    pub auth: String,
    pub body: String,
    pub attachments: i64,
}

/// Newest first, at most `limit`; only `address`'s when given, only after `before` (an id) when
/// given, for paging.
pub async fn list(
    db: &SqlitePool,
    address: Option<&str>,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<RoleMail>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, address, sender, subject, sent_at, received_at, auth,
                substr(body, 1, 300) AS body, attachments
           FROM role_mail
          WHERE (?1 IS NULL OR address = ?1) AND (?2 IS NULL OR id < ?2)
          ORDER BY id DESC LIMIT ?3",
    )
    .bind(address.map(str::to_ascii_lowercase))
    .bind(before)
    .bind(limit.clamp(1, 100))
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64) -> Result<Option<RoleMail>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, address, sender, subject, sent_at, received_at, auth, body, attachments
           FROM role_mail WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}

#[cfg(test)]
mod tests {
    use super::defang;

    #[test]
    fn links_lose_their_scheme_and_dots() {
        assert_eq!(
            defang("see https://bad.example.org/x.html now"),
            "see hxxps://bad[.]example[.]org/x[.]html now"
        );
        assert_eq!(defang("HTTP://A.B"), "HXXP://A[.]B");
        assert_eq!(defang("www.example.org."), "www[.]example[.]org[.]");
        assert_eq!(defang("no links. at all."), "no links. at all.");
        assert_eq!(defang("a <http://x.y>"), "a <hxxp://x[.]y>");
    }
}
