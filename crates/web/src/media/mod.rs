//! Members' own Jellyfin servers at `media.<handle>.<co-op>` (`docs/design/MEDIA-LINKS.md`).
//!
//! The Jellyfin runs on the member's own machine, which calls in ([`tunnel`]) or is reached over the
//! tailnet; n3xu5 never holds a
//! film. This server gives it a normal address and n3xu5 sign-in:
//!
//! - [`proxy`] answers the link's host: it passes requests on, once they carry a Jellyfin session
//!   that belongs to someone on the link.
//! - [`signin`] is the bridge from a n3xu5 session to a Jellyfin one. It uses Jellyfin's own Quick
//!   Connect, so every app that offers a code works and nothing is installed on the Jellyfin.
//! - [`jellyfin`] is the few calls n3xu5 makes to a member's Jellyfin with its API key.
//! - `apps::watch` is the pages: opening a link, entering a code, and who is on yours.
//!
//! No n3xu5 password or session ever reaches a member's Jellyfin.

pub mod jellyfin;
pub mod kids;
pub mod perf;
pub mod proxy;
pub mod signin;
pub mod tunnel;

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::body::Body;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use sqlx::SqlitePool;
use tokio::sync::oneshot;

use crate::config::MediaConfig;
use crate::error::AppError;
use crate::limits::MediaLimits;
use crate::state::AppState;

/// The label in front of a member's handle (D-41). `n3xu5_core::sites` keeps members' own sites
/// off it.
pub const LABEL: &str = "media";

/// How long a session Jellyfin has vouched for is believed before asking again.
const TOKEN_GOOD: Duration = Duration::from_secs(60);
/// How long a refused one is refused without asking.
const TOKEN_BAD: Duration = Duration::from_secs(10);
/// How long after a signed-in request the same address may fetch a stream or a poster without a
/// token: some apps (Android TV) hand the player an address with none.
const NEARBY: Duration = Duration::from_secs(3600);
/// A code can be approved for as long as Jellyfin keeps it.
const CODE_LIFE: Duration = Duration::from_secs(600);
/// The most entries any of the in-memory maps holds before the old ones are swept.
const MAP_MAX: usize = 20_000;

/// A member's link, as the pages and the proxy read it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Link {
    pub id: i64,
    pub user_id: i64,
    pub handle: String,
    pub upstream: String,
    pub api_key_sealed: Option<Vec<u8>>,
    pub server_name: String,
    pub local_accounts: bool,
    pub paused: bool,
    pub stopped: bool,
}

const LINK: &str = "SELECT l.id, l.user_id, u.handle, l.upstream, l.api_key_sealed, l.server_name,
        l.local_accounts != 0 AS local_accounts, l.paused != 0 AS paused, l.stopped != 0 AS stopped
   FROM media_links l JOIN users u ON u.id = l.user_id AND u.disabled = 0";

impl Link {
    pub async fn by_handle(db: &SqlitePool, handle: &str) -> Result<Option<Link>, AppError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{LINK} WHERE u.handle = ? COLLATE NOCASE"
        )))
        .bind(handle)
        .fetch_optional(db)
        .await?)
    }

    pub async fn by_id(db: &SqlitePool, id: i64) -> Result<Option<Link>, AppError> {
        Ok(
            sqlx::query_as(sqlx::AssertSqlSafe(format!("{LINK} WHERE l.id = ?")))
                .bind(id)
                .fetch_optional(db)
                .await?,
        )
    }

    pub async fn of_member(db: &SqlitePool, user: i64) -> Result<Option<Link>, AppError> {
        Ok(
            sqlx::query_as(sqlx::AssertSqlSafe(format!("{LINK} WHERE l.user_id = ?")))
                .bind(user)
                .fetch_optional(db)
                .await?,
        )
    }

    /// Whether the address answers: connected, and neither the owner nor the operator has
    /// turned it off.
    pub fn open(&self) -> bool {
        self.api_key_sealed.is_some() && !self.paused && !self.stopped
    }

    fn aad(&self) -> Vec<u8> {
        key_aad(self.user_id, self.id)
    }

    /// Whether its computer calls in, rather than being at an address.
    pub fn calls_in(&self) -> bool {
        tunnel::calls_in(&self.upstream)
    }

    /// The Jellyfin API key, if one is stored and opens.
    pub fn api_key(&self, state: &AppState) -> Option<String> {
        let sealed = self.api_key_sealed.as_deref()?;
        let plain = state.0.seal.open(sealed, &self.aad())?;
        String::from_utf8(plain).ok()
    }
}

/// What a sealed API key is bound to, so it opens in no other row.
pub fn key_aad(user: i64, link: i64) -> Vec<u8> {
    format!("media:{user}:{link}").into_bytes()
}

/// Whether anything of this member's is held under the content policy (CP-11): a hold on
/// everything of theirs takes the link down with it.
pub async fn held(db: &SqlitePool, user: i64) -> Result<bool, AppError> {
    let n: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM content_holds WHERE user_id = ? AND slug = '*' AND lifted_at IS NULL LIMIT 1",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    Ok(n.is_some())
}

/// Take accounts n3xu5 made out of a Jellyfin, once the database no longer has them. Nobody waits
/// for the slowest to be shut out, and all of it is done even if whoever asked hangs up. `false`:
/// one is still there.
pub async fn shut_out(state: &AppState, link: &Link, accounts: Vec<String>) -> bool {
    let (state, link) = (state.clone(), link.clone());
    let gone = async move {
        let Some(media) = &state.0.media else {
            return false;
        };
        for a in &accounts {
            media.cut(link.id, Some(a));
        }
        let key = link.api_key(&state);
        let mut all = true;
        for a in &accounts {
            all &= match &key {
                Some(key) => media.delete_account(&link.upstream, key, a).await.is_ok(),
                None => false,
            };
            // Where Jellyfin's own accounts may sign in, it still could until now.
            media.cut(link.id, Some(a));
        }
        all
    };
    tokio::spawn(gone).await.unwrap_or(false)
}

/// The Jellyfin account that is this member's on this link.
pub async fn account_on(db: &SqlitePool, link: i64, user: i64) -> Result<Option<String>, AppError> {
    Ok(
        sqlx::query_scalar("SELECT jf_user FROM media_people WHERE link_id = ? AND user_id = ?")
            .bind(link)
            .bind(user)
            .fetch_optional(db)
            .await?,
    )
}

/// What a member leaves behind in Jellyfins when their account goes, read while its rows still
/// say. [`Leaving::go`] clears it up once they don't.
pub struct Leaving {
    cuts: Vec<(i64, Option<String>)>,
    /// Their own Jellyfin's address, and n3xu5's key to it if it has one.
    own: Option<(String, Option<String>)>,
    /// Accounts n3xu5 made for them in others': whose link, and the account.
    accounts: Vec<(Link, String)>,
}

impl Leaving {
    pub async fn of(state: &AppState, db: &SqlitePool, user: i64) -> Result<Leaving, AppError> {
        let own = Link::of_member(db, user)
            .await?
            .map(|l| (l.upstream.clone(), l.api_key(state)));
        let made: Vec<(i64, String)> = sqlx::query_as(
            "SELECT link_id, jf_user FROM media_people WHERE user_id = ?1 AND made_here = 1
             UNION ALL SELECT link_id, jf_user FROM media_kids WHERE user_id = ?1",
        )
        .bind(user)
        .fetch_all(db)
        .await?;
        let mut accounts = Vec::new();
        for (link, account) in made {
            // Its owner may be disabled; the account is there all the same.
            let l: Option<Link> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "{} WHERE l.id = ?",
                LINK.replace(" AND u.disabled = 0", "")
            )))
            .bind(link)
            .fetch_optional(db)
            .await?;
            accounts.extend(l.map(|l| (l, account)));
        }
        Ok(Leaving {
            cuts: places_of(db, user).await?,
            own,
            accounts,
        })
    }

    /// End what they were watching, give their Jellyfin its key back and delete the accounts
    /// made for them. A Jellyfin that is off keeps its own, as `/watch` says of removing someone.
    pub async fn go(self, state: &AppState, media: &Media) {
        for (link, who) in &self.cuts {
            media.cut(*link, who.as_deref());
        }
        if let Some((up, key)) = self.own {
            if let Some(key) = key {
                let _ = media.drop_key(&up, &key).await;
            }
            media.computers.send_away(&up);
        }
        for (link, account) in self.accounts {
            if let Some(key) = link.api_key(state) {
                let _ = media.delete_account(&link.upstream, &key, &account).await;
            }
            // Until then Jellyfin still knew it, and where Jellyfin's own accounts may sign in
            // that was enough.
            media.cut(link.id, Some(&account));
        }
    }
}

/// Where a member has access, for [`Media::cut`]: everyone on their own link, them and their
/// children on others'.
async fn places_of(db: &SqlitePool, user: i64) -> Result<Vec<(i64, Option<String>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, NULL FROM media_links WHERE user_id = ?1
         UNION ALL SELECT link_id, jf_user FROM media_people WHERE user_id = ?1
         UNION ALL SELECT link_id, jf_user FROM media_kids WHERE user_id = ?1",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

/// Where a link's Jellyfin is, whatever state the link and its owner are in.
pub async fn upstream_of(db: &SqlitePool, link: i64) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT upstream FROM media_links WHERE id = ?")
        .bind(link)
        .fetch_optional(db)
        .await
}

/// The host a member's link answers on, under `coop`.
pub fn host_of(handle: &str, coop: &str) -> String {
    format!("{LABEL}.{}.{coop}", handle.to_ascii_lowercase())
}

/// The link a host names, if it is one: `media.<handle>.<co-op>`, connected and on.
pub async fn asks_for(state: &AppState, name: &str, handle: &str) -> Result<bool, AppError> {
    if state.0.media.is_none() || name != LABEL {
        return Ok(false);
    }
    let db = state.db().await;
    match Link::by_handle(&db, handle).await? {
        Some(l) if l.open() => Ok(!held(&db, l.user_id).await?),
        _ => Ok(false),
    }
}

/// A device waiting for its code to be approved, seen as it asked for one through the link.
#[derive(Debug, Clone)]
pub struct Waiting {
    pub app: String,
    pub device: String,
    /// The rate-limit key of the address it asked from.
    pub from: String,
    pub at: Instant,
}

/// Proof that a member signed in on n3xu5 to approve one code on one link, carried back to the
/// browser that asked and good for one use.
struct Grant {
    link: i64,
    user: i64,
    code: String,
    until: Instant,
}

/// What Jellyfin said of a session: until when that is believed, and whose it is (`None`:
/// nobody's).
type Vouched = (Instant, Option<String>);

/// Whom a request is for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum For {
    /// A Jellyfin account.
    Account(String),
    /// Whoever is at an address where someone signed in: a media file asked for with no session.
    Near,
    /// Anyone: the sign-in screen and its steps.
    Anyone,
}

/// A request being answered.
struct Open {
    who: For,
    /// Whether it is for something played, rather than looked at.
    film: bool,
    /// Ends it when dropped.
    _cut: oneshot::Sender<()>,
}

/// Until when an address may ask for media without a session, and the child who was there, when
/// nobody else was.
type Nearby = (Instant, Option<String>);

/// A link's traffic: what it has sent since the last write, when it may send more, and what is
/// being sent now.
#[derive(Default)]
pub struct Load {
    bytes: AtomicU64,
    next: Mutex<Option<Instant>>,
    open: Mutex<HashMap<u64, Open>>,
    opened: AtomicU64,
}

/// One request being answered. It is taken off its link's list when it ends.
struct Sending {
    load: Arc<Load>,
    n: u64,
    /// Resolves when whoever it is for may no longer have it.
    cut: oneshot::Receiver<()>,
}

impl Sending {
    fn new(load: Arc<Load>, who: For, film: bool) -> Sending {
        let n = load.opened.fetch_add(1, Ordering::Relaxed);
        let (_cut, cut) = oneshot::channel();
        lock(&load.open).insert(n, Open { who, film, _cut });
        Sending { load, n, cut }
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        lock(&self.load.open).remove(&self.n);
    }
}

impl Load {
    /// Reserve room for `len` bytes at `mbit` megabits a second: how long to wait before sending
    /// them. Up to a second's worth may go at once.
    fn wait(&self, len: usize, mbit: u32) -> Duration {
        if mbit == 0 {
            return Duration::ZERO;
        }
        let takes = Duration::from_secs_f64(len as f64 * 8.0 / (f64::from(mbit) * 1e6));
        let now = Instant::now();
        let mut next = lock(&self.next);
        let from = next
            .unwrap_or(now)
            .max(now.checked_sub(Duration::from_secs(1)).unwrap_or(now));
        let due = from + takes;
        *next = Some(due);
        due.saturating_duration_since(now)
    }
}

/// Everything the links keep in memory. A restart forgets it all: sessions are asked about
/// again, and a sign-in in progress starts over.
pub struct Media {
    pub(crate) client: Client<tunnel::Dial, Body>,
    /// Members' computers that called in.
    pub computers: Arc<tunnel::Computers>,
    /// Whether any member may put a Jellyfin here without asking the operator.
    pub open_to_members: bool,
    /// Whether adults may make profiles for children, and those profiles open anything.
    pub kids: bool,
    /// Where to get `n3xu5-link`.
    pub program: String,
    networks: Vec<(Ipv4Addr, u8)>,
    hosts: Vec<String>,
    /// By link and the SHA-256 of a token.
    tokens: Mutex<HashMap<(i64, String), Vouched>>,
    /// By link and address: tokenless media requests that pass.
    nearby: Mutex<HashMap<(i64, String), Nearby>>,
    /// By link and code.
    waiting: Mutex<HashMap<(i64, String), Waiting>>,
    /// By the SHA-256 of the grant.
    grants: Mutex<HashMap<String, Grant>>,
    /// An owner connecting their Jellyfin: the Quick Connect secret and code, by link.
    connecting: Mutex<HashMap<i64, (Instant, String, String)>>,
    loads: Mutex<HashMap<i64, Arc<Load>>>,
    total: Arc<Load>,
    perf: perf::Perf,
    /// How many times access has been taken away ([`Media::cut`]).
    cuts: AtomicU64,
    flushed: Mutex<Option<Instant>>,
    /// The operator's caps (`limits.media`); 0 is none.
    requests_per_link: usize,
    mbit_per_link: u32,
    mbit_total: u32,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Media {
    pub fn new(cfg: &MediaConfig, limits: &MediaLimits) -> Result<Media, String> {
        let mut networks = Vec::new();
        for n in &cfg.networks {
            let parsed = n.split_once('/').and_then(|(ip, bits)| {
                Some((
                    ip.parse::<Ipv4Addr>().ok()?,
                    bits.parse::<u8>().ok().filter(|b| *b <= 32)?,
                ))
            });
            networks.push(parsed.ok_or_else(|| format!("networks: {n:?} isn't <ip>/<bits>"))?);
        }
        for h in &cfg.hosts {
            let ok = h.split_once(':').is_some_and(|(name, port)| {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
                    && port.parse::<u16>().is_ok_and(|p| p != 0)
            });
            if !ok {
                return Err(format!("hosts: {h:?} isn't <name>:<port>"));
            }
        }
        let mut http = HttpConnector::new();
        http.set_nodelay(true);
        http.set_connect_timeout(Some(Duration::from_secs(5)));
        // A computer that went to sleep says nothing, so ask whether it is still there.
        http.set_keepalive(Some(Duration::from_secs(30)));
        http.set_keepalive_interval(Some(Duration::from_secs(10)));
        http.set_keepalive_retries(Some(3));
        #[cfg(target_os = "linux")]
        http.set_tcp_user_timeout(Some(Duration::from_secs(60)));
        let computers = Arc::<tunnel::Computers>::default();
        Ok(Media {
            client: Client::builder(TokioExecutor::new())
                .pool_idle_timeout(Duration::from_secs(30))
                .pool_timer(TokioTimer::new())
                .build(tunnel::Dial {
                    http,
                    computers: computers.clone(),
                }),
            computers,
            open_to_members: cfg.members,
            kids: cfg.kids,
            program: cfg.program.clone(),
            networks,
            hosts: cfg.hosts.clone(),
            tokens: Mutex::default(),
            nearby: Mutex::default(),
            waiting: Mutex::default(),
            grants: Mutex::default(),
            connecting: Mutex::default(),
            loads: Mutex::default(),
            total: Arc::default(),
            perf: perf::Perf::default(),
            cuts: AtomicU64::new(0),
            flushed: Mutex::default(),
            requests_per_link: limits.requests_per_link,
            mbit_per_link: limits.mbit_per_link,
            mbit_total: limits.mbit_total,
        })
    }

    /// `http://<ip>:<port>` with the address inside the operator's networks, or why not. A bare
    /// `<ip>` gets Jellyfin's port. A name passes only if the operator's config has it: what one
    /// resolves to can change.
    pub fn upstream(&self, typed: &str) -> Result<String, &'static str> {
        const SHAPE: &str = "Give its address on the private network, like 100.64.0.1:8096.";
        let rest = typed.trim().trim_end_matches('/');
        let rest = rest.strip_prefix("http://").unwrap_or(rest);
        if self.hosts.iter().any(|h| h == rest) {
            return Ok(format!("http://{rest}"));
        }
        let (ip, port) = rest.split_once(':').unwrap_or((rest, "8096"));
        let ip: Ipv4Addr = ip.parse().map_err(|_| SHAPE)?;
        let port: u16 = port.parse().ok().filter(|p| *p != 0).ok_or(SHAPE)?;
        let inside = self.networks.iter().any(|(net, bits)| {
            let mask = u32::MAX.checked_shl(32 - u32::from(*bits)).unwrap_or(0);
            u32::from(ip) & mask == u32::from(*net) & mask
        });
        if !inside {
            return Err("That address isn't on the private network n3xu5 can reach.");
        }
        Ok(format!("http://{ip}:{port}"))
    }

    // ── sessions ─────────────────────────────────────────────────────────────────────────

    fn token(&self, link: i64, hash: &str) -> Option<Option<String>> {
        let t = lock(&self.tokens);
        let (until, who) = t.get(&(link, hash.to_string()))?;
        (*until > Instant::now()).then(|| who.clone())
    }

    /// Whether Jellyfin has vouched for this session before, if not lately.
    fn has_known(&self, link: i64, hash: &str) -> bool {
        lock(&self.tokens)
            .get(&(link, hash.to_string()))
            .is_some_and(|(_, who)| who.is_some())
    }

    /// `cuts` as for [`Media::mark_nearby`]: an answer that was on its way when access was taken
    /// away may be from a computer that is no longer the link's.
    fn remember_token(&self, link: i64, hash: String, who: Option<String>, cuts: u64) {
        let now = Instant::now();
        let life = if who.is_some() { TOKEN_GOOD } else { TOKEN_BAD };
        let mut t = lock(&self.tokens);
        if self.cuts.load(Ordering::SeqCst) != cuts {
            return;
        }
        if t.len() >= MAP_MAX {
            t.retain(|_, (until, _)| *until > now);
            if t.len() >= MAP_MAX {
                t.clear();
            }
        }
        t.insert((link, hash), (now + life, who));
    }

    /// `cuts` is the count from before the request was let in: if access has been taken away
    /// since, this address may be the one that lost it. A child marks an address as theirs only
    /// where nobody else has: with two people there it can't be told who asks.
    fn mark_nearby(&self, link: i64, from: &str, cuts: u64, child: Option<&str>) {
        let now = Instant::now();
        let mut n = lock(&self.nearby);
        if self.cuts.load(Ordering::SeqCst) != cuts {
            return;
        }
        if n.len() >= MAP_MAX {
            n.retain(|_, (until, _)| *until > now);
            if n.len() >= MAP_MAX {
                n.clear();
            }
        }
        let at = (link, from.to_string());
        let others = |(until, who): &Nearby| *until > now && who.as_deref() != child;
        let child = child.filter(|_| !n.get(&at).is_some_and(others));
        n.insert(at, (now + NEARBY, child.map(str::to_string)));
    }

    /// For whom a tokenless request from here is.
    fn nearby(&self, link: i64, from: &str) -> Option<For> {
        lock(&self.nearby)
            .get(&(link, from.to_string()))
            .filter(|(until, _)| *until > Instant::now())
            .map(|(_, child)| child.clone().map_or(For::Near, For::Account))
    }

    /// Take access away now, after the database says so: forget what is known about the link's
    /// sessions, and end what is being sent. `who` is the one Jellyfin account that lost it;
    /// `None` is everyone.
    pub fn cut(&self, link: i64, who: Option<&str>) {
        // Counted first, so an answer that passed the gate just before sees it (`proxy::answer`).
        self.cuts.fetch_add(1, Ordering::SeqCst);
        lock(&self.tokens).retain(|(l, _), _| *l != link);
        lock(&self.nearby).retain(|(l, _), _| *l != link);
        let load = self.load(link);
        lock(&load.open).retain(|_, o| match (who, &o.who) {
            (None, _) | (_, For::Near) => false,
            (Some(gone), For::Account(w)) => w != gone,
            (Some(_), For::Anyone) => true,
        });
    }

    /// End the films one account is being sent. It keeps its access: what it asks for next, the
    /// proxy answers.
    fn end_films(&self, link: i64, account: &str) {
        lock(&self.load(link).open)
            .retain(|_, o| !o.film || !matches!(&o.who, For::Account(w) if w == account));
    }

    /// Take away everything `user` has here: their own link's traffic, and theirs on others'.
    /// For an account that was disabled or put on hold; [`Leaving`] is for one that is deleted.
    pub async fn cut_member(&self, db: &SqlitePool, user: i64) -> Result<(), sqlx::Error> {
        for (link, who) in places_of(db, user).await? {
            if who.is_none()
                && let Some(up) = upstream_of(db, link).await?
            {
                self.computers.send_away(&up);
            }
            self.cut(link, who.as_deref());
        }
        Ok(())
    }

    // ── codes and grants ─────────────────────────────────────────────────────────────────

    fn note_waiting(&self, link: i64, code: String, w: Waiting) {
        let mut m = lock(&self.waiting);
        if m.len() >= MAP_MAX {
            m.retain(|_, w| w.at.elapsed() < CODE_LIFE);
            if m.len() >= MAP_MAX {
                m.clear();
            }
        }
        m.insert((link, code), w);
    }

    /// The device that asked for `code` through the link, if it did in the last ten minutes.
    pub fn waiting(&self, link: i64, code: &str) -> Option<Waiting> {
        lock(&self.waiting)
            .get(&(link, code.to_string()))
            .filter(|w| w.at.elapsed() < CODE_LIFE)
            .cloned()
    }

    pub fn done_waiting(&self, link: i64, code: &str) {
        lock(&self.waiting).remove(&(link, code.to_string()));
    }

    /// A new grant for `user` to finish the sign-in that shows `code`.
    pub fn grant(&self, link: i64, user: i64, code: &str) -> String {
        let token = crate::idp::new_token();
        let now = Instant::now();
        let mut g = lock(&self.grants);
        g.retain(|_, g| g.until > now);
        if g.len() >= MAP_MAX {
            g.clear();
        }
        g.insert(
            crate::session::sha256_hex(&token),
            Grant {
                link,
                user,
                code: code.to_string(),
                until: now + Duration::from_secs(120),
            },
        );
        token
    }

    /// Spend a grant on `link`: the member and the code it was for.
    fn spend(&self, link: i64, token: &str) -> Option<(i64, String)> {
        let g = lock(&self.grants).remove(&crate::session::sha256_hex(token))?;
        (g.link == link && g.until > Instant::now()).then_some((g.user, g.code))
    }

    pub fn start_connecting(&self, link: i64, secret: String, code: String) {
        lock(&self.connecting).insert(link, (Instant::now() + CODE_LIFE, secret, code));
    }

    /// The secret and code of an owner's connection in progress.
    pub fn connecting(&self, link: i64) -> Option<(String, String)> {
        lock(&self.connecting)
            .get(&link)
            .filter(|(until, _, _)| *until > Instant::now())
            .map(|(_, s, c)| (s.clone(), c.clone()))
    }

    pub fn stop_connecting(&self, link: i64) {
        lock(&self.connecting).remove(&link);
    }

    // ── traffic ──────────────────────────────────────────────────────────────────────────

    fn load(&self, link: i64) -> Arc<Load> {
        lock(&self.loads).entry(link).or_default().clone()
    }

    /// Write what each link has sent to `media_usage`, and how it went to `media_perf`, at most once a minute unless `now`.
    pub async fn flush(&self, db: &SqlitePool, now: bool) -> Result<(), sqlx::Error> {
        {
            let mut f = lock(&self.flushed);
            if !now && f.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
                return Ok(());
            }
            *f = Some(Instant::now());
        }
        let sent: Vec<(i64, i64)> = lock(&self.loads)
            .iter()
            .map(|(id, l)| (*id, l.bytes.swap(0, Ordering::Relaxed)))
            .filter(|(_, b)| *b > 0)
            .map(|(id, b)| (id, i64::try_from(b).unwrap_or(i64::MAX)))
            .collect();
        for (link, bytes) in sent {
            // A link deleted meanwhile has nowhere to count to.
            sqlx::query(
                "INSERT INTO media_usage (link_id, month, bytes)
                 SELECT id, strftime('%Y-%m', 'now'), ?2 FROM media_links WHERE id = ?1
                 ON CONFLICT (link_id, month) DO UPDATE SET bytes = bytes + excluded.bytes",
            )
            .bind(link)
            .bind(bytes)
            .execute(db)
            .await?;
        }
        self.perf.flush(db).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media() -> Media {
        Media::new(
            &MediaConfig {
                networks: vec!["100.64.0.0/10".into()],
                hosts: vec!["caddy:8097".into()],
                members: false,
                kids: false,
                program: String::new(),
            },
            &MediaLimits::default(),
        )
        .unwrap()
    }

    #[test]
    fn only_the_operators_networks_can_be_reached() {
        let m = media();
        for (typed, want) in [
            ("100.64.0.1", "http://100.64.0.1:8096"),
            ("100.64.0.1:8920", "http://100.64.0.1:8920"),
            (
                " http://100.127.255.254:8096/ ",
                "http://100.127.255.254:8096",
            ),
        ] {
            assert_eq!(m.upstream(typed).unwrap(), want);
        }
        assert_eq!(m.upstream("caddy:8097").unwrap(), "http://caddy:8097");
        for bad in [
            "",
            "caddy",
            "caddy:2019",
            "l1-none.n3xu5-link.invalid",
            "Caddy:8097@evil.example",
            "127.0.0.1:8080",
            "172.18.0.5:8080",
            "100.128.0.1:8096",
            "100.63.255.255",
            "n3xu5d:8080",
            "gitea:3000",
            "https://100.64.0.1:8096",
            "100.64.0.1:0",
            "100.64.0.1:8096/web",
            "100.64.0.1:8096@evil.example",
            "evil.example#100.64.0.1",
        ] {
            assert!(m.upstream(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_grant_is_spent_once_and_only_on_its_link() {
        let m = media();
        let g = m.grant(1, 7, "123456");
        assert_eq!(m.spend(2, &g), None, "another link");
        assert_eq!(m.spend(1, &g), None, "and that spent it");
        let g = m.grant(1, 7, "123456");
        assert_eq!(m.spend(1, &g), Some((7, "123456".into())));
        assert_eq!(m.spend(1, &g), None);
    }

    #[test]
    fn pacing_holds_a_link_to_its_speed() {
        let l = Load::default();
        assert_eq!(l.wait(1 << 30, 0), Duration::ZERO, "no cap");
        // 8 megabits a second is a megabyte a second: the first is within the second's grace.
        assert!(l.wait(1_000_000, 8) < Duration::from_millis(1100));
        let third = {
            l.wait(1_000_000, 8);
            l.wait(1_000_000, 8)
        };
        assert!(third > Duration::from_millis(1500), "{third:?}");
        assert!(third < Duration::from_millis(3100), "{third:?}");
    }
}
