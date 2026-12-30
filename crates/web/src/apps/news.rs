//! `/news` and its feed, `/news.atom`: our own posts, public, with no account and no script. Each post is a file in
//! `static/news/` (its README has the rules), so a post goes live with a deploy. While there is no post, there is
//! no page and no feed.

use std::path::Path;

use askama::Template;
use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use sha2::{Digest as _, Sha256};

use super::{App, Nav, esc, jsdate};
use crate::state::AppState;
use crate::user_pages::render_markdown;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/news", get(index))
        .route("/news.atom", get(feed))
        .route("/news/{name}", get(post))
}

struct Post {
    /// The name of the file, without `.md`: `2027-02-28-a-short-name`. It starts with the date.
    name: String,
    title: String,
    /// The text after the title, in Markdown.
    text: String,
}

impl Post {
    fn read(name: &str, src: &str) -> Option<Post> {
        let (day, short) = (name.get(..10)?, name.get(10..)?.strip_prefix('-')?);
        let real = jsdate::parse(day)
            .map(|ms| jsdate::parts(ms / 1000))
            .is_some_and(|p| format!("{:04}-{:02}-{:02}", p.year, p.month0 + 1, p.day) == day);
        let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
        // XML has no way to write these: one of them breaks the feed for all posts.
        let clean = !src.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
        let (title, text) = src.split_once('\n').unwrap_or((src, ""));
        let title = title.strip_prefix("# ")?.trim();
        (real && clean && !short.is_empty() && short.bytes().all(plain) && !title.is_empty()).then(
            || Post {
                name: name.into(),
                title: title.into(),
                text: text.into(),
            },
        )
    }

    fn day(&self) -> &str {
        &self.name[..10]
    }
}

/// All the posts, newest first. A file that is not a good post is left out, and the log says so.
fn posts(static_dir: &Path) -> Vec<Post> {
    let mut out: Vec<Post> = std::fs::read_dir(static_dir.join("news"))
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let path = e.ok()?.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".md")?;
            if name == "README" {
                return None;
            }
            let post = Post::read(name, &std::fs::read_to_string(&path).unwrap_or_default());
            if post.is_none() {
                tracing::error!("static/news/{name}.md is not a post: see its README");
            }
            post
        })
        .collect();
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

#[derive(Template)]
#[template(path = "app/news.html")]
struct NewsPage<'a> {
    nav: Option<Nav>,
    title: &'a str,
    body: &'a str,
}

fn page(app: &App, title: &str, body: &str) -> Response {
    let nav = app.session.as_ref().map(|s| Nav::new(s, ""));
    super::page(StatusCode::OK, NewsPage { nav, title, body }.render())
}

fn not_found(app: &App) -> Response {
    let body = "<h1>news</h1>\n<p>There is no such page.</p>";
    super::doc(
        "news",
        body,
        StatusCode::NOT_FOUND,
        app.session.as_ref(),
        "",
    )
}

async fn index(app: App, State(state): State<AppState>) -> Response {
    let posts = posts(&state.0.config.static_dir);
    if posts.is_empty() {
        return not_found(&app);
    }
    let list: String = posts
        .iter()
        .map(|p| {
            let (day, name, title) = (p.day(), &p.name, esc(&p.title));
            format!("<li><a href=\"/news/{name}\">{title}</a><br><span class=\"hint\">{day}</span></li>\n")
        })
        .collect();
    page(
        &app,
        "news",
        &format!(
            "<h1>news</h1>
<ul>
{list}</ul>
<p class=\"hint\">To get new posts in a feed reader, give it this address: <a href=\"/news.atom\">/news.atom</a>. You do not need an account.</p>"
        ),
    )
}

async fn post(app: App, State(state): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    // Only a name from the folder counts, so the address never becomes a path.
    let posts = posts(&state.0.config.static_dir);
    let Some(p) = posts.iter().find(|p| p.name == name) else {
        return not_found(&app);
    };
    let (day, title, text) = (p.day(), esc(&p.title), render_markdown(&p.text));
    page(
        &app,
        &p.title,
        &format!(
            "<p><a href=\"/news\">← news</a></p>\n<h1>{title}</h1>\n<p class=\"hint\">{day}</p>\n{text}"
        ),
    )
}

/// The permanent id of a post or of the feed. It comes from the name only, so readers do not see each post as new when
/// the site moves to a different domain.
fn id(name: &str) -> String {
    let hash = Sha256::digest(format!("n3xu5 news {name}"));
    let bytes = hash[..16].try_into().expect("a hash has 32 bytes");
    format!(
        "urn:uuid:{}",
        uuid::Builder::from_custom_bytes(bytes).into_uuid()
    )
}

/// Atom 1.0 (RFC 4287), with the full text of each post.
async fn feed(app: App, State(state): State<AppState>) -> Response {
    let posts = posts(&state.0.config.static_dir);
    let Some(newest) = posts.first() else {
        return not_found(&app);
    };
    let site = esc(&state.origin(app.site.domain()));
    let entries: String = posts
        .iter()
        .map(|p| {
            let html = render_markdown(&p.text).replace("href=\"/", &format!("href=\"{site}/"));
            format!(
                "<entry><title>{}</title><id>{}</id><updated>{}T00:00:00Z</updated><link href=\"{site}/news/{}\"/><content type=\"html\">{}</content></entry>\n",
                esc(&p.title), id(&p.name), p.day(), p.name, esc(&html)
            )
        })
        .collect();
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>
<feed xmlns=\"http://www.w3.org/2005/Atom\"><title>n3xu5 news</title><id>{}</id><updated>{}T00:00:00Z</updated>
<author><name>n3xu5</name></author><link rel=\"self\" href=\"{site}/news.atom\"/><link href=\"{site}/news\"/>
{entries}</feed>\n",
        id(""),
        newest.day()
    );
    let head = [
        (CONTENT_TYPE, "application/atom+xml; charset=utf-8"),
        (CACHE_CONTROL, "public, max-age=600"),
    ];
    (head, body).into_response()
}
