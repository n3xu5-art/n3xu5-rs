//! Database rows the reference returns as JSON verbatim (`SELECT …` → `json(rows.results)`).
//! Field names, types and nullability follow the baseline schema (`crates/db`). SQLite has
//! no boolean, so flags like `read` stay integers (0/1) on the wire.

use serde::{Deserialize, Serialize};

/// An `events` row (`SELECT * FROM events`). Times are unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: i64,
    pub project: String,
    pub title: String,
    pub descr: String,
    pub location: String,
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    /// `public` or `crew`.
    pub visibility: String,
    pub chat_url: String,
    pub uid: String,
    pub created_by: i64,
    pub created_at: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub parent_id: Option<i64>,
    pub duration_minutes: Option<i64>,
    pub recurrence: Option<String>,
}

/// A `projects` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub created_at: i64,
}

/// `SELECT handle, stance, rsvp FROM event_actions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventAction {
    pub handle: String,
    pub stance: Option<String>,
    pub rsvp: Option<String>,
}

/// `SELECT cs.*, u.handle FROM calendar_shares cs JOIN users u …`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarShare {
    pub id: i64,
    pub event_id: i64,
    pub shared_by: i64,
    pub shared_with: i64,
    pub created_at: i64,
    pub handle: String,
}

/// `SELECT slug, title, format, bytes, updated_at, published FROM user_pages`. `slug` is `""` for
/// the home page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserPage {
    pub slug: String,
    pub title: String,
    pub format: String,
    pub bytes: i64,
    pub updated_at: i64,
    /// n3xu5d only: 1 when anyone can read the page. The reference sends none (its pages are
    /// all public), so it reads as `None` there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<i64>,
}

/// `SELECT id, enc_meta, size, received_at, read FROM mail_objects`. `enc_meta` is
/// ASCII-armored PGP; the body lives in the object store (binary PGP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailItem {
    pub id: i64,
    pub enc_meta: String,
    pub size: i64,
    pub received_at: i64,
    pub read: i64,
}

/// `SELECT id, token, subject, status, contact, updated_at FROM tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketSummary {
    pub id: i64,
    pub token: String,
    pub subject: String,
    /// `open` · `in_progress` · `resolved` · `closed`.
    pub status: String,
    pub contact: String,
    pub updated_at: i64,
}

/// `SELECT id, entry_date, description, direction, amount_usd, currency, amount_native, created_by FROM financials_ledger`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub id: i64,
    pub entry_date: String,
    pub description: String,
    /// `in` or `out`.
    pub direction: String,
    pub amount_usd: f64,
    pub currency: String,
    pub amount_native: Option<f64>,
    pub created_by: Option<i64>,
}

/// `SELECT id, body, created_at, read FROM messages` (the public contact form).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestMessage {
    pub id: i64,
    pub body: String,
    pub created_at: i64,
    pub read: i64,
}

/// `SELECT id, author_handle, created_at FROM board_posts`. Bodies are fetched separately (encrypted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardPostMeta {
    pub id: i64,
    pub author_handle: String,
    pub created_at: i64,
}

/// `SELECT scope, level FROM grants`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub scope: String,
    /// `read` · `write` · `manage`.
    pub level: String,
}
