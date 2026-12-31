//! Sweeping rows that have expired (audit 2026-11-11, §7.2). Every table here is looked up with
//! an `expires_at > unixepoch()` filter, so an expired row is already treated exactly like a
//! missing one; deleting it only frees space (and, for `sessions`, the `client_key` that
//! `KEYS.md` promises goes with the session). `n3xu5d` calls this once at start and then hourly.
//!
//! [`keep_less`] is the other half: rows that never expire by themselves but have done their job.
//! Whoever runs the server can read them, so they go (`docs/design/OPERATOR-BLIND.md`).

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
        "DELETE FROM key_rotations WHERE expires_at < unixepoch()",
        // From the reference; n3xu5d issues none.
        "DELETE FROM sso_tickets WHERE expires_at < unixepoch()",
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

/// Drop what no page shows any more and nothing needs: words, and who did what with whom. Returns
/// how many rows changed. One transaction.
pub async fn keep_less(
    db: &SqlitePool,
    keep: &crate::limits::Retention,
) -> Result<u64, sqlx::Error> {
    const DAY: i64 = 86_400;
    let mut tx = db.begin().await?;
    let mut changed = 0;
    for (statement, days) in [
        // A finished ticket and its messages (by cascade). Not one behind a safety event, which is
        // preserved, nor one whose report still slows a member: they may contest it. Nor a report of an
        // intimate image that nobody has decided on.
        (
            "DELETE FROM tickets WHERE status IN ('closed', 'resolved') AND updated_at < unixepoch() - ?
                AND NOT EXISTS (SELECT 1 FROM safety_events e WHERE e.ticket_id = tickets.id)
                AND NOT EXISTS (SELECT 1 FROM intimate_reports i
                                 WHERE i.ticket_id = tickets.id AND i.decision IS NULL)
                AND NOT EXISTS (SELECT 1 FROM report_targets r
                                 WHERE r.ticket_id = tickets.id AND r.decision = 'upheld')",
            keep.closed_ticket_days,
        ),
        (
            "DELETE FROM invites WHERE expires_at < unixepoch() - ?1
                OR (used_by IS NOT NULL AND created_at < unixepoch() - ?1)",
            keep.used_invite_days,
        ),
    ] {
        changed += sqlx::query(statement)
            .bind(days.saturating_mul(DAY))
            .execute(&mut *tx)
            .await?
            .rows_affected();
    }
    for statement in [
        // Deleted means deleted: these were hidden from everyone but a reader of the database.
        "UPDATE forum_posts SET body = '' WHERE body != '' AND (deleted_at IS NOT NULL
            OR thread_id IN (SELECT id FROM forum_threads WHERE deleted_at IS NOT NULL))",
        "UPDATE forum_threads SET title = '' WHERE title != '' AND deleted_at IS NOT NULL",
        // Only an unfinished guest needs to be known by who asked them in (`apps::watch`).
        "UPDATE users SET invited_by = NULL WHERE invited_by IS NOT NULL AND unfinished = 0",
        // The Monday (UTC) its week began: enough to find accounts nobody uses. Which evenings
        // someone is here isn't n3xu5's to keep.
        "UPDATE users SET last_sign_in = last_sign_in - (last_sign_in - 345600) % 604800
          WHERE (last_sign_in - 345600) % 604800 != 0",
        "DELETE FROM admin_log WHERE at <= unixepoch() - 31536000",
        // Notices of half a year ago. The last one about a thing that is still hidden stays: without it, its
        // owner would get the same notice again.
        "DELETE FROM notices WHERE at <= unixepoch() - 180 * 86400
            AND NOT (id = (SELECT MAX(id) FROM notices n WHERE n.user_id = notices.user_id
                              AND n.slug = notices.slug AND n.path = notices.path)
                     AND EXISTS (SELECT 1 FROM to_tell t WHERE t.user_id = notices.user_id
                              AND t.slug = notices.slug AND t.path = notices.path))",
        // What a report named that led to nothing, if its owner may hear of it. The report's own row, only times, stays for the count.
        "DELETE FROM intimate_items WHERE ticket_id IN (SELECT ticket_id FROM intimate_reports r
          WHERE r.decision = 'kept' AND NOT r.quiet AND NOT EXISTS (SELECT 1 FROM tickets t WHERE t.id = r.ticket_id))",
        "DELETE FROM quiet_names WHERE ticket_id IN (SELECT ticket_id FROM intimate_reports WHERE NOT quiet)",
        "DELETE FROM media_usage WHERE month < strftime('%Y-%m', 'now', 'start of month', '-1 month')",
        "DELETE FROM storage_usage WHERE month < strftime('%Y-%m', 'now', 'start of month', '-1 month')",
    ] {
        changed += sqlx::query(statement)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    }
    tx.commit().await?;
    Ok(changed)
}

// How long an unnamed site blob is kept before the sweep takes it
// (`limits.retention.site_blob_grace_secs`): a draft names its blobs before they're uploaded
// (MEMBER-SITES.md §5.1), so this is only a margin.
//
// How long a reader's upload that no note names is kept
// (`limits.retention.unclaimed_upload_hours`; RS-137, MEMBER-SITES.md §7), so a draft link
// can't park files.

/// What uploads and unsent letters left on the disk when the last server stopped. Only at start,
/// before any request: later these belong to uploads still running. Returns how many files went.
pub async fn after_a_restart(state: &crate::state::AppState) -> Result<u64, StoreError> {
    let objects = state.0.config.data_dir.join("objects");
    let mut gone = tokio::task::spawn_blocking(move || Store::clear_unfinished(&objects))
        .await
        .map_err(std::io::Error::other)
        .flatten()
        .map_err(StoreError::from)?;
    let store = state.store().await;
    for (key, _) in store.list(Namespace::Stash, "").await? {
        store.delete(Namespace::Stash, &key).await?;
        gone += 1;
    }
    Ok(gone)
}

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
