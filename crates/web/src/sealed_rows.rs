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
