//! n3xu5-db — SQLite via sqlx: pool setup and the migrations (baseline plus one per feature).
//! Queries live next to their handlers in `n3xu5-web`.
//!
//! The baseline in `migrations/0001_baseline.sql` is generated from the pinned reference
//! schema by `scripts/build-baseline.mjs`; don't hand-edit it.

use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{SqlitePool, migrate::Migrator};

/// The workspace baseline schema (RS-11).
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Open a fresh in-memory database with foreign keys enforced and the baseline applied.
pub async fn open_memory() -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
    // The database lives only as long as its one connection: sqlx's default idle timeout
    // (10 min) and max lifetime (30 min) would close it and silently start an empty one.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .min_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(options)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

/// Open (creating if needed) the database file at `path`, with foreign keys enforced, WAL
/// journaling, and the baseline applied.
pub async fn open_file(path: &std::path::Path) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
    let pool = SqlitePoolOptions::new().connect_with(options).await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}
