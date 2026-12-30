//! Feeds as the server keeps them: in memory only, read when a member asks, one read for all who ask
//! at the same time (PODCASTS.md §4.2). There is no list of feeds to look at on a schedule, because
//! such a list would say what members follow.

use std::collections::HashMap;
use std::io::BufReader;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use bytes::Bytes;
use n3xu5_podcast::{Feed, dates::published};
use tokio::sync::Semaphore;

use crate::net::{Ask, Outside, Refused};

/// A copy is good for an hour, or longer if the feed says so, but never for more than a day.
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// After the first error; each one after it doubles the wait, up to a day.
const FIRST_WAIT: i64 = 5 * 60;

/// Most feeds are small. One that isn't is asked for again, with room for it. Each size has places of
/// its own for feeds that are on their way, so that slow large ones don't hold up the small ones.
/// Reading and showing take their part of [`WORK`] when all of the feed is here.
const SMALL: Read = Read {
    bytes: 4 << 20,
    at_a_time: 16,
    work: 32,
};
const LARGE: Read = Read {
    bytes: 32 << 20,
    at_a_time: 1,
    work: 64,
};
/// Feeds that are read from one host at the same time.
const PER_HOST: usize = 2;
/// MiB for all feeds that are read or shown at this moment.
const WORK: u32 = 64;

struct Read {
    /// The most that the feed may have.
    bytes: usize,
    at_a_time: usize,
    /// MiB for its longest text and for what the parser makes of it (measured: 38 for the worst
    /// feed of 4 MiB, less than 64 for the worst of 32 MiB).
    work: u32,
}

/// Why a feed can't be shown. The words are for the member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Trouble {
    #[error(transparent)]
    Refused(#[from] Refused),
    #[error("the show's own server says that it is not there any more")]
    Gone,
    #[error("the show's own server answered with an error ({0})")]
    Status(u16),
    #[error(transparent)]
    Bad(#[from] n3xu5_podcast::Bad),
    #[error("something went wrong here")]
    Here,
}

/// A feed, and what went wrong since it was read.
pub struct Answer {
    pub feed: Feed,
    /// When its publisher last sent it, or said that it's still the same.
    pub read_at: i64,
    /// The last read failed, and this is the copy from before.
    pub trouble: Option<Trouble>,
}

/// What is kept of one address.
#[derive(Clone, Default)]
struct Kept {
    /// The feed as JSON, packed, and how large it is unpacked.
    feed: Option<(Bytes, usize)>,
    /// Its `<ttl>`, in minutes.
    ttl: Option<u32>,
    read_at: i64,
    /// No read before this.
    next: i64,
    failures: u32,
    trouble: Option<Trouble>,
    etag: Option<HeaderValue>,
    modified: Option<HeaderValue>,
}

impl Kept {
    /// Also if the next read is more than a day away: then the clock was wrong when it was set.
    fn is_old(&self, now: i64) -> bool {
        self.next <= now || self.next > now + DAY
    }
}

#[derive(Default)]
struct Slot {
    /// Held by the one who reads. The others wait for it, and find the copy.
    turn: tokio::sync::Mutex<()>,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Cache {
    /// The slot, when it was last used, and its size.
    slots: HashMap<String, (Arc<Slot>, u64, usize)>,
    bytes: usize,
    clock: u64,
}

/// What a slot takes besides its feed and its address.
const SLOT: usize = 1000;

impl Cache {
    fn slot(&mut self, address: &str) -> Arc<Slot> {
        self.clock += 1;
        if let Some((slot, used, _)) = self.slots.get_mut(address) {
            *used = self.clock;
            return slot.clone();
        }
        self.put(address, Arc::default(), 0)
    }

    fn put(&mut self, address: &str, slot: Arc<Slot>, feed: usize) -> Arc<Slot> {
        let size = SLOT + address.len() + feed;
        let new = (slot.clone(), self.clock, size);
        if let Some((_, _, old)) = self.slots.insert(address.to_string(), new) {
            self.bytes -= old;
        }
        self.bytes += size;
        slot
    }

    /// Those that nobody used for the longest time go, until a tenth is free.
    fn shrink(&mut self, max: usize) {
        if self.bytes <= max {
            return;
        }
        let mut old: Vec<(u64, String)> = (self.slots.iter())
            .map(|(address, (_, used, _))| (*used, address.clone()))
            .collect();
        old.sort_unstable();
        for (_, address) in old {
            if self.bytes <= max / 10 * 9 {
                break;
            }
            if let Some((_, _, size)) = self.slots.remove(&address) {
                self.bytes -= size;
            }
        }
    }
}

pub struct Feeds {
    outside: RwLock<Outside>,
    cache: Mutex<Cache>,
    max: usize,
    /// Reads from one host at a time: publishers with many shows get no flood from us.
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
    small: Semaphore,
    large: Semaphore,
    work: Arc<Semaphore>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Feeds {
    pub fn new(outside: Outside, max: usize) -> Self {
        Self {
            outside: RwLock::new(outside),
            cache: Mutex::default(),
            max,
            hosts: Mutex::default(),
            small: Semaphore::new(SMALL.at_a_time),
            large: Semaphore::new(LARGE.at_a_time),
            work: Arc::new(Semaphore::new(WORK as usize)),
        }
    }

    /// Test mode only: another way outside.
    pub fn use_outside(&self, outside: Outside) {
        *self.outside.write().unwrap_or_else(PoisonError::into_inner) = outside;
    }

    /// The feed at a public address. `now`: seconds since 1970.
    pub async fn get(&self, address: &str, now: i64) -> Result<Answer, Trouble> {
        let slot = lock(&self.cache).slot(address);
        if lock(&slot.kept).is_old(now) {
            let _turn = slot.turn.lock().await;
            // Somebody else may have read it while this one waited.
            let kept = lock(&slot.kept).clone();
            if kept.is_old(now) {
                let new = self.read(address, kept, now).await;
                let marks = [&new.etag, &new.modified].into_iter().flatten();
                let size = marks.map(HeaderValue::len).sum::<usize>()
                    + new.feed.as_ref().map_or(0, |(packed, _)| packed.len());
                *lock(&slot.kept) = new;
                let mut cache = lock(&self.cache);
                cache.put(address, slot.clone(), size);
                cache.shrink(self.max);
            }
        }
        let kept = lock(&slot.kept).clone();
        let Some((packed, size)) = kept.feed else {
            return Err(kept.trouble.unwrap_or(Trouble::Here));
        };
        // Opened, it takes about two times as much as the JSON. Never more than there is: nobody would
        // get past one that waits for the impossible.
        let room = u32::try_from(1 + (size >> 19)).map_or(WORK, |r| r.min(WORK));
        let room = self.work.clone().acquire_many_owned(room).await;
        let feed = tokio::task::spawn_blocking(move || {
            // Here, so that the room is taken until the work ends, also if the member went away.
            let _room = room;
            let unpacked = flate2::read::GzDecoder::new(&packed[..]);
            serde_json::from_reader::<_, Feed>(BufReader::new(unpacked)).ok()
        });
        Ok(Answer {
            feed: feed.await.ok().flatten().ok_or(Trouble::Here)?,
            read_at: kept.read_at,
            trouble: kept.trouble,
        })
    }

    fn host(&self, address: &str) -> Arc<Semaphore> {
        let host = url::Url::parse(address).ok();
        let host = host
            .as_ref()
            .and_then(url::Url::host_str)
            .unwrap_or_default();
        let mut all = lock(&self.hosts);
        // Those that nobody reads from now.
        all.retain(|_, s| Arc::strong_count(s) > 1);
        let new = || Arc::new(Semaphore::new(PER_HOST));
        all.entry(host.to_string()).or_insert_with(new).clone()
    }

    /// What to keep after a new read. An error keeps the old copy and waits longer each time.
    async fn read(&self, address: &str, old: Kept, now: i64) -> Kept {
        let host = self.host(address);
        // Before the places for all: those who wait for one host take none of them.
        let _one = host.acquire().await;
        let mut answer = self.ask(address, &old, now, &SMALL, &self.small).await;
        if matches!(answer, Err((Trouble::Refused(Refused::Size), _))) {
            answer = self.ask(address, &old, now, &LARGE, &self.large).await;
        }
        match answer {
            Ok((Some(feed), headers)) => Kept {
                next: now + good_for(&headers, feed.ttl),
                read_at: now,
                feed: Some((feed.packed, feed.size)),
                ttl: feed.ttl,
                etag: own(&headers, header::ETAG),
                modified: own(&headers, header::LAST_MODIFIED),
                ..Kept::default()
            },
            // The same as before.
            Ok((None, headers)) => Kept {
                next: now + good_for(&headers, old.ttl),
                read_at: now,
                failures: 0,
                trouble: None,
                ..old
            },
            Err((trouble, after)) => {
                let wait = FIRST_WAIT << old.failures.min(9);
                Kept {
                    next: now + wait.max(after.unwrap_or(0)).min(DAY),
                    failures: old.failures + 1,
                    trouble: Some(trouble),
                    ..old
                }
            }
        }
    }

    /// One question to the publisher, in one of `places`. `None`: nothing changed. With an error: how many seconds the
    /// publisher wants us to wait.
    async fn ask(
        &self,
        address: &str,
        old: &Kept,
        now: i64,
        size: &Read,
        places: &Semaphore,
    ) -> Result<(Option<Packed>, HeaderMap), (Trouble, Option<i64>)> {
        let _place = places.acquire().await;
        let outside = (self.outside.read())
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut ask = Ask::new(5, size.bytes);
        ask.headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("application/rss+xml, application/xml;q=0.9, */*;q=0.5"),
        );
        if old.feed.is_some() {
            let known: [(HeaderName, &Option<HeaderValue>); 2] = [
                (header::IF_NONE_MATCH, &old.etag),
                (header::IF_MODIFIED_SINCE, &old.modified),
            ];
            for (name, value) in known {
                if let Some(v) = value {
                    ask.headers.insert(name, v.clone());
                }
            }
        }
        let page = outside
            .read(address, &ask)
            .await
            .map_err(|e| (e.into(), None))?;
        match page.status {
            StatusCode::OK => {}
            StatusCode::NOT_MODIFIED if old.feed.is_some() => return Ok((None, page.headers)),
            StatusCode::NOT_FOUND | StatusCode::GONE => return Err((Trouble::Gone, None)),
            other => {
                let after = (page.headers.get(header::RETRY_AFTER)).and_then(|v| {
                    let v = v.to_str().ok()?;
                    // Seconds, or a date.
                    let secs = || v.trim().parse().ok();
                    secs().or_else(|| Some(published(v)? - now))
                });
                return Err((Trouble::Status(other.as_u16()), after));
            }
        }
        // The parser works for some tenths of a second on the largest feeds.
        let room = self.work.clone().acquire_many_owned(size.work).await;
        let packed = tokio::task::spawn_blocking(move || {
            let _room = room;
            pack(page.body)
        });
        match packed.await {
            Ok(Ok(p)) => Ok((Some(p), page.headers)),
            Ok(Err(t)) => Err((t, None)),
            Err(_) => Err((Trouble::Here, None)),
        }
    }

    #[cfg(test)]
    fn held(&self) -> (usize, usize) {
        let c = lock(&self.cache);
        assert_eq!(
            c.bytes,
            c.slots.values().map(|(_, _, size)| size).sum::<usize>()
        );
        (c.slots.len(), c.bytes)
    }
}

struct Packed {
    packed: Bytes,
    size: usize,
    ttl: Option<u32>,
}

/// Counts what goes through it.
struct Count<W>(W, usize);

impl<W: std::io::Write> std::io::Write for Count<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = self.0.write(b)?;
        self.1 += n;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

fn pack(body: Vec<u8>) -> Result<Packed, Trouble> {
    let feed = n3xu5_podcast::parse(&body[..])?;
    drop(body);
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut out = Count(gzip, 0);
    serde_json::to_writer(&mut out, &feed).map_err(|_| Trouble::Here)?;
    Ok(Packed {
        size: out.1,
        // Boxed: without the room that a growing `Vec` keeps at its end, which nobody would count.
        packed: (out
            .0
            .finish()
            .map_err(|_| Trouble::Here)?
            .into_boxed_slice())
        .into(),
        ttl: feed.ttl,
    })
}

/// A copy of one header. A plain clone would keep all headers of the answer in memory.
fn own(headers: &HeaderMap, name: HeaderName) -> Option<HeaderValue> {
    HeaderValue::from_bytes(headers.get(name)?.as_bytes()).ok()
}

/// How long a copy is good, from `<ttl>` (minutes) and `Cache-Control: max-age` (seconds).
fn good_for(headers: &HeaderMap, ttl: Option<u32>) -> i64 {
    let age = headers
        .get_all(header::CACHE_CONTROL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .find_map(|p| {
            p.trim()
                .to_ascii_lowercase()
                .strip_prefix("max-age=")?
                .parse()
                .ok()
        });
    let ttl = i64::from(ttl.unwrap_or(0)) * 60;
    ttl.max(age.unwrap_or(0)).clamp(HOUR, DAY)
}

#[cfg(test)]
mod tests;
