//! The smallest real site on `n3xu5-site`: a public page, a members' page that keeps a note per
//! member, and a crew-only page. Copy this to start a port (`docs/design/SITES.md`).
//!
//! ```sh
//! HELLO_OIDC_SECRET=… cargo run -p n3xu5-site --example hello -- hello.toml
//! ```
//!
//! `hello.toml`:
//! ```toml
//! listen = "127.0.0.1:8090"
//! origin = "http://localhost:8090"
//! database = "hello.db"
//! [sign_in]
//! issuer = "https://sso.n3xu5.art"
//! client_id = "hello"
//! secret_env = "HELLO_OIDC_SECRET"
//! scope = "openid profile groups"
//! ```

use askama::Template;
use axum::extract::Form;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Extension, Router};
use n3xu5_site::{MaybeMember, Member, Site};
use serde::Deserialize;
use sqlx::migrate::Migrator;

static MIGRATOR: Migrator = sqlx::migrate!("examples/migrations");

#[derive(Template)]
#[template(
    ext = "html",
    source = r#"<!doctype html><title>hello</title>
{% if let Some(h) = handle %}<p>signed in as {{ h }}</p>
<form method="post" action="/auth/logout"><button>sign out</button></form>
{% else %}<p><a href="/auth/login?next=/notes">sign in with n3xu5</a></p>{% endif %}"#
)]
struct Home {
    handle: Option<String>,
}

#[derive(Template)]
#[template(
    ext = "html",
    source = r#"<!doctype html><title>notes</title><p>{{ handle }}'s note</p>
<form method="post"><textarea name="body">{{ body }}</textarea><button>save</button></form>"#
)]
struct Notes {
    handle: String,
    body: String,
}

/// Every page goes out with the house page headers (type, referrer policy, CSP).
fn page(t: &impl Template) -> Response {
    let mut res = Html(t.render().unwrap_or_default()).into_response();
    let h: &mut HeaderMap = res.headers_mut();
    for (name, value) in n3xu5_site::headers::page_headers() {
        h.insert(name, value);
    }
    h.insert("cache-control", HeaderValue::from_static("no-store"));
    res
}

async fn home(MaybeMember(m): MaybeMember) -> Response {
    page(&Home {
        handle: m.map(|m| m.handle),
    })
}

async fn notes(Extension(site): Extension<Site>, m: Member) -> Response {
    // Keyed on `sub`: handles can change.
    let body: Option<String> = sqlx::query_scalar("SELECT body FROM notes WHERE sub = ?")
        .bind(&m.sub)
        .fetch_optional(site.db())
        .await
        .unwrap_or_default();
    page(&Notes {
        handle: m.handle,
        body: body.unwrap_or_default(),
    })
}

#[derive(Deserialize)]
struct NoteForm {
    body: String,
}

/// A POST needs a session (the extractor answers 403 without one); the session cookie is
/// `SameSite=Lax`, so another site can't post here as the member.
async fn save(Extension(site): Extension<Site>, m: Member, Form(f): Form<NoteForm>) -> Response {
    let saved = sqlx::query(
        "INSERT INTO notes (sub, body) VALUES (?, ?)
         ON CONFLICT(sub) DO UPDATE SET body = excluded.body",
    )
    .bind(&m.sub)
    .bind(f.body.chars().take(10_000).collect::<String>())
    .execute(site.db())
    .await;
    match saved {
        Ok(_) => Redirect::to("/notes").into_response(),
        Err(_) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "not saved").into_response(),
    }
}

async fn crew(m: Member) -> Result<&'static str, n3xu5_site::NotAllowed> {
    m.require_group("crew")?;
    Ok("crew only")
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    n3xu5_site::init_tracing();
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "hello.toml".into());
    let site = Site::open(n3xu5_site::Config::load(path)?, &MIGRATOR).await?;
    let app = Router::new()
        .route("/", get(home))
        .route("/notes", get(notes).post(save))
        .route("/crew", get(crew));
    n3xu5_site::serve(app, site).await
}
