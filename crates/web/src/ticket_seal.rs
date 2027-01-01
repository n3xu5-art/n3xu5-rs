//! Support tickets and reports, sealed as they arrive (`docs/design/OPERATOR-BLIND.md` §3).
//!
//! Each ticket has a key of its own. Its words, subject and contact are sealed with it, and it is
//! kept twice: under the ticket's private link, of which the database has only a hash, and
//! encrypted to each admin's mail key and the admins' spare key. So whoever wrote it reads it with
//! the link, an admin reads it in their own browser, and a disk or a backup shows no words. The
//! server sees them as they arrive, and again when the link is used, since both work without
//! JavaScript.
//!
//! **Nothing is sealed until a spare key has been tried** (`apps::spare_key`): with one admin, one
//! lost passphrase would otherwise lose every open ticket.

use n3xu5_auth::sealed::SealKey;
use n3xu5_pgp::{Cert, Format, Payload, encrypt};
use sha2::Digest as _;
use sqlx::{SqliteConnection, SqlitePool};

use crate::error::AppError;
use crate::session::{Session, sha256_hex};
use crate::util::{b64u, unb64u};

const LINK: &[u8] = b"n3xu5 ticket key";
const HEAD: &[u8] = b"n3xu5 ticket head";
const MESSAGE: &[u8] = b"n3xu5 ticket message";

/// The keys a new ticket is sealed to.
pub struct Readers {
    certs: Vec<Cert>,
    /// How many admins can open it.
    pub admins: usize,
    /// Admins who can't: they have no encryption keys yet.
    pub without: usize,
    pub tried_at: i64,
}

/// Who reads new tickets, or `None` while they aren't sealed: no spare key has been tried.
pub async fn readers(db: &SqlitePool) -> Result<Option<Readers>, AppError> {
    let spare: Option<(String, i64)> = sqlx::query_as(
        "SELECT pubkey, tested_at FROM ticket_spare_keys WHERE tested_at IS NOT NULL ORDER BY id DESC LIMIT 1",
    )
    .fetch_optional(db)
    .await?;
    let Some((spare, tried_at)) = spare else {
        return Ok(None);
    };
    let keys: Vec<Option<String>> =
        sqlx::query_scalar("SELECT data_pubkey FROM users WHERE role = 'admin' AND disabled = 0")
            .fetch_all(db)
            .await?;
    let usable = |k: &str| {
        Cert::from_armored(k)
            .ok()
            .filter(|c| c.can_encrypt(crate::util::now_secs() as i64))
    };
    let Some(spare) = usable(&spare) else {
        // It opened something when it was tried, so this is a damaged row. A report has to get
        // through whatever happens to it.
        tracing::error!("the tickets' spare key can't be read; new tickets aren't sealed");
        return Ok(None);
    };
    let mut certs: Vec<Cert> = keys.iter().filter_map(|k| usable(k.as_deref()?)).collect();
    let admins = certs.len();
    certs.push(spare);
    Ok(Some(Readers {
        certs,
        admins,
        without: keys.len() - admins,
        tried_at,
    }))
}

/// The key a private link makes. The link is 32 random bytes, so one hash is enough.
fn link_key(token: &str) -> SealKey {
    let mut h = sha2::Sha256::new();
    h.update(b"n3xu5 ticket link v1");
    h.update(token.as_bytes());
    SealKey::from_bytes(&h.finalize().into())
}

/// What the database has of a sealed ticket's link.
fn link_name(token: &str) -> String {
    format!("sealed:{}", sha256_hex(token))
}

/// What someone sends to start a ticket.
pub struct New<'a> {
    pub subject: &'a str,
    /// The subject is one of n3xu5's own (a report's kind), so it stays readable in the queue.
    pub ours: bool,
    pub contact: &'a str,
    pub body: &'a str,
}

/// A ticket just stored.
pub struct Made {
    pub id: i64,
    pub token: String,
    pub sealed: bool,
}

impl Made {
    /// What whoever wrote it has to know about the link.
    pub fn keep_it(&self) -> &'static str {
        if self.sealed {
            "Bookmark this link. What you wrote is sealed, so it's the only way back to it, signed in or not, and nobody can give it to you again:"
        } else {
            "Bookmark this link — it's the only way back to this thread if you're not logged in:"
        }
    }
}

/// Store a new ticket.
pub async fn create(
    db: &SqlitePool,
    from: Option<&Session>,
    new: New<'_>,
) -> Result<Made, AppError> {
    let readers = readers(db).await?;
    let mut tx = db.begin().await?;
    let made = create_in(&mut tx, readers, from, new).await?;
    tx.commit().await?;
    Ok(made)
}

/// [`create`], as part of a transaction, for what must be stored with its ticket or not at all.
pub async fn create_in(
    tx: &mut SqliteConnection,
    readers: Option<Readers>,
    from: Option<&Session>,
    new: New<'_>,
) -> Result<Made, AppError> {
    let token = crate::idp::new_token();
    let new = New {
        body: &crate::apps::file_links::without_keys(new.body),
        ..new
    };
    let sealed = match readers {
        None => None,
        Some(r) => {
            let raw = SealKey::generate_bytes();
            let now = crate::util::now_secs() as i64;
            let certs: Vec<&Cert> = r.certs.iter().collect();
            let to_admins = encrypt(&certs, Payload::Text(&b64u(&raw)), Format::Armored, now)
                .map_err(|_| {
                    AppError::new(
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                        "sealing failed",
                    )
                })?;
            let key = SealKey::from_bytes(&raw);
            let head = serde_json::json!({ "subject": new.subject, "contact": new.contact });
            Some((
                b64u(&link_key(&token).seal(&raw, LINK)),
                String::from_utf8(to_admins).expect("armor is ASCII"),
                b64u(&key.seal(head.to_string().as_bytes(), HEAD)),
                b64u(&key.seal(new.body.as_bytes(), MESSAGE)),
            ))
        }
    };
    let (name, contact, subject, body) = match &sealed {
        Some((.., body)) => (
            link_name(&token),
            "",
            if new.ours { new.subject } else { "" },
            body.as_str(),
        ),
        None => (token.clone(), new.contact, new.subject, new.body),
    };
    let (key_link, key_admins, head) = match &sealed {
        Some((l, a, h, _)) => (Some(l), Some(a), Some(h)),
        None => (None, None, None),
    };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO tickets (token, user_id, contact, subject, key_link, key_admins, head)
         VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(name)
    .bind(from.map(|s| s.user_id.0))
    .bind(contact)
    .bind(subject)
    .bind(key_link)
    .bind(key_admins)
    .bind(head)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO ticket_messages (ticket_id, author, body) VALUES (?, ?, ?)")
        .bind(id)
        .bind(from.map_or("guest", |s| s.handle.as_str()))
        .bind(body)
        .execute(&mut *tx)
        .await?;
    Ok(Made {
        id,
        token,
        sealed: sealed.is_some(),
    })
}

/// A ticket opened with its private link.
pub struct ByLink {
    pub id: i64,
    pub user_id: Option<i64>,
    pub subject: String,
    pub status: String,
    key: Option<SealKey>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    user_id: Option<i64>,
    subject: String,
    status: String,
    key_link: Option<String>,
    head: Option<String>,
}

/// The ticket this link opens, if any.
pub async fn by_link(db: &SqlitePool, token: &str) -> Result<Option<ByLink>, AppError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, user_id, subject, status, key_link, head FROM tickets
          WHERE (token = ?1 AND key_link IS NULL) OR (token = ?2 AND key_link IS NOT NULL)",
    )
    .bind(token)
    .bind(link_name(token))
    .fetch_optional(db)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let (mut subject, mut key) = (row.subject, None);
    if let Some(wrapped) = &row.key_link {
        let k = open(&link_key(token), wrapped, LINK)
            .and_then(|raw| Some(SealKey::from_bytes(&raw.try_into().ok()?)))
            .ok_or_else(broken)?;
        let head = open(&k, row.head.as_deref().unwrap_or(""), HEAD).ok_or_else(broken)?;
        let head: serde_json::Value = serde_json::from_slice(&head).map_err(|_| broken())?;
        subject = head["subject"].as_str().unwrap_or("").to_string();
        key = Some(k);
    }
    Ok(Some(ByLink {
        id: row.id,
        user_id: row.user_id,
        subject,
        status: row.status,
        key,
    }))
}

impl ByLink {
    pub fn sealed(&self) -> bool {
        self.key.is_some()
    }

    /// A stored message's words. One that doesn't open doesn't take the others with it: an older
    /// build, after a rollback, would have stored a reply unsealed.
    pub fn read(&self, body: &str) -> String {
        match &self.key {
            None => body.to_string(),
            Some(k) => open(k, body, MESSAGE)
                .and_then(|b| String::from_utf8(b).ok())
                .unwrap_or_else(|| "[this message can't be opened]".into()),
        }
    }

    /// Words as this ticket stores them.
    pub fn write(&self, words: &str) -> String {
        match &self.key {
            None => words.to_string(),
            Some(k) => b64u(&k.seal(words.as_bytes(), MESSAGE)),
        }
    }
}

fn open(key: &SealKey, sealed: &str, label: &[u8]) -> Option<Vec<u8>> {
    key.open(&unb64u(sealed).ok()?, label)
}

fn broken() -> AppError {
    AppError::new(
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        "this ticket can't be opened: what is stored of it is damaged",
    )
}

/// Whether an admin's browser sent something shaped like a sealed message, of at most `max`
/// characters of words. The server can't open it to check more.
pub fn looks_sealed(s: &str, max: usize) -> bool {
    // A version byte, a nonce and a tag around at least one byte; UTF-8 is at most 4 a character.
    unb64u(s).is_ok_and(|b| b[..].first() == Some(&2) && (30..=29 + 4 * max).contains(&b.len()))
}
