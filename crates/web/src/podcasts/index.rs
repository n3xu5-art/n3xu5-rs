//! Our own copy of the public list of shows (PODCASTS.md §3), as a small SQLite file for search.
//!
//! [`build`] makes it from the file that Podcast Index publishes (`n3x podcasts index`), in a
//! container with no network, no keys and no database of ours. [`Index`] reads it in the server.
//!
//! **Both files hold what strangers wrote.** They are opened read-only, with SQLite's own advice for
//! files that are not trusted (sqlite.org/security.html), every text gets a limit, and a word that a
//! member searches for can't be a command for FTS5.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use n3xu5_podcast::{notes::plain, web_address};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};

/// A file whose content nobody vouches for: nothing in its schema may run a function with side
/// effects, a damaged page is an error, and it is never written, locked or mapped into memory.
async fn open_untrusted(path: &Path, connections: u32) -> sqlx::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .immutable(true)
        .pragma("trusted_schema", "OFF")
        .pragma("cell_size_check", "ON")
        .pragma("mmap_size", "0")
        .pragma("query_only", "ON");
    SqlitePoolOptions::new()
        .max_connections(connections)
        // Better no answer than a page that waits for others.
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(options)
        .await
}

const SCHEMA: &str = "
CREATE TABLE shows (
  place      INTEGER PRIMARY KEY, -- 1 is the show that most people hear; search looks at these first
  id         INTEGER NOT NULL UNIQUE,
  feed       TEXT NOT NULL UNIQUE,
  title      TEXT NOT NULL,
  author     TEXT NOT NULL,
  about      TEXT NOT NULL,
  language   TEXT NOT NULL,
  image      TEXT,
  guid       TEXT NOT NULL,
  explicit   INTEGER NOT NULL,
  newest     INTEGER NOT NULL,
  popularity INTEGER NOT NULL
);
CREATE VIRTUAL TABLE words USING fts5(title, author, about, content='shows', content_rowid='place',
  tokenize='unicode61 remove_diacritics 2');
";

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("the index: {0}")]
    Db(#[from] sqlx::Error),
    #[error("the index: {0}")]
    Io(#[from] std::io::Error),
    #[error("the source file is damaged, or not the file that we know: {0}")]
    Source(String),
    #[error("only {new} shows, and the old index has {old}: the old one stays")]
    Small { new: i64, old: i64 },
    #[error("less than {0} bytes would stay free on the disk")]
    Disk(u64),
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The size that the finished file may have.
    pub max_bytes: u64,
    /// What must stay free on the disk while this works.
    pub min_free: u64,
    /// Fewer shows than this are a mistake, also if there is no old index to compare with.
    pub min_shows: i64,
}

/// What a build did, for the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Built {
    pub shows: i64,
    pub bytes: u64,
    /// The file reached its size before the shows ended.
    pub full: bool,
}

/// Shows read and written at a time.
const BATCH: usize = 2000;

/// Makes the index `out` from the file `from`. The old `out` stays until the new one is complete, and
/// for good if the new one has less than half of its shows. `now`: seconds since 1970.
pub async fn build(from: &Path, out: &Path, limits: Limits, now: i64) -> Result<Built, BuildError> {
    let source = open_untrusted(from, 1).await?;
    examine(&source).await?;
    let new = out.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let done = fill(&source, &new, out, limits, now).await;
    source.close().await;
    match done {
        Ok(built) => {
            std::fs::rename(&new, out)?;
            Ok(built)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&new);
            Err(e)
        }
    }
}

/// Whole pages, and `podcasts` is an ordinary table: a view, a virtual table or a column that is
/// computed could be a program without an end.
async fn examine(source: &SqlitePool) -> Result<(), BuildError> {
    let bad = |e: sqlx::Error| BuildError::Source(e.to_string());
    let kind: Option<String> = sqlx::query_scalar(
        "SELECT sql FROM sqlite_schema WHERE name = 'podcasts' AND type = 'table'",
    )
    .fetch_optional(source)
    .await
    .map_err(bad)?;
    let sql = kind.ok_or_else(|| BuildError::Source("it has no table `podcasts`".into()))?;
    let computed: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pragma_table_xinfo('podcasts') WHERE hidden != 0")
            .fetch_one(source)
            .await
            .map_err(bad)?;
    // SQLite writes this beginning itself, in the same form for each ordinary table.
    if !sql.starts_with("CREATE TABLE ") || computed != 0 {
        return Err(BuildError::Source("`podcasts` is no ordinary table".into()));
    }
    let check: String = sqlx::query_scalar("PRAGMA quick_check(1)")
        .fetch_one(source)
        .await
        .map_err(bad)?;
    if check != "ok" {
        return Err(BuildError::Source(check));
    }
    Ok(())
}

async fn fill(
    source: &SqlitePool,
    new: &Path,
    old: &Path,
    limits: Limits,
    now: i64,
) -> Result<Built, BuildError> {
    let bad = |e: sqlx::Error| BuildError::Source(e.to_string());
    // The shows that most people hear, then the newest. A date that is still to come is a mistake or a
    // trick to be first, and counts as none. Three numbers for each of some millions of shows.
    let mut order: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT CAST(popularityScore AS INTEGER), CAST(newestItemPubdate AS INTEGER), id FROM podcasts
         WHERE NOT CAST(dead AS INTEGER) AND id IS NOT NULL",
    )
    .fetch_all(source)
    .await
    .map_err(bad)?;
    for (popularity, newest, _) in &mut order {
        *popularity = (*popularity).clamp(0, 30);
        if !(0..=now + 86_400).contains(newest) {
            *newest = 0;
        }
    }
    order.sort_unstable_by_key(|k| std::cmp::Reverse(*k));

    // Nobody reads this file until it is complete, so it needs no journal.
    let options = SqliteConnectOptions::new()
        .filename(new)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Off)
        .synchronous(SqliteSynchronous::Off);
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    sqlx::raw_sql(SCHEMA).execute(&db).await?;
    let (mut full, mut place) = (false, 0i64);
    let dir = new
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for batch in order.chunks(BATCH) {
        if crate::disk::available(dir).is_some_and(|free| free < limits.min_free) {
            return Err(BuildError::Disk(limits.min_free));
        }
        // Its indexes are put in order at the end, which takes up to as much room again as they have,
        // and gives some back. The size here is the most that the file will have.
        if size(&db).await? >= limits.max_bytes {
            full = true;
            break;
        }
        let ids: Vec<i64> = batch.iter().map(|(_, _, id)| *id).collect();
        let rows = sqlx::query(
            "SELECT id, CAST(substr(url, 1, 4096) AS BLOB) AS url, CAST(substr(title, 1, 2000) AS BLOB) AS title,
               CAST(substr(itunesAuthor, 1, 1000) AS BLOB) AS author, CAST(substr(description, 1, 4000) AS BLOB) AS about,
               CAST(substr(language, 1, 35) AS BLOB) AS language, CAST(substr(imageUrl, 1, 4096) AS BLOB) AS image,
               CAST(substr(podcastGuid, 1, 36) AS BLOB) AS guid, CAST(explicit AS INTEGER) = 1 AS explicit
             FROM podcasts WHERE id IN (SELECT value FROM json_each(?))",
        )
        .bind(serde_json::to_string(&ids).unwrap_or_default())
        .fetch_all(source)
        .await
        .map_err(bad)?;
        let mut found = HashMap::with_capacity(rows.len());
        for r in rows {
            found.insert(r.try_get::<i64, _>("id").map_err(bad)?, r);
        }
        let mut tx = db.begin().await?;
        for (popularity, newest, id) in batch {
            let Some(r) = found.remove(id) else { continue };
            let text = |c: &str| {
                let b: Option<Vec<u8>> = r.try_get(c).ok().flatten();
                String::from_utf8_lossy(&b.unwrap_or_default()).into_owned()
            };
            let (title, feed) = (plain(&text("title"), 300), web_address(&text("url")));
            let Some(feed) = feed.filter(|_| !title.is_empty()) else {
                continue;
            };
            let (author, about) = (plain(&text("author"), 200), plain(&text("about"), 300));
            let explicit: Option<bool> = r.try_get("explicit").ok().flatten();
            // Two rows can name one address after it is written in one way. The first one is in.
            let put = sqlx::query(
                "INSERT OR IGNORE INTO shows VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(place + 1)
            .bind(id)
            .bind(feed)
            .bind(&title)
            .bind(&author)
            .bind(&about)
            .bind(plain(&text("language"), 35).to_ascii_lowercase())
            .bind(web_address(&text("image")))
            .bind(plain(&text("guid"), 36))
            .bind(explicit.unwrap_or(false))
            .bind(newest)
            .bind(popularity)
            .execute(&mut *tx)
            .await?;
            if put.rows_affected() == 0 {
                continue;
            }
            place += 1;
            sqlx::query("INSERT INTO words(rowid, title, author, about) VALUES (?, ?, ?, ?)")
                .bind(place)
                .bind(title)
                .bind(author)
                .bind(about)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
    }
    sqlx::query("INSERT INTO words(words) VALUES ('optimize')")
        .execute(&db)
        .await?;
    let shows = count(&db).await?;
    // Data that is still only in the memory of the system would be lost with the power.
    db.close().await;
    std::fs::File::open(new)?.sync_all()?;
    let before = match open_untrusted(old, 1).await {
        Ok(o) => count(&o).await.unwrap_or(0),
        Err(_) => 0,
    };
    if shows < limits.min_shows.max(1) || shows < before / 2 {
        return Err(BuildError::Small {
            new: shows,
            old: before,
        });
    }
    let bytes = std::fs::metadata(new)?.len();
    Ok(Built { shows, bytes, full })
}

async fn count(db: &SqlitePool) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM shows")
        .fetch_one(db)
        .await
}

async fn size(db: &SqlitePool) -> sqlx::Result<u64> {
    let bytes: i64 = sqlx::query_scalar(
        "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
    )
    .fetch_one(db)
    .await?;
    Ok(bytes.unsigned_abs())
}

/// One show, as search gives it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct Show {
    pub id: i64,
    pub feed: String,
    pub title: String,
    pub author: String,
    pub about: String,
    pub language: String,
    pub image: Option<String>,
    pub guid: String,
    pub explicit: bool,
    /// The date of the newest episode, in seconds since 1970; 0 if nobody knows.
    pub newest: i64,
}

/// The words of a member as a question for FTS5: letters and digits only, each word in quotation
/// marks, so none is a command, and at most [`MOST_WORDS`] different ones. The last one can be the
/// start of a word, since it may still be on its way. `None`: no words.
fn question(words: &str) -> Option<String> {
    // Marks that stand on a letter (`é` in two parts) belong to its word, as they do for FTS5.
    let in_word = |c: char| c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c);
    let mut q: Vec<String> = Vec::new();
    for w in words.split(|c| !in_word(c)).filter(|w| !w.is_empty()) {
        let w: String = w.chars().take(60).collect::<String>().to_lowercase();
        if q.len() < MOST_WORDS && !q.contains(&w) {
            q.push(w);
        }
    }
    let last = q.last()?;
    // One or two letters are the start of too many words. In Chinese or Japanese they are a word.
    let start = last.chars().count() > 2 || last.chars().any(|c| c >= '\u{2e80}');
    let q: Vec<String> = q.iter().map(|w| format!("\"{w}\"")).collect();
    Some(q.join(" ") + if start { "*" } else { "" })
}

/// Each word costs time, however many shows have it.
const MOST_WORDS: usize = 8;

const COLUMNS: &str =
    "s.id, s.feed, s.title, s.author, s.about, s.language, s.image, s.guid, s.explicit, s.newest";

/// The index as the server reads it. A new file at the same path is taken at the next question.
pub struct Index {
    path: PathBuf,
    open: Mutex<Option<(Stamp, SqlitePool)>>,
}

/// Tells one file from the next: when it was written, and how long it is.
type Stamp = (SystemTime, u64);

impl Index {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            open: Mutex::new(None),
        }
    }

    /// `None` if there is no file yet, or it can't be read: then the page has no search, and the rest
    /// works.
    async fn db(&self) -> Option<SqlitePool> {
        let meta = std::fs::metadata(&self.path).ok()?;
        let stamp = (meta.modified().ok()?, meta.len());
        let held = |i: &Self| {
            i.open
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        };
        if let Some((_, db)) = held(self).filter(|(s, _)| *s == stamp) {
            return Some(db);
        }
        match open_untrusted(&self.path, 4).await {
            Ok(db) => {
                let mut open = self
                    .open
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *open = Some((stamp, db.clone()));
                Some(db)
            }
            Err(e) => {
                tracing::warn!(%e, "the index of podcasts can't be opened");
                None
            }
        }
    }

    pub async fn is_there(&self) -> bool {
        self.db().await.is_some()
    }

    /// The best shows for these words: first those with all of them in the title, then in the title
    /// and the author, then with the description. In each group, the very title comes first, then what
    /// most people hear, then what is still alive.
    ///
    /// A word that is everywhere has hundreds of thousands of shows, and the first [`CANDIDATES`] of
    /// each group by `place` are looked at. So there is no bm25 here: it counts each word in all shows.
    pub async fn search(
        &self,
        words: &str,
        hide_explicit: bool,
        page: u32,
        now: i64,
    ) -> sqlx::Result<Vec<Show>> {
        let (Some(q), Some(db)) = (question(words), self.db().await) else {
            return Ok(Vec::new());
        };
        if page > LAST_PAGE {
            return Ok(Vec::new());
        }
        let group = |n: u8| {
            format!(
                "SELECT * FROM (SELECT rowid AS place, {n} AS part FROM words WHERE words MATCH ?{n}
                 ORDER BY rowid LIMIT {CANDIDATES})"
            )
        };
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM
               (SELECT place, min(part) AS part FROM ({} UNION ALL {} UNION ALL {}) GROUP BY place) AS w
             JOIN shows s ON s.place = w.place
             WHERE NOT (?4 AND s.explicit)
             ORDER BY lower(s.title) = lower(?5) DESC, w.part, s.popularity DESC, s.newest > ?6 DESC,
               length(s.title), s.place
             LIMIT {PER_PAGE} OFFSET ?7",
            group(1),
            group(2),
            group(3)
        )))
        .bind(format!("{{title}} : ({q})"))
        .bind(format!("{{title author}} : ({q})"))
        .bind(q)
        .bind(hide_explicit)
        .bind(words.trim())
        .bind(now - 90 * 86_400)
        .bind(i64::from(page) * PER_PAGE)
        .fetch_all(&db)
        .await
    }

    pub async fn by_id(&self, id: i64) -> sqlx::Result<Option<Show>> {
        self.one(Some(id), None).await
    }

    /// The show with this address, in the form of `web_address`. An address that is not here can be
    /// secret (PODCASTS.md §4.1).
    pub async fn by_feed(&self, address: &str) -> sqlx::Result<Option<Show>> {
        self.one(None, Some(address)).await
    }

    async fn one(&self, id: Option<i64>, feed: Option<&str>) -> sqlx::Result<Option<Show>> {
        let Some(db) = self.db().await else {
            return Ok(None);
        };
        let sql = format!("SELECT {COLUMNS} FROM shows s WHERE s.id = ? OR s.feed = ?");
        sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .bind(feed)
            .fetch_optional(&db)
            .await
    }
}

/// How many shows of each group a search looks at.
const CANDIDATES: u32 = 2000;

/// The number of the last page of results, from 0.
const LAST_PAGE: u32 = 19;

/// Shows on one page of results.
pub const PER_PAGE: i64 = 30;

#[cfg(test)]
mod tests;
