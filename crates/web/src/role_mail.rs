//! Mail to the co-op's role addresses (`docs/design/ROLE-MAILBOXES.md`): abuse@, security@,
//! webmaster@ and postmaster@ on the email domain, as `[mail_bridge] role_addresses` lists them.
//!
//! - **In:** `email-gate` asks `/internal/mail/rcpt` as for any address; for a role address the
//!   answer is `{"role": "<address>"}` instead of a member. It then POSTs the message's text,
//!   signed like every bridge request, to `/internal/mail/role`. Attachments are never sent, only
//!   counted.
//! - **Not encrypted.** Role mail is addressed to the co-op, not to a member, and Claude reads it
//!   on the server for an admin, through `/mcp` with the `inbox` scope: that holds no key, so mail
//!   sealed as tickets are would be closed to it. That's the trade Nova chose on 2026-12-23. So it
//!   is kept briefly: `limits.retention.role_mail_days` (30), or `role_mail_opened_days` (7) once
//!   opened. Each reading is written in the admins' log (`/admin/log`).
//! - **Who reads:** only a holder of the group that the address belongs to (`role_holders`).
//! - **Out:** [`list`] and [`open`], for the MCP tools and for `/admin/inbox`. Links in what they return are defanged
//!   (`hxxps://example[.]org`), because abuse reports can point at material nobody should open
//!   by accident (the same care `alerts.rs` takes).

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use n3xu5_core::reserved;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::AppError;
use crate::mail_bridge::{email_domain, signed_body};
use crate::state::AppState;
use crate::util::json;

use crate::mail_bridge::ROLE_PATH as PATH;
/// Longest text part kept; a longer one is cut there with a note.
const MAX_TEXT: usize = 64 * 1024;
const MAX_SUBJECT: usize = 998;
const MAX_SENDER: usize = 320;

/// In `role_addresses`: each name of the list `[inbox …]` in `crates/core/reserved-names.txt`.
const ALL: &str = "*";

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
        .any(|r| r.eq_ignore_ascii_case(local) || (r == ALL && reserved::inbox(local).is_some()))
        .then(|| {
            format!(
                "{}@{}",
                local.to_ascii_lowercase(),
                ours.to_ascii_lowercase()
            )
        })
}

/// Whether the config names this address, and not only `*`. A member can have a reserved name from before, and with `*`
/// their mail stays theirs.
pub(crate) fn is_named(state: &AppState, role: &str) -> bool {
    let local = role.split('@').next().unwrap_or("");
    let named = state.0.config.mail_bridge.iter();
    named
        .flat_map(|b| &b.role_addresses)
        .any(|r| r.eq_ignore_ascii_case(local))
}

/// This address, if mail to it goes into an inbox that somebody holds.
pub(crate) async fn read_by_someone(
    state: &AppState,
    db: &SqlitePool,
    address: &str,
) -> Result<Option<String>, sqlx::Error> {
    let Some(role) = role_address(state, address) else {
        return Ok(None);
    };
    let held: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM role_holders WHERE grp = ?)")
        .bind(group(&role))
        .fetch_one(db)
        .await?;
    let ours = is_named(state, &role) || !was_a_member(db, &role).await?;
    Ok((held && ours).then_some(role))
}

/// The group that reads the mail to a role address.
fn group(role: &str) -> &'static str {
    let local = role.split('@').next().unwrap_or("");
    reserved::inbox(local).unwrap_or("general")
}

/// Whether this address is, or was, a person's: a member who is disabled now, or a deleted account. Mail to them comes
/// back to its sender, and does not go to the admins.
pub(crate) async fn was_a_member(db: &SqlitePool, role: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE handle = ?1 COLLATE NOCASE)
             OR EXISTS (SELECT 1 FROM deleted_handles WHERE handle = ?1 COLLATE NOCASE)
             OR EXISTS (SELECT 1 FROM crew_emails WHERE address = ?2 COLLATE NOCASE)",
    )
    .bind(role.split('@').next().unwrap_or(""))
    .bind(role)
    .fetch_one(db)
    .await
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
        text.push_str("\n\n[cut: the message was longer than 64 KiB]");
    }
    let db = state.db().await;
    let held: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(length(CAST(body AS BLOB)) + length(subject) + length(sender)), 0) FROM role_mail",
    )
    .fetch_one(&db)
    .await?;
    if held >= state.0.config.limits.mail.role_mail_total_bytes {
        tracing::error!("role mail is full; new mail to it is refused");
        return Err(AppError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "no room for more role mail",
        ));
    }
    let done = sqlx::query(
        "INSERT OR IGNORE INTO role_mail
           (msg_key, address, sender, subject, sent_at, received_at, auth, body, attachments, grp)
         VALUES (?, ?, ?, ?, ?, unixepoch(), ?, ?, ?, ?)",
    )
    .bind(&d.key)
    .bind(&address)
    .bind(one_line(&d.from, MAX_SENDER))
    .bind(one_line(&d.subject, MAX_SUBJECT))
    .bind(one_line(&d.date, 100))
    .bind(one_line(&d.auth, 200))
    .bind(&text)
    .bind(d.attachments.clamp(0, 1000))
    .bind(group(&address))
    .execute(&db)
    .await?;
    let answer = if done.rows_affected() == 0 {
        "{\"ok\":true,\"duplicate\":true}"
    } else {
        "{\"ok\":true}"
    };
    Ok(json(StatusCode::OK, answer.to_string()))
}

/// Delete role mail that has had its time. `n3xu5d` calls it at start and hourly, whether or not
/// role addresses are still on.
pub async fn purge(db: &SqlitePool, keep: &crate::limits::Retention) -> Result<u64, sqlx::Error> {
    let gone = sqlx::query(
        "DELETE FROM role_mail WHERE received_at < unixepoch() - ?1 * 86400
            OR opened_at < unixepoch() - ?2 * 86400",
    )
    .bind(keep.role_mail_days)
    .bind(keep.role_mail_opened_days)
    .execute(db)
    .await?;
    Ok(gone.rows_affected())
}

/// Links made unclickable: `https://` → `hxxps://`, and every `.` in what follows → `[.]`
/// up to the next space. Plain text otherwise as sent.
pub fn defang(s: &str) -> String {
    const STARTS: [&str; 4] = ["https://", "http://", "ftp://", "www."];
    let mut out = String::with_capacity(s.len() + 16);
    let mut rest = s;
    loop {
        // Looked for from each place on, never through the whole text again: a stranger's letter can
        // be nothing but links.
        let next = rest.char_indices().find_map(|(i, _)| {
            let here = &rest.as_bytes()[i..];
            let starts = |p: &&str| {
                here.len() >= p.len() && here[..p.len()].eq_ignore_ascii_case(p.as_bytes())
            };
            STARTS.into_iter().find(starts).map(|p| (i, p))
        });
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
    pub grp: String,
}

/// Who reads: a holder of a group (`role_holders`), on their own page or through their connector. Nobody else gets
/// anything, an admin neither.
#[derive(Debug, Clone, Copy)]
pub struct Reader {
    pub user: i64,
    pub connector: bool,
}

/// Newest first, at most `limit`; only `address`'s when given, only after `before` (an id) when
/// given, for paging.
pub async fn list(
    db: &SqlitePool,
    reader: Reader,
    address: Option<&str>,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<RoleMail>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, address, sender, subject, sent_at, received_at, auth,
                substr(body, 1, 300) AS body, attachments, grp
           FROM role_mail
          WHERE (?1 IS NULL OR address = ?1) AND (?2 IS NULL OR id < ?2)
            AND grp IN (SELECT h.grp FROM role_holders h WHERE h.user_id = ?4 AND h.connector >= ?5)
          ORDER BY id DESC LIMIT ?3",
    )
    .bind(address.map(str::to_ascii_lowercase))
    .bind(before)
    .bind(limit.clamp(1, 100))
    .bind(reader.user)
    .bind(reader.connector)
    .fetch_all(db)
    .await
}

/// One message, whole. From here on it has `role_mail_opened_days` left.
pub async fn open(
    db: &SqlitePool,
    reader: Reader,
    id: i64,
) -> Result<Option<RoleMail>, sqlx::Error> {
    sqlx::query_as(
        "UPDATE role_mail SET opened_at = COALESCE(opened_at, unixepoch()) WHERE id = ?1
            AND grp IN (SELECT h.grp FROM role_holders h WHERE h.user_id = ?2 AND h.connector >= ?3)
         RETURNING id, address, sender, subject, sent_at, received_at, auth, body, attachments, grp",
    )
    .bind(id)
    .bind(reader.user)
    .bind(reader.connector)
    .fetch_optional(db)
    .await
}

/// The groups of reserved names that have an inbox.
pub const GROUPS: [&str; 5] = ["general", "safety", "security", "law", "money"];

/// Who holds each inbox: the group, their handle, and if their connector reads it too.
pub async fn holders(db: &SqlitePool) -> Result<Vec<(String, String, bool)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT h.grp, u.handle, h.connector FROM role_holders h JOIN users u ON u.id = h.user_id
          ORDER BY h.grp, u.handle",
    )
    .fetch_all(db)
    .await
}

/// `n3x inbox hold` and `n3x inbox drop`: give or take one inbox. `connector`: `None` takes it. Answers whether
/// there is a member with this handle. The database writes the change in the admins' log.
pub async fn set_holder(
    db: &SqlitePool,
    handle: &str,
    group: &str,
    connector: Option<bool>,
) -> Result<bool, sqlx::Error> {
    let user: Option<i64> =
        // The inbox of a disabled account can be taken, and not given.
        sqlx::query_scalar("SELECT id FROM users WHERE handle = ?1 COLLATE NOCASE AND (disabled = 0 OR ?2)")
            .bind(handle)
            .bind(connector.is_none())
            .fetch_optional(db)
            .await?;
    let Some(user) = user else { return Ok(false) };
    let sql = match connector {
        Some(_) => {
            "INSERT INTO role_holders (user_id, grp, connector) VALUES (?1, ?2, ?3)
             ON CONFLICT (grp, user_id) DO UPDATE SET connector = ?3 WHERE connector != ?3"
        }
        None => "DELETE FROM role_holders WHERE user_id = ?1 AND grp = ?2 AND ?3 IS NULL",
    };
    sqlx::query(sql)
        .bind(user)
        .bind(group)
        .bind(connector)
        .execute(db)
        .await?;
    Ok(true)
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
        assert_eq!(defang("é ＷＷＷ. wWw.é.org"), "é ＷＷＷ. wWw[.]é[.]org");
    }

    #[test]
    fn a_letter_that_is_all_links_takes_no_time() {
        let many = "www.a ".repeat(200_000);
        let at = std::time::Instant::now();
        assert_eq!(defang(&many), many.replace('.', "[.]"));
        assert!(at.elapsed().as_secs() < 5);
    }
}
