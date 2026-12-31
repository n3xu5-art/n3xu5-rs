//! n3xu5-db — SQLite via sqlx: pool setup and the migrations (baseline plus one per feature).
//! Queries live next to their handlers in `n3xu5-web`.
//!
//! The baseline in `migrations/0001_baseline.sql` is generated from the pinned reference
//! schema by `scripts/build-baseline.mjs`; don't hand-edit it.

pub mod import;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{ConnectOptions, SqlitePool, migrate::Migrator};

/// The workspace baseline schema (RS-11).
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Open a fresh in-memory database with foreign keys enforced and the baseline applied.
pub async fn open_memory() -> sqlx::Result<SqlitePool> {
    open_memory_with(&MIGRATOR).await
}

/// [`open_memory`] with another schema: a site on `n3xu5-site` passes its own migrations.
pub async fn open_memory_with(migrator: &Migrator) -> sqlx::Result<SqlitePool> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let name = format!("/n3xu5-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let options = SqliteConnectOptions::new()
        .filename(name)
        .vfs("memdb")
        .create_if_missing(true)
        .foreign_keys(true);
    // The database lives only as long as something is connected to it. sqlx closes the pool's
    // connection when a request is broken off in the middle of a question, and also when it is old.
    // So one more connection stays open as long as the pool, and does nothing.
    let stays = Mutex::new(options.connect().await?);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .after_connect(move |_, _| {
            let _ = &stays;
            Box::pin(async { Ok(()) })
        })
        .connect_with(options)
        .await?;
    migrator.run(&pool).await?;
    Ok(pool)
}

/// Open (creating if needed) the database file at `path`, with foreign keys enforced, WAL
/// journaling, and the baseline applied. What is deleted is overwritten (`secure_delete`): SQLite
/// otherwise leaves it readable in the file, and in a cold copy of it, until the space is reused.
pub async fn open_file(path: &std::path::Path) -> sqlx::Result<SqlitePool> {
    open_file_with(path, &MIGRATOR).await
}

/// [`open_file`] with another schema: a site on `n3xu5-site` passes its own migrations.
pub async fn open_file_with(
    path: &std::path::Path,
    migrator: &Migrator,
) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .pragma("secure_delete", "ON")
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
    let pool = SqlitePoolOptions::new().connect_with(options).await?;
    migrator.run(&pool).await?;
    Ok(pool)
}

/// An existing database, read-only: never created, never migrated, never written. For `n3x`
/// commands that only read, where a mistyped path must fail rather than answer from a new empty
/// file (review of #68: `upstream orphans` said "0 account(s)" for a path that didn't exist).
/// Run it as the database's owner (in the container, `docker exec`): opened by another user while
/// the server is stopped, SQLite may create `-wal` and `-shm` files that user owns.
pub async fn open_read_only(path: &std::path::Path) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .read_only(true);
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
}

/// An existing database for an `n3x` command that changes rows: never created, never migrated
/// (the command and the server come from one image, so the schema is already the server's),
/// foreign keys on so deletes cascade as the server's do. Run it as the database's owner.
pub async fn open_existing(path: &std::path::Path) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .pragma("secure_delete", "ON")
        .foreign_keys(true);
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
}

/// A consistent copy of a live database for backups: `VACUUM INTO` while the server keeps
/// running, then `PRAGMA integrity_check` on the copy. Never migrates (a backup taken by a newer
/// `n3x` must not change the schema), never creates `src`, and refuses an existing `out`.
/// Returns the number of applied migrations recorded in the copy, so a restore can tell which
/// build it needs.
pub async fn snapshot(src: &std::path::Path, out: &std::path::Path) -> sqlx::Result<i64> {
    if out.exists() {
        return Err(sqlx::Error::Protocol(format!(
            "{} already exists",
            out.display()
        )));
    }
    let open = |path: &std::path::Path, create: bool| {
        SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(create)
            .foreign_keys(true)
    };
    let one = |o| SqlitePoolOptions::new().max_connections(1).connect_with(o);
    let live = one(open(src, false)).await?;
    let target = out
        .to_str()
        .ok_or_else(|| sqlx::Error::Protocol("output path isn't UTF-8".into()))?;
    sqlx::query("VACUUM INTO ?")
        .bind(target)
        .execute(&live)
        .await?;
    live.close().await;

    let copy = one(open(out, false)).await?;
    let check: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&copy)
        .await?;
    if check != "ok" {
        return Err(sqlx::Error::Protocol(format!("integrity check: {check}")));
    }
    let applied: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&copy)
        .await?;
    copy.close().await;
    Ok(applied)
}
