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
