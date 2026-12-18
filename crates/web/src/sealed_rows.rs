//! D-44: every sealed secret moves to the current format (`n3xu5_auth::sealed`), once, at startup.
//!
//! The rows are `user_factors.secret_sealed` for TOTP seeds and email-code addresses, each bound
//! to `<method>:<user>:<factor>`. A legacy value is opened and sealed again in its row; a current
//! one is left alone; one that opens under neither format (another key, a damaged row) is left
//! as it is and counted. Only counts are logged, never a value or an id. The next deploy after
//! this one has run removes the legacy branch from `SealKey` and `chacha20poly1305` with it.

use n3xu5_auth::sealed::{Reseal, SealKey};
use sqlx::SqlitePool;

/// What one pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Resealed {
    pub rewritten: u64,
    pub current: u64,
    pub unopenable: u64,
}

impl Resealed {
    /// Rows were sealed and not one of them opens: the key file is almost certainly another
    /// server's or out of date, not every row damaged at once. Starting anyway would lock out
    /// every member with an authenticator app or email codes without a word (review of #67).
    pub fn wrong_key(&self) -> bool {
        self.unopenable > 0 && self.rewritten == 0 && self.current == 0
    }
}

fn aad(method: &str, user_id: i64, factor_id: i64) -> Option<Vec<u8>> {
    match method {
        "totp" => Some(crate::idp::totp_aad(user_id, factor_id)),
        "email_code" => Some(crate::email_code::aad(user_id, factor_id)),
        _ => None,
    }
}

pub async fn reseal_all(db: &SqlitePool, seal: &SealKey) -> Result<Resealed, sqlx::Error> {
    let rows: Vec<(i64, i64, String, Vec<u8>)> = sqlx::query_as(
        "SELECT id, user_id, method, secret_sealed FROM user_factors WHERE secret_sealed IS NOT NULL",
    )
    .fetch_all(db)
    .await?;
    let mut done = Resealed::default();
    for (id, user_id, method, sealed) in rows {
        let Some(aad) = aad(&method, user_id, id) else {
            done.unopenable += 1;
            continue;
        };
        match seal.reseal(&sealed, &aad) {
            Reseal::Current => done.current += 1,
            Reseal::Unopenable => done.unopenable += 1,
            Reseal::Rewritten(new) => {
                // Only if the row still holds what was read, so a factor changed meanwhile wins.
                let r = sqlx::query(
                    "UPDATE user_factors SET secret_sealed = ? WHERE id = ? AND secret_sealed = ?",
                )
                .bind(new)
                .bind(id)
                .bind(&sealed)
                .execute(db)
                .await?;
                done.rewritten += r.rows_affected();
            }
        }
    }
    // At info, as before: the deploy canary fails on any warn line, and one stray row must not
    // block every deploy. The hand test reads `unopenable` from this line; a wrong key stops the
    // start instead (`wrong_key`).
    if done.rewritten > 0 || done.unopenable > 0 {
        tracing::info!(
            rewritten = done.rewritten,
            current = done.current,
            unopenable = done.unopenable,
            "sealed secrets moved to the current format"
        );
    }
    Ok(done)
}

/// What [`check_key`] found for the instance sealing key.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyCheck {
    /// The fingerprint on record is this key's.
    Matches,
    /// Nothing on record yet: [`record_key`] stores it once the start has shown the key is good.
    Unrecorded,
    /// Another key's fingerprint is on record: the key file isn't the one this database has used.
    Mismatch,
}

/// Compares the sealing key with the fingerprint on record. Reads only.
pub async fn check_key(db: &SqlitePool, seal: &SealKey) -> Result<KeyCheck, sqlx::Error> {
    let stored: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT fingerprint FROM instance_keys WHERE purpose = 'seal'")
            .fetch_optional(db)
            .await?;
    Ok(match stored {
        None => KeyCheck::Unrecorded,
        Some(f) if f.as_slice() == seal.fingerprint().as_slice() => KeyCheck::Matches,
        Some(_) => KeyCheck::Mismatch,
    })
}

/// Records the key's fingerprint if none is, and only when the key has been shown to be this
/// database's: a sealed row opened (`opened`), or nothing yet depends on the key. Rows keyed under
/// its label key (upstream links, sign-ins in flight) can't be checked, since the subject they hash
/// isn't stored, so with those and nothing sealed the key is left unrecorded, and the first start
/// that opens a sealed row records it (second review of #67). Returns whether it recorded.
pub async fn record_key(
    db: &SqlitePool,
    seal: &SealKey,
    opened: bool,
) -> Result<bool, sqlx::Error> {
    if !opened {
        let keyed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM upstream_links) OR EXISTS (SELECT 1 FROM upstream_logins WHERE subject_key IS NOT NULL)",
        )
        .fetch_one(db)
        .await?;
        if keyed {
            tracing::info!(
                "sealing key not recorded yet: nothing sealed to check it against, and upstream \
                 links depend on it"
            );
            return Ok(false);
        }
    }
    let r = sqlx::query(
        "INSERT INTO instance_keys (purpose, fingerprint, first_seen) VALUES ('seal', ?, unixepoch())
         ON CONFLICT (purpose) DO NOTHING",
    )
    .bind(seal.fingerprint().as_slice())
    .execute(db)
    .await?;
    Ok(r.rows_affected() > 0)
}

/// Reads a sealing key file: 64 hex characters, surrounding whitespace ignored. The error names
/// the file and never its contents.
pub fn read_key_file(path: &std::path::Path) -> Result<SealKey, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let hex = text.trim();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{}: expected 64 hex characters", path.display()));
    }
    let mut key = [0u8; 32];
    for (i, k) in key.iter_mut().enumerate() {
        *k = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("checked hex");
    }
    Ok(SealKey::from_bytes(&key))
}

/// A key's fingerprint as people read and compare it: the first 16 hex characters. Public: it
/// opens nothing (`SealKey::fingerprint`).
#[must_use]
pub fn short_fingerprint(fingerprint: &[u8]) -> String {
    fingerprint
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `--key-lost`: which key is declared lost, so a wrong key file grabbed by mistake can't pass for
/// a lost one (second review of `n3x seal prune`). With a fingerprint on record, `recorded` is at
/// least its first 8 hex characters; with none, `recorded` is "none" and `expect` the exact number
/// of rows that would go.
#[derive(Debug, Clone)]
pub struct KeyLost {
    pub recorded: String,
    pub expect: Option<u64>,
}

/// What [`prune`] found, and with `apply`, removed. Counts and fingerprints only.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    /// Sealed factor rows that open with this key (kept).
    pub opened: u64,
    /// Sealed factor rows that open with neither format (removed with `apply`).
    pub unopenable: u64,
    /// Sealed rows of a method that seals nothing: never touched, counted so they aren't missed.
    pub other: u64,
    /// Rows removed (0 without `apply`).
    pub removed: u64,
    /// The fingerprint on record, short ([`short_fingerprint`]), if any.
    pub recorded: Option<String>,
    /// This key's fingerprint, short.
    pub this_key: String,
    /// The fingerprint row was removed (`key_lost` with `apply`).
    pub fingerprint_removed: bool,
}

/// Why [`prune`] refused. Nothing was changed.
#[derive(Debug, thiserror::Error)]
pub enum PruneError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error(
        "this key ({this}) isn't the one on record ({recorded}). Check every key file you have, \
         backups included, with `n3x seal fingerprint`; only if none is {recorded}, declare it \
         lost with --key-lost {recorded}"
    )]
    KeyMismatch { this: String, recorded: String },
    #[error(
        "none of the {0} sealed factors opens with this key, which looks like the wrong key file \
         rather than {0} damaged rows; if the key is truly lost, declare it with \
         --key-lost none --expect {0}"
    )]
    NothingOpens(u64),
    #[error(
        "--key-lost, but this key opens {0} sealed factors or matches the record: it isn't lost"
    )]
    NotLost(u64),
    #[error("--key-lost doesn't name the key on record: {0}")]
    LostUnconfirmed(String),
}

/// `n3x seal prune`: the factor rows (authenticator apps, email codes) whose sealed secret no key
/// opens. Without `apply` it only counts. It removes nothing while the key looks wrong rather than
/// lost: on a fingerprint mismatch, or when not one row opens, it refuses unless `key_lost` names
/// the key declared lost (its fingerprint on record, or with none on record, the exact count).
/// `key_lost` is refused when this key opens anything or matches the record. With `key_lost` the
/// fingerprint row goes too, so the next start records this key. Removing a factor removes its
/// pending email codes (`ON DELETE CASCADE`). The check and the removal run in one
/// `BEGIN IMMEDIATE` transaction, and each row goes only if it still holds what was read. Never
/// prints or logs a value or an id.
pub async fn prune(
    db: &SqlitePool,
    seal: &SealKey,
    key_lost: Option<&KeyLost>,
    apply: bool,
) -> Result<Pruned, PruneError> {
    let mut conn = db.acquire().await?;
    sqlx::query("BEGIN IMMEDIATE").execute(&mut *conn).await?;
    let result = prune_in(&mut conn, seal, key_lost, apply).await;
    if result.is_ok() && apply {
        sqlx::query("COMMIT").execute(&mut *conn).await?;
    } else {
        // Its own failure is ignored, so it never hides why prune stopped (SQLite may already
        // have rolled back, e.g. on a full disk).
        let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
    }
    result
}

async fn prune_in(
    conn: &mut sqlx::SqliteConnection,
    seal: &SealKey,
    key_lost: Option<&KeyLost>,
    apply: bool,
) -> Result<Pruned, PruneError> {
    let stored: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT fingerprint FROM instance_keys WHERE purpose = 'seal'")
            .fetch_optional(&mut *conn)
            .await?;
    let matches = stored.as_deref() == Some(seal.fingerprint().as_slice());
    let mut found = Pruned {
        recorded: stored.as_deref().map(short_fingerprint),
        this_key: short_fingerprint(seal.fingerprint()),
        ..Pruned::default()
    };
    let rows: Vec<(i64, i64, String, Vec<u8>)> = sqlx::query_as(
        "SELECT id, user_id, method, secret_sealed FROM user_factors WHERE secret_sealed IS NOT NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut gone = Vec::new();
    for (id, user_id, method, sealed) in rows {
        let Some(aad) = aad(&method, user_id, id) else {
            found.other += 1;
            continue;
        };
        match seal.reseal(&sealed, &aad) {
            Reseal::Current | Reseal::Rewritten(_) => found.opened += 1,
            Reseal::Unopenable => {
                found.unopenable += 1;
                gone.push((id, sealed));
            }
        }
    }
    match key_lost {
        Some(lost) => {
            if found.opened > 0 || matches {
                return Err(PruneError::NotLost(found.opened));
            }
            match &stored {
                Some(f) => {
                    let full: String = f.iter().map(|b| format!("{b:02x}")).collect();
                    let named = lost.recorded.to_ascii_lowercase();
                    if named.len() < 8 || !full.starts_with(&named) {
                        return Err(PruneError::LostUnconfirmed(format!(
                            "the key on record is {}; give at least its first 8 characters",
                            found.recorded.clone().unwrap_or_default()
                        )));
                    }
                }
                None => {
                    if lost.recorded != "none" || lost.expect != Some(found.unopenable) {
                        return Err(PruneError::LostUnconfirmed(format!(
                            "no key is on record; give --key-lost none --expect {}",
                            found.unopenable
                        )));
                    }
                }
            }
        }
        None => {
            if stored.is_some() && !matches {
                return Err(PruneError::KeyMismatch {
                    this: found.this_key.clone(),
                    recorded: found.recorded.clone().unwrap_or_default(),
                });
            }
            if found.opened == 0 && found.unopenable > 0 {
                return Err(PruneError::NothingOpens(found.unopenable));
            }
        }
    }
    if !apply {
        return Ok(found);
    }
    for (id, sealed) in &gone {
        let r = sqlx::query("DELETE FROM user_factors WHERE id = ? AND secret_sealed = ?")
            .bind(id)
            .bind(sealed)
            .execute(&mut *conn)
            .await?;
        found.removed += r.rows_affected();
    }
    if key_lost.is_some() {
        let r = sqlx::query("DELETE FROM instance_keys WHERE purpose = 'seal'")
            .execute(&mut *conn)
            .await?;
        found.fingerprint_removed = r.rows_affected() > 0;
    }
    Ok(found)
}
