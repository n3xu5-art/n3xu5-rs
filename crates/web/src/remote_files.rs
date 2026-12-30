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
use n3xu5_store::remote::{Bucket, Name, Remote};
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
    /// The most bytes of files to keep in the bucket, which someone pays for. 0: no limit.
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

/// The bucket `c` names. The error never quotes the file, which holds the key.
pub fn connect(c: &RemoteConfig) -> Result<Remote, String> {
    let at = c.key_file.display();
    let text = std::fs::read_to_string(&c.key_file).map_err(|e| format!("{at}: {e}"))?;
    let k: KeyFile = toml::from_str(&text).map_err(|e| format!("{at}: {}", e.message()))?;
    Remote::new(&Bucket {
        endpoint: k.endpoint,
        region: k.region,
        bucket: k.bucket,
        key_id: k.key_id,
        key: k.key,
        read_only: k.read_only,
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
    remote
        .get(
            &Name::parse(name)?,
            &ObjectKey::from_bytes(key),
            size as u64,
        )
        .await?
        .ok_or_else(|| StoreError::InvalidKey("nothing at that name in the bucket".into()))
}

/// Binds a file's sealed key to its name in the bucket.
fn aad(name: &str) -> Vec<u8> {
    format!("n3xu5 remote object key/{name}").into_bytes()
}

// ── moving ────────────────────────────────────────────────────────────────────────────────

/// The mover, for as long as the server runs. Nothing to do where there is no bucket, or where this
/// server may only read it.
pub async fn run(state: AppState) {
    if state.0.remote.as_ref().is_none_or(Remote::read_only) {
        return;
    }
    loop {
        let wait = match turn(&state).await {
            Ok(0) => 60,
            Ok(n) => {
                tracing::info!("moved {n} files");
                60
            }
            Err(e) => {
                tracing::warn!(%e, "moving files stopped; trying again in five minutes");
                300
            }
        };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

/// Failures in a row that end a turn: one file may be the problem, three are the bucket or the disk.
const GIVE_UP: u32 = 3;
/// Files looked up at a time.
const BATCH: i64 = 200;

/// Finish what a stopped server left, hide what was deleted, and move every file whose time has
/// come. One at a time, and never two turns at once. Returns how many moved.
pub async fn turn(state: &AppState) -> Result<u64, SweepError> {
    let (Some(remote), Some(config)) = (&state.0.remote, &state.0.config.files.remote) else {
        return Ok(0);
    };
    let db = state.db().await;
    let mover = Mover {
        state,
        remote,
        config,
        db: &db,
    };
    // Nobody is copying now, so what says so was cut off; the file is still here.
    sqlx::query(
        "UPDATE remote_objects SET state = 'gone', store_key = NULL, sealed_key = NULL
          WHERE state = 'copying'",
    )
    .execute(&db)
    .await?;
    let both: Vec<(String, String)> =
        sqlx::query_as("SELECT name, store_key FROM remote_objects WHERE state = 'both'")
            .fetch_all(&db)
            .await?;
    for (name, store_key) in both {
        mover.leave(&name, &store_key).await?;
    }
    mover.hide().await?;
    match config.home {
        Home::Remote => mover.out().await,
        Home::Server => mover.back().await,
    }
}

struct Mover<'a> {
    state: &'a AppState,
    remote: &'a Remote,
    config: &'a RemoteConfig,
    db: &'a SqlitePool,
}

impl Mover<'_> {
    /// Hide what members deleted. Its key is destroyed already; the bucket's own rule deletes it.
    async fn hide(&self) -> Result<(), SweepError> {
        let gone: Vec<String> =
            sqlx::query_scalar("SELECT name FROM remote_objects WHERE state = 'gone'")
                .fetch_all(self.db)
                .await?;
        for name in gone {
            self.remote.hide(&Name::parse(&name)?).await?;
            sqlx::query("DELETE FROM remote_objects WHERE name = ? AND state = 'gone'")
                .bind(&name)
                .execute(self.db)
                .await?;
        }
        Ok(())
    }

    /// Everything to the bucket, the oldest first.
    async fn out(&self) -> Result<u64, SweepError> {
        let (mut moved, mut failed, mut last) = (0, 0, (i64::MIN, String::new()));
        loop {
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
                return Ok(moved);
            };
            last = end;
            for (_, store_key) in files {
                match self.copy_out(&store_key).await {
                    Ok(Some(true)) => (moved, failed) = (moved + 1, 0),
                    Ok(Some(false)) => failed = 0,
                    Ok(None) => return Ok(moved),
                    Err(e) => {
                        failed += 1;
                        if failed == GIVE_UP {
                            return Err(e);
                        }
                        tracing::warn!(%e, "a file didn't move; it stays here");
                    }
                }
                self.hide().await?;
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
                            UNION ALL SELECT 1 FROM group_files WHERE r2_key = ?2)",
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
        let kept = sqlx::query(
            "UPDATE remote_objects SET state = 'both' WHERE name = ? AND state = 'copying'",
        )
        .bind(name.as_str())
        .execute(self.db)
        .await?;
        if kept.rows_affected() == 0 {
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
        sqlx::query("UPDATE remote_objects SET state = 'there' WHERE name = ? AND state = 'both'")
            .bind(name)
            .execute(self.db)
            .await?;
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
    async fn back(&self) -> Result<u64, SweepError> {
        let (mut moved, mut failed, mut last) = (0, 0, String::new());
        loop {
            let files: Vec<(String, String, Vec<u8>, i64)> = sqlx::query_as(
                "SELECT name, store_key, sealed_key, size FROM remote_objects
                  WHERE state = 'there' AND name > ? ORDER BY name LIMIT ?",
            )
            .bind(&last)
            .bind(BATCH)
            .fetch_all(self.db)
            .await?;
            let Some(end) = files.last() else {
                return Ok(moved);
            };
            last.clone_from(&end.0);
            for (name, store_key, sealed, size) in files {
                let Ok(_room) = crate::disk::reserve(self.state, size as u64) else {
                    return Ok(moved);
                };
                match self.copy_back(&name, &store_key, &sealed, size).await {
                    Ok(()) => (moved, failed) = (moved + 1, 0),
                    Err(e) => {
                        failed += 1;
                        if failed == GIVE_UP {
                            return Err(e);
                        }
                        tracing::warn!(%e, "a file didn't come back; it stays in the bucket");
                    }
                }
                self.hide().await?;
            }
        }
    }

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
        let mut sent = Sha256::new();
        while let Some(piece) = there.try_next().await? {
            sent.update(&piece);
            up.write(piece).await?;
        }
        up.finish().await?;
        let here = store.get_stream(Namespace::Files, &at).await?;
        // `None`: deleted this moment, and `forget` finds that too.
        if let Some((_, here)) = here
            && digest(here).await? != <[u8; 32]>::from(sent.finalize())
        {
            store.delete(Namespace::Files, &at).await?;
            return Err(StoreError::Seal.into());
        }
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
