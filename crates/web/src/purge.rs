//! Sweeping rows that have expired (audit 2026-11-11, §7.2). Every table here is looked up with
//! an `expires_at > unixepoch()` filter, so an expired row is already treated exactly like a
//! missing one; deleting it only frees space (and, for `sessions`, the `client_key` that
//! `KEYS.md` promises goes with the session). `n3xu5d` calls this once at start and then hourly.
//!
//! Deliberately not here: `invites` and `sso_tickets` are records with their own lifecycle, and
//! `key_rotations` is read without an expiry filter.

use sqlx::SqlitePool;

/// Delete every expired row and return how many went. One transaction, so a failure changes
/// nothing.
pub async fn purge_expired(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let mut tx = db.begin().await?;
    let mut gone = 0;
    for statement in [
        "DELETE FROM sessions WHERE expires_at < unixepoch()",
        "DELETE FROM idp_sessions WHERE expires_at < unixepoch()",
        "DELETE FROM pgp_challenges WHERE expires_at < unixepoch()",
        "DELETE FROM rp_logins WHERE expires_at < unixepoch()",
        "DELETE FROM email_codes WHERE expires_at < unixepoch()",
        "DELETE FROM recovery_tokens WHERE expires_at < unixepoch()",
        // An hour's grace, as `oidc::token` keeps: a used code replayed inside it still finds
        // its row and revokes what it issued.
        "DELETE FROM oidc_codes WHERE expires_at < unixepoch() - 3600",
        "DELETE FROM oidc_tokens WHERE expires_at < unixepoch() - 3600",
    ] {
        gone += sqlx::query(statement)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    }
    tx.commit().await?;
    Ok(gone)
}
