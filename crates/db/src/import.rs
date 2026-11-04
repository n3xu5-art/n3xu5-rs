//! RS-50: import the reference's database (a `wrangler d1 export` dump) into a fresh n3xu5d
//! database, once, at the cutover.
//!
//! Rather than parse SQL, SQLite reads the dump itself: it's loaded whole into a staging
//! database, then each table both schemas have is copied over using only the columns both have.
//! Columns n3xu5d added get their defaults; columns only the reference had (the old session
//! labels) are dropped and reported. Tables only the reference had (chat, SAVUG) are skipped and
//! reported. Transient tables are skipped on purpose: sessions, sign-in challenges and OIDC codes
//! and tokens die at the cutover, as their secrets are regenerated (RS-51).

use std::path::Path;

use sqlx::Row;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

/// Never copied, whatever the dump holds.
pub const TRANSIENT: &[&str] = &[
    "sessions",
    "pgp_challenges",
    "sso_tickets",
    "oidc_codes",
    "oidc_tokens",
];

/// What an import did, table by table.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Rows copied, by table.
    pub copied: Vec<(String, i64)>,
    /// In the dump but not in n3xu5d's schema (or transient), so not copied.
    pub skipped_tables: Vec<String>,
    /// `(table, column)` the dump had and n3xu5d doesn't, so dropped.
    pub dropped_columns: Vec<(String, String)>,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{0} already holds members: an import only goes into a fresh database")]
    NotEmpty(String),
    #[error("staging file {0} already exists: remove it or pick another target")]
    StagingExists(String),
    #[error("the dump didn't load: {0}")]
    BadDump(sqlx::Error),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Import `dump` (the text of a `wrangler d1 export`) into the database at `target`, creating it
/// with every migration if it doesn't exist. Refuses a target that already has members.
pub async fn import_d1(target: &Path, dump: &str) -> Result<Report, ImportError> {
    let staging = target.with_extension("import-staging.db");
    if staging.exists() {
        return Err(ImportError::StagingExists(staging.display().to_string()));
    }
    let result = run(target, &staging, dump).await;
    let _ = std::fs::remove_file(&staging);
    result
}

async fn run(target: &Path, staging: &Path, dump: &str) -> Result<Report, ImportError> {
    let main = crate::open_file(target).await?;
    let members: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&main)
        .await?;
    if members > 0 {
        return Err(ImportError::NotEmpty(target.display().to_string()));
    }

    // The dump, loaded as-is into its own database.
    let stage = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(staging)
                .create_if_missing(true),
        )
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(dump))
        .execute(&stage)
        .await
        .map_err(ImportError::BadDump)?;
    stage.close().await;

    let mut conn = main.acquire().await?;
    let staging_path = staging
        .to_str()
        .ok_or_else(|| sqlx::Error::Protocol("staging path isn't UTF-8".into()))?;
    sqlx::query("ATTACH DATABASE ? AS ref")
        .bind(staging_path)
        .execute(&mut *conn)
        .await?;

    let mut report = Report::default();
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM ref.sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_cf_%' AND name != 'd1_migrations' ORDER BY name",
    )
    .fetch_all(&mut *conn)
    .await?;
    let columns = |schema: &'static str| {
        move |t: String| {
            sqlx::query_scalar::<_, String>("SELECT name FROM pragma_table_info(?1, ?2)")
                .bind(t)
                .bind(schema)
        }
    };

    sqlx::query("BEGIN").execute(&mut *conn).await?;
    sqlx::query("PRAGMA defer_foreign_keys = ON")
        .execute(&mut *conn)
        .await?;
    let outcome: Result<(), sqlx::Error> = async {
        for t in &tables {
            let ours = columns("main")(t.clone()).fetch_all(&mut *conn).await?;
            if ours.is_empty() || TRANSIENT.contains(&t.as_str()) {
                report.skipped_tables.push(t.clone());
                continue;
            }
            let theirs = columns("ref")(t.clone()).fetch_all(&mut *conn).await?;
            let common: Vec<&String> = theirs.iter().filter(|c| ours.contains(c)).collect();
            for c in theirs.iter().filter(|c| !ours.contains(c)) {
                report.dropped_columns.push((t.clone(), c.clone()));
            }
            let list = common
                .iter()
                .map(|c| ident(c))
                .collect::<Vec<_>>()
                .join(", ");
            // The target is fresh, so any rows here came from our migrations' seeds (default
            // projects, groups); the dump holds the reference's own copy of them, as it is now.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM main.{}",
                ident(t)
            )))
            .execute(&mut *conn)
            .await?;
            let sql = format!(
                "INSERT INTO main.{t} ({list}) SELECT {list} FROM ref.{t}",
                t = ident(t)
            );
            let n = sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut *conn)
                .await?
                .rows_affected();
            report.copied.push((t.clone(), n as i64));
        }
        // Autoincrement counters, so new rows never reuse an imported id.
        let has_seq: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM ref.sqlite_master WHERE name = 'sqlite_sequence'",
        )
        .fetch_one(&mut *conn)
        .await?;
        if has_seq > 0 {
            let seqs = sqlx::query("SELECT name, seq FROM ref.sqlite_sequence")
                .fetch_all(&mut *conn)
                .await?;
            for row in seqs {
                let name: String = row.try_get("name")?;
                let seq: i64 = row.try_get("seq")?;
                if !report.copied.iter().any(|(t, _)| *t == name) {
                    continue;
                }
                sqlx::query("DELETE FROM main.sqlite_sequence WHERE name = ?")
                    .bind(&name)
                    .execute(&mut *conn)
                    .await?;
                sqlx::query("INSERT INTO main.sqlite_sequence (name, seq) VALUES (?, ?)")
                    .bind(&name)
                    .bind(seq)
                    .execute(&mut *conn)
                    .await?;
            }
        }
        Ok(())
    }
    .await;
    match outcome {
        // Deferred foreign keys are checked here: a dangling reference fails the whole import.
        Ok(()) => {
            sqlx::query("COMMIT").execute(&mut *conn).await?;
        }
        Err(e) => {
            let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
            return Err(e.into());
        }
    }
    sqlx::query("DETACH DATABASE ref")
        .execute(&mut *conn)
        .await?;
    let check: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut *conn)
        .await?;
    if check != "ok" {
        return Err(sqlx::Error::Protocol(format!("integrity check after import: {check}")).into());
    }
    Ok(report)
}
