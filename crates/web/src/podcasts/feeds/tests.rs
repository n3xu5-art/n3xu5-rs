//! The memory of feeds, against publishers on this computer (`Outside::stand_in`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::response::Response;

use super::*;

const NOW: i64 = 1_798_632_000;

type Says = (u16, Vec<(&'static str, String)>, Vec<u8>);

/// What the publisher answers next, and what it was asked.
#[derive(Default)]
struct Publisher {
    asked: AtomicUsize,
    /// Status, headers, body.
    says: Mutex<Says>,
    known: Mutex<Vec<String>>,
    slow: Mutex<Duration>,
}

impl Publisher {
    fn say(&self, status: u16, headers: &[(&'static str, &str)], body: impl Into<Vec<u8>>) {
        let headers = headers.iter().map(|(n, v)| (*n, v.to_string())).collect();
        *lock(&self.says) = (status, headers, body.into());
    }
    fn asked(&self) -> usize {
        self.asked.swap(0, Ordering::SeqCst)
    }
}

async fn answer(State(p): State<Arc<Publisher>>, req: Request) -> Response {
    p.asked.fetch_add(1, Ordering::SeqCst);
    let known: Vec<String> = ["if-none-match", "if-modified-since"]
        .iter()
        .filter_map(|n| Some(req.headers().get(*n)?.to_str().unwrap().to_string()))
        .collect();
    *lock(&p.known) = known;
    let slow = *lock(&p.slow);
    tokio::time::sleep(slow).await;
    let (status, headers, body) = lock(&p.says).clone();
    let mut res = Response::builder().status(status);
    for (n, v) in headers {
        res = res.header(n, v);
    }
    res.body(body.into()).unwrap()
}

async fn feeds(max: usize) -> (Arc<Feeds>, Arc<Publisher>) {
    let p = Arc::new(Publisher::default());
    let app = Router::new().fallback(answer).with_state(p.clone());
    let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = at.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(at, app).await.unwrap() });
    let outside = Outside::stand_in(port, "a-test/1").unwrap();
    p.say(200, &[], feed("One", ""));
    (Arc::new(Feeds::new(outside, max)), p)
}

fn feed(title: &str, more: &str) -> String {
    format!(
        "<rss><channel><title>{title}</title>{more}<item><title>e</title><enclosure url=\"https://a.example/1.mp3\" type=\"audio/mpeg\"/></item></channel></rss>"
    )
}

const A: &str = "http://a.test/feed";
const MIB: usize = 1 << 20;

fn free(f: &Feeds) -> (usize, usize, usize) {
    (
        f.small.available_permits(),
        f.large.available_permits(),
        f.work.available_permits(),
    )
}

const ALL_FREE: (usize, usize, usize) = (16, 1, 64);

#[tokio::test]
async fn many_who_ask_at_the_same_time_share_one_read() {
    let (f, p) = feeds(MIB).await;
    *lock(&p.slow) = Duration::from_millis(100);
    let all = (0..20).map(|_| {
        let f = f.clone();
        tokio::spawn(async move { f.get(A, NOW).await.map(|a| a.feed.title) })
    });
    for one in all.collect::<Vec<_>>() {
        assert_eq!(one.await.unwrap().unwrap(), "One");
    }
    assert_eq!(p.asked(), 1);
    // A slow publisher holds up nobody who wants a different show.
    let (other, slow) = (f.clone(), f.clone());
    *lock(&p.slow) = Duration::from_secs(5);
    let waits = tokio::spawn(async move { slow.get("http://b.test/", NOW).await.is_ok() });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let quick = tokio::time::timeout(Duration::from_secs(2), other.get(A, NOW));
    assert!(quick.await.unwrap().is_ok());
    waits.abort();
}

#[tokio::test]
async fn a_copy_is_good_for_an_hour_or_as_long_as_the_feed_says() {
    for (headers, more, good) in [
        (vec![], "", HOUR),
        (vec![("cache-control", "max-age=60")], "", HOUR),
        (
            vec![("cache-control", "public, Max-Age=7200")],
            "",
            2 * HOUR,
        ),
        (vec![], "<ttl>180</ttl>", 3 * HOUR),
        (
            vec![("cache-control", "max-age=7200")],
            "<ttl>180</ttl>",
            3 * HOUR,
        ),
        (vec![("cache-control", "max-age=99999999999")], "", DAY),
        (
            vec![("cache-control", "max-age=-1")],
            "<ttl>4294967295</ttl>",
            DAY,
        ),
        (vec![("cache-control", "max-age=soon")], "", HOUR),
    ] {
        let (f, p) = feeds(MIB).await;
        p.say(200, &headers, feed("One", more));
        f.get(A, NOW).await.unwrap();
        assert_eq!(p.asked(), 1);
        f.get(A, NOW + good - 1).await.unwrap();
        assert_eq!(p.asked(), 0, "{headers:?} {more}");
        f.get(A, NOW + good).await.unwrap();
        assert_eq!(p.asked(), 1, "{headers:?} {more}");
    }
}

#[tokio::test]
async fn an_unchanged_feed_sends_no_text_again() {
    let (f, p) = feeds(MIB).await;
    let dated = "Wed, 30 Dec 2026 12:00:00 GMT";
    p.say(
        200,
        &[("etag", "\"v1\""), ("last-modified", dated)],
        feed("One", ""),
    );
    f.get(A, NOW).await.unwrap();
    assert!(
        lock(&p.known).is_empty(),
        "nothing is known at the first read"
    );
    p.say(304, &[], "");
    let a = f.get(A, NOW + HOUR).await.unwrap();
    assert_eq!(*lock(&p.known), ["\"v1\"", dated]);
    assert_eq!(
        (a.feed.title.as_str(), a.read_at, a.trouble),
        ("One", NOW + HOUR, None)
    );
    // It still knows what to ask with after a 304.
    f.get(A, NOW + 2 * HOUR).await.unwrap();
    assert_eq!(lock(&p.known).len(), 2);
    p.say(200, &[], feed("Two", ""));
    assert_eq!(f.get(A, NOW + 3 * HOUR).await.unwrap().feed.title, "Two");
    f.get(A, NOW + 4 * HOUR).await.unwrap();
    assert!(lock(&p.known).is_empty(), "the new one had no mark");
}

#[tokio::test]
async fn errors_keep_the_old_copy_and_wait_longer_each_time() {
    let (f, p) = feeds(MIB).await;
    f.get(A, NOW).await.unwrap();
    p.asked();
    p.say(500, &[], "oh no");
    let mut at = NOW + HOUR;
    for wait in [
        300, 600, 1200, 2400, 4800, 9600, 19_200, 38_400, 76_800, DAY, DAY, DAY,
    ] {
        let a = f.get(A, at).await.unwrap();
        assert_eq!((a.feed.title.as_str(), a.read_at), ("One", NOW));
        assert_eq!(a.trouble, Some(Trouble::Status(500)));
        assert_eq!(p.asked(), 1, "{wait}");
        assert!(f.get(A, at + wait - 1).await.is_ok());
        assert_eq!(p.asked(), 0, "{wait}");
        at += wait;
    }
    // Good again: the trouble and the long wait are forgotten.
    p.say(200, &[], feed("Two", ""));
    let a = f.get(A, at).await.unwrap();
    assert_eq!((a.feed.title.as_str(), a.trouble), ("Two", None));
    p.say(500, &[], "");
    f.get(A, at + HOUR).await.unwrap();
    p.asked();
    f.get(A, at + HOUR + 300).await.unwrap();
    assert_eq!(p.asked(), 1);
}

#[tokio::test]
async fn a_show_that_cant_be_read_says_why() {
    let gone = Trouble::Gone;
    for (status, body, want) in [
        (404, "", gone),
        (410, "", gone),
        (403, "", Trouble::Status(403)),
        (204, "", Trouble::Status(204)),
        (304, "", Trouble::Status(304)),
        (
            200,
            "<!DOCTYPE html><html></html>",
            Trouble::Bad(n3xu5_podcast::Bad::NotAFeed),
        ),
        (
            200,
            "<rss><channel>",
            Trouble::Bad(n3xu5_podcast::Bad::Read),
        ),
    ] {
        let (f, p) = feeds(MIB).await;
        p.say(status, &[], body);
        let e = f.get(A, NOW).await.err().unwrap();
        assert_eq!(e, want, "{status} {body}");
        // Everybody who asks in the next minutes gets the same answer without a new question.
        assert_eq!(f.get(A, NOW + 299).await.err(), Some(want));
        assert_eq!(p.asked(), 1);
    }
    let (f, _) = feeds(MIB).await;
    for at in [
        "http://127.0.0.1/",
        "http://localhost/",
        "http://ours.test/",
        "file:///etc/passwd",
        "",
    ] {
        let e = f.get(at, NOW).await.err();
        assert_eq!(e, Some(Trouble::Refused(Refused::Address)), "{at}");
    }
}

#[tokio::test]
async fn the_publisher_can_ask_us_to_wait() {
    for (after, wait) in [
        ("7200", 7200),
        ("10", 300),
        ("99999999", DAY),
        ("-5", 300),
        ("tomorrow", 300),
        ("Wed, 30 Dec 2026 14:00:00 GMT", 7200),
        ("Wed, 30 Dec 2020 14:00:00 GMT", 300),
    ] {
        let (f, p) = feeds(MIB).await;
        p.say(503, &[("retry-after", after)], "");
        assert!(f.get(A, NOW).await.is_err());
        p.asked();
        assert!(f.get(A, NOW + wait - 1).await.is_err());
        assert_eq!(p.asked(), 0, "{after}");
        assert!(f.get(A, NOW + wait).await.is_err());
        assert_eq!(p.asked(), 1, "{after}");
    }
}

/// Text that does not pack: each episode has other notes.
fn wide(n: usize, size: usize) -> String {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut items = String::new();
    for _ in 0..n {
        items.push_str("<item><enclosure url=\"https://a.example/1.mp3\"/><description>");
        for _ in 0..size / 16 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            items.push_str(&format!("{x:016x}"));
        }
        items.push_str("</description></item>");
    }
    feed("Wide", &items)
}

#[tokio::test]
async fn the_memory_stays_below_its_limit() {
    let (f, p) = feeds(200 << 10).await;
    p.say(200, &[], wide(4, 10 << 10));
    let mut most = 0;
    for i in 0..40 {
        assert!(f.get(&format!("http://a.test/{i}"), NOW).await.is_ok());
        let (_, bytes) = f.held();
        assert!(bytes <= 200 << 10, "{bytes}");
        most = most.max(bytes);
    }
    assert!(most > 150 << 10, "it uses what it has: {most}");
    p.asked();
    // The last ones are still there, the first ones are not.
    f.get("http://a.test/39", NOW).await.unwrap();
    f.get("http://a.test/38", NOW).await.unwrap();
    assert_eq!(p.asked(), 0);
    f.get("http://a.test/0", NOW).await.unwrap();
    assert_eq!(p.asked(), 1);

    // Addresses that answer nothing take room too.
    p.say(404, &[], "");
    for i in 0..1000 {
        assert!(f.get(&format!("http://b.test/{i}"), NOW).await.is_err());
    }
    let (slots, bytes) = f.held();
    assert!(slots < 250 && bytes <= 200 << 10, "{slots} {bytes}");

    // One that is larger than all of the memory is shown, and not kept.
    p.say(200, &[], wide(40, 10 << 10));
    assert_eq!(
        f.get("http://c.test/", NOW)
            .await
            .unwrap()
            .feed
            .episodes
            .len(),
        41
    );
    assert!(f.held().1 <= 200 << 10);
}

#[tokio::test]
async fn a_large_feed_is_read_with_room_for_it_and_a_too_large_one_is_refused() {
    let (f, p) = feeds(64 * MIB).await;
    p.say(200, &[], wide(60, 100 << 10));
    let a = f.get(A, NOW).await.unwrap();
    assert_eq!(
        (a.feed.episodes.len(), p.asked()),
        (61, 2),
        "small first, then large"
    );
    assert_eq!(free(&f), ALL_FREE, "all room is given back");
    p.say(
        200,
        &[],
        format!("<rss><channel><title>{}", " ".repeat(33 * MIB)),
    );
    let e = f.get("http://b.test/", NOW).await.err();
    assert_eq!(e, Some(Trouble::Refused(Refused::Size)));
    assert_eq!(free(&f), ALL_FREE);

    // Many large ones at a time all come, one after the other.
    p.say(200, &[], wide(60, 100 << 10));
    let all = (0..6).map(|i| {
        let f = f.clone();
        tokio::spawn(async move { f.get(&format!("http://c{i}.test/"), NOW).await.is_ok() })
    });
    for one in all.collect::<Vec<_>>() {
        assert!(one.await.unwrap());
    }
    assert_eq!(free(&f), ALL_FREE);
}

#[tokio::test]
async fn one_who_leaves_stops_nothing_for_the_others() {
    let (f, p) = feeds(MIB).await;
    *lock(&p.slow) = Duration::from_millis(200);
    let first = {
        let f = f.clone();
        tokio::spawn(async move { f.get(A, NOW).await.is_ok() })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    first.abort();
    *lock(&p.slow) = Duration::ZERO;
    assert_eq!(f.get(A, NOW).await.unwrap().feed.title, "One");
    assert_eq!(free(&f), ALL_FREE);
}

#[tokio::test]
async fn slow_publishers_hold_up_no_feed_that_already_came() {
    let (f, p) = feeds(MIB).await;
    f.get(A, NOW).await.unwrap();
    *lock(&p.slow) = Duration::from_secs(20);
    let all: Vec<_> = (0..30)
        .map(|i| {
            let f = f.clone();
            tokio::spawn(async move { f.get(&format!("http://s{i}.test/"), NOW).await.is_ok() })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(free(&f).0, 0, "all places for feeds on their way are taken");
    let copy = tokio::time::timeout(Duration::from_secs(2), f.get(A, NOW + 1));
    assert_eq!(copy.await.expect("not held up").unwrap().feed.title, "One");
    all.iter().for_each(tokio::task::JoinHandle::abort);
}

#[tokio::test]
async fn long_marks_of_a_publisher_count_too() {
    let (f, p) = feeds(100 << 10).await;
    let mark = format!("\"{}\"", "m".repeat(7000));
    p.say(200, &[("etag", &mark)], feed("One", ""));
    for i in 0..50 {
        f.get(&format!("http://a.test/{i}"), NOW).await.unwrap();
    }
    let (slots, bytes) = f.held();
    assert!(slots < 14 && bytes > 50 << 10, "{slots} {bytes}");
}

#[tokio::test]
async fn slow_large_feeds_hold_up_no_small_one() {
    // 5 MiB at once and then nothing: too large for the first read, and slow for the second.
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let app = Router::new().fallback(move |req: Request| {
        let large = req.headers()["host"].to_str().unwrap().starts_with("large");
        count.fetch_add(usize::from(large), Ordering::SeqCst);
        async move {
            if !large {
                return Response::new(feed("Small", "").into());
            }
            let parts = futures_util::stream::unfold(0, |n| async move {
                if n == 5 {
                    std::future::pending::<()>().await;
                }
                Some((Ok::<_, std::io::Error>(vec![b' '; MIB]), n + 1))
            });
            Response::new(axum::body::Body::from_stream(parts))
        }
    });
    let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = at.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(at, app).await.unwrap() });
    let f = Arc::new(Feeds::new(
        Outside::stand_in(port, "a-test/1").unwrap(),
        MIB,
    ));
    let all: Vec<_> = (0..4)
        .map(|i| {
            let f = f.clone();
            tokio::spawn(async move { f.get(&format!("http://large{i}.test/"), NOW).await.is_ok() })
        })
        .collect();
    while asked.load(Ordering::SeqCst) < 5 || free(&f) != (16, 0, 64) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let small = tokio::time::timeout(Duration::from_secs(5), f.get("http://small.test/", NOW));
    assert_eq!(
        small.await.expect("not held up").unwrap().feed.title,
        "Small"
    );
    assert_eq!(asked.load(Ordering::SeqCst), 5, "one large one at a time");
    all.iter().for_each(tokio::task::JoinHandle::abort);
}

#[tokio::test]
async fn reading_and_showing_wait_for_their_part_of_the_memory() {
    let (f, _) = feeds(MIB).await;
    f.get(A, NOW).await.unwrap();
    let soon = Duration::from_millis(300);
    let most = f.work.acquire_many(WORK - SMALL.work + 1).await.unwrap();
    let new = tokio::time::timeout(soon, f.get("http://b.test/", NOW));
    assert!(new.await.is_err(), "a new feed needs {} MiB", SMALL.work);
    assert!(f.get(A, NOW).await.is_ok(), "a small copy needs less");
    let rest = f.work.acquire_many(SMALL.work - 1).await.unwrap();
    let copy = tokio::time::timeout(soon, f.get(A, NOW));
    assert!(copy.await.is_err(), "a copy needs some too");
    drop((most, rest));

    // A copy that seems to need more than there is still opens, and stops nobody.
    let kept = lock(&f.cache).slot(A);
    lock(&kept.kept).feed.as_mut().unwrap().1 = 1 << 30;
    let copy = tokio::time::timeout(Duration::from_secs(5), f.get(A, NOW));
    assert!(copy.await.expect("it opens").is_ok());
    assert_eq!(free(&f), ALL_FREE);
}

#[test]
fn a_kept_mark_does_not_keep_the_whole_answer() {
    let all = Bytes::from(vec![b'x'; 1000]);
    let mut headers = HeaderMap::new();
    let mark = HeaderValue::from_maybe_shared(all.slice(..3)).unwrap();
    headers.insert(header::ETAG, mark);
    let mine = own(&headers, header::ETAG).unwrap();
    assert_eq!(mine, "xxx");
    assert_ne!(mine.as_bytes().as_ptr(), all.as_ptr());
    assert_eq!(own(&headers, header::LAST_MODIFIED), None);
}

#[tokio::test]
async fn an_unchanged_feed_is_good_again_and_for_as_long_as_before() {
    let (f, p) = feeds(MIB).await;
    p.say(200, &[("etag", "\"a\"")], feed("One", "<ttl>180</ttl>"));
    f.get(A, NOW).await.unwrap();
    p.say(500, &[], "");
    let mut at = NOW + 3 * HOUR;
    for wait in [300, 600] {
        f.get(A, at).await.unwrap();
        at += wait;
    }
    p.say(304, &[], "");
    assert_eq!(f.get(A, at).await.unwrap().trouble, None);
    p.asked();
    f.get(A, at + 3 * HOUR - 1).await.unwrap();
    assert_eq!(p.asked(), 0, "its <ttl> still counts");
    // The errors before are forgotten: the next one waits five minutes.
    p.say(500, &[], "");
    f.get(A, at + 3 * HOUR).await.unwrap();
    f.get(A, at + 3 * HOUR + 300).await.unwrap();
    assert_eq!(p.asked(), 2);
}

#[tokio::test]
async fn a_clock_that_was_wrong_keeps_no_old_copy() {
    let (f, p) = feeds(MIB).await;
    f.get(A, NOW + 3650 * DAY).await.unwrap();
    f.get(A, NOW).await.unwrap();
    assert_eq!(p.asked(), 2);
}
