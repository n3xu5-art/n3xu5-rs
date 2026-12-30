//! `/podcasts` (docs/design/PODCASTS.md §2) from a member's side: an index of made-up shows, and a
//! publisher on this computer.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use common::*;
use n3xu5_podcast::{episode_id, show_id};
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
    ] {
        assert_eq!(c.get(at).await.status, StatusCode::NOT_FOUND, "{at}");
    }
    for at in ["/podcasts", "/podcasts/blocked"] {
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
        .map(|_| podcasts.wait(bob, "pages").unwrap())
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
    // Also when something breaks.
    std::fs::write(w.dir.join("index.db"), "not a database").unwrap();
    c.post("/podcasts", &[("q", "bones")]).await;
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
