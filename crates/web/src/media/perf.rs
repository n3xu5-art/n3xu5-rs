//! How well a link is doing, so its owner can tell a slow Jellyfin from a slow connection
//! (`docs/design/MEDIA-PERF.md`).
//!
//! Kept by link, week and kind of request: how many, how long until the first byte came, and how
//! often a member's machine went quiet halfway. Never who asked, what for, or when in the week.
//! Only time spent waiting for the member's machine counts. A viewer who takes their time (a
//! player with enough for now, or a phone with one bar) is no fault of the link's.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::SqlitePool;

use super::lock;

/// A first byte later than this is felt.
const SLOW: Duration = Duration::from_secs(1);
/// Silence longer than this, halfway, is about what a player has saved up for on a thin line.
const QUIET: Duration = Duration::from_secs(2);

/// What a request is for, as far as is kept. `path` as [`super::proxy`] cleans it.
pub fn kind(path: &str) -> &'static str {
    let film = path.starts_with("/videos/") || path.starts_with("/audio/");
    if film && path.contains("/subtitles/") {
        "subtitles"
    } else if film && (path.contains("/hls1/") || path.contains("/hls/")) {
        "segment"
    } else if (film && !path.ends_with(".m3u8")) || path.ends_with("/download") {
        "file"
    } else if path.contains("/images/") {
        "picture"
    } else {
        "page"
    }
}

/// requests, ms to the first byte, slow ones, silences, ms of silence, failed
type Counts = [i64; 6];

#[derive(Default, Clone)]
pub struct Perf(Arc<Mutex<HashMap<(i64, &'static str), Counts>>>);

impl Perf {
    pub(super) fn start(&self, link: i64, kind: &'static str) -> Timing {
        Timing {
            to: Some(self.clone()),
            of: (link, kind),
            started: Instant::now(),
            first: None,
            waiting: None,
            counts: [1, 0, 0, 0, 0, 0],
        }
    }

    /// Add what was counted since the last time to `media_perf`. A year is kept.
    pub(super) async fn flush(&self, db: &SqlitePool) -> Result<(), sqlx::Error> {
        let counted = std::mem::take(&mut *lock(&self.0));
        if counted.is_empty() {
            return Ok(());
        }
        for ((link, kind), counts) in counted {
            // A link deleted meanwhile has nowhere to count to. The week is its Monday.
            let mut q = sqlx::query(
                "INSERT INTO media_perf (link_id, week, kind, requests, first_ms, slow, stalls, stalled_ms, failed)
                 SELECT id, date('now', 'weekday 0', '-6 days'), ?2, ?3, ?4, ?5, ?6, ?7, ?8 FROM media_links WHERE id = ?1
                 ON CONFLICT (link_id, week, kind) DO UPDATE SET
                   requests = requests + excluded.requests, first_ms = first_ms + excluded.first_ms,
                   slow = slow + excluded.slow, stalls = stalls + excluded.stalls,
                   stalled_ms = stalled_ms + excluded.stalled_ms, failed = failed + excluded.failed",
            )
            .bind(link)
            .bind(kind);
            for n in counts {
                q = q.bind(n);
            }
            q.execute(db).await?;
        }
        sqlx::query("DELETE FROM media_perf WHERE week < date('now', '-1 year')")
            .execute(db)
            .await?;
        Ok(())
    }
}

/// One request, from its start until it is dropped, which is when it is counted.
pub(super) struct Timing {
    to: Option<Perf>,
    of: (i64, &'static str),
    started: Instant,
    first: Option<Duration>,
    waiting: Option<Instant>,
    counts: Counts,
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

impl Timing {
    /// Not a request to time after all: a socket is open for hours and says little.
    pub fn never_mind(&mut self) {
        self.to = None;
    }

    pub fn failed(&mut self) {
        self.counts[5] = 1;
    }

    /// The member's machine was asked for more and has nothing yet.
    pub fn waits(&mut self) {
        self.waiting.get_or_insert_with(Instant::now);
    }

    /// It sent something, or ended.
    pub fn came(&mut self) {
        let waited = self.waiting.take().map(|t| t.elapsed());
        if self.first.is_none() {
            self.first = Some(self.started.elapsed());
        } else if let Some(d) = waited.filter(|d| *d >= QUIET) {
            self.counts[3] += 1;
            self.counts[4] += ms(d);
        }
    }
}

impl Drop for Timing {
    fn drop(&mut self) {
        let Some(to) = self.to.take() else { return };
        // A viewer who gave up while waiting waited all the same.
        if self.first.is_none() || self.waiting.is_some() {
            self.came();
        }
        let first = self.first.unwrap_or_default();
        self.counts[1] = ms(first);
        self.counts[2] = i64::from(first >= SLOW);
        let mut all = lock(&to.0);
        for (sum, n) in all.entry(self.of).or_default().iter_mut().zip(self.counts) {
            *sum += n;
        }
    }
}

/// The last four weeks, for the link's owner. Empty until there is something to say.
pub async fn table(db: &SqlitePool, link: i64) -> Result<String, sqlx::Error> {
    type Row = (String, String, i64, i64, i64, i64, i64, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT week, CASE kind WHEN 'segment' THEN 'Films, converted' WHEN 'file' THEN 'Films, as they are'
                  WHEN 'subtitles' THEN 'Subtitles' ELSE 'Pages and pictures' END AS what,
                SUM(requests), SUM(first_ms), SUM(slow), SUM(stalls), SUM(stalled_ms), SUM(failed)
           FROM media_perf WHERE link_id = ? AND week >= date('now', '-28 days')
          GROUP BY week, what ORDER BY week DESC, what",
    )
    .bind(link)
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok(String::new());
    }
    let mut b = String::from(
        "<details><summary>How it's running</summary><table><tr><th>week of</th><th></th><th>requests</th><th>answers in</th><th>over 1 s</th><th>went quiet</th><th>failed</th></tr>",
    );
    for (week, what, n, first, slow, stalls, stalled, failed) in rows {
        b.push_str(&format!(
            "<tr><td>{week}</td><td>{what}</td><td>{n}</td><td>{:.1} s</td><td>{}%</td><td>{stalls} ({} s)</td><td>{failed}</td></tr>",
            first as f64 / n.max(1) as f64 / 1000.0,
            100 * slow / n.max(1),
            stalled / 1000,
        ));
    }
    b.push_str("</table><p class=\"hint\">This is how long n3xu5 waited for your Jellyfin. If a film stops and nothing here went quiet, it was the viewer's own connection. n3xu5 doesn't keep who watched or what.</p></details>");
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_kept_as_its_kind_and_nothing_more() {
        for (path, want) in [
            ("/videos/a/hls1/main/12.mp4", "segment"),
            ("/audio/a/hls1/main/0.ts", "segment"),
            ("/videos/a/stream.mkv", "file"),
            ("/videos/a/stream", "file"),
            ("/audio/a/universal", "file"),
            ("/items/a/download", "file"),
            ("/videos/a/b/subtitles/2/0/stream.vtt", "subtitles"),
            ("/videos/a/main.m3u8", "page"),
            ("/videos/a/master.m3u8", "page"),
            ("/items/a/images/primary", "picture"),
            ("/users/a/items", "page"),
            ("/web/subtitles/x", "page"),
        ] {
            assert_eq!(kind(path), want, "{path}");
        }
    }

    fn counted(f: impl FnOnce(&mut Timing)) -> Option<Counts> {
        let p = Perf::default();
        f(&mut p.start(1, "file"));
        lock(&p.0).remove(&(1, "file"))
    }

    /// As if `t` had been waiting since `ago`.
    fn since(t: &mut Timing, ago: u64) {
        t.waiting = Instant::now().checked_sub(Duration::from_millis(ago));
    }

    #[test]
    fn only_waiting_for_the_members_machine_counts() {
        let quick = counted(|t| {
            t.waits();
            t.came();
            since(t, 1500);
            t.came();
            // The viewer takes nothing for a while: nobody waits, so nothing is counted.
            t.came();
        });
        assert_eq!(quick, Some([1, 0, 0, 0, 0, 0]), "a short pause isn't one");
        let [n, _, slow, stalls, quiet, failed] = counted(|t| {
            t.came();
            for ago in [2100, 3000] {
                since(t, ago);
                t.came();
            }
        })
        .unwrap();
        assert_eq!((n, slow, stalls, failed), (1, 0, 2, 0));
        assert!((5100..5600).contains(&quiet), "{quiet}");
    }

    #[test]
    fn giving_up_while_waiting_is_counted_as_waiting() {
        let halfway = counted(|t| {
            t.came();
            since(t, 4000);
        })
        .unwrap();
        assert_eq!(halfway[3], 1, "it had gone quiet");
        let never = counted(|t| {
            t.started = Instant::now().checked_sub(Duration::from_secs(9)).unwrap();
            t.waits();
        })
        .unwrap();
        assert!(
            never[1] >= 9000 && never[2] == 1 && never[3] == 0,
            "{never:?}"
        );
    }

    #[test]
    fn a_failure_is_one_and_a_socket_is_none() {
        assert_eq!(counted(Timing::failed).unwrap()[5], 1);
        assert_eq!(counted(Timing::never_mind), None);
    }
}
