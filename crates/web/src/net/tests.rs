//! Each rule of PODCASTS.md §4.3, against a real server on this computer. Names ending in `.test`
//! lead to it (the resolver below gives its port, which the library uses when an address names
//! none), and every other name goes through the real resolver.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::Response;
use futures_util::StreamExt;

use super::*;

#[test]
fn only_public_addresses_pass() {
    for ok in [
        "93.184.215.14",
        "1.1.1.1",
        "2606:4700::1111",
        "2001:4860:4860::8888",
        "::ffff:8.8.8.8",
    ] {
        assert!(is_public(ok.parse().unwrap()), "{ok}");
    }
    for bad in [
        "127.0.0.1",
        "10.1.2.3",
        "172.18.0.5",
        "192.168.1.1",
        "100.64.0.7",
        "100.127.255.1",
        "169.254.1.1",
        "0.0.0.0",
        "255.255.255.255",
        "198.18.0.1",
        "192.0.0.8",
        "192.88.99.1",
        "224.0.0.1",
        "240.0.0.1",
        "203.0.113.5",
        "::1",
        "::",
        "::127.0.0.1", // IPv4-compatible
        "::10.0.0.1",
        "fd7a:115c:a1e0::1",
        "fe80::1",
        "fec0::1", // site-local
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::ffff:0:127.0.0.1", // IPv4-translated
        "2001:db8::1",
        "3fff::1",
        "2002:7f00:1::1",                       // 6to4 around 127.0.0.1
        "2002:0808:0808::1", // and around a public one: the relay decides where it goes
        "2001:0:4136:e378:8000:63bf:3fff:fdd2", // Teredo
        "64:ff9b::a00:1",
        "64:ff9b:1::a00:1",
        "100::1",
        "ff02::1",
    ] {
        assert!(!is_public(bad.parse().unwrap()), "{bad}");
    }
}

#[test]
fn only_dotted_dns_names_are_hosts() {
    for ok in ["example.org", "mail.example.co.uk", "xn--bcher-kva.example"] {
        assert!(public_dns_name(ok), "{ok}");
    }
    for bad in [
        "localhost",
        "gitea",
        "127.0.0.1",
        "[::1]",
        "example.org:8443",
        "a/b.example",
        "-x.example",
        "example.123",
        "example.org.",
        "",
    ] {
        assert!(!public_dns_name(bad), "{bad}");
    }
}

/// `*.test` is the server of this test; `private.example` is a name that a stranger pointed at
/// this computer.
struct ToTheTest(u16);

impl Resolve for ToTheTest {
    fn resolve(&self, name: Name) -> Resolving {
        if name.as_str().ends_with(".test") {
            let at = SocketAddr::from(([127, 0, 0, 1], self.0));
            return Box::pin(async move { Ok(Box::new(std::iter::once(at)) as Addrs) });
        }
        PublicOnly(vec![]).resolve(name)
    }
}

/// What the server saw of each request: `host path`, and its `Authorization`.
type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

fn gz(b: &[u8]) -> Vec<u8> {
    let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    w.write_all(b).unwrap();
    w.finish().unwrap()
}

/// 16 MiB of nothing in about 16 KiB.
static BOMB: LazyLock<Vec<u8>> = LazyLock::new(|| gz(&vec![0u8; 16 << 20]));

const FEED: &[u8] = b"<rss><channel><title>A show</title></channel></rss>";

async fn answer(State((seen, sent)): State<(Seen, Arc<AtomicUsize>)>, req: Request) -> Response {
    let (parts, _) = req.into_parts();
    let h = |n: &str| {
        let v = parts.headers.get(n)?;
        Some(v.to_str().unwrap().to_string())
    };
    let host = h("host").unwrap();
    let path = parts.uri.path().to_string();
    seen.lock()
        .unwrap()
        .push((format!("{host}{path}"), h("authorization")));
    let to = |code: u16, at: &str| {
        Response::builder()
            .status(code)
            .header("location", at)
            .body(Body::empty())
            .unwrap()
    };
    let packed = |how: &str, b: Vec<u8>| {
        Response::builder()
            .header("content-encoding", how)
            .body(Body::from(b))
            .unwrap()
    };
    match path.as_str() {
        "/feed" => Response::builder()
            .header("etag", "\"v1\"")
            .body(Body::from(FEED))
            .unwrap(),
        "/what-we-send" => Response::new(Body::from(format!(
            "{:?} {:?} {:?} {:?}",
            h("accept-encoding"),
            h("user-agent"),
            h("if-none-match"),
            h("referer"),
        ))),
        "/unchanged" => Response::builder().status(304).body(Body::empty()).unwrap(),
        "/broken" => Response::builder()
            .status(503)
            .header("retry-after", "120")
            .body(Body::from("a page of an error"))
            .unwrap(),
        "/packed" => packed("gzip", gz(FEED)),
        "/packed-x" => packed("X-GZIP", gz(FEED)),
        "/packed-many" => packed("gzip", gz(b"").repeat(50_000)),
        "/packed-empty-blocks" => {
            let mut b = gz(b"")[..10].to_vec();
            b.extend([0, 0, 0, 0xff, 0xff].repeat(1 << 20)); // stored blocks with nothing in them
            packed("gzip", b)
        }
        "/unchanged-br" => Response::builder()
            .status(304)
            .header("content-encoding", "br")
            .body(Body::empty())
            .unwrap(),
        "/to-utf8" => Response::builder()
            .status(301)
            .header("location", "/\u{e9}t\u{e9}".as_bytes())
            .body(Body::empty())
            .unwrap(),
        "/packed-false" => packed("gzip", b"this is not gzip".to_vec()),
        "/packed-cut" => {
            let mut b = gz(&FEED.repeat(100));
            b.truncate(b.len() / 2);
            packed("gzip", b)
        }
        "/packed-other" => packed("br", b"?".to_vec()),
        "/bomb" => packed("gzip", BOMB.clone()),
        "/endless" => {
            let piece = futures_util::stream::repeat(vec![b'x'; 16 << 10]).map(move |b| {
                sent.fetch_add(b.len(), Ordering::SeqCst);
                Ok::<_, std::io::Error>(b)
            });
            Response::new(Body::from_stream(piece))
        }
        "/drip" => {
            let drops = futures_util::stream::unfold((), |()| async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                Some((Ok::<_, std::io::Error>("x"), ()))
            });
            Response::new(Body::from_stream(drops))
        }
        "/silent" => {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Response::new(Body::empty())
        }
        "/gone-to-relative" => to(301, "feed"),
        "/gone-to-other" => to(308, "http://b.test/feed"),
        "/for-now" => to(302, "/feed"),
        "/good-then-now" => to(301, "/for-now"),
        "/loop" => to(302, "/loop"),
        "/no-place" => Response::builder().status(302).body(Body::empty()).unwrap(),
        "/to" => {
            let at = parts.uri.query().unwrap();
            let at = url::form_urlencoded::parse(at.as_bytes()).next().unwrap();
            to(302, &at.1)
        }
        _ => Response::builder().status(404).body(Body::empty()).unwrap(),
    }
}

struct Test {
    out: Outside,
    seen: Seen,
    sent: Arc<AtomicUsize>,
    port: u16,
}

impl Test {
    async fn new() -> Self {
        let (seen, sent) = (Seen::default(), Arc::new(AtomicUsize::new(0)));
        let app = Router::new()
            .fallback(answer)
            .with_state((seen.clone(), sent.clone()));
        let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = at.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(at, app).await.unwrap() });
        let ours = Ours {
            domains: vec!["ours.test".into()],
            addresses: vec![],
        };
        let out = Outside::with_resolver(ours, "a-test/1", Arc::new(ToTheTest(port))).unwrap();
        Self {
            out,
            seen,
            sent,
            port,
        }
    }
    async fn read(&self, at: &str) -> Result<Page, Refused> {
        self.out.read(at, &Ask::new(5, 1 << 20)).await
    }
    async fn no(&self, at: &str) -> Refused {
        match self.read(at).await {
            Ok(p) => panic!("{at} answered {}", p.status),
            Err(e) => e,
        }
    }
    fn saw(&self) -> Vec<String> {
        let seen = std::mem::take(&mut *self.seen.lock().unwrap());
        seen.into_iter().map(|(at, _)| at).collect()
    }
}

#[tokio::test]
async fn an_ordinary_feed_is_read() {
    let t = Test::new().await;
    let page = t.read("http://a.test/feed").await.unwrap();
    assert_eq!((page.status.as_u16(), &page.body[..]), (200, FEED));
    assert_eq!(page.headers["etag"], "\"v1\"");
    assert_eq!(page.moved, None);
    // A port that says what the scheme says already is the same address.
    assert_eq!(t.saw(), ["a.test/feed"]);

    let mut ask = Ask::new(0, 1000);
    ask.headers
        .insert("if-none-match", "\"v1\"".parse().unwrap());
    let page = t.out.read("http://a.test/what-we-send", &ask).await;
    assert_eq!(
        String::from_utf8(page.unwrap().body).unwrap(),
        r#"Some("gzip") Some("a-test/1") Some("\"v1\"") None"#
    );
}

#[tokio::test]
async fn an_answer_that_is_not_200_has_its_headers_and_no_body() {
    let t = Test::new().await;
    let page = t.read("http://a.test/unchanged").await.unwrap();
    assert_eq!((page.status.as_u16(), page.body.len()), (304, 0));
    let page = t.read("http://a.test/unchanged-br").await.unwrap();
    assert_eq!(page.status.as_u16(), 304, "however it says it is packed");
    let page = t.read("http://a.test/broken").await.unwrap();
    assert_eq!((page.status.as_u16(), page.body.len()), (503, 0));
    assert_eq!(page.headers["retry-after"], "120");
}

/// The gap that was here until 2026-12-30: the library asks no resolver for a host that is numbers.
#[tokio::test]
async fn numbers_are_never_a_host() {
    let t = Test::new().await;
    let port = t.port;
    for at in [
        "http://127.0.0.1/feed".to_string(),
        format!("http://127.0.0.1:{port}/feed"),
        format!("http://[::1]:{port}/feed"),
        format!("http://[::ffff:127.0.0.1]:{port}/feed"),
        "http://2130706433/feed".into(), // 127.0.0.1 as one number
        "http://0x7f.1/feed".into(),
        "http://0177.0.0.1/feed".into(),
        "http://127.1/feed".into(),
        "http://1.1.1.1/feed".into(), // a public one too
        "http://\u{ff11}\u{ff12}\u{ff17}.0.0.1/feed".into(), // wide digits
    ] {
        assert_eq!(t.no(&at).await, Refused::Address, "{at}");
        let through = format!(
            "http://a.test/to?at={}",
            url::form_urlencoded::byte_serialize(at.as_bytes()).collect::<String>()
        );
        assert_eq!(t.no(&through).await, Refused::Address, "a move to {at}");
    }
    assert!(t.saw().iter().all(|s| s.starts_with("a.test/to")));
}

#[tokio::test]
async fn other_schemes_ports_and_names_are_refused() {
    let t = Test::new().await;
    for at in [
        "",
        "feed",
        "file:///etc/passwd",
        "ftp://a.test/feed",
        "gopher://a.test/feed",
        "data:text/xml,<rss/>",
        "http://localhost/feed",
        "http://gitea/feed",
        "http://a.test./feed",
        "http://a.test:8080/feed",
        "http://a.test:22/feed",
        "http://user:secret@a.test/feed", // no login unless it was asked for
        "http://user@a.test/feed",
        "http://ours.test/feed",
        "http://OURS.test/feed",
        "http://media.nova.ours.test/feed",
    ] {
        assert_eq!(t.no(at).await, Refused::Address, "{at}");
    }
    assert!(t.saw().is_empty(), "nothing was asked");
    // Not ours, although it ends with the same letters.
    assert!(t.read("http://notours.test/feed").await.is_ok());
}

#[tokio::test]
async fn names_that_lead_to_a_private_address_are_refused() {
    let to = |ours: Vec<IpAddr>, name: &'static str| async move {
        PublicOnly(ours)
            .resolve(name.parse().unwrap())
            .await
            .is_ok()
    };
    assert!(!to(vec![], "localhost").await);
    // Numbers resolve to themselves, which stands in for a stranger's name here.
    assert!(!to(vec![], "10.0.0.1").await);
    assert!(to(vec![], "93.184.215.14").await);
    // The server's own public address: a stranger's name can point at it, in either form.
    let own = "93.184.215.14".parse().unwrap();
    assert!(!to(vec![own], "93.184.215.14").await);
    assert!(!to(vec![own], "::ffff:93.184.215.14").await);
    assert!(to(vec![own], "1.1.1.1").await);
}

/// The client itself has the resolver above: past every other check, `localhost` with an open port
/// is still not reached.
#[tokio::test]
async fn the_client_itself_reaches_no_private_address() {
    let t = Test::new().await;
    let at = format!("http://localhost:{}/feed", t.port);
    assert!(reqwest::get(&at).await.is_ok(), "the port is open");
    t.saw();
    let out = Outside::new(Ours::default(), "t").unwrap();
    assert!(out.client.get(&at).send().await.is_err());
    assert!(t.saw().is_empty());
}

#[test]
fn ours_is_written_in_any_form() {
    let ours = Ours {
        domains: vec!["Ours.Example.".into()],
        addresses: vec!["::ffff:93.184.215.14".parse().unwrap()],
    }
    .plain();
    assert!(ours.has_host("a.ours.example") && ours.has_host("ours.example"));
    assert_eq!(ours.addresses, ["93.184.215.14".parse::<IpAddr>().unwrap()]);
}

#[tokio::test]
async fn moves_are_followed_and_counted() {
    let t = Test::new().await;
    let page = t.read("http://a.test/gone-to-relative").await.unwrap();
    assert_eq!(page.body, FEED);
    assert_eq!(page.moved.unwrap().as_str(), "http://a.test/feed");
    let page = t.read("http://a.test/gone-to-other").await.unwrap();
    assert_eq!(page.moved.unwrap().as_str(), "http://b.test/feed");
    // Only for now: the old address stays the right one.
    assert_eq!(t.read("http://a.test/for-now").await.unwrap().moved, None);
    // For good, then for now: the address in the middle is the one to keep.
    let page = t.read("http://a.test/good-then-now").await.unwrap();
    assert_eq!(page.moved.unwrap().as_str(), "http://a.test/for-now");
    t.saw();

    assert_eq!(t.no("http://a.test/loop").await, Refused::Moves);
    assert_eq!(t.saw().len(), 6, "the first one and five moves");
    let e = t
        .out
        .read("http://a.test/for-now", &Ask::new(0, 1000))
        .await;
    assert_eq!(e.err().unwrap(), Refused::Moves);
    assert_eq!(t.no("http://a.test/no-place").await, Refused::Address);
    let page = t.read("http://a.test/to-utf8").await.unwrap();
    assert_eq!(page.moved.unwrap().as_str(), "http://a.test/%C3%A9t%C3%A9");
}

#[tokio::test]
async fn a_move_obeys_the_same_rules() {
    let t = Test::new().await;
    for at in [
        "http://localhost/feed",
        "http://ours.test/feed",
        "http://a.test:8080/feed",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "http://name:word@b.test/feed",
        "http://[::1]/feed",
    ] {
        let e = t.no(&format!("http://a.test/to?at={at}")).await;
        assert_eq!(e, Refused::Address, "{at}");
    }
    assert!(t.saw().iter().all(|s| s.starts_with("a.test/")));
}

#[test]
fn a_move_from_https_to_http_is_refused() {
    let go = |from: &str, to: &str| {
        let mut h = HeaderMap::new();
        h.insert("location", to.parse().unwrap());
        next(&from.parse().unwrap(), &h).map(|u| u.to_string())
    };
    let no = Err(Refused::Downgrade);
    assert_eq!(go("https://a.example/x", "http://a.example/x"), no);
    assert_eq!(
        go("http://a.example/x", "https://a.example/x").unwrap(),
        "https://a.example/x"
    );
    // Without a scheme, it keeps the one it had.
    assert_eq!(
        go("https://a.example/x", "//b.example/y").unwrap(),
        "https://b.example/y"
    );
}

#[tokio::test]
async fn a_login_goes_to_the_first_host_only() {
    let t = Test::new().await;
    let mut ask = Ask::new(5, 1000);
    ask.login = true;
    let go = async |path: &str| {
        let at = format!("http://name:pass%2Bword@a.test{path}");
        let page = t.out.read(&at, &ask).await.unwrap();
        (page.moved, std::mem::take(&mut *t.seen.lock().unwrap()))
    };
    // base64 of "name:pass+word"
    let auth = Some("Basic bmFtZTpwYXNzK3dvcmQ=".to_string());
    let (moved, seen) = go("/gone-to-relative").await;
    assert_eq!(
        seen,
        [
            ("a.test/gone-to-relative".into(), auth.clone()),
            ("a.test/feed".into(), auth.clone())
        ]
    );
    // On the same host the new address keeps the login, or it would not open the next time.
    assert_eq!(
        moved.unwrap().as_str(),
        "http://name:pass%2Bword@a.test/feed"
    );
    let (moved, seen) = go("/gone-to-other").await;
    assert_eq!(
        seen,
        [
            ("a.test/gone-to-other".into(), auth),
            ("b.test/feed".into(), None)
        ]
    );
    assert_eq!(moved.unwrap().as_str(), "http://b.test/feed");
}

#[test]
fn a_login_survives_only_a_move_to_https_on_the_same_host() {
    let keeps = |a: &str, b: &str| keeps_login(&a.parse().unwrap(), &b.parse().unwrap());
    assert!(keeps("http://a.example/x", "http://a.example/y"));
    assert!(keeps("http://a.example/x", "https://a.example/x"));
    assert!(!keeps("https://a.example/x", "http://a.example/x"));
    assert!(!keeps("https://a.example/x", "https://b.a.example/x"));
}

#[tokio::test]
async fn packed_answers_are_unpacked_or_refused() {
    let t = Test::new().await;
    assert_eq!(t.read("http://a.test/packed").await.unwrap().body, FEED);
    assert_eq!(t.read("http://a.test/packed-x").await.unwrap().body, FEED);
    for at in ["false", "cut", "other", "many"] {
        let e = t.no(&format!("http://a.test/packed-{at}")).await;
        assert_eq!(e, Refused::Packing, "{at}");
    }
}

#[tokio::test]
async fn the_limit_counts_what_comes_out() {
    let t = Test::new().await;
    LazyLock::force(&BOMB);
    let len = FEED.len();
    for (path, max, ok) in [
        ("/feed", len, true),
        ("/feed", len - 1, false),
        ("/packed", len, true),
        ("/packed", len - 1, false),
        ("/bomb", 1 << 20, false),
        ("/endless", 1 << 20, false),
        ("/packed-empty-blocks", 1 << 20, false),
    ] {
        let got = t
            .out
            .read(&format!("http://a.test{path}"), &Ask::new(0, max))
            .await;
        match ok {
            true => assert_eq!(got.unwrap().body, FEED, "{path} {max}"),
            false => assert_eq!(got.err().unwrap(), Refused::Size, "{path} {max}"),
        }
    }
    // It stopped to read: what is on the way when it stops is some buffers, not more.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let sent = t.sent.load(Ordering::SeqCst);
    assert!(sent < 32 << 20, "{sent} bytes of an endless answer");
}

#[tokio::test]
async fn slow_answers_are_left() {
    let mut t = Test::new().await;
    t.out.first_byte = Duration::from_millis(400);
    assert_eq!(t.no("http://a.test/silent").await, Refused::Slow);
    // Bytes come all the time, but the answer has no end.
    t.out.first_byte = Duration::from_secs(60);
    t.out.whole = Duration::from_millis(1500);
    assert_eq!(t.no("http://a.test/drip").await, Refused::Slow);
    // `open` has no limit in total: sound can be as long as it is.
    let (mut res, _) = t
        .out
        .open("http://a.test/drip", &Ask::new(0, 0))
        .await
        .unwrap();
    for _ in 0..3 {
        assert_eq!(&res.chunk().await.unwrap().unwrap()[..], b"x");
    }
}

#[tokio::test]
async fn an_error_never_says_the_address() {
    let mut t = Test::new().await;
    t.out.first_byte = Duration::from_millis(400);
    let secret = "s3cret-feed";
    let mut said = HashMap::new();
    for at in [
        format!("http://{secret}.nothing.invalid/{secret}"),
        format!("http://127.0.0.1/{secret}"),
        format!("http://a.test/to?at=http://{secret}/"),
        format!("http://{secret}:{secret}@a.test/silent"),
        format!("http://a.test/silent?{secret}"),
    ] {
        let e = t.no(&at).await;
        said.insert(at, format!("{e} {e:?}"));
    }
    assert_eq!(said.len(), 5);
    assert!(said.values().all(|s| !s.contains("s3cret")), "{said:?}");
}
