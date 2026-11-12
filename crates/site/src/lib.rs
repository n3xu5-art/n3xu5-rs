//! One way to run a site beside n3xu5 (`docs/design/RUST-ALL.md` S2, `docs/design/SITES.md`).
//!
//! A ported site is an axum `Router` of its own pages plus this crate, which brings:
//!
//! - [`Config`]: one TOML file (listen address, public origin, database, sign-in), secrets from
//!   the environment only;
//! - [`headers`]: the house response headers and page CSP, the same ones n3xu5d sends;
//! - SQLite through `n3xu5-db` with the site's own migrations;
//! - "Sign in with n3xu5" (`n3xu5-oidc-rp`) with server-side sessions: `/auth/login`,
//!   `/auth/callback`, `POST /auth/logout`, and the [`Member`] / [`MaybeMember`] extractors;
//! - [`serve`]: bind, graceful shutdown, a clean close of the database.
//!
//! ```ignore
//! let site = Site::open(Config::load("site.toml")?, &MIGRATOR).await?;
//! let app = Router::new().route("/", get(home)).route("/me", get(me));
//! n3xu5_site::serve(app, site).await
//! ```

pub mod config;
pub mod headers;
mod signin;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::HeaderMap;
use axum::http::header::COOKIE;
use axum::{Extension, Router};
use n3xu5_oidc_rp::http::{Reqwest, Rp, Transport};
use sha2::{Digest as _, Sha256};
use sqlx::SqlitePool;
use sqlx::migrate::Migrator;

pub use config::Config;
pub use signin::{MaybeMember, Member, NotAllowed};

/// The site: its config, its database and its sign-in. Cheap to clone; every handler can take
/// it as `Extension<Site>`.
#[derive(Clone)]
pub struct Site(Arc<Inner>);

struct Inner {
    config: Config,
    db: SqlitePool,
    rp: Rp,
    /// `None` when the secret's environment variable isn't set: sign-in then answers 503.
    secret: Option<String>,
}

impl Site {
    /// Open the database file (creating it), run the site's migrations and this crate's two
    /// tables, and read the client secret from the environment.
    pub async fn open(config: Config, migrator: &Migrator) -> anyhow::Result<Site> {
        let db = n3xu5_db::open_file_with(&config.database, migrator).await?;
        let secret = config.client_secret();
        Site::with(config, db, secret, Reqwest::new()).await
    }

    /// An in-memory site with a stand-in provider and a given secret, for tests.
    pub async fn for_tests(
        config: Config,
        migrator: &Migrator,
        secret: Option<&str>,
        transport: impl Transport + 'static,
    ) -> anyhow::Result<Site> {
        let db = n3xu5_db::open_memory_with(migrator).await?;
        Site::with(config, db, secret.map(str::to_string), transport).await
    }

    async fn with(
        config: Config,
        db: SqlitePool,
        secret: Option<String>,
        transport: impl Transport + 'static,
    ) -> anyhow::Result<Site> {
        signin::create_tables(&db).await?;
        Ok(Site(Arc::new(Inner {
            config,
            db,
            rp: Rp::new(transport),
            secret: secret.filter(|s| !s.is_empty()),
        })))
    }

    pub fn config(&self) -> &Config {
        &self.0.config
    }

    pub fn db(&self) -> &SqlitePool {
        &self.0.db
    }

    /// The site's pages plus sign-in, with the house headers and the [`Site`] extension.
    pub fn router(&self, app: Router) -> Router {
        app.merge(signin::routes())
            .layer(axum::middleware::from_fn(headers::security_headers))
            .layer(Extension(self.clone()))
    }
}

/// Run the site until SIGINT or SIGTERM, then close the database cleanly.
pub async fn serve(app: Router, site: Site) -> anyhow::Result<()> {
    let listen = site.config().listen;
    let listener = tokio::net::TcpListener::bind(listen).await?;
    tracing::info!(%listen, origin = %site.config().origin, "listening");
    axum::serve(listener, site.router(app))
        .with_graceful_shutdown(shutdown())
        .await?;
    // Closing the pool checkpoints and removes the WAL.
    site.db().close().await;
    Ok(())
}

/// Logs to stderr (journald under systemd), `RUST_LOG` to filter, `info` by default.
pub fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = term => {},
    }
}

/// A cookie's value from the request, the first one with that name.
pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookies = headers.get(COOKIE)?.to_str().ok()?;
    let mut rest = cookies;
    loop {
        if let Some(v) = rest.strip_prefix(name).and_then(|r| r.strip_prefix('='))
            && let Some(value) = v.split(';').next().filter(|s| !s.is_empty())
        {
            return Some(value.to_string());
        }
        let next = rest.find(';')?;
        rest = rest[next + 1..].trim_start();
    }
}

/// SHA-256 as lowercase hex: how session and sign-in tokens are stored.
pub fn sha256_hex(s: &str) -> String {
    let digest = Sha256::digest(s.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(char::from(b"0123456789abcdef"[usize::from(b >> 4)]));
        out.push(char::from(b"0123456789abcdef"[usize::from(b & 0xf)]));
    }
    out
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
