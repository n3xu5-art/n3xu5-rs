//! Drive and group files in a bucket away from the server (`[files.remote]`, STORAGE.md). An upload
//! lands on the server's disk as it always did. The mover ([`run`]) seals it, copies it to the
//! bucket, reads it back, and only then deletes it here; [`open`] reads it from wherever it is.
//!
//! `remote_objects` says where each file is, and holds the only key to it. The triggers in 0050
//! destroy that key in the transaction that deletes a file or saves it anew, so nothing here or in
//! the handlers has to remember to; what is left is to hide the object ([`turn`]).

use std::path::PathBuf;
use std::time::Duration;

use axum::http::StatusCode;
use futures_util::TryStreamExt as _;
use n3xu5_store::remote::{Bucket, Name, PATIENCE, Remote};
use n3xu5_store::seal::ObjectKey;
use n3xu5_store::{ChunkStream, Key, Namespace, StoreError};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use sqlx::SqlitePool;

use crate::error::AppError;
use crate::purge::SweepError;
use crate::state::AppState;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteConfig {
    /// A TOML file with `endpoint`, `region`, `bucket`, `key_id` and `key`, and `read_only = true`
    /// for a copy of the server that may only read. Keep it outside `data_dir` and away from the
    /// other keys, so a backup or a test start never carries the right to change the bucket.
    pub key_file: PathBuf,
    /// Where files belong. `server` brings them all back, as far as the disk has room.
    #[serde(default)]
    pub home: Home,
    /// How long a file stays on the server before it moves: a document saved again and again then
    /// moves once. A nearly full disk doesn't wait.
    #[serde(default = "an_hour")]
    pub after_secs: u32,
    /// The most bytes of files to keep in the bucket, which someone pays for. 0: no limit. Padding (at
    /// most 3.2%) and what waits there to be deleted come on top.
    #[serde(default)]
    pub most_bytes: u64,
}

fn an_hour() -> u32 {
    3600
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Home {
    #[default]
    Remote,
    Server,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyFile {
    endpoint: String,
    region: String,
    bucket: String,
    key_id: String,
    key: String,
    #[serde(default)]
    read_only: bool,
}

/// The bucket `c` names. No error quotes the file, which holds the key.
pub fn connect(c: &RemoteConfig) -> Result<Remote, String> {
    let at = c.key_file.display();
    let text = std::fs::read_to_string(&c.key_file).map_err(|e| format!("{at}: {e}"))?;
    let k: KeyFile = toml::from_str(&text).map_err(|e| {
        let line = text[..e.span().map_or(0, |s| s.start)]
            .matches('\n')
            .count()
            + 1;
        format!("{at}: line {line} isn't what this file should have")
    })?;
    Remote::new(&Bucket {
        endpoint: k.endpoint,
        region: k.region,
        bucket: k.bucket,
        key_id: k.key_id,
        key: k.key,
        read_only: k.read_only,
        patience: PATIENCE,
    })
    .map_err(|e| format!("{at}: {e}"))
}

/// How many files are only in the bucket: a server without it must not start and call them missing.
pub async fn away(db: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM remote_objects WHERE state IN ('both', 'there')")
        .fetch_one(db)
        .await
}

// ── reading ───────────────────────────────────────────────────────────────────────────────

/// The size and the bytes of the file at `r2_key`, wherever it is. `None` only if there is no such
/// file: a bucket that doesn't answer is a 503.
pub async fn open(state: &AppState, r2_key: &str) -> Result<Option<(u64, ChunkStream)>, AppError> {
    let Ok(key) = Key::parse(r2_key) else {
        return Ok(None);
    };
    // Twice, since the mover may bring a file back between the two looks.
    for _ in 0..2 {
        if let Some(here) = state
            .store()
            .await
            .get_stream(Namespace::Files, &key)
            .await?
        {
            return Ok(Some(here));
        }
        let row: Option<(String, Vec<u8>, i64)> = sqlx::query_as(
            "SELECT name, sealed_key, size FROM remote_objects
              WHERE store_key = ? AND state IN ('both', 'there')",
        )
        .bind(r2_key)
        .fetch_optional(&state.db().await)
        .await?;
        if let Some((name, sealed, size)) = row {
            return match fetch(state, &name, &sealed, size).await {
                Ok(found) => Ok(Some((size as u64, found))),
                Err(e) => {
                    tracing::warn!(%e, "a file in the bucket can't be read");
                    Err(AppError::new(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "this file is safe, but its storage doesn't answer right now; please try again in a few minutes",
                    ))
                }
            };
        }
    }
    Ok(None)
}

/// How long the bucket may take to begin its answer. A member waits for it, so a clear answer soon is
/// better than the client's own patience.
const ANSWER: Duration = Duration::from_secs(20);

async fn fetch(
    state: &AppState,
    name: &str,
    sealed: &[u8],
    size: i64,
) -> Result<ChunkStream, StoreError> {
    let remote = state.0.remote.as_ref().ok_or(StoreError::Seal)?;
    let key: [u8; 32] = (state.0.seal.open(sealed, &aad(name)))
        .and_then(|k| k.try_into().ok())
        .ok_or(StoreError::Seal)?;
    let (name, key) = (Name::parse(name)?, ObjectKey::from_bytes(key));
    match tokio::time::timeout(ANSWER, remote.get(&name, &key, size as u64)).await {
        Ok(found) => {
            found?.ok_or_else(|| StoreError::InvalidKey("nothing there by that name".into()))
        }
        Err(_) => Err(StoreError::Quiet),
    }
}

/// Binds a file's sealed key to its name in the bucket.
fn aad(name: &str) -> Vec<u8> {
    format!("n3xu5 remote object key/{name}").into_bytes()
}

// ── moving ────────────────────────────────────────────────────────────────────────────────

/// The mover, for as long as the server runs. Nothing to do where there is no bucket, or where this
/// server may only read it.
pub async fn run(state: AppState) {
    let Some(remote) = &state.0.remote else {
        return;
    };
    if remote.read_only() {
        tracing::info!("the bucket's key file says read_only: no file moves, and none is hidden");
        return;
    }
    let mut wait = PAUSE;
    loop {
        let went_well = match turn(&state).await {
            Ok(done) => {
                if done != Done::default() {
                    tracing::info!("moved {} files; {} failed", done.moved, done.failed);
                }
                done.failed == 0
            }
            Err(e) => {
                tracing::warn!(%e, "moving files stopped");
                false
            }
        };
        wait = next_wait(wait, went_well);
        tokio::time::sleep(wait).await;
    }
}

const PAUSE: Duration = Duration::from_secs(60);
/// Each try can leave a copy in the bucket that is paid for until its rule deletes it, so what keeps
/// failing is tried less and less often.
const LONGEST_PAUSE: Duration = Duration::from_secs(2 * 3600);

fn next_wait(last: Duration, went_well: bool) -> Duration {
    match went_well {
        true => PAUSE,
        false => (last * 2).min(LONGEST_PAUSE),
    }
}

/// Failures of the bucket or the disk in a row that end a turn. One file's own fault never does.
const GIVE_UP: u32 = 3;
/// Files looked up at a time.
const BATCH: i64 = 200;

/// What a turn did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    pub moved: u64,
    /// Files and objects it had to leave as they were.
    pub failed: u64,
}

/// Finish what a stopped server left, hide what was deleted, and move every file whose time has
/// come. One at a time, and never two turns at once.
pub async fn turn(state: &AppState) -> Result<Done, SweepError> {
    let (Some(remote), Some(config)) = (&state.0.remote, &state.0.config.files.remote) else {
        return Ok(Done::default());
    };
    let db = state.db().await;
    let mut mover = Mover {
        state,
        remote,
        config,
        db: &db,
        done: Done::default(),
        in_a_row: 0,
    };
    mover.settle().await?;
    match config.home {
        Home::Remote => mover.out().await?,
        Home::Server => mover.back().await?,
    }
    mover.hide().await?;
    Ok(mover.done)
}

struct Mover<'a> {
    state: &'a AppState,
    remote: &'a Remote,
    config: &'a RemoteConfig,
    db: &'a SqlitePool,
    done: Done,
    in_a_row: u32,
}

impl Mover<'_> {
    /// Count how one file went. Ends the turn where the bucket or the disk is the trouble, and not
    /// that file: one bad file must not keep the others from moving.
    fn count(&mut self, what: &str, went: Result<bool, SweepError>) -> Result<(), SweepError> {
        let e = match went {
            Ok(moved) => {
                self.done.moved += u64::from(moved);
                self.in_a_row = 0;
                return Ok(());
            }
            Err(SweepError::Store(e)) => e,
            Err(e) => return Err(e),
        };
        self.done.failed += 1;
        self.in_a_row += u32::from(e.is_the_store());
        if self.in_a_row == GIVE_UP {
            return Err(e.into());
        }
        tracing::warn!(%e, "{what}");
        Ok(())
    }

    /// The files that were on their way when the last server stopped, or when the backup was made
    /// that this database comes from.
    async fn settle(&mut self) -> Result<(), SweepError> {
        let rows: Vec<(String, String, Vec<u8>, i64, bool)> = sqlx::query_as(
            "SELECT name, store_key, sealed_key, size, state = 'both' FROM remote_objects
              WHERE state IN ('copying', 'both')",
        )
        .fetch_all(self.db)
        .await?;
        for (name, store_key, sealed, size, checked) in rows {
            let went = self
                .settle_one(&name, &store_key, &sealed, size, checked)
                .await;
            self.count("a half-moved file stays as it is", went.map(|()| false))?;
        }
        Ok(())
    }

    async fn settle_one(
        &self,
        name: &str,
        store_key: &str,
        sealed: &[u8],
        size: i64,
        checked: bool,
    ) -> Result<(), SweepError> {
        let store = self.state.store().await;
        let here = store
            .head(Namespace::Files, &Key::parse(store_key)?)
            .await?;
        if here.is_some() && (!checked || self.config.home == Home::Server) {
            self.forget(name).await?;
            return Ok(());
        }
        if !checked {
            // Not here: this row may hold the only key to the only copy.
            digest(fetch(self.state, name, sealed, size).await?).await?;
            self.set(name, "copying", "both").await?;
        }
        self.leave(name, store_key).await
    }

    /// Whether the row was still in the state `from`, and now is in `to`.
    async fn set(&self, name: &str, from: &str, to: &str) -> Result<bool, sqlx::Error> {
        let r = sqlx::query("UPDATE remote_objects SET state = ? WHERE name = ? AND state = ?")
            .bind(to)
            .bind(name)
            .bind(from)
            .execute(self.db)
            .await?;
        Ok(r.rows_affected() > 0)
    }

    /// Hide what members deleted. Its key is destroyed already; the bucket's own rule deletes it.
    async fn hide(&mut self) -> Result<(), SweepError> {
        let gone: Vec<String> =
            sqlx::query_scalar("SELECT name FROM remote_objects WHERE state = 'gone'")
                .fetch_all(self.db)
                .await?;
        if gone.is_empty() {
            return Ok(());
        }
        for name in gone {
            let went = self.hide_one(&name).await;
            self.count("an object isn't hidden yet", went.map(|()| false))?;
        }
        // The write-ahead log keeps old pages, and the keys in them, until it starts afresh.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(self.db)
            .await?;
        Ok(())
    }

    async fn hide_one(&self, name: &str) -> Result<(), SweepError> {
        self.remote.hide(&Name::parse(name)?).await?;
        sqlx::query("DELETE FROM remote_objects WHERE name = ? AND state = 'gone'")
            .bind(name)
            .execute(self.db)
            .await?;
        Ok(())
    }

    /// Everything to the bucket, the oldest first.
    async fn out(&mut self) -> Result<(), SweepError> {
        let mut last = (i64::MIN, String::new());
        loop {
            self.hide().await?;
            let wait = match crate::disk::nearly_full(self.state) {
                true => 0,
                false => self.config.after_secs,
            };
            let files: Vec<(i64, String)> = sqlx::query_as(
                "SELECT at, r2_key FROM (SELECT uploaded_at AS at, r2_key FROM user_files
                               UNION ALL SELECT updated_at AS at, r2_key FROM group_files) f
                  WHERE (at, r2_key) > (?1, ?2) AND at <= unixepoch() - ?3
                    AND NOT EXISTS (SELECT 1 FROM remote_objects o WHERE o.store_key = f.r2_key)
                  ORDER BY at, r2_key LIMIT ?4",
            )
            .bind(last.0)
            .bind(&last.1)
            .bind(wait)
            .bind(BATCH)
            .fetch_all(self.db)
            .await?;
            let Some(end) = files.last().cloned() else {
                return Ok(());
            };
            last = end;
            for (_, store_key) in files {
                let went = match self.copy_out(&store_key).await {
                    Ok(None) => return Ok(()),
                    Ok(Some(moved)) => Ok(moved),
                    Err(e) => Err(e),
                };
                self.count("a file didn't move; it stays here", went)?;
            }
        }
    }

    /// One file to the bucket. `Some(false)` if it went meanwhile, `None` if the bucket has had all
    /// it may.
    async fn copy_out(&self, store_key: &str) -> Result<Option<bool>, SweepError> {
        let Ok(at) = Key::parse(store_key) else {
            return Ok(Some(false));
        };
        let store = self.state.store().await;
        let Some((size, here)) = store.get_stream(Namespace::Files, &at).await? else {
            return Ok(Some(false));
        };
        let most = self.config.most_bytes;
        let stored: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(size), 0) FROM remote_objects")
            .fetch_one(self.db)
            .await?;
        if most > 0 && (stored as u64).saturating_add(size) > most {
            tracing::info!(stored, most, "the bucket has all that most_bytes allows");
            return Ok(None);
        }
        let (name, key) = (Name::generate(), ObjectKey::generate());
        let sealed = (self.state.0.seal).seal(key.as_bytes(), &aad(name.as_str()));
        // Written before the first byte goes, so no stop leaves an object nobody knows of. Only for a
        // file that still is one: from here on, deleting it marks this row.
        let begun = sqlx::query(
            "INSERT INTO remote_objects (name, store_key, sealed_key, size) SELECT ?1, ?2, ?3, ?4
              WHERE EXISTS (SELECT 1 FROM user_files WHERE r2_key = ?2
                            UNION ALL SELECT 1 FROM group_files WHERE r2_key = ?2)
             ON CONFLICT DO NOTHING",
        )
        .bind(name.as_str())
        .bind(store_key)
        .bind(sealed)
        .bind(size as i64)
        .execute(self.db)
        .await?;
        if begun.rows_affected() == 0 {
            return Ok(Some(false));
        }
        let copied = async {
            self.remote.put(&name, &key, size, here).await?;
            let there = self.remote.get(&name, &key, size).await?;
            let here = store.get_stream(Namespace::Files, &at).await?;
            match (there, here) {
                (Some(there), Some((_, here))) => Ok(digest(there).await? == digest(here).await?),
                // Deleted while it was copied.
                (Some(_), None) => Ok(true),
                (None, _) => Ok(false),
            }
        }
        .await;
        let copied = match copied {
            Ok(true) => Ok(()),
            Ok(false) => Err(StoreError::Seal),
            Err(e) => Err(e),
        };
        if let Err(e) = copied {
            self.forget(name.as_str()).await?;
            return Err(e.into());
        }
        if !self.set(name.as_str(), "copying", "both").await? {
            return Ok(Some(false));
        }
        self.leave(name.as_str(), store_key).await?;
        Ok(Some(true))
    }

    /// The bucket's copy is checked: the one here goes.
    async fn leave(&self, name: &str, store_key: &str) -> Result<(), SweepError> {
        let store = self.state.store().await;
        store
            .delete(Namespace::Files, &Key::parse(store_key)?)
            .await?;
        self.set(name, "both", "there").await?;
        Ok(())
    }

    /// The bucket's copy isn't wanted, or isn't good. `true` if it was still a file's.
    async fn forget(&self, name: &str) -> Result<bool, sqlx::Error> {
        let r = sqlx::query(
            "UPDATE remote_objects SET state = 'gone', store_key = NULL, sealed_key = NULL
              WHERE name = ? AND state != 'gone'",
        )
        .bind(name)
        .execute(self.db)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    /// Everything back to the server, as far as the disk has room.
    async fn back(&mut self) -> Result<(), SweepError> {
        let mut last = String::new();
        loop {
            self.hide().await?;
            let files: Vec<(String, String, Vec<u8>, i64)> = sqlx::query_as(
                "SELECT name, store_key, sealed_key, size FROM remote_objects
                  WHERE state = 'there' AND name > ? ORDER BY name LIMIT ?",
            )
            .bind(&last)
            .bind(BATCH)
            .fetch_all(self.db)
            .await?;
            let Some(end) = files.last() else {
                return Ok(());
            };
            last.clone_from(&end.0);
            for (name, store_key, sealed, size) in files {
                let Ok(_room) = crate::disk::reserve(self.state, size as u64) else {
                    return Ok(());
                };
                let went = self.copy_back(&name, &store_key, &sealed, size).await;
                self.count(
                    "a file didn't come back; it stays in the bucket",
                    went.map(|()| true),
                )?;
            }
        }
    }

    /// The seal checks each piece as it comes, and the store syncs the file before it has its name.
    async fn copy_back(
        &self,
        name: &str,
        store_key: &str,
        sealed: &[u8],
        size: i64,
    ) -> Result<(), SweepError> {
        let store = self.state.store().await;
        let at = Key::parse(store_key)?;
        let mut there = fetch(self.state, name, sealed, size).await?;
        let mut up = store.begin(Namespace::Files, &at).await?;
        while let Some(piece) = there.try_next().await? {
            up.write(piece).await?;
        }
        up.finish().await?;
        if !self.forget(name).await? {
            // The member deleted it while it came back.
            store.delete(Namespace::Files, &at).await?;
        }
        Ok(())
    }
}

async fn digest(bytes: ChunkStream) -> Result<[u8; 32], StoreError> {
    let all = bytes
        .try_fold(Sha256::new(), async |mut all, piece| {
            all.update(&piece);
            Ok(all)
        })
        .await?;
    Ok(all.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_keeps_failing_is_tried_less_and_less_often() {
        let mut wait = PAUSE;
        let mut tries = 0;
        let mut day = Duration::ZERO;
        while day < Duration::from_secs(24 * 3600) {
            wait = next_wait(wait, false);
            day += wait;
            tries += 1;
        }
        assert_eq!(wait, LONGEST_PAUSE);
        assert!(tries < 20, "{tries} in a day");
        assert_eq!(next_wait(wait, true), PAUSE);
    }
}
