//! Sweeping rows that have expired (audit 2026-11-11, §7.2). Every table here is looked up with
//! an `expires_at > unixepoch()` filter, so an expired row is already treated exactly like a
//! missing one; deleting it only frees space (and, for `sessions`, the `client_key` that
//! `KEYS.md` promises goes with the session). `n3xu5d` calls this once at start and then hourly.
//!
//! Deliberately not here: `invites` and `sso_tickets` are records with their own lifecycle, and
//! `key_rotations` is read without an expiry filter.

use n3xu5_store::{Key, Namespace, Store, StoreError};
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
        "DELETE FROM upstream_logins WHERE expires_at < unixepoch()",
        "DELETE FROM email_codes WHERE expires_at < unixepoch()",
        "DELETE FROM recovery_tokens WHERE expires_at < unixepoch()",
        // An hour's grace, as `oidc::token` keeps: a used code replayed inside it still finds
        // its row and revokes what it issued.
        "DELETE FROM oidc_codes WHERE expires_at < unixepoch() - 3600",
        "DELETE FROM oidc_tokens WHERE expires_at < unixepoch() - 3600",
        "DELETE FROM oidc_refresh WHERE expires_at < unixepoch()",
        "DELETE FROM media_invites WHERE expires_at < unixepoch()",
        "DELETE FROM account_finishes WHERE expires_at < unixepoch()",
    ] {
        gone += sqlx::query(statement)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    }
    tx.commit().await?;
    // Accounts an invitation made that nobody can open any more: no password, no session, and on
    // nobody's Jellyfin, from where a new link would come (MEDIA-LINKS.md §10). An hour old, so
    // not one being made. Not a banned or held one: those records are for people to end.
    gone += sqlx::query(
        "DELETE FROM users WHERE unfinished = 1 AND disabled = 0 AND created_at < unixepoch() - 3600
            AND NOT EXISTS (SELECT 1 FROM content_holds h WHERE h.user_id = users.id)
            AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.user_id = users.id)
            AND NOT EXISTS (SELECT 1 FROM media_people p WHERE p.user_id = users.id)",
    )
    .execute(db)
    .await?
    .rows_affected();
    Ok(gone)
}

// How long an unnamed site blob is kept before the sweep takes it
// (`limits.retention.site_blob_grace_secs`): a draft names its blobs before they're uploaded
// (MEMBER-SITES.md §5.1), so this is only a margin.
//
// How long a reader's upload that no note names is kept
// (`limits.retention.unclaimed_upload_hours`; RS-137, MEMBER-SITES.md §7), so a draft link
// can't park files.

/// Most stored objects one sweep deletes; the rest wait for the next hour.
const SITE_SWEEP_BATCH: i64 = 1000;

/// Why a site sweep stopped. What it did before that stays done.
#[derive(Debug, thiserror::Error)]
pub enum SweepError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("store: {0}")]
    Store(#[from] StoreError),
}

/// Member sites' storage (RS-119, MEMBER-SITES.md §7): drop the blobs no version of their site
/// names any more, then delete from the store every object whose row is gone (`site_gone`,
/// filled by 0033's triggers, cascades included), and first drop uploads no note claimed in a
/// day. Returns how many objects went.
///
/// A blob's store key is new for every row (`keys::site_blob`), so an object deleted here is
/// never one a later upload of the same bytes wrote. An object is deleted before its
/// `site_gone` row, so a failure leaves the row for the next sweep, never an orphan.
pub async fn sweep_sites(
    db: &SqlitePool,
    store: &Store,
    keep: &crate::limits::Retention,
) -> Result<u64, SweepError> {
    sqlx::query(
        "DELETE FROM site_blobs
          WHERE created_at < unixepoch() - ?
            AND NOT EXISTS (SELECT 1 FROM site_files f
                              JOIN site_versions v ON v.id = f.version_id
                             WHERE v.site_id = site_blobs.site_id
                               AND f.sha256 = site_blobs.sha256)",
    )
    .bind(keep.site_blob_grace_secs)
    .execute(db)
    .await?;

    // Uploads no note claimed within a day; the `site_uploads_gone` trigger queues their objects.
    sqlx::query("DELETE FROM site_uploads WHERE note_id IS NULL AND received_at < unixepoch() - ?")
        .bind(keep.unclaimed_upload_hours.saturating_mul(3600))
        .execute(db)
        .await?;

    let gone: Vec<String> =
        sqlx::query_scalar("SELECT store_key FROM site_gone ORDER BY gone_at LIMIT ?")
            .bind(SITE_SWEEP_BATCH)
            .fetch_all(db)
            .await?;
    let mut deleted = 0;
    for store_key in gone {
        // A key that can't be parsed was never written, so there is nothing to delete.
        if let Ok(key) = Key::parse(&store_key) {
            store.delete(Namespace::Sites, &key).await?;
            deleted += 1;
        }
        sqlx::query("DELETE FROM site_gone WHERE store_key = ?")
            .bind(&store_key)
            .execute(db)
            .await?;
    }
    Ok(deleted)
}
