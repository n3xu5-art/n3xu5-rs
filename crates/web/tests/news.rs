//! `/news` and `/news.atom` (static/news/README.md): public, newest first, no script, and nothing at all until there is
//! a post.

mod common;

use std::path::{Path, PathBuf};

use axum::http::StatusCode;
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use quick_xml::events::Event;

const TWO: &[(&str, &str)] = &[
    (
        "2027-01-20-an-older-post.md",
        "# An <older> post & more\n\nWords.\n",
    ),
    (
        "2027-02-28-a-new-post.md",
        "# A new post\n\nWrite to [support](/support) or [the code](https://example.org/x).\n\n- **One:** 1 < 2 & \"3\"\n\n<script>alert(1)</script>\n",
    ),
];

/// A copy of `static/` with these files as its news. The folder goes away with the value.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, posts: &[(&str, &str)]) -> Folder {
        let dir = std::env::temp_dir().join(format!("n3xu5-news-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("news")).unwrap();
        for e in std::fs::read_dir(format!("{ROOT}/static")).unwrap() {
            let e = e.unwrap();
            if e.file_name() != "news" {
                std::os::unix::fs::symlink(e.path(), dir.join(e.file_name())).unwrap();
            }
        }
        for (file, text) in posts {
            std::fs::write(dir.join("news").join(file), text).unwrap();
        }
        Folder(dir)
    }

    async fn guest(&self) -> Client {
        guest(&self.0).await
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn guest(static_dir: &Path) -> Client {
    let mut c = Client::on(&state(static_dir).await);
    c.host = COOP.into();
    c
}

async fn state(static_dir: &Path) -> AppState {
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{}"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        "#,
        static_dir.display()
    ))
    .unwrap();
    AppState::build(config).await.unwrap()
}

/// A GET with the body as it was sent. `Client::get` undoes the escaping, and that is what we look at here.
async fn raw(c: &mut Client, path: &str) -> Res {
    let (status, headers, body) = c.get_bytes(path).await;
    Res {
        status,
        location: None,
        headers,
        body: String::from_utf8(body).unwrap(),
    }
}

/// The text of each `name` element, in order. Fails if the feed is not well-formed.
fn texts(xml: &str, name: &str) -> Vec<String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let (mut out, mut open, mut depth) = (Vec::new(), None::<String>, 0);
    loop {
        match reader.read_event().unwrap() {
            Event::Start(e) => {
                depth += 1;
                if e.name().as_ref() == name.as_bytes() {
                    open = Some(String::new());
                }
            }
            Event::End(e) => {
                depth -= 1;
                if e.name().as_ref() == name.as_bytes() {
                    out.push(open.take().unwrap());
                }
            }
            Event::Text(t) => {
                if let Some(o) = &mut open {
                    o.push_str(std::str::from_utf8(&t).unwrap());
                }
            }
            Event::GeneralRef(r) => {
                if let Some(o) = &mut open {
                    o.push_str(match std::str::from_utf8(&r).unwrap() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "#39" => "'",
                        other => panic!("&{other}; is not in XML"),
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(depth, 0, "an element is still open");
    out
}

#[tokio::test]
async fn without_a_post_there_is_no_page_and_no_feed() {
    let f = Folder::new("none", &[("README.md", "# News\n\nThe rules.\n")]);
    let mut c = f.guest().await;
    for path in ["/news", "/news.atom", "/news/README", "/news/x"] {
        let r = raw(&mut c, path).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
        assert!(!r.body.contains("The rules."), "{path}");
    }
}

#[tokio::test]
async fn the_page_lists_the_posts_newest_first_and_names_the_feed() {
    let f = Folder::new("list", TWO);
    let r = raw(&mut f.guest().await, "/news").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let new = r
        .body
        .find("href=\"/news/2027-02-28-a-new-post\">A new post</a>");
    let old = r
        .body
        .find("href=\"/news/2027-01-20-an-older-post\">An &lt;older&gt; post &amp; more</a>");
    assert!(new.unwrap() < old.unwrap());
    assert!(r.body.contains("2027-02-28</span>"));
    let head = r.body.split("</head>").next().unwrap();
    assert!(head.contains("rel=\"alternate\" type=\"application/atom+xml\""));
    assert!(
        !head.contains("noindex"),
        "search engines may list our news"
    );
    assert!(r.body.contains("<a href=\"/news.atom\">"));
    assert!(!r.body.contains("<script"));
}

#[tokio::test]
async fn a_post_shows_its_title_its_day_and_its_text() {
    let f = Folder::new("post", TWO);
    let mut c = f.guest().await;
    let r = raw(&mut c, "/news/2027-02-28-a-new-post").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains("<title>n3xu5 // A new post</title>"));
    assert_eq!(r.body.matches("<h1>").count(), 1);
    assert!(r.body.contains("<h1>A new post</h1>"));
    assert!(r.body.contains("2027-02-28"));
    assert!(r.body.contains("<a href=\"/support\""));
    assert!(!r.body.contains("<script"), "no script, not even in a post");
    let r = raw(&mut c, "/news/2027-01-20-an-older-post").await;
    let title = r.body.split("</title>").next().unwrap();
    assert!(
        title.contains("An ") && !title.contains("<older>"),
        "{title}"
    );
    assert!(r.body.contains("<h1>An &lt;older&gt; post &amp; more</h1>"));
}

#[tokio::test]
async fn the_feed_is_atom_with_the_full_text_and_full_addresses() {
    let f = Folder::new("feed", TWO);
    let r = raw(&mut f.guest().await, "/news.atom").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        r.headers["content-type"],
        "application/atom+xml; charset=utf-8"
    );
    assert_eq!(
        texts(&r.body, "title"),
        ["n3xu5 news", "A new post", "An <older> post & more"]
    );
    // The feed's own time is that of its newest post.
    assert_eq!(
        texts(&r.body, "updated"),
        [
            "2027-02-28T00:00:00Z",
            "2027-02-28T00:00:00Z",
            "2027-01-20T00:00:00Z"
        ]
    );
    let html = &texts(&r.body, "content")[0];
    assert!(
        html.contains(&format!("<a href=\"https://{COOP}/support\"")),
        "a reader has no site to add: {html}"
    );
    assert!(html.contains("<a href=\"https://example.org/x\""), "{html}");
    assert!(html.contains("1 &lt; 2 &amp; &quot;3&quot;"), "{html}");
    assert!(!html.contains("<script"), "{html}");
    for link in [
        format!("rel=\"self\" href=\"https://{COOP}/news.atom\""),
        format!("href=\"https://{COOP}/news/2027-02-28-a-new-post\""),
    ] {
        assert!(r.body.contains(&link), "{link}");
    }
}

/// Feed readers know a post by its id. These are fixed: a change here shows all old posts as new to every reader.
#[tokio::test]
async fn the_ids_stay_the_same_for_ever() {
    let f = Folder::new("ids", TWO);
    let r = raw(&mut f.guest().await, "/news.atom").await;
    assert_eq!(
        texts(&r.body, "id"),
        [
            "urn:uuid:767c816d-f7c2-8591-a86a-d181cf667193",
            "urn:uuid:68ca3c73-ec60-84aa-93f7-62d8b3219ae3",
            "urn:uuid:386abd38-541d-850d-85f5-af052afdb56d"
        ]
    );
}

#[tokio::test]
async fn a_file_that_is_not_a_good_post_stays_off() {
    let good = "# Title\n\nWords.\n";
    let f = Folder::new(
        "bad",
        &[
            TWO[0],
            ("2027-02-30-no-such-day.md", good),
            ("2027-2-3-short-date.md", good),
            ("no-date.md", good),
            ("2027-02-03.md", good),
            ("2027-02-03-Capital.md", good),
            ("2027-02-03-a space.md", good),
            ("2027-02-03-é.md", good),
            ("2027-02-04-no-title.md", "Words.\n"),
            ("2027-02-05-empty.md", ""),
            ("2027-02-05-a-bell.md", "# Title\n\nWords.\x07\n"),
            ("2027-02-06-a-draft.md.txt", good),
        ],
    );
    let mut c = f.guest().await;
    let r = raw(&mut c, "/news").await;
    assert_eq!(r.body.matches("<li>").count(), 1, "{}", r.body);
    assert_eq!(
        texts(&raw(&mut c, "/news.atom").await.body, "entry").len(),
        1
    );
    for path in [
        "/news/2027-02-04-no-title",
        "/news/2027-01-20-an-older-post.md",
        "/news/..%2Flearn%2FCOURSES.json",
        "/news/%2e%2e%2fnews%2f2027-01-20-an-older-post",
        "/news/",
    ] {
        assert_eq!(
            raw(&mut c, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_member_gets_the_same_feed_and_the_sign_in_host_has_no_news() {
    let f = Folder::new("member", TWO);
    let s = state(&f.0).await;
    let mut alice = member(&s, "alice");
    let r = raw(&mut alice, "/news/2027-02-28-a-new-post").await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("class=\"app-nav\""), "{}", r.body);
    let feed = raw(&mut alice, "/news.atom").await;
    assert!(
        feed.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("public")
    );
    assert_eq!(
        feed.body,
        raw(&mut f.guest().await, "/news.atom").await.body
    );
    let mut idp = Client::on(&s);
    for path in ["/news", "/news.atom", "/news/2027-02-28-a-new-post"] {
        assert_eq!(
            raw(&mut idp, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

/// What we publish: each file in `static/news/` is a post that the page shows.
#[tokio::test]
async fn each_post_in_the_repository_is_good() {
    let dir = format!("{ROOT}/static");
    let mut names: Vec<String> = std::fs::read_dir(format!("{dir}/news"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != "README.md")
        .collect();
    names.sort();
    let mut c = guest(Path::new(&dir)).await;
    let list = raw(&mut c, "/news").await.body;
    for name in &names {
        let post = name.strip_suffix(".md").expect("a post ends with .md");
        assert!(list.contains(&format!("/news/{post}\"")), "{name}");
        assert_eq!(
            raw(&mut c, &format!("/news/{post}")).await.status,
            StatusCode::OK
        );
    }
    let feed = raw(&mut c, "/news.atom").await;
    if names.is_empty() {
        assert_eq!(feed.status, StatusCode::NOT_FOUND);
    } else {
        assert_eq!(texts(&feed.body, "content").len(), names.len());
    }
}
