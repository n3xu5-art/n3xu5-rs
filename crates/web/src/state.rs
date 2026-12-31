//! Shared state. The DB, store and limiters sit behind a lock only so test mode can swap them
//! wholesale on `POST /__test/reset`; in production they're set once at startup.

use std::collections::BTreeMap;
use std::sync::Arc;

use n3xu5_auth::sealed::SealKey;
use n3xu5_core::security::Requirements;
use n3xu5_core::{Domain, Role};
use n3xu5_store::Store;
use sqlx::SqlitePool;
use tokio::sync::RwLock;

use crate::config::{Config, RateLimits, TenantKind};
use crate::modules::Modules;
use crate::oidc_keys::OidcKeys;
use crate::ratelimit::Limiters;
use crate::seed::Seed;

pub struct Live {
    pub db: SqlitePool,
    pub store: Store,
    pub limiters: Arc<Limiters>,
    /// Live sites' manifests by version (RS-136); rebuilt with the rest on a test reset.
    pub site_cache: Arc<crate::apps::site_hosts::SiteCache>,
}

pub struct Inner {
    pub config: Config,
    pub tenants: BTreeMap<Domain, TenantKind>,
    /// Coop domains whose one-label subdomains are members' sites (`user_pages = true`).
    pub user_pages: std::collections::BTreeSet<Domain>,
    /// Office hosts by domain (`kind = "office"`), and the office domain of each co-op that has one.
    pub offices: BTreeMap<Domain, crate::office::OfficeSite>,
    pub office_of: BTreeMap<Domain, Domain>,
    /// Test mode only: tenants' local origins (`[[tenant]] origin`), by domain.
    pub origins: BTreeMap<Domain, String>,
    /// Private portals by host (`[tenant.portal]`).
    pub portals: BTreeMap<Domain, crate::config::PortalConfig>,
    pub modules: Modules,
    /// The reference's `[vars]`: from the config, or the seed in test mode.
    pub env: BTreeMap<String, String>,
    pub cookie_name: String,
    pub rate_limits: RateLimits,
    pub seed: Option<Seed>,
    /// Seals TOTP secrets at rest (`config.secrets_key_file`).
    pub seal: SealKey,
    /// The OIDC signing key; `None` (outside test mode, without a key file) means the OIDC
    /// endpoints answer 503, as the reference does without `OIDC_SIGNING_KEY`.
    pub oidc: Option<OidcKeys>,
    /// The security floor for plain members, and for crew and admins (`[security]`).
    pub floor_members: Requirements,
    pub floor_crew: Requirements,
    /// Passkey ceremonies in flight (RS-22d).
    pub ceremonies: crate::passkey::Ceremonies,
    /// Outbound mail (email sign-in codes); an outbox in test mode.
    pub mailer: crate::mailer::Mailer,
    /// The mail bridge's verifying key and replay cache (`[mail_bridge]`).
    pub mail_bridge: Option<(
        ed25519_dalek::VerifyingKey,
        i64,
        n3xu5_auth::signed::NonceCache,
    )>,
    pub live: RwLock<Live>,
    /// Test mode: alerts recorded instead of sent (`crate::alerts`).
    pub alerts_sent: std::sync::Mutex<Vec<String>>,
    /// Upstream sign-in providers (`config.upstreams`, checked at start; UPSTREAM-SIGNIN §2).
    pub upstreams: Vec<crate::upstream::Upstream>,
    /// How n3xu5 reaches upstream providers (RS-126); test mode can swap in a stand-in.
    pub upstream_client: std::sync::RwLock<crate::upstream::Client>,
    /// Links to members' Jellyfin servers (`[media]`); `None` when they're off.
    pub media: Option<crate::media::Media>,
    /// The podcast page's index and feeds (`[podcasts]`); `None` when it's off.
    pub podcasts: Option<crate::podcasts::Podcasts>,
    /// The pass and the meeting point of the swarm (`[swarm]`); `None` when it's off.
    pub swarm: Option<crate::apps::member_pass::Swarm>,
    /// The bucket Drive and group files go to (`[files.remote]`).
    pub remote: Option<n3xu5_store::remote::Remote>,
    /// Members or group owners with an upload of some kind in flight (RS-111, D-47).
    pub upload_slots:
        std::sync::Mutex<std::collections::HashSet<(crate::apps::uploads::Kind, i64)>>,
    /// One permit for each upload streaming in, `limits.files.uploads_at_once` in all.
    pub upload_bodies: tokio::sync::Semaphore,
    /// Bytes that running uploads have declared and not yet sent (`disk::reserve`).
    pub arriving: std::sync::atomic::AtomicU64,
    /// Test mode: the free space the disk guard sees, in place of the disk's own.
    pub pretend_free: std::sync::Mutex<Option<u64>>,
    /// Held while one bundle is given its place at the drop or in an inbox; counts the bundles.
    pub bundles_placed: tokio::sync::Mutex<u64>,
    /// JMAP requests in flight per account, `maxConcurrentRequests` permits each (RS-135).
    /// Idle entries are dropped on the next call.
    pub jmap_gates: std::sync::Mutex<std::collections::HashMap<i64, Arc<tokio::sync::Semaphore>>>,
}

#[derive(Clone)]
pub struct AppState(pub Arc<Inner>);

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("config: {0}")]
    Config(String),
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("store: {0}")]
    Store(#[from] n3xu5_store::StoreError),
    #[error("static files: {0}")]
    Static(#[from] std::io::Error),
}

/// Handles a member can't take: each would be `<handle>.<coop domain>` for a member's page,
/// and these are infrastructure, roles or other services' names (or would impersonate one),
/// including the hosts mail programs look up under a domain: `openpgpkey` (WKD), `autoconfig`,
/// `autodiscover` and `mta-sts` (D-59, IS-0).
const RESERVED_HANDLES: &[&str] = &[
    "abuse",
    "admin",
    "administrator",
    "api",
    "auth",
    "autoconfig",
    "autodiscover",
    "beta",
    "cal",
    "calendar",
    "cdn",
    "chat",
    "dev",
    "drafts",
    "element",
    "files",
    "ftp",
    "git",
    "gitea",
    "headscale",
    "help",
    "hostmaster",
    "hs",
    "imap",
    "info",
    "irc",
    "mail",
    "management",
    "matrix",
    "moderator",
    "mta-sts",
    "n3xu5",
    "news",
    "no-reply",
    "noreply",
    "openpgpkey",
    "operator",
    "packages",
    "pop",
    "portal",
    "postmaster",
    "root",
    "security",
    "smtp",
    "sso",
    "staff",
    "staging",
    "static",
    "status",
    "support",
    "sysadmin",
    "system",
    "test",
    "webmaster",
    "www",
];

/// Checks a tenant's test-mode `origin`: only in test mode, `http` or `https`, its host the
/// tenant's own domain, nothing after the port. Gives it back without a trailing slash.
fn local_origin(origin: &str, domain: &str, test_mode: bool) -> Result<String, String> {
    if !test_mode {
        return Err("is for test mode only".into());
    }
    let u = url::Url::parse(origin).map_err(|_| "isn't an address".to_string())?;
    let host_ok = u.host_str().is_some_and(|h| h.eq_ignore_ascii_case(domain));
    if !matches!(u.scheme(), "http" | "https")
        || !host_ok
        || !u.username().is_empty()
        || u.password().is_some()
        || !matches!(u.path(), "" | "/")
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err("must be http(s)://<this domain>[:port] and nothing more".into());
    }
    Ok(u.origin().ascii_serialization())
}

impl AppState {
    /// Where one of this instance's own hosts is reached: its test-mode `origin`, or
    /// `https://<domain>`.
    pub fn origin(&self, domain: &str) -> String {
        self.0
            .origins
            .iter()
            .find(|(d, _)| d.as_str().eq_ignore_ascii_case(domain))
            .map_or_else(|| format!("https://{domain}"), |(_, o)| o.clone())
    }

    /// A host under one of its tenants (a member's site, a draft): reached with that tenant's
    /// scheme and port. `https://<host>` unless the tenant has a test-mode `origin`.
    pub fn origin_under(&self, tenant: &str, host: &str) -> String {
        let base = self.origin(tenant);
        let Ok(u) = url::Url::parse(&base) else {
            return format!("https://{host}");
        };
        match u.port() {
            Some(p) => format!("{}://{host}:{p}", u.scheme()),
            None => format!("{}://{host}", u.scheme()),
        }
    }

    /// The origin of any host this instance answers for: a tenant, or a host under one (a
    /// member's site, a draft), with the nearest tenant's test-mode scheme and port.
    pub fn own_origin(&self, host: &str) -> String {
        let nearest = self
            .0
            .origins
            .keys()
            .filter(|d| {
                let d = d.as_str();
                host.eq_ignore_ascii_case(d)
                    || host
                        .to_ascii_lowercase()
                        .ends_with(&format!(".{}", d.to_ascii_lowercase()))
            })
            .max_by_key(|d| d.as_str().len());
        match nearest {
            Some(d) => self.origin_under(d.as_str(), host),
            None => format!("https://{host}"),
        }
    }

    pub async fn build(config: Config) -> Result<AppState, StartError> {
        let mut tenants = BTreeMap::new();
        for t in &config.tenants {
            let d = Domain::parse(&t.domain)
                .map_err(|e| StartError::Config(format!("tenant {:?}: {e}", t.domain)))?;
            if tenants.insert(d, t.kind).is_some() {
                return Err(StartError::Config(format!(
                    "tenant {:?} listed twice",
                    t.domain
                )));
            }
        }
        for t in &config.tenants {
            match (&t.idp, &t.sso_client) {
                (None, None) => {}
                (Some(idp), Some(_)) => {
                    let ok = Domain::parse(idp)
                        .ok()
                        .and_then(|d| tenants.get(&d).copied())
                        == Some(TenantKind::Idp);
                    if !ok || t.kind == TenantKind::Idp {
                        return Err(StartError::Config(format!(
                            "tenant {:?}: idp {idp:?} must be a kind = \"idp\" tenant in this config",
                            t.domain
                        )));
                    }
                }
                _ => {
                    return Err(StartError::Config(format!(
                        "tenant {:?}: set both `idp` and `sso_client`, or neither",
                        t.domain
                    )));
                }
            }
        }
        if tenants.is_empty() {
            return Err(StartError::Config("no [[tenant]] configured".into()));
        }
        let upstreams = crate::upstream::load(&config.upstreams, config.test_mode)
            .map_err(StartError::Config)?;
        let mut origins = BTreeMap::new();
        for t in &config.tenants {
            let Some(o) = &t.origin else { continue };
            let o = local_origin(o, &t.domain, config.test_mode)
                .map_err(|e| StartError::Config(format!("tenant {:?}: origin {e}", t.domain)))?;
            let d = Domain::parse(&t.domain).map_err(|e| StartError::Config(e.to_string()))?;
            origins.insert(d, o);
        }
        let mut user_pages = std::collections::BTreeSet::new();
        for t in config.tenants.iter().filter(|t| t.user_pages) {
            if t.kind != TenantKind::Coop {
                return Err(StartError::Config(format!(
                    "tenant {:?}: user_pages is for kind = \"coop\" tenants",
                    t.domain
                )));
            }
            user_pages
                .insert(Domain::parse(&t.domain).map_err(|e| StartError::Config(e.to_string()))?);
        }
        let mut offices = BTreeMap::new();
        let mut office_of = BTreeMap::new();
        for t in config
            .tenants
            .iter()
            .filter(|t| t.kind == TenantKind::Office)
        {
            let Some(o) = &t.office else {
                return Err(StartError::Config(format!(
                    "tenant {:?}: kind = \"office\" needs [tenant.office]",
                    t.domain
                )));
            };
            let parent = Domain::parse(&o.parent).map_err(|e| StartError::Config(e.to_string()))?;
            if tenants.get(&parent) != Some(&TenantKind::Coop) {
                return Err(StartError::Config(format!(
                    "tenant {:?}: office parent {:?} must be a kind = \"coop\" tenant",
                    t.domain, o.parent
                )));
            }
            let parent_origin = o.parent_origin.clone().unwrap_or_else(|| {
                origins
                    .get(&parent)
                    .cloned()
                    .unwrap_or_else(|| format!("https://{}", parent.as_str()))
            });
            let origin = o.origin.clone().unwrap_or_else(|| {
                t.origin
                    .as_deref()
                    .and_then(|x| local_origin(x, &t.domain, config.test_mode).ok())
                    .unwrap_or_else(|| format!("https://{}", t.domain))
            });
            let site = crate::office::OfficeSite::load(&o.assets, parent_origin, origin)
                .map_err(|e| StartError::Config(format!("tenant {:?}: {e}", t.domain)))?;
            let d = Domain::parse(&t.domain).map_err(|e| StartError::Config(e.to_string()))?;
            office_of.insert(parent, d.clone());
            offices.insert(d, site);
        }
        let mut portals = BTreeMap::new();
        for t in &config.tenants {
            let Some(p) = &t.portal else { continue };
            if t.kind != TenantKind::Persona || t.idp.is_none() {
                return Err(StartError::Config(format!(
                    "tenant {:?}: a portal is a kind = \"persona\" tenant with `idp` and `sso_client`",
                    t.domain
                )));
            }
            if !p.assets.is_dir() {
                return Err(StartError::Config(format!(
                    "tenant {:?}: portal assets {:?} is not a directory",
                    t.domain, p.assets
                )));
            }
            let d = Domain::parse(&t.domain).map_err(|e| StartError::Config(e.to_string()))?;
            portals.insert(d, p.clone());
        }
        let mail_bridge = match &config.mail_bridge {
            None => None,
            Some(b) => {
                use base64::Engine as _;
                let raw = base64::engine::general_purpose::STANDARD
                    .decode(b.public_key.trim())
                    .ok()
                    .and_then(|v| <[u8; 32]>::try_from(v).ok())
                    .ok_or_else(|| {
                        StartError::Config("[mail_bridge] public_key: 32 bytes, base64".into())
                    })?;
                let key = ed25519_dalek::VerifyingKey::from_bytes(&raw)
                    .map_err(|e| StartError::Config(format!("[mail_bridge] public_key: {e}")))?;
                Some((key, b.max_skew, n3xu5_auth::signed::NonceCache::default()))
            }
        };
        let modules = Modules::load(&config.static_dir)?;
        let seal_persistent = config.secrets_key_file.is_some();
        let seal = load_seal_key(&config)?;
        let oidc = load_oidc_keys(&config)?;
        let mailer = crate::mailer::Mailer::from_config(config.mail.as_ref(), config.test_mode)
            .map_err(|e| StartError::Config(format!("[mail] {e}")))?;
        let floor_members = config
            .security
            .members
            .requirements()
            .map_err(|e| StartError::Config(format!("[security.members] {e}")))?;
        let floor_crew = config
            .security
            .crew
            .requirements()
            .map_err(|e| StartError::Config(format!("[security.crew] {e}")))?;

        crate::cookies::init(config.test_mode);
        let (seed, env, rate_limits, cookie_name) = if config.test_mode {
            let path = config
                .seed
                .as_ref()
                .ok_or_else(|| StartError::Config("test_mode needs `seed`".into()))?;
            let seed = Seed::from_json(&std::fs::read_to_string(path)?)
                .map_err(|e| StartError::Config(format!("seed: {e}")))?;
            let (env, rl, cookie) = (
                seed.env.clone(),
                seed.rate_limits,
                seed.session_cookie.clone(),
            );
            (Some(seed), env, rl, cookie)
        } else {
            (
                None,
                config.env.clone(),
                config.rate_limits,
                crate::cookies::init(false).session.to_string(),
            )
        };

        let media = config
            .media
            .as_ref()
            .map(|m| crate::media::Media::new(m, &config.limits.media))
            .transpose()
            .map_err(|e| StartError::Config(format!("[media] {e}")))?;
        let podcasts = (config.podcasts.as_ref())
            .map(|p| crate::podcasts::Podcasts::new(&config, p))
            .transpose()
            .map_err(|e| StartError::Config(format!("[podcasts] {e}")))?;
        let swarm = (config.swarm.as_ref())
            .map(crate::apps::member_pass::Swarm::new)
            .transpose()
            .map_err(|e| StartError::Config(format!("[swarm] {e}")))?;
        let remote = (config.files.remote.as_ref())
            .map(crate::remote_files::connect)
            .transpose()
            .map_err(|e| StartError::Config(format!("[files.remote] {e}")))?;
        let live = fresh_live(&config, seed.as_ref(), rate_limits).await?;
        // RS-140: restore the days the mail share came into force, so the 3-of-7 relay-plan
        // alert survives a restart. Test mode starts empty and writes nothing.
        if !config.test_mode {
            let path = config.data_dir.join("mail-short-days.json");
            let (days, last_alert) = crate::ratelimit::load_short(&path);
            live.limiters.restore_short(days, last_alert);
        }
        let uploads_at_once =
            (config.limits.files.uploads_at_once).clamp(1, tokio::sync::Semaphore::MAX_PERMITS);
        let state = AppState(Arc::new(Inner {
            config,
            tenants,
            user_pages,
            portals,
            offices,
            office_of,
            modules,
            env,
            cookie_name,
            rate_limits,
            seed,
            seal,
            oidc,
            floor_members,
            floor_crew,
            ceremonies: Default::default(),
            mailer,
            mail_bridge,
            live: RwLock::new(live),
            alerts_sent: std::sync::Mutex::new(Vec::new()),
            upstreams,
            upstream_client: std::sync::RwLock::new(crate::upstream::Client::new(Arc::new(
                crate::upstream::Reqwest::new(),
            ))),
            origins,
            media,
            podcasts,
            swarm,
            remote,
            upload_slots: std::sync::Mutex::new(std::collections::HashSet::new()),
            upload_bodies: tokio::sync::Semaphore::new(uploads_at_once),
            arriving: std::sync::atomic::AtomicU64::new(0),
            pretend_free: std::sync::Mutex::new(None),
            bundles_placed: tokio::sync::Mutex::new(0),
            jmap_gates: std::sync::Mutex::new(std::collections::HashMap::new()),
        }));
        // The sealing key must be the one this database has used, before anything else is written
        // (review of #67). A test-mode key made up for this process is never recorded.
        let db = state.db().await;
        if seal_persistent
            && crate::sealed_rows::check_key(&db, &state.0.seal).await?
                == crate::sealed_rows::KeyCheck::Mismatch
        {
            return Err(StartError::Config(
                "secrets_key_file isn't the key this database was first started with. Nothing was \
                 changed. Put the right key file back and start again \
                 (docs/RUNBOOK-weekly-deploy.md, \"When the server won't start\")"
                    .into(),
            ));
        }
        let away = crate::remote_files::away(&db).await?;
        if away > 0 && state.0.remote.is_none() {
            return Err(StartError::Config(format!(
                "{away} files are in a bucket, and there is no [files.remote] to say which. Put it \
                 back, with `home = \"server\"` to bring the files home (docs/design/STORAGE.md)"
            )));
        }
        // Calendar feed links stored as they are become their SHA-256 (12-16), before the first
        // request, so a link already in someone's calendar app keeps working.
        let hashed = crate::apps::calendar::hash_feed_tokens(&state.db().await).await?;
        if hashed > 0 {
            tracing::info!(hashed, "calendar feed links now stored hashed");
        }
        // D-44 step 2: every sealed secret in the current format before the first request.
        let mut opened = false;
        if n3xu5_auth::sealed::WRITE_V2 {
            let done = crate::sealed_rows::reseal_all(&state.db().await, &state.0.seal).await?;
            opened = done.current + done.rewritten > 0;
            // Nothing was changed: unopenable rows are left as they were, so the right key file
            // and a restart put everything back.
            if done.wrong_key() {
                return Err(StartError::Config(format!(
                    "none of the {} sealed secrets opens with secrets_key_file: is it this \
                     server's key? Nothing was changed. Put the right key file back and start again; if the key \
                     is lost, those factors can't be opened by anyone, and removing their rows is \
                     the only way to start (docs/RUNBOOK-weekly-deploy.md, D-44)",
                    done.unopenable
                )));
            }
        }
        if seal_persistent {
            crate::sealed_rows::record_key(&db, &state.0.seal, opened).await?;
        }
        Ok(state)
    }

    /// The client for upstream sign-in providers (RS-126).
    pub fn upstream_client(&self) -> crate::upstream::Client {
        self.0
            .upstream_client
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Test mode only: names that end in `.test` are podcast publishers on this computer.
    pub fn use_podcast_stand_in(&self, port: u16) {
        assert!(self.0.config.test_mode, "test mode only");
        let podcasts = self.0.podcasts.as_ref().expect("[podcasts] is on");
        let agent = crate::podcasts::agent(&self.0.config).expect("a coop tenant");
        let outside = crate::net::Outside::stand_in(port, &agent).expect("a client");
        podcasts.feeds.use_outside(outside);
    }

    /// Test mode only: reach upstream providers through `net` instead of the network.
    pub fn use_upstream_net(&self, net: Arc<dyn crate::upstream::Net>) {
        assert!(
            self.0.config.test_mode,
            "use_upstream_net is test mode only"
        );
        *self
            .0
            .upstream_client
            .write()
            .unwrap_or_else(|e| e.into_inner()) = crate::upstream::Client::new(net);
    }

    /// Test mode only: rebuild DB, store and limiters from the seed.
    pub async fn reset(&self) -> Result<(), StartError> {
        let live = fresh_live(&self.0.config, self.0.seed.as_ref(), self.0.rate_limits).await?;
        *self.0.live.write().await = live;
        Ok(())
    }

    /// The global floor for a role (D-19/D-22).
    pub fn floor(&self, role: Role) -> Requirements {
        if role.is_crew() {
            self.0.floor_crew
        } else {
            self.0.floor_members
        }
    }

    pub async fn db(&self) -> SqlitePool {
        self.0.live.read().await.db.clone()
    }

    /// Is `handle` reserved for a new member or a rename? The fixed list above, plus the first
    /// label of every configured tenant that sits one level under a member-pages domain (so a
    /// member's page can never shadow `sso.`, `beta.` or a portal). Existing accounts keep
    /// whatever handle they have.
    /// A handle a deleted account held: retired for good (migration 0017).
    pub async fn retired_handle(&self, handle: &str) -> Result<bool, sqlx::Error> {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM deleted_handles WHERE handle = ?")
            .bind(handle)
            .fetch_one(&self.db().await)
            .await?;
        Ok(n > 0)
    }

    pub fn reserved_handle(&self, handle: &str) -> bool {
        let h = handle.to_ascii_lowercase();
        RESERVED_HANDLES.contains(&h.as_str())
            || self.0.tenants.keys().any(|d| {
                d.as_str().split_once('.').is_some_and(|(label, parent)| {
                    label == h
                        && n3xu5_core::Domain::parse(parent)
                            .is_ok_and(|p| self.0.user_pages.contains(&p))
                })
            })
    }

    pub async fn store(&self) -> Store {
        self.0.live.read().await.store.clone()
    }

    /// A permit for one JMAP API request by this account, or `None` while it already has
    /// `maxConcurrentRequests` in flight (RFC 8620 §2). The permit is released on drop.
    pub fn jmap_permit(&self, user: i64) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let mut gates = self.0.jmap_gates.lock().unwrap_or_else(|e| e.into_inner());
        // A gate nobody holds a permit of (only the map owns it) is idle: forget it.
        gates.retain(|_, g| Arc::strong_count(g) > 1);
        let gate = gates
            .entry(user)
            .or_insert_with(|| {
                Arc::new(tokio::sync::Semaphore::new(
                    usize::try_from(self.0.config.limits.jmap.max_concurrent_requests)
                        .unwrap_or(usize::MAX),
                ))
            })
            .clone();
        gate.try_acquire_owned().ok()
    }

    pub async fn site_cache(&self) -> Arc<crate::apps::site_hosts::SiteCache> {
        self.0.live.read().await.site_cache.clone()
    }

    pub async fn limiters(&self) -> Arc<Limiters> {
        self.0.live.read().await.limiters.clone()
    }
}

async fn fresh_live(
    config: &Config,
    seed: Option<&Seed>,
    limits: RateLimits,
) -> Result<Live, StartError> {
    let (db, store) = if config.test_mode {
        let db = n3xu5_db::open_memory().await?;
        let store = Store::memory().with_parts_in_flight(config.limits.store.parts_in_flight);
        if let Some(seed) = seed {
            seed.apply(&db, &store).await?;
        }
        (db, store)
    } else {
        std::fs::create_dir_all(&config.data_dir)?;
        let db = n3xu5_db::open_file(&config.data_dir.join("n3xu5.db")).await?;
        (
            db,
            Store::local(&config.data_dir.join("objects"))?
                .with_parts_in_flight(config.limits.store.parts_in_flight),
        )
    };
    Ok(Live {
        db,
        store,
        limiters: Arc::new(Limiters::new(limits).with_mail(&config.limits.mail)),
        site_cache: Arc::new(crate::apps::site_hosts::SiteCache::new(
            config.limits.sites.cache_entries,
            config.limits.sites.cache_files,
        )),
    })
}

/// The instance sealing key: 64 hex characters in `secrets_key_file`. Required outside test
/// mode; test mode falls back to a random key (sealed data then lasts one process).
fn load_seal_key(config: &Config) -> Result<SealKey, StartError> {
    let Some(path) = &config.secrets_key_file else {
        return if config.test_mode {
            Ok(SealKey::from_bytes(&SealKey::generate_bytes()))
        } else {
            Err(StartError::Config(
                "secrets_key_file is required (64 hex chars; keep it outside data_dir)".into(),
            ))
        };
    };
    crate::sealed_rows::read_key_file(path).map_err(StartError::Config)
}

/// The OIDC signing key from `oidc_signing_key_file` (+ the previous public key). A file that
/// is present but wrong stops startup; no file means OIDC is off (test mode: a random key).
fn load_oidc_keys(config: &Config) -> Result<Option<OidcKeys>, StartError> {
    let Some(path) = &config.oidc_signing_key_file else {
        return Ok(config.test_mode.then(OidcKeys::generate));
    };
    let private = std::fs::read_to_string(path)?;
    let previous = match &config.oidc_signing_key_prev_file {
        Some(p) => Some(std::fs::read_to_string(p)?),
        None => None,
    };
    OidcKeys::from_jwk(&private, previous.as_deref())
        .map(Some)
        .map_err(|e| StartError::Config(format!("{}: {e}", path.display())))
}

#[cfg(test)]
mod origin_tests {
    use super::local_origin;

    #[test]
    fn a_local_origin_is_test_mode_only_and_names_its_own_domain() {
        let d = "sso.n3xu5.localhost";
        assert_eq!(
            local_origin("http://sso.n3xu5.localhost:8080/", d, true).unwrap(),
            "http://sso.n3xu5.localhost:8080"
        );
        assert_eq!(
            local_origin("https://SSO.n3xu5.localhost", d, true).unwrap(),
            "https://sso.n3xu5.localhost"
        );
        assert!(local_origin("http://sso.n3xu5.localhost:8080", d, false).is_err());
        for bad in [
            "http://other.localhost:8080",
            "ftp://sso.n3xu5.localhost",
            "http://sso.n3xu5.localhost:8080/x",
            "http://sso.n3xu5.localhost:8080/?a",
            "http://u@sso.n3xu5.localhost:8080",
            "sso.n3xu5.localhost",
        ] {
            assert!(local_origin(bad, d, true).is_err(), "{bad}");
        }
    }
}
