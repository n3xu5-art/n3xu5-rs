//! `/podcasts` (docs/design/PODCASTS.md §2) from a member's side: an index of made-up shows, and a
//! publisher on this computer.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use common::*;
use n3xu5_podcast::{episode_id, show_id};
use n3xu5_web::access::now;
use n3xu5_web::podcasts::index::{Limits, build};
use n3xu5_web::state::AppState;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

struct World {
    state: AppState,
    /// What the publisher was asked: address and headers, one line each.
    asked: Arc<Mutex<Vec<String>>>,
    dir: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `(id, address, title, author, about, explicit)`.
type Row = (
    i64,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    i64,
);

const SHOWS: &[Row] = &[
    (
        1,
        "http://one.test/feed",
        "Rust & Bones",
        "Ada <b>B</b>",
        "Old tools and <i>rust</i>",
        0,
    ),
    (
        2,
        "http://two.test/feed",
        "Rust Never Sleeps",
        "",
        "Loud",
        1,
    ),
    (3, "http://gone.test/feed", "Rust Gone", "", "", 0),
    (4, "http://closed.test/feed", "Rust Closed", "", "", 0),
    (5, "http://long.test/feed", "The Long One", "", "", 0),
    (17, "http://later.test/feed", "Later", "", "", 0),
    (18, "http://tired.test/feed", "Tired", "", "", 0),
    (
        6,
        "http://evil.test/feed",
        "Evil &lt;zz&gt;\"'",
        "A &lt;zz&gt;\"'",
        "B &lt;zz&gt;\"'",
        1,
    ),
    (
        7,
        "https://one.test/feed",
        "Rust & Bones, a second time",
        "",
        "",
        0,
    ),
];

async fn index(dir: &Path, more: i64) {
    let from = dir.join("from.db");
    let options = SqliteConnectOptions::new()
        .filename(&from)
        .create_if_missing(true);
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TABLE podcasts (id INTEGER PRIMARY KEY, url TEXT, title TEXT, dead INTEGER, explicit INTEGER,
           itunesAuthor TEXT, itunesOwnerName TEXT, imageUrl TEXT, newestItemPubdate INTEGER, language TEXT,
           popularityScore INTEGER, podcastGuid TEXT, description TEXT, lastHttpStatus INTEGER, lastUpdate INTEGER,
           link TEXT, originalUrl TEXT, episodeCount INTEGER, category1 TEXT)",
    )
    .execute(&db)
    .await
    .unwrap();
    let newest = i64::try_from(unix_now()).unwrap() - 86_400;
    let mut all: Vec<(i64, String, String, String, String, i64)> = SHOWS
        .iter()
        .map(|r| (r.0, r.1.into(), r.2.into(), r.3.into(), r.4.into(), r.5))
        .collect();
    all.extend((0..more).map(|i| {
        let id = 1000 + i;
        (
            id,
            format!("http://m{i}.test/"),
            format!("Many {i}"),
            String::new(),
            String::new(),
            0,
        )
    }));
    for (id, url, title, author, about, explicit) in all {
        sqlx::query(
            "INSERT INTO podcasts (id, url, title, dead, explicit, itunesAuthor, itunesOwnerName, imageUrl, newestItemPubdate,
               language, popularityScore, podcastGuid, description, lastHttpStatus, lastUpdate, link, originalUrl, episodeCount, category1)
             VALUES (?, ?, ?, 0, ?, ?, '', '', ?, 'en', 0, '', ?, 200, ?, '', '', 3, '')",
        )
        .bind(id).bind(&url).bind(title).bind(explicit).bind(author).bind(newest).bind(about).bind(newest)
        .execute(&db)
        .await
        .unwrap();
    }
    db.close().await;
    let limits = Limits {
        max_bytes: 1 << 30,
        min_free: 0,
        min_shows: 1,
    };
    build(&from, &dir.join("index.db"), limits, newest)
        .await
        .unwrap();
}

const ONE: &str = r#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:podcast="https://podcastindex.org/namespace/1.0"><channel>
<title>Rust &amp; Bones</title><link>https://one.example/</link><itunes:author>Ada &lt;script&gt;</itunes:author>
<description><![CDATA[<p>About <b>tools</b><script>alert(1)</script><img src="https://spy.example/x.gif"></p>]]></description>
<podcast:funding url="https://one.example/give">Give &lt;b&gt;</podcast:funding>
<podcast:funding url="javascript:alert(1)">Bad</podcast:funding>
<podcast:person role="host" href="https://ada.example/">Ada</podcast:person>
<item><title>Second "one"</title><guid>g2</guid><pubDate>Tue, 29 Dec 2026 10:00:00 GMT</pubDate><itunes:duration>1:02:03</itunes:duration>
  <enclosure url="http://sound.example/2.mp3?a=1&amp;b=%22%3E" length="12000001" type="audio/mpeg"/>
  <description><![CDATA[Notes <a href="https://ok.example/">here</a> <a href="javascript:alert(1)" onclick="x()">there</a>]]></description></item>
<item><title>First, a film</title><guid>g1</guid><itunes:explicit>true</itunes:explicit><enclosure url="https://sound.example/1.mp4" type="video/mp4"/></item>
</channel></rss>"#;

/// Each text and each address of a feed, with signs that end an attribute or start a tag.
fn evil() -> String {
    let t = "&quot;&apos;&gt;&amp;lt;zz a=1&amp;gt;";
    let a =
        "https://h.example/&quot;&apos;&gt;&lt;zz&gt;?a=&quot;&gt;&lt;zz&gt;#&quot;&gt;&lt;zz&gt;";
    let person = format!("<podcast:person role=\"R{t}\" href=\"{a}\">P{t}</podcast:person>");
    format!(
        r#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:podcast="https://podcastindex.org/namespace/1.0"><channel>
<title>T{t}</title><link>{a}</link><language>en{t}</language><itunes:author>A{t}</itunes:author>
<description>&lt;p&gt;D{t}&lt;a href='{a}'&gt;x{t}&lt;/a&gt; http://b.example/'x&lt;zz&gt;</description>
<podcast:funding url="{a}">F{t}</podcast:funding>{person}
<item><title>E{t}</title><guid>g</guid><link>{a}</link><enclosure url="{a}" length="18446744073709551615" type="audio/mpeg"/>
<description>N{t} {a} &lt;a href="javascript:x"&gt;j&lt;/a&gt;</description>{person}</item></channel></rss>"#
    )
}

async fn publisher(State(asked): State<Arc<Mutex<Vec<String>>>>, req: Request) -> Response {
    let host = req.headers()["host"]
        .to_str()
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .to_string();
    let headers = format!("{host}{} {:?}", req.uri(), req.headers());
    asked.lock().unwrap().push(headers);
    let feed = |title: &str, more: &str| {
        format!(
            "<rss xmlns:itunes=\"http://www.itunes.com/dtds/podcast-1.0.dtd\" xmlns:podcast=\"https://podcastindex.org/namespace/1.0\"><channel><title>{title}</title>{more}</channel></rss>"
        )
    };
    let (status, body) = match host.as_str() {
        "one.test" => (200, ONE.to_string()),
        "evil.test" => (200, evil()),
        "gone.test" => (410, String::new()),
        "closed.test" => (
            200,
            feed("Rust Closed", "<podcast:block>yes</podcast:block>"),
        ),
        "tired.test" => {
            static ASKED: AtomicUsize = AtomicUsize::new(0);
            let first = ASKED.fetch_add(1, Ordering::SeqCst) == 0;
            (if first { 200 } else { 503 }, feed("Tired", ""))
        }
        "many.test" => {
            // How many are read from this host at the same time.
            static NOW: AtomicUsize = AtomicUsize::new(0);
            let n = NOW.fetch_add(1, Ordering::SeqCst) + 1;
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            NOW.fetch_sub(1, Ordering::SeqCst);
            (200, feed(&format!("Read with {n}"), ""))
        }
        "later.test" => (
            200,
            feed(
                "Later",
                "<podcast:guid>917393e3-1b1e-5cef-ace4-edaa54e1f810</podcast:guid><item><title>In 2099</title><guid>x</guid><pubDate>Thu, 01 Jan 2099 10:00:00 GMT</pubDate><enclosure url=\"https://a.example/x.mp3\"/></item>",
            ),
        ),
        "long.test" => {
            let items: String = (0..250)
                .map(|i| format!("<item><title>Part {i} of it</title><guid>{i}</guid><enclosure url=\"https://a.example/{i}.mp3\"/></item>"))
                .collect();
            (
                200,
                feed(
                    "The Long One",
                    &format!("<itunes:type>serial</itunes:type>{items}"),
                ),
            )
        }
        _ => (500, String::new()),
    };
    Response::builder()
        .status(status)
        .body(body.into())
        .unwrap()
}

async fn world_with(more: i64, tables: &str) -> World {
    let dir = std::env::temp_dir().join(format!("n3xu5-podcast-pages-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    index(&dir, more).await;
    let at = dir.join("index.db");
    let tail = format!("[podcasts]\nindex = \"{}\"\n{tables}", at.display());
    let (_, state) = Client::with_tables(&tail).await;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new().fallback(publisher).with_state(asked.clone());
    let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.use_podcast_stand_in(at.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(at, app).await.unwrap() });
    World { state, asked, dir }
}

async fn world() -> World {
    world_with(0, "").await
}

impl World {
    fn as_(&self, handle: &str) -> Client {
        member(&self.state, handle)
    }
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

fn csp(r: &Res) -> &str {
    r.headers["content-security-policy"].to_str().unwrap()
}

/// The page of `ONE`'s episode `guid`.
fn episode(guid: &str) -> String {
    let name = show_id(None, "http://one.test/feed");
    format!("/podcasts/show/1/{}", episode_id(&name, guid))
}

#[tokio::test]
async fn without_the_setting_there_is_no_page() {
    let (_, state) = Client::with_tables("").await;
    let mut c = member(&state, "root");
    for at in [
        "/podcasts",
        "/podcasts/show/1",
        "/podcasts/show/1/x",
        "/podcasts/blocked",
        "/podcasts/my",
        "/podcasts.mjs",
    ] {
        assert_eq!(c.get(at).await.status, StatusCode::NOT_FOUND, "{at}");
    }
    for at in [
        "/podcasts",
        "/podcasts/blocked",
        "/api/podcasts/pass",
        "/api/podcasts/feeds",
    ] {
        assert_eq!(
            c.post(at, &[("q", "x")]).await.status,
            StatusCode::NOT_FOUND,
            "{at}"
        );
    }
}

#[tokio::test]
async fn it_works_without_the_index_and_says_so() {
    let (_, state) = Client::with_tables("[podcasts]\nindex = \"/nowhere/index.db\"").await;
    let r = member(&state, "bob").get("/podcasts").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("no list of shows here yet"), "{}", r.body);
    assert!(!r.body.contains("name=\"q\""));
}

#[tokio::test]
async fn only_a_member_can_search_or_make_the_server_read() {
    let w = world().await;
    let mut c = Client::on(&w.state);
    c.host = COOP.into();
    for at in ["/podcasts", "/podcasts/show/1", &episode("g1")] {
        let r = c.get(at).await;
        assert!(!r.body.contains("Rust"), "{at}");
        let to = cap(&r.body, "href=\"([^\"]*)\">sign in");
        let back = if at == "/podcasts" {
            String::new()
        } else {
            format!("?return={at}")
        };
        assert_eq!(to, format!("/podcasts/login{back}"));
    }
    let r = c.post("/podcasts", &[("q", "rust")]).await;
    assert!(!r.body.contains("Bones"));
    for who in ["bob", "alice"] {
        assert_eq!(
            w.as_(who).get("/podcasts/blocked").await.status,
            StatusCode::NOT_FOUND
        );
        let r = w
            .as_(who)
            .post("/podcasts/blocked", &[("show", "1"), ("why", "x")])
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    assert!(w.asked().is_empty());
}

#[tokio::test]
async fn a_search_finds_shows_and_tells_nobody() {
    let w = world().await;
    let mut c = w.as_("bob");
    let r = c.get("/podcasts").await;
    assert!(r.body.contains("name=\"q\""), "{}", r.body);
    assert!(!r.body.contains("Blocked shows"));
    let r = c.post("/podcasts", &[("q", "rust")]).await;
    assert_eq!(r.status, StatusCode::OK);
    for title in ["Rust & Bones", "Rust Never Sleeps", "Rust Gone"] {
        assert!(r.body.contains(title), "{title}");
    }
    assert_eq!(r.body.matches(">explicit<").count(), 1);
    assert!(r.body.contains("<time data-unix="));
    assert!(!r.body.contains("More shows"));
    // The words are not in an address, and no cache keeps the page.
    assert!(!r.body.contains("?q="));
    assert!(
        r.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    let r = c.post("/podcasts", &[("q", "rust"), ("hide", "1")]).await;
    assert!(!r.body.contains("Never Sleeps") && r.body.contains("Bones"));
    assert!(r.body.contains("value=\"1\" style=\"width:auto\" checked"));
    let r = c.post("/podcasts", &[("q", "zzzz\"><script>")]).await;
    assert!(r.body.contains("Nothing found"));
    for q in ["", "   ", "\"", "*", "NEAR(", "a OR", "title:x", "\0"] {
        let r = c.post("/podcasts", &[("q", q)]).await;
        assert_eq!(r.status, StatusCode::OK, "{q:?}");
    }
    // Another site can't make a member's browser search.
    let from = axum::http::Request::post("/podcasts")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("origin", "https://evil.example");
    let r = c.send(from, "q=rust".into()).await;
    assert!(r.status.is_client_error() && !r.body.contains("Bones"));
    assert!(w.asked().is_empty(), "a search asks no publisher");
}

#[tokio::test]
async fn long_results_come_in_pages() {
    let w = world_with(70, "").await;
    let mut c = w.as_("bob");
    let mut seen = std::collections::BTreeSet::new();
    let links = regex::Regex::new(r"/podcasts/show/(\d+)").unwrap();
    for (page, before, after) in [("0", false, true), ("1", true, true), ("2", true, false)] {
        let r = c
            .post("/podcasts", &[("q", "many"), ("hide", "1"), ("page", page)])
            .await;

        seen.extend(links.captures_iter(&r.body).map(|m| m[1].to_string()));
        assert_eq!(r.body.contains("Better matches"), before, "{page}");
        assert_eq!(r.body.contains("More shows"), after, "{page}");
        assert!(r.body.contains("type=\"hidden\" name=\"hide\""));
    }
    assert_eq!(seen.len(), 70);
    let r = c
        .post("/podcasts", &[("q", "many"), ("page", "4000000000")])
        .await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn an_address_opens_the_show_we_know_and_nothing_else() {
    let w = world().await;
    let mut c = w.as_("bob");
    for q in ["http://one.test/feed", "  HTTP://ONE.test/feed#x "] {
        let r = c.post("/podcasts", &[("q", q)]).await;
        assert_eq!(r.location.as_deref(), Some("/podcasts/show/1"), "{q}");
    }
    for q in [
        "https://private.test/feed?token=s3cret",
        "file:///etc/passwd",
        "://",
        "http://user:pw@one.test/x",
    ] {
        let r = c.post("/podcasts", &[("q", q)]).await;
        assert_eq!(r.status, StatusCode::OK, "{q}");
        assert!(
            r.body.contains("No show in our list has that address"),
            "{q}"
        );
    }
    assert!(w.asked().is_empty());
}

#[tokio::test]
async fn a_show_lists_its_episodes_and_runs_nothing_of_theirs() {
    let w = world().await;
    let mut c = w.as_("bob");
    let r = c.get("/podcasts/show/1").await;
    assert_eq!(r.status, StatusCode::OK);
    let b = &r.body[r.body.find("<main").unwrap()..];
    for has in [
        "Rust & Bones",
        "2 episodes",
        "https://one.example/give",
        "Second \"one\"",
        "1 h 2 min",
        "Ada</a> (host)",
        &episode("g2"),
    ] {
        assert!(b.contains(has), "{has}: {b}");
    }
    for not in ["alert(1)</", "spy.example", "javascript:", "<img"] {
        assert!(!b.contains(not), "{not}: {b}");
    }
    assert!(b.contains("/report?where=https%3A%2F%2F"), "{b}");
    assert!(!b.contains("Block this show"));
    assert!(r.body.contains("<title>n3xu5 // Rust & Bones · podcasts<"));
    // The publisher learns that this server reads, and nothing about who asked.
    let asked = w.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("n3xu5-podcasts/1"));
    for not in ["cookie", "referer", "bob", "forwarded", "authorization"] {
        assert!(!asked[0].to_lowercase().contains(not), "{not}: {asked:?}");
    }
    w.as_("alice").get("/podcasts/show/1").await;
    assert!(w.asked().is_empty(), "the second member reads our copy");
}

#[tokio::test]
async fn an_episode_plays_only_on_a_press() {
    let w = world().await;
    let mut c = w.as_("bob");
    let r = c.get(&episode("g2")).await;
    assert_eq!(r.status, StatusCode::OK);
    let tag = cap(&r.body, "(<audio[^>]*src=\"[^\"]*)");
    assert!(
        tag.contains("controls") && tag.contains("preload=\"none\""),
        "{tag}"
    );
    assert!(
        tag.contains("https://sound.example/2.mp3?a=1&b=%22%3E"),
        "{tag}"
    );
    assert!(r.body.contains("sees your internet address") && r.body.contains("13 MB"));
    assert!(r.body.contains("href=\"https://ok.example/\""));
    assert!(!r.body.contains("javascript:") && !r.body.contains("onclick"));
    assert!(
        csp(&r).ends_with("; media-src 'self' https:"),
        "{}",
        csp(&r)
    );
    assert!(csp(&r).contains("script-src"));
    assert_eq!(r.headers["referrer-policy"], "no-referrer");
    let r = c.get(&episode("g1")).await;
    assert!(r.body.contains("<video ") && r.body.contains(">explicit<"));
    // Only the page of an episode may load sound from elsewhere.
    for at in ["/podcasts", "/podcasts/show/1"] {
        assert!(!csp(&c.get(at).await).contains("media-src"), "{at}");
    }
    for at in [
        "/podcasts/show/1/nope",
        &episode("g9"),
        "/podcasts/show/99",
        "/podcasts/show/-1",
    ] {
        assert_eq!(c.get(at).await.status, StatusCode::NOT_FOUND, "{at}");
    }
    assert!(c.get("/podcasts/show/x").await.status.is_client_error());
}

#[tokio::test]
async fn a_long_serial_starts_at_its_beginning() {
    let w = world().await;
    let mut c = w.as_("bob");
    let r = c.get("/podcasts/show/5").await;
    assert!(r.body.contains("250 episodes, the first one first"));
    assert!(
        r.body.contains("Part 249 of it")
            && r.body.contains("Part 150 of it")
            && !r.body.contains("Part 149 of it")
    );
    assert!(r.body.contains("More episodes") && !r.body.contains("← Before"));
    let r = c.get("/podcasts/show/5?page=2").await;
    assert!(r.body.contains("Part 49 of it") && r.body.contains("Part 0 of it"));
    assert!(!r.body.contains("More episodes") && r.body.contains("← Before"));
    for page in ["18446744073709551615", "-1", "x"] {
        let r = c.get(&format!("/podcasts/show/5?page={page}")).await;
        assert_eq!(r.status, StatusCode::OK, "{page}");
    }
}

#[tokio::test]
async fn a_show_that_cant_be_shown_says_why() {
    let w = world().await;
    let mut c = w.as_("bob");
    for (id, status, says) in [
        (3, StatusCode::NOT_FOUND, "Rust Gone"),
        (2, StatusCode::BAD_GATEWAY, "500"),
        (4, StatusCode::NOT_FOUND, "don't want apps to list it"),
    ] {
        let r = c.get(&format!("/podcasts/show/{id}")).await;
        assert_eq!(r.status, status, "{id}");
        assert!(r.body.contains(says), "{id}: {}", r.body);
        assert!(!r.body.contains(".test/"), "{id}");
    }
}

#[tokio::test]
async fn an_admin_can_block_a_show_and_show_it_again() {
    let w = world().await;
    let (mut root, mut bob) = (w.as_("root"), w.as_("bob"));
    assert!(bob.get("/podcasts/show/1").await.status.is_success());
    w.asked();
    assert!(
        root.get("/podcasts/show/1")
            .await
            .body
            .contains("Block this show")
    );
    for bad in [
        &[("show", "1"), ("why", " ")][..],
        &[("show", "77"), ("why", "x")],
        &[("why", "x")],
    ] {
        assert_eq!(
            root.post("/podcasts/blocked", bad).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    let r = root
        .post(
            "/podcasts/blocked",
            &[("show", "1"), ("why", "sells <harm>")],
        )
        .await;
    assert_eq!(r.location.as_deref(), Some("/podcasts/blocked"));
    let r = root.get("/podcasts/blocked").await;
    assert!(
        r.body.contains("sells <harm>")
            && r.body.contains("root")
            && r.body.contains("Rust & Bones")
    );

    // Gone from each way in, at once, for everybody, also from our copy.
    for at in ["/podcasts/show/1", &episode("g2")] {
        let r = bob.get(at).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{at}");
        assert!(
            !r.body.contains("Bones") && !r.body.contains("harm"),
            "{at}"
        );
    }
    let r = bob.post("/podcasts", &[("q", "rust")]).await;
    assert!(!r.body.contains("Bones") && r.body.contains("Never Sleeps"));
    assert!(w.asked().is_empty(), "a blocked show is not read");

    let r = root
        .post("/podcasts/blocked", &[("lift", "http://one.test/feed")])
        .await;
    assert!(r.status.is_redirection());
    assert!(bob.get("/podcasts/show/1").await.status.is_success());
    assert!(
        root.get("/podcasts/blocked")
            .await
            .body
            .contains("No show is blocked")
    );
}

#[tokio::test]
async fn one_member_can_ask_only_so_often() {
    let w = world().await;
    let mut bob = w.as_("bob");
    for _ in 0..60 {
        assert_eq!(bob.get("/podcasts").await.status, StatusCode::OK);
    }
    for r in [
        bob.get("/podcasts/show/1").await,
        bob.post("/podcasts", &[("q", "rust")]).await,
    ] {
        assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
        assert!(!r.body.contains("Bones"));
    }
    assert!(w.asked().is_empty());
    assert_eq!(w.as_("alice").get("/podcasts").await.status, StatusCode::OK);
}

#[tokio::test]
async fn the_report_form_knows_which_show() {
    let w = world().await;
    let mut c = w.as_("bob");
    let page = c.get("/podcasts/show/1").await.body;
    let to = cap(&page, "href=\"(/report\\?where=[^\"]*)");
    let r = c.get(&to).await;
    assert!(r.body.contains("/podcasts/show/1"), "{}", r.body);
    let r = c.get("/report?where=%22%3E%3Cscript%3Ex&what=filled").await;
    assert!(!r.body.contains("filled"), "only the place is filled in");
}

#[tokio::test]
async fn one_member_cant_fill_the_room_for_reads() {
    let w = world().await;
    let podcasts = w.state.0.podcasts.as_ref().unwrap();
    let bob: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&w.state.db().await)
        .await
        .unwrap();
    let four: Vec<_> = (0..4)
        .map(|_| podcasts.wait(&format!("m{bob}"), "pages").unwrap())
        .collect();
    let r = w.as_("bob").get("/podcasts/show/1").await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        w.as_("alice").get("/podcasts/show/1").await.status,
        StatusCode::OK
    );
    drop(four);
    // Each page gives its place back, also the ones that say no.
    for _ in 0..6 {
        assert_eq!(
            w.as_("bob").get("/podcasts/show/1").await.status,
            StatusCode::OK
        );
        assert_eq!(
            w.as_("bob").get("/podcasts/show/3").await.status,
            StatusCode::NOT_FOUND
        );
    }
}

/// A page as the browser gets it. `Client` turns `&lt;` back into `<`, so it can't see a missing escape.
async fn raw(w: &World, at: &str, form: Option<&str>) -> String {
    use tower::ServiceExt as _;
    let req = Request::builder().uri(at).header("host", COOP);
    let req = req.header("cookie", "n3xu5_session=root");
    let req = match form {
        Some(f) => (req.method("POST"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(f.to_string().into()),
        None => req.body(axum::body::Body::empty()),
    };
    let res = n3xu5_web::router(w.state.clone()).oneshot(req.unwrap());
    let body = axum::body::to_bytes(res.await.unwrap().into_body(), 1 << 22);
    let page = String::from_utf8(body.await.unwrap().to_vec()).unwrap();
    page[page.find("<main").expect("a page")..].to_string()
}

#[tokio::test]
async fn no_text_of_a_stranger_becomes_part_of_the_page() {
    let w = world().await;
    let name = show_id(None, "http://evil.test/feed");
    let ep = format!("/podcasts/show/6/{}", episode_id(&name, "g"));
    let block = "show=6&why=%22%27%3E%3Czz%3E";
    let see = [
        // Where, what is sent, and a text that must be there.
        ("/podcasts", Some("q=evil"), "Evil &"),
        (
            "/podcasts",
            Some("q=%22%27%3E%3Czz%3E&page=1"),
            "Nothing found",
        ),
        ("/podcasts/show/6", None, "/podcasts/show/6/"),
        (ep.as_str(), None, "<audio"),
        (
            "/podcasts/blocked?show=%22%3E%3Czz%3E",
            None,
            "No show is blocked",
        ),
    ];
    let mut pages = Vec::new();
    for (at, form, there) in see {
        let page = raw(&w, at, form).await;
        assert!(page.contains(there), "{at}: {page}");
        pages.push(page);
    }
    w.as_("root")
        .send(
            Request::post("/podcasts/blocked")
                .header("content-type", "application/x-www-form-urlencoded"),
            block.into(),
        )
        .await;
    pages.push(raw(&w, "/podcasts/blocked", None).await);
    assert!(pages[5].contains("Evil &"), "{}", pages[5]);
    // A tag, with only whole attributes; what isn't one shows as text that has a `<`.
    let tag = regex::Regex::new(r#"^</?[a-z][a-z0-9]*(?: [a-z-]+(?:="[^"<>]*")?)*>"#).unwrap();
    let links = regex::Regex::new(r#"<a [^>]*href="http[^>]*>"#).unwrap();
    for page in &pages {
        for (at, _) in page.match_indices('<') {
            let near: String = page[at..].chars().take(200).collect();
            assert!(
                !near.starts_with("<zz") && tag.is_match(&page[at..]),
                "{near}"
            );
        }
        assert!(!page.contains("javascript:"));
        for l in links.find_iter(page) {
            assert!(
                l.as_str().contains("rel=\"noopener noreferrer nofollow\""),
                "{}",
                l.as_str()
            );
        }
    }
    // A length or a language that can't be true isn't shown.
    assert!(!pages[3].contains(" MB") && !pages[3].contains("lang="));
    assert!(
        raw(&w, "/podcasts/show/5", None)
            .await
            .contains("250 episodes")
    );
}

#[tokio::test]
async fn no_other_page_can_open_a_show_in_the_background() {
    let w = world().await;
    let mut c = w.as_("bob");
    let ep = episode("g1");
    for at in ["/podcasts/show/1", ep.as_str()] {
        for (name, value) in [
            ("sec-fetch-dest", "image"),
            ("sec-fetch-dest", "empty"),
            ("sec-purpose", "prefetch"),
        ] {
            let r = c
                .send(
                    Request::get(at).header(name, value),
                    axum::body::Body::empty(),
                )
                .await;
            assert_eq!(r.status, StatusCode::FORBIDDEN, "{at} {name} {value}");
        }
    }
    assert!(w.asked().is_empty());
    let visit = Request::get(ep.as_str()).header("sec-fetch-dest", "document");
    assert_eq!(
        c.send(visit, axum::body::Body::empty()).await.status,
        StatusCode::OK
    );
    // A sound or a picture that leads to "sign out" signs nobody out.
    let out = || Request::get("/mail/logout");
    let r = c
        .send(
            out().header("sec-fetch-dest", "audio"),
            axum::body::Body::empty(),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(c.get("/podcasts/show/1").await.status, StatusCode::OK);
    c.send(
        out().header("sec-fetch-dest", "document"),
        axum::body::Body::empty(),
    )
    .await;
    assert!(c.get("/podcasts/show/1").await.body.contains("sign in"));
}

#[tokio::test]
async fn an_admin_can_block_a_show_that_does_not_open() {
    let w = world().await;
    let mut root = w.as_("root");
    for id in ["3", "4"] {
        let r = root.get(&format!("/podcasts/show/{id}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert!(r.body.contains("/report?where="));
        let form = root
            .get(&cap(&r.body, "href=\"(/podcasts/blocked[^\"]*)"))
            .await;
        assert!(
            form.body.contains(&format!("value=\"{id}\"")),
            "{}",
            form.body
        );
        root.post("/podcasts/blocked", &[("show", id), ("why", "x")])
            .await;
    }
    let r = w.as_("bob").post("/podcasts", &[("q", "rust")]).await;
    assert!(
        !r.body.contains("Rust Gone")
            && !r.body.contains("Rust Closed")
            && r.body.contains("Bones")
    );
    assert!(
        !w.as_("bob")
            .get("/podcasts/show/3")
            .await
            .body
            .contains("Gone")
    );
}

#[tokio::test]
async fn a_block_counts_with_http_and_with_https_and_when_the_list_cant_be_read() {
    let w = world().await;
    let (mut root, mut bob) = (w.as_("root"), w.as_("bob"));
    // Another site can't block, or show again.
    for body in ["show=1&why=x", "lift=x"] {
        let from = Request::post("/podcasts/blocked")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("origin", "https://evil.example");
        assert_eq!(
            root.send(from, body.into()).await.status,
            StatusCode::FORBIDDEN
        );
    }
    assert!(
        root.get("/podcasts/blocked")
            .await
            .body
            .contains("No show is blocked")
    );
    root.post("/podcasts/blocked", &[("show", "1"), ("why", "x")])
        .await;
    assert_eq!(
        bob.get("/podcasts/show/7").await.status,
        StatusCode::NOT_FOUND
    );
    assert!(
        !bob.post("/podcasts", &[("q", "bones")])
            .await
            .body
            .contains("second time")
    );

    sqlx::raw_sql("DROP TABLE podcast_blocks")
        .execute(&w.state.db().await)
        .await
        .unwrap();
    w.asked();
    let r = bob.get("/podcasts/show/5").await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    let r = bob.post("/podcasts", &[("q", "rust")]).await;
    assert!(r.status.is_server_error() && !r.body.contains("Bones"));
    assert!(w.asked().is_empty());
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// At the level that the server runs with (§4.3). For the whole process: with one for this thread only,
/// tests that run at the same time can switch log lines off.
#[tokio::test]
async fn neither_the_log_nor_the_database_learns_what_a_member_looks_for() {
    let logs = Logs::default();
    let to = logs.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_writer(move || to.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .finish(),
    )
    .unwrap();
    tracing::info!("the log works");
    let w = world().await;
    let mut c = w.as_("bob");
    for at in [
        "/podcasts/show/1",
        &episode("g1"),
        "/podcasts/show/2",
        "/podcasts/show/3",
    ] {
        c.get(at).await;
    }
    for q in [
        "bones",
        "https://private.test/feed?token=s3cret",
        "http://one.test/feed",
    ] {
        c.post("/podcasts", &[("q", q)]).await;
    }
    let p = pass(&w, "bob").await;
    let body = |feed: &str| serde_json::json!({ "pass": p, "feed": feed, "show": "its-name", "episode": "its-episode" });
    for feed in [
        "http://one.test/feed",
        "http://two.test/feed",
        "https://private.test/feed?token=s3cret",
        "ftp://one.test",
    ] {
        ask(&w, body(feed), &[]).await;
    }
    // Also when something breaks.
    std::fs::write(w.dir.join("index.db"), "not a database").unwrap();
    c.post("/podcasts", &[("q", "bones")]).await;
    let broken = ask(&w, body("http://one.test/feed"), &[]).await;
    assert_eq!(broken.status, StatusCode::SERVICE_UNAVAILABLE);
    let log = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("the log works"));
    let db = w.state.db().await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let mut all = log;
    for t in tables {
        let sql = format!("SELECT * FROM \"{t}\"");
        // Tables of the full-text search have columns that can't be read like this.
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .fetch_all(&db)
            .await
            .unwrap_or_default();
        for r in rows {
            use sqlx::Row as _;
            for i in 0..r.len() {
                all.push_str(&r.try_get_unchecked::<String, _>(i).unwrap_or_default());
                all.push('\n');
            }
        }
    }
    assert!(all.contains("bob"), "the tables were read");
    for not in [
        "its-name",
        "its-episode",
        "one.test",
        "two.test",
        "gone.test",
        "Bones",
        "bones",
        "s3cret",
        "/podcasts/show",
    ] {
        assert!(!all.contains(not), "{not}");
    }
}

#[tokio::test]
async fn one_host_gives_two_feeds_at_a_time() {
    let w = world().await;
    let feeds = &w.state.0.podcasts.as_ref().unwrap().feeds;
    let all = (0..6).map(|i| async move {
        let at = format!("http://many.test/{i}");
        feeds.get(&at, now()).await.unwrap().feed.title.clone()
    });
    let all = futures_util::future::join_all(all).await;
    assert!(all.contains(&"Read with 2".to_string()), "{all:?}");
    assert!(
        all.iter()
            .all(|t| ["Read with 1", "Read with 2"].contains(&t.as_str())),
        "{all:?}"
    );
}

#[tokio::test]
async fn one_household_waits_for_four_answers_with_all_its_addresses() {
    let w = world().await;
    let podcasts = w.state.0.podcasts.as_ref().unwrap();
    let all: Vec<_> = (1..9)
        .map(|i| podcasts.wait(&format!("2001:db8::{i}"), "feeds"))
        .collect();
    assert_eq!(all.iter().filter(|w| w.is_some()).count(), 4);
    assert!(podcasts.wait("2001:db8:0:1::1", "feeds").is_some());
}

/// A question for a show as `/podcasts.mjs` asks it: no cookie, and the pass that members get.
async fn ask(w: &World, body: serde_json::Value, headers: &[(&'static str, &str)]) -> Res {
    let mut c = Client::on(&w.state);
    c.host = COOP.into();
    let mut req = Request::post("/api/podcasts/feeds").header("content-type", "application/json");
    for (n, v) in headers {
        req = req.header(*n, *v);
    }
    c.send(req, body.to_string().into()).await
}

async fn pass(w: &World, who: &str) -> String {
    let mut c = w.as_(who);
    let req = Request::post("/api/podcasts/pass").header("content-type", "application/json");
    let r = c.send(req, "{}".into()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    v["pass"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_page_reads_feeds_with_a_pass_that_names_nobody() {
    use serde_json::{Value, json};
    let w = world().await;
    let pass_bob = pass(&w, "bob").await;
    assert_eq!(pass_bob, pass(&w, "alice").await, "the same for all");
    let mut nobody = Client::on(&w.state);
    nobody.host = COOP.into();
    let req = || Request::post("/api/podcasts/pass").header("content-type", "application/json");
    let r = nobody.send(req(), "{}".into()).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let other = req().header("origin", "https://evil.example");
    let r = w.as_("bob").send(other, "{}".into()).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let one = "http://one.test/feed";
    let r = ask(&w, json!({ "pass": pass_bob, "feed": one }), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers["cache-control"], "no-store");
    let got: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(
        (&got["title"], &got["page"], &got["old"]),
        (
            &json!("Rust & Bones"),
            &json!("/podcasts/show/1"),
            &json!(false)
        )
    );
    let e = &got["episodes"][0];
    assert_eq!(e["page"], episode("g2").as_str());
    assert_eq!(e["id"], episode_id(&show_id(None, one), "g2"));
    assert_eq!(
        (&e["duration"], &e["video"], &got["episodes"][1]["video"]),
        (&json!(3723), &json!(false), &json!(true))
    );
    assert!(
        e["sound"]
            .as_str()
            .unwrap()
            .starts_with("https://sound.example/2.mp3")
    );
    assert_eq!(
        (&e["explicit"], &got["episodes"][1]["explicit"]),
        (&json!(false), &json!(true))
    );
    // With the name that a member's list has for the show, its episodes have the names of that list.
    let named = json!({ "pass": pass_bob, "feed": one, "show": "another", "episode": episode_id("another", "g1") });
    let got: Value = serde_json::from_str(&ask(&w, named, &[]).await.body).unwrap();
    assert_eq!(got["episodes"].as_array().unwrap().len(), 1);
    assert_eq!(got["episodes"][0]["page"], episode("g1").as_str());
    // Only the newest ones, or the one that is asked for.
    let long = "http://long.test/feed";
    let got: Value = serde_json::from_str(
        &ask(&w, json!({ "pass": pass_bob, "feed": long }), &[])
            .await
            .body,
    )
    .unwrap();
    assert_eq!(got["episodes"].as_array().unwrap().len(), 100);
    let last = json!({ "pass": pass_bob, "feed": long, "episode": episode_id(&show_id(None, long), "249") });
    let got: Value = serde_json::from_str(&ask(&w, last, &[]).await.body).unwrap();
    assert_eq!(got["episodes"][0]["title"], "Part 249 of it");

    w.asked();
    let root = |feed: &str| json!({ "pass": pass_bob, "feed": feed });
    for (body, status) in [
        (json!({ "pass": "", "feed": one }), StatusCode::UNAUTHORIZED),
        (
            json!({ "pass": "0".repeat(64), "feed": one }),
            StatusCode::UNAUTHORIZED,
        ),
        (json!({ "feed": one }), StatusCode::BAD_REQUEST),
        // Each episode's name is made from it, so a long one would take seconds.
        (
            json!({ "pass": pass_bob, "feed": one, "show": "x".repeat(65) }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "pass": pass_bob, "feed": one, "episode": "x".repeat(20_000) }),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (root("file:///etc/passwd"), StatusCode::BAD_REQUEST),
        (
            root("https://private.test/feed?token=s3cret"),
            StatusCode::NOT_FOUND,
        ),
        (root("http://gone.test/feed"), StatusCode::NOT_FOUND),
        (root("http://closed.test/feed"), StatusCode::NOT_FOUND),
        (root("http://two.test/feed"), StatusCode::BAD_GATEWAY),
    ] {
        let r = ask(&w, body.clone(), &[]).await;
        assert_eq!(r.status, status, "{body}: {}", r.body);
        assert!(!r.body.contains("episodes"));
    }
    assert!(w.asked().iter().all(|a| !a.contains("private.test")));
    let r = ask(&w, root(one), &[("origin", "https://evil.example")]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    w.as_("root")
        .post("/podcasts/blocked", &[("show", "1"), ("why", "x")])
        .await;
    assert_eq!(ask(&w, root(one), &[]).await.status, StatusCode::NOT_FOUND);

    // One address waits for four answers at most, and members are not in the way of each other.
    let podcasts = w.state.0.podcasts.as_ref().unwrap();
    // No address reaches a test, so it is "unknown" here.
    let one: Vec<_> = (0..4)
        .map(|_| podcasts.wait("unknown", "feeds").unwrap())
        .collect();
    assert_eq!(
        ask(&w, root(long), &[]).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    drop(one);
    let other: Vec<_> = (0..4)
        .map(|_| podcasts.wait("192.0.2.9", "feeds").unwrap())
        .collect();
    assert_eq!(ask(&w, root(long), &[]).await.status, StatusCode::OK);
    drop(other);
}

#[tokio::test]
async fn a_pass_is_good_for_two_days() {
    let w = world().await;
    let podcasts = w.state.0.podcasts.as_ref().unwrap();
    let day = 86_400;
    let noon = 20_000 * day + day / 2;
    let p = podcasts.pass(noon);
    for (at, good) in [
        (noon, true),
        (noon + day, true),
        (noon + 2 * day, false),
        (noon - day, false),
    ] {
        assert_eq!(podcasts.pass_ok(&p, at), good, "{at}");
    }
    let other = world().await;
    assert!(
        !other.state.0.podcasts.as_ref().unwrap().pass_ok(&p, noon),
        "each server has its own"
    );
}

#[tokio::test]
async fn the_buttons_are_for_a_member_with_keys_and_javascript() {
    let w = world().await;
    let db = w.state.db().await;
    let mut bob = w.as_("bob");
    let set = |sql: &'static str| sqlx::raw_sql(sql).execute(&db);
    set("UPDATE users SET data_pubkey = NULL, js_enabled = 1 WHERE handle = 'bob'")
        .await
        .unwrap();
    let r = bob.get("/podcasts/show/1").await;
    assert!(
        r.body.contains("one time first")
            && !r.body.contains("/podcasts.mjs")
            && !r.body.contains("/unlock.mjs")
    );
    set("UPDATE users SET data_pubkey = 'a key' WHERE handle = 'bob'")
        .await
        .unwrap();
    let r = bob.get(&episode("g2")).await;
    let name = show_id(None, "http://one.test/feed");
    for has in [
        "src=\"/podcasts.mjs\"",
        &format!("data-show=\"{name}\""),
        "data-feed=\"http://one.test/feed\"",
        "data-guid=\"g2\"",
        "data-newest=\"1798538400\"",
    ] {
        assert!(r.body.contains(has), "{has}");
    }
    // A show that says its own name has a second one, from its address. A date in the future hides
    // nothing that comes before it.
    let later = bob.get("/podcasts/show/17").await.body;
    let data = |name: &str| {
        later
            .split(&format!("data-{name}=\""))
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
    };
    assert_eq!(data("show"), "917393e3-1b1e-5cef-ace4-edaa54e1f810");
    assert_eq!(data("alt"), show_id(None, "http://later.test/feed"));
    assert!((now() - data("newest").parse::<i64>().unwrap()).abs() < 60);
    let my = bob.get("/podcasts/my").await;
    assert!(my.body.contains("id=\"pod-list\"") && my.body.contains("<noscript>"));
    set("UPDATE users SET js_enabled = 0 WHERE handle = 'bob'")
        .await
        .unwrap();
    assert!(
        !bob.get("/podcasts/show/1")
            .await
            .body
            .contains("/podcasts.mjs")
    );
    let my = bob.get("/podcasts/my").await;
    assert!(my.body.contains("JavaScript is off") && !my.body.contains("pod-list"));
    let mut nobody = Client::on(&w.state);
    nobody.host = COOP.into();
    assert!(
        nobody
            .get("/podcasts/my")
            .await
            .body
            .contains("/podcasts/login?return=/podcasts/my")
    );
}

/// Runs `script` on `/podcasts.mjs` as `t`, with `a` as its data.
fn in_browser(script: &str, args: &serde_json::Value) -> serde_json::Value {
    common::node::browser("podcasts.mjs", script, args, "UTC")
}

#[test]
fn the_browser_gives_shows_and_episodes_their_names() {
    use serde_json::json;
    let feed = "http://one.test/feed";
    let odd = "käse \u{1f9c0} & <b>";
    let args = json!({ "feed": feed, "odd": odd });
    let got = in_browser(
        "
        const d = { show: 'its-name', alt: 'other-name', feed: a.feed, title: 'T', newest: '7' };
        const follow = (shows, more) => t.steps.follow({ library: { shows }, ...more }, d).library[0].item;
        return {
          ids: [await t.episodeId('its-name', 'g2'), await t.episodeId('ü', a.odd), await t.episodeId('x', 'y'.repeat(2000))],
          first: follow(), other: follow([{ id: 'its-name', feed: 'http://b.test/' }]).id,
          kept: follow([], { favorites: { episodes: [{ show: 'its-name', feed: 'http://b.test/' }] } }).id,
          again: follow([{ id: 'its-name', feed: a.feed }]).id,
        };",
        &args,
    );
    let ids = [
        episode_id("its-name", "g2"),
        episode_id("ü", odd),
        episode_id("x", &"y".repeat(2000)),
    ];
    assert_eq!(got["ids"], json!(ids));
    assert_eq!(
        got["first"],
        json!({ "id": "its-name", "feed": feed, "title": "T", "seen": 7 })
    );
    assert_eq!(
        (&got["other"], &got["kept"], &got["again"]),
        (
            &json!("other-name"),
            &json!("other-name"),
            &json!("its-name")
        )
    );
}

#[test]
fn an_episode_is_new_until_it_is_heard_or_all_are_seen() {
    use serde_json::json;
    let got = in_browser(
        "
        const e = (id, published) => ({ id, published, title: id.toUpperCase() });
        const shows = [{ id: 's', feed: 'f', title: 'S', seen: 10 }, { id: 'u', feed: 'g', title: 'U' }, { id: 'broken', feed: 'h', title: 'B', seen: 0 }];
        const feeds = new Map([['s', { episodes: [e('a', 30), e('b', 11), e('c', 10), e('undated', null)] }], ['u', { episodes: [e('d', 20)] }]]);
        const all = t.fresh(shows, ['b'], feeds);
        return { ids: all.map(e => e.id), item: all[0].item, none: t.fresh(undefined, undefined, new Map()) };",
        &json!({}),
    );
    assert_eq!(got["ids"], json!(["a", "d"]));
    assert_eq!(
        got["item"],
        json!({ "id": "a", "show": "s", "feed": "f", "title": "A", "show_title": "S" })
    );
    assert_eq!(got["none"], json!([]));
}

/// "Done" with the real lists: not new, not in the queue, and no place in it.
#[test]
fn each_button_changes_only_its_own_part() {
    use serde_json::json;
    let got = in_browser(
        "
        const { change } = await import('./podcast-lists.mjs');
        const item = id => ({ id, show: 's', feed: 'f', title: id, show_title: 'S' });
        let all = { library: { shows: [{ id: 's', feed: 'f', title: 'S', seen: 1 }], queue: ['a', 'b', 'c'].map(item), later: 1 }, favorites: { episodes: [item('a')] }, places: { at: { a: { s: 5 }, b: { s: 6 } } }, heard: { episodes: ['z'] } };
        const seen = [];
        for (const [name, ...with_] of [['heard', 'a'], ['before', 'c', 'b'], ['before', 'c', null], ['favorite', item('b')], ['favorite', item('b')], ['unfavorite', 'a'], ['queue', item('b')], ['queue', item('d')], ['unqueue', 'c'], ['allSeen', [{ id: 'y', published: 9, item: { show: 's' } }, { id: 'x', published: 4, item: { show: 's' } }], 9], ['allSeen', [{ id: 'x', published: 4, item: { show: 's' } }], 9], ['allSeen', [{ id: 'later', published: 99, item: { show: 's' } }], 9], ['unfollow', 's']]) {
          for (const [record, steps] of Object.entries(t.steps[name](...with_))) all = { ...all, [record]: change(all[record], steps) };
          seen.push(name + ' ' + [all.library.queue, all.favorites.episodes].map(l => l.map(e => e.id).join('+')).join(' ') + ' ' + (all.library.shows[0]?.seen ?? '-'));
        }
        return { seen, most: t.steps.heard('x').heard[0].max, heard: all.heard.episodes, at: all.places.at, later: all.library.later };",
        &json!({}),
    );
    let steps = [
        "heard b+c a 1",
        "before c+b a 1",
        "before b+c a 1",
        "favorite b+c b+a 1",
        "favorite b+c b+a 1",
        "unfavorite b+c b 1",
        "queue b+c b 1",
        "queue b+c+d b 1",
        "unqueue b+d b 1",
        "allSeen b+d b 9",
        "allSeen b+d b 9",
        "allSeen b+d b 9",
        "unfollow b+d b -",
    ];
    assert_eq!(got["seen"], json!(steps));
    assert_eq!(got["most"], json!(10_000), "docs/formats/podcast-lists");
    assert_eq!(
        (&got["heard"], &got["at"], &got["later"]),
        (
            &json!(["later", "a", "z"]),
            &json!({ "b": { "s": 6 } }),
            &json!(1)
        )
    );
}

/// It asks for feeds without the sign-in, a few at a time, and gets one new pass for all of them.
#[test]
fn the_browser_asks_for_feeds_without_the_sign_in() {
    use serde_json::json;
    let got = in_browser(
        "
        let good = 'old', passes = 0, now = 0, most = 0, busy = 2;
        const asked = [], waits = [], cookies = new Set();
        const give = (status, body) => new Response(JSON.stringify(body), { status });
        globalThis.fetch = async (path, init) => {
          const body = JSON.parse(init.body);
          most = Math.max(most, ++now);
          await new Promise(ok => setTimeout(ok, 2));
          now--;
          if (path.endsWith('/pass')) { passes++; return give(200, { pass: good }); }
          cookies.add(init.credentials);
          if (body.pass !== good) return give(401, { error: 'old' });
          if (body.feed === 'busy' && busy-- > 0) return give(429, { error: 'wait' });
          if (body.feed === 'gone') return give(404, { error: 'not in the list' });
          if (body.feed === 'always') return give(429, { error: 'wait' });
          asked.push(body);
          return give(200, { title: body.feed });
        };
        const read = t.feedReader(async ms => { waits.push(ms); });
        await read({ feed: 'one', show: 's' });
        good = 'new';
        const seen = [];
        await t.each(['a', 'b', 'c', 'd', 'e', 'f', 'g'], async feed => { seen.push((await read({ feed })).title); });
        const passes_after = passes, most_after = most;
        await read({ feed: 'busy' });
        const gone = await read({ feed: 'gone' }).catch(e => e.message);
        const always = await read({ feed: 'always' }).catch(e => e.status);
        const feeds = [...asked].map(b => b.feed).join('');
        return { feeds, first: asked[0], seen: seen.sort().join(''), passes_after, most_after, gone, always, waits, cookies: [...cookies] };",
        &json!({}),
    );
    assert_eq!(
        got["first"],
        json!({ "pass": "old", "feed": "one", "show": "s" })
    );
    assert_eq!(
        (&got["seen"], &got["passes_after"], &got["most_after"]),
        (&json!("abcdefg"), &json!(2), &json!(3))
    );
    assert_eq!(
        (&got["gone"], &got["always"], &got["cookies"]),
        (&json!("not in the list"), &json!(429), &json!(["omit"]))
    );
    assert_eq!(
        got["waits"],
        json!([1000, 2000, 1000, 2000, 3000, 4000, 5000])
    );
}

/// Runs `script` with `common/podcast-dom.js`: a small page, and our server with real sealed lists.
fn on_page(script: &str) -> serde_json::Value {
    let all = format!("{}\n{script}", include_str!("common/podcast-dom.js"));
    in_browser(&all, &serde_json::json!({}))
}

#[test]
fn the_keyboard_stays_on_the_same_button_or_does_nothing() {
    use serde_json::json;
    let got = on_page(
        "
        await phone.change({ library: [show('s', 'f'), ...queued('1', '2', '3')] });
        site.feeds.f = feed(ep('b', 30), ep('a', 20));
        let p = await mine('#queue');
        const seen = [p.ids()];
        const after = async act => { await act; seen.push(p.ids() + ' ' + p.focus()); };
        await after(p.press('down', 0));
        await after(p.enter());
        await after(p.press('up', 2));
        await after(p.enter());
        await after(p.press('remove', 1));
        await after(p.enter());
        await after(p.enter());
        // The same row in another list, and its button does what that list says.
        await phone.change({ library: queued('9'), favorites: [{ do: 'add', in: 'episodes', item: item('9') }] });
        const two = await mine('#queue');
        two.tab('favorites');
        await two.press('remove', 0);
        const other = [(await phone.read('library')).queue.length, (await phone.read('favorites')).episodes.length];
        await phone.change({ library: [{ do: 'drop', in: 'queue', id: '9' }] });
        p = await mine();
        await after(p.press('add to queue', 0));
        await after(p.press('favorite', 0));
        await after(p.press('done', 0));
        await after(p.press('mark all as seen'));
        // Nothing is on the list twice, and a link goes to its page.
        const all = await phone.read('library');
        return { seen, other, queue: all.queue.length, favorites: (await phone.read('favorites')).episodes.map(e => e.id), shows: all.shows[0].seen };",
    );
    let seen = [
        "123",
        "213 down: E1",
        "231 link E1",
        "213 up: E1",
        "123 link E1",
        "13 remove: E3",
        "1 remove: E1",
        " Queue",
        "baall link Eb",
        "baall link Eb",
        "aall done: Ea",
        " New episodes",
    ];
    assert_eq!(got["seen"], json!(seen));
    assert_eq!(got["other"], json!([1, 0]));
    assert_eq!(
        (&got["queue"], &got["favorites"], &got["shows"]),
        (&json!(0), &json!(["b"]), &json!(20))
    );
}

#[test]
fn a_change_that_is_not_saved_stays_and_one_that_is_refused_stops_nothing() {
    use serde_json::json;
    let got = on_page(
        "
        await phone.change({ library: [show('s', 'f'), ...queued('1', '2')] });
        site.feeds.f = feed(ep('a', 20));
        const p = await mine();
        const free = p.closes();
        let off = true;
        site.fail = (path, body) => (body?.records && off ? 'net' : null);
        await p.press('favorite', 0);
        const lost = [p.state.className, p.state.textContent.trim(), p.closes(), p.focus()];
        await p.press('try again');
        const still = [p.focus(), p.closes()];
        off = false;
        await p.enter();
        const saved = [p.state.className, p.state.textContent, p.closes(), p.focus(), (await phone.read('favorites')).episodes.length];
        // Too large: no other try helps, and what frees space must go through.
        site.fail = (path, body) => (body?.records?.some(r => r.name === 'favorites') ? [413, { error: 'too large' }] : null);
        p.tab('favorites');
        await p.press('remove', 0);
        const refused = [p.state.textContent.trim(), p.closes()];
        p.tab('queue');
        await p.press('remove', 0);
        return { free, lost, still, saved, refused, then: [p.state.textContent, (await phone.read('library')).queue.length] };",
    );
    assert_eq!(got["free"], json!(true));
    assert_eq!(
        got["lost"],
        json!([
            "err",
            "Not saved yet: no network try again",
            false,
            "favorite: Ea"
        ])
    );
    assert_eq!(got["still"], json!(["try again", false]));
    assert_eq!(
        got["saved"],
        json!([
            "ok",
            "Added to your favorites.",
            true,
            "Added to your favorites.",
            1
        ])
    );
    assert_eq!(got["refused"], json!(["Not saved: too large", true]));
    assert_eq!(got["then"], json!(["Removed from your queue.", 1]));
}

#[test]
fn a_list_that_does_not_open_closes_no_other_one() {
    use serde_json::json;
    let got = on_page(
        "
        await phone.change({ library: [show('s', 'f'), ...queued('1')], favorites: [{ do: 'add', in: 'episodes', item: item('9') }], heard: [{ do: 'add', in: 'episodes', item: 'a' }] });
        site.feeds.f = feed(ep('b', 30), ep('a', 20));
        const body = site.records.favorites.body;
        site.records.favorites.body = (body[0] === 'A' ? 'B' : 'A') + body.slice(1);
        const p = await mine();
        const first = [p.ids(), p.state.className, p.state.textContent.includes('start that list again')];
        p.tab('favorites');
        const bad = p.text();
        p.tab('queue');
        const queue = p.ids();
        await p.press('start that list again, empty');
        p.tab('favorites');
        return { first, bad, queue, after: [p.text(), p.state.textContent], asked: site.asked.length };",
    );
    assert_eq!(got["first"], json!(["ball", "err", true]));
    assert_eq!(
        (&got["bad"], &got["queue"]),
        (&json!(["This list doesn't open."]), &json!("1"))
    );
    assert_eq!(got["after"], json!([["No favorites yet."], ""]));
    assert_eq!(got["asked"], json!(1), "no feed is read twice");
}

#[test]
fn shows_that_can_not_be_read_can_be_tried_again() {
    use serde_json::json;
    let got = on_page(
        "
        await phone.change({ library: [show('s', 'f'), show('u', 'g'), show('v', 'h')] });
        site.feeds.f = feed(ep('b', 30));
        let off = true, busy = 1;
        site.fail = path => (path.endsWith('/pass') && off ? 'net' : null);
        const p = await mine('#constructor');
        const more = () => p.at['pod-more'].textContent.trim();
        const none = [more(), site.passes, site.asked.length];
        off = false;
        site.feeds.g = feed();
        await p.press('try again');
        const one = [more(), p.ids(), site.passes, p.focus()];
        // The first load fails, and then works: one listener, and no old error.
        let first = true;
        site.fail = path => (path.endsWith('/library') && first ? (first = false, 'net') : null);
        const q = await mine();
        const failed = q.state.textContent.trim();
        await q.press('try again');
        // The server has no place for us, three times: the page asks again, and loses no show.
        let full = 3;
        const real = t.feedReader();
        const r = await mine('', async want => { if (full-- > 0) throw Object.assign(new Error('wait'), { status: 429 }); return real(want); });
        const waited = [full, r.ids(), r.at['pod-more'].textContent.trim()];
        return { none, one, waited, failed, after: [q.state.textContent, q.ids(), q.at['pod-tabs'].on.click.length] };",
    );
    assert_eq!(
        got["none"],
        json!([
            "Some of your shows can't be read now: 3. See \"shows\". try again",
            0,
            0
        ])
    );
    assert_eq!(
        got["one"],
        json!([
            "Some of your shows can't be read now: 1. See \"shows\". try again",
            "ball",
            1,
            "New episodes"
        ])
    );
    assert_eq!(
        (&got["waited"][1], &got["waited"][2]),
        (&json!("ball"), &got["one"][0])
    );
    assert_eq!(
        (&got["failed"], &got["after"]),
        (&json!("no network try again"), &json!(["", "ball", 1]))
    );
}

#[test]
fn the_buttons_of_an_episode_know_what_is_in_the_lists() {
    use serde_json::json;
    let got = on_page(
        "
        // The member follows a different show that says it has the same name, and has its episode 1.
        const old = await t.episodeId('g', '1');
        await phone.change({ library: [show('g', 'other')], favorites: [{ do: 'add', in: 'episodes', item: item(old, 'g', 'other') }] });
        const p = await its({ feed: 'f', guid: '1', episodeTitle: 'One' });
        const seen = [p.text().join()];
        for (const b of ['favorite', 'add to queue', 'follow']) { await p.press(b); seen.push(p.text().join() + ' | ' + p.focus()); }
        const [library, favorites] = [await phone.read('library'), await phone.read('favorites')];
        const names = [library.shows.map(s => s.id), library.queue.map(e => e.show), favorites.episodes.map(e => e.show)];
        const alt = await t.episodeId('alt', '1');
        // The feed says another name now. The list keeps the one that it has.
        const q = await its({ show: 'new-name', feed: 'f', guid: '1' });
        const later = q.text().join();
        for (const b of ['remove from favorites', 'remove from queue', 'stop following']) await q.press(b);
        const left = [await phone.read('library'), await phone.read('favorites')];
        const only = await its({ feed: 'f' });
        return { seen, names, right: favorites.episodes[0].id === alt, later, left: [left[0].shows.length, left[0].queue.length, left[1].episodes.length], only: only.text() };",
    );
    let seen = [
        "follow,favorite,add to queue",
        "follow,remove from favorites,add to queue | remove from favorites",
        "follow,remove from favorites,remove from queue | remove from queue",
        "stop following,remove from favorites,remove from queue | stop following",
    ];
    assert_eq!(got["seen"], json!(seen));
    assert_eq!(got["names"], json!([["g", "alt"], ["alt"], ["alt", "g"]]));
    assert_eq!(
        (&got["right"], &got["later"]),
        (
            &json!(true),
            &json!("stop following,remove from favorites,remove from queue")
        )
    );
    assert_eq!(
        (&got["left"], &got["only"]),
        (&json!([1, 0, 1]), &json!(["follow"]))
    );
}

#[tokio::test]
async fn an_old_copy_says_so_and_600_a_minute_are_enough() {
    let w = world().await;
    let tired = "http://tired.test/feed";
    let podcasts = w.state.0.podcasts.as_ref().unwrap();
    podcasts.feeds.get(tired, now() - 3 * 86_400).await.unwrap();
    let body = serde_json::json!({ "pass": pass(&w, "bob").await, "feed": tired });
    let r = ask(&w, body.clone(), &[]).await;
    assert!(r.body.contains("\"old\":true"), "{}", r.body);
    let limits = w.state.limiters().await;
    while limits.allow(n3xu5_web::ratelimit::Bucket::PodcastFeeds, "unknown") {}
    assert_eq!(
        ask(&w, body, &[]).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[test]
fn an_episode_goes_on_where_it_stopped_on_another_device() {
    use serde_json::json;
    let got = on_page(
        "
        const id = await t.episodeId('g', '1');
        const p = await its({ feed: 'f', guid: '1', episodeTitle: 'One' });
        const said = () => p.state.textContent.trim();
        const at = async () => (await phone.read('places')).at?.[id];
        // Three seconds are not a start. A minute is, and it is saved when the sound stops.
        p.sound.play(); p.sound.runs(3); p.sound.pause(); await p.done();
        const seen = [await at()];
        p.sound.play(); p.sound.runs(60.7); p.sound.pause(); await p.done();
        seen.push(await at(), (await phone.read('library')).queue.map(e => [e.id === id, e.show, e.title]), p.text().join());
        // Two minutes later while it plays, and when the page goes out of view.
        const real = Date.now;
        p.sound.play(); p.sound.runs(10); await p.done();
        seen.push(await at());
        Date.now = () => real() + 121e3;
        p.sound.runs(10); await p.done();
        Date.now = real;
        seen.push(await at());
        p.sound.runs(5); p.hide(); await p.done();
        seen.push(await at(), said());
        // The member takes it out of the queue: it does not come back by itself.
        await p.press('remove from queue');
        p.sound.runs(5); p.sound.pause(); await p.done();
        seen.push(p.text().join());
        // A different device. Nothing moves before the member presses play.
        const q = await its({ feed: 'f', guid: '1', episodeTitle: 'One' });
        const before = q.sound.currentTime;
        await phone.change({ library: queued('2') });
        q.sound.play();
        const goes = [before, q.sound.currentTime, q.state.textContent];
        q.sound.runs(600); await q.done();
        return { seen, goes, end: [await at(), (await phone.read('heard')).episodes[0] === id, q.state.textContent, q.state.querySelector('a').href] };",
    );
    let after = "follow,favorite,remove from queue";
    assert_eq!(
        got["seen"],
        json!([
            null,
            [63, 600],
            [[true, "g", "One"]],
            after,
            [63, 600],
            [83, 600],
            [88, 600],
            "",
            "follow,favorite,add to queue"
        ])
    );
    assert_eq!(got["goes"], json!([0, 93, "It goes on at 1:33."]));
    assert_eq!(
        got["end"],
        json!([null, true, "Finished. Your queue ", "/podcasts/my#queue"])
    );
}

#[test]
fn a_place_waits_for_the_network_and_only_the_newest_one_is_saved() {
    use serde_json::json;
    let got = on_page(
        "
        const p = await its({ feed: 'f', guid: '1', episodeTitle: 'One' });
        let off = true, saves = 0;
        site.fail = (path, body) => (body?.records ? (saves++, off ? 'net' : null) : null);
        p.sound.play(); p.sound.runs(30); p.sound.pause(); await p.done();
        const lost = [p.state.textContent.trim(), p.closes()];
        off = false;
        p.sound.play(); p.sound.runs(30); p.sound.pause(); await p.done();
        const at = Object.values((await phone.read('places')).at);
        return { lost, at, after: [p.state.textContent, p.closes()] };",
    );
    assert_eq!(
        got["lost"],
        json!(["Not saved yet: no network try again", false])
    );
    assert_eq!(
        (&got["at"], &got["after"]),
        (&json!([[60, 600]]), &json!(["", true]))
    );
}

#[test]
fn the_queue_goes_on_until_the_member_or_the_timer_stops_it() {
    use serde_json::json;
    let got = on_page(
        "
        await phone.change({ library: queued('1', '2', '3', '4'), places: [{ do: 'set', in: 'at', id: '2', value: [100, 600] }, { do: 'set', in: 'at', id: '4', value: [598, 600] }] });
        site.feeds.f = feed(ep('1', 1), ep('2', 2), { ...ep('3', 3), video: true }, ep('4', 4));
        const p = await mine('#queue');
        const now = () => [p.at['pod-title'].textContent, p.sound.src.slice(-5), Math.round(p.sound.currentTime), p.sound.paused, p.state.textContent];
        const rows = p.text().slice(1, 2);
        const seen = [p.at['pod-now'].hidden ?? true];
        const saw = async act => { act(); await p.done(); seen.push([...now(), p.ids()]); };
        await saw(() => p.press('play', 0));
        const focus = p.focus();
        await saw(() => p.sound.runs(600));
        await saw(() => p.sound.runs(600));
        // It was nearly at its end, so it starts again.
        await saw(() => p.press('play', 1));
        await saw(() => p.press('up', 1));
        await saw(() => p.press('play', 0));
        p.field('stop after').choose('end');
        await saw(() => p.sound.runs(600));
        const timer = p.field('stop after').value;
        p.sound.blocked = true;
        await phone.change({ library: queued('1') });
        const q = await mine('#queue');
        q.sound.blocked = true;
        await q.press('play', 1);
        return { rows, seen, focus, timer, wait: q.state.textContent };",
    );
    assert_eq!(
        got["rows"],
        json!(["E2S · at 1:40 of 10:00play up down remove"])
    );
    let seen = json!([
        true,
        ["E1", "1.mp3", 0, false, "", "1234"],
        ["E2", "2.mp3", 100, false, "It goes on at 1:40.", "234"],
        [
            "E2",
            "2.mp3",
            600,
            true,
            "The next one in your queue is a video: E3. Press \"play\" in its row.",
            "34"
        ],
        ["E4", "4.mp3", 0, false, "", "34"],
        ["E4", "4.mp3", 0, false, "Now number 1.", "43"],
        ["E4", "4.mp3", 0, false, "", "43"],
        ["E4", "4.mp3", 600, true, "Finished.", "3"],
    ]);
    assert_eq!(got["seen"], seen);
    assert_eq!((&got["focus"], &got["timer"]), (&json!("E1"), &json!("")));
    assert_eq!(
        got["wait"],
        json!("Your browser waits for you: press play in the player.")
    );
}

#[test]
fn the_player_remembers_speed_and_skips_and_obeys_the_headphones() {
    use serde_json::json;
    let got = on_page(
        "
        const p = await its({ feed: 'f', guid: '1', episodeTitle: 'One' });
        const keys = () => p.at['pod-player'].querySelectorAll('button').map(b => b.textContent).join();
        const first = [keys(), p.sound.playbackRate];
        p.field('speed').choose('1.5'); await p.done();
        p.field('skip back').choose('10'); await p.done();
        p.sound.play(); p.sound.runs(100);
        const press = n => { p.at['pod-player'].querySelectorAll('button')[n].click(); return p.sound.currentTime; };
        const skips = [press(0), press(1)];
        phoneButtons.seekbackward(); skips.push(p.sound.currentTime);
        phoneButtons.seekto({ seekTime: 595 }); skips.push(press(1));
        phoneButtons.seekto({ seekTime: 4 }); skips.push(press(0));
        const says = navigator.mediaSession.metadata;
        // The timer, with a clock that runs fast.
        const real = globalThis.setTimeout;
        let timer = null;
        globalThis.setTimeout = (act, ms) => { timer = [ms, act]; };
        p.field('stop after').choose('30');
        globalThis.setTimeout = real;
        timer[1](); await p.done();
        const slept = [timer[0], p.sound.paused, p.state.textContent];
        await phone.change({ library: queued('1') });
        site.feeds.f = feed(ep('1', 1));
        const q = await mine('#queue');
        await q.press('play', 0);
        q.field('go on').checked = false; q.field('go on').fire('change'); await q.done();
        return { first, skips, says: [says.title, says.artist], slept, other: [q.sound.playbackRate, q.field('skip back').value], kept: (await phone.read('private')).settings };",
    );
    assert_eq!(got["first"], json!(["back 15 s,forward 30 s", 1]));
    assert_eq!(got["skips"], json!([90, 120, 110, 600, 0]));
    assert_eq!(got["says"], json!(["One", "S"]));
    assert_eq!(
        got["slept"],
        json!([1_800_000, true, "The sleep timer stopped the sound."])
    );
    assert_eq!(got["other"], json!([1.5, "10"]));
    assert_eq!(
        got["kept"],
        json!({ "speed": 1.5, "back": 10, "go_on": false })
    );
}
