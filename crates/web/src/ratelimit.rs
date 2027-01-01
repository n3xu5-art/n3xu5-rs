//! Rate limits: per client IP (the reference's `RL_AUTH` / `RL_MSG` bindings), and per OIDC
//! client for code redemption (`RL_TOKEN`, D-31).
//!
//! The reference fails *open* when a binding is missing; here limits are always configured.
//! `governor`'s GCRA admits a burst of `limit` and then refills one every `period/limit`.
//! That's the same "the 6th try inside a minute is refused" behaviour scenarios can see,
//! though not byte-for-byte Cloudflare's window. Keys are the client IP string.

use std::collections::HashMap;
use std::net::Ipv6Addr;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};

use crate::config::{Limit, RateLimits};

pub struct Limiters {
    auth: DefaultKeyedRateLimiter<String>,
    msg: DefaultKeyedRateLimiter<String>,
    token: DefaultKeyedRateLimiter<String>,
    send_site: DefaultKeyedRateLimiter<String>,
    slowed: DefaultKeyedRateLimiter<String>,
    doorbell: DefaultKeyedRateLimiter<String>,
    site_read: DefaultKeyedRateLimiter<String>,
    drop: DefaultKeyedRateLimiter<String>,
    game: DefaultKeyedRateLimiter<String>,
    drop_kib: DefaultKeyedRateLimiter<String>,
    take: DefaultKeyedRateLimiter<String>,
    media_sign_in: DefaultKeyedRateLimiter<String>,
    podcasts: DefaultKeyedRateLimiter<String>,
    podcast_feeds: DefaultKeyedRateLimiter<String>,
    link_bytes: Sent,
    links_bytes: Sent,
    /// `RL_SEND_SITE`'s limit: "short" is more than half of it (D-54).
    site_limit: u32,
    share: Mutex<Share>,
    /// How many more sends each member gets once the day's mail is short (D-54), and when the
    /// operator is told: the share was in force on `short_days` of the last `short_window`
    /// days, at most once per `short_window` days. The operator's `limits.mail`.
    share_per_member: u32,
    short_days: usize,
    short_window: i64,
}

/// The current UTC day number.
pub fn utc_day() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs() / 86_400).unwrap_or(0))
}

/// Bytes that went out for each key since the start of this period. In memory: a restart forgets.
struct Sent {
    most: u64,
    period: u64,
    /// The number of the period, and the bytes in it.
    now: Mutex<(u64, HashMap<i64, u64>)>,
}

impl Sent {
    fn new(mib: Limit) -> Sent {
        Sent {
            most: u64::from(mib.limit) << 20,
            period: mib.period.max(1),
            now: Mutex::default(),
        }
    }

    fn at<T>(&self, key: i64, f: impl FnOnce(&mut u64) -> T) -> T {
        let period = crate::util::now_secs() / self.period;
        let mut now = self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if now.0 != period {
            *now = (period, HashMap::new());
        }
        f(now.1.entry(key).or_default())
    }

    fn left(&self, key: i64) -> bool {
        self.at(key, |sent| *sent < self.most)
    }

    fn add(&self, key: i64, bytes: usize) {
        self.at(key, |sent| *sent = sent.saturating_add(bytes as u64));
    }
}

/// The day's member sends and the days the share was in force (D-54). In memory: a restart
/// forgets, which only makes the share and the alert come later.
#[derive(Default)]
struct Share {
    day: i64,
    /// Member sends so far this UTC day, site-wide.
    sent: u32,
    /// Sends by each member since the day became short.
    since_short: HashMap<i64, u32>,
    /// UTC days (within the window) on which the share came into force.
    short_days: Vec<i64>,
    last_alert: Option<i64>,
}

impl Share {
    fn roll(&mut self, day: i64) {
        if self.day != day {
            self.day = day;
            self.sent = 0;
            self.since_short.clear();
        }
    }
}

/// The short-day record as it rests on disk (RS-140): day numbers only, never a member.
#[derive(serde::Serialize, serde::Deserialize)]
struct ShortFile {
    short_days: Vec<i64>,
    #[serde(default)]
    last_alert: Option<i64>,
}

/// Read `<path>` (`<data_dir>/mail-short-days.json`). A missing file is an empty record; a
/// corrupt or unreadable one is too, with one log line that never names its contents.
pub fn load_short(path: &Path) -> (Vec<i64>, Option<i64>) {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<ShortFile>(&text) {
            Ok(f) => (f.short_days, f.last_alert),
            Err(_) => {
                tracing::warn!("the mail short-day record is unreadable; starting empty");
                (Vec::new(), None)
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
        Err(e) => {
            tracing::warn!(error = %e, "could not read the mail short-day record; starting empty");
            (Vec::new(), None)
        }
    }
}

/// Write `<path>` atomically: the temp file is renamed into place, so a crash mid-write leaves
/// the old record intact (RS-140).
pub fn save_short(path: &Path, days: &[i64], last_alert: Option<i64>) -> std::io::Result<()> {
    let text = serde_json::to_string(&ShortFile {
        short_days: days.to_vec(),
        last_alert,
    })
    .map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text.as_bytes())?;
    std::fs::rename(&tmp, path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Auth,
    Msg,
    /// Keyed by an authenticated confidential client's `client_id`, not an IP.
    Token,
    /// Keyed on one constant: all outbound member mail on the site. In memory, so a restart
    /// resets the count.
    SendSite,
    /// Keyed by member id: a member slowed by abuse reports sends one message a minute (D-52,
    /// `crate::abuse`). Not configurable; consulted only for slowed members.
    Slowed,
    /// Keyed by site id: a site's notes doorbell, 20 a day (`RL_DOORBELL`, D-54). Not counted
    /// against `SendSite`.
    Doorbell,
    /// Keyed by client IP: requests to live member sites (`RL_SITE_READ`, RS-136). Generous,
    /// since one page load fetches many files.
    SiteRead,
    /// Keyed by member id: posts to n3xu5's Sneakernet drop (`apps::sneakernet`). Not
    /// configurable; in memory only, so no record of who left what outlives an hour.
    Drop,
    /// Keyed by client IP: game pages that replay a link or run a computer's search
    /// (`RL_GAME`, `apps::games::Computed`, audit 2026-12-23 §3.2).
    Game,
    /// Keyed by member id: what a member may take from the Sneakernet drop, or their inbox, as one
    /// archive, both together (`RL_DROP_TAKE`, audit 2026-12-23 §3.3). In memory only.
    Take,
    /// Keyed by client IP: sign-ins started at a member's Jellyfin link (`RL_MEDIA_SIGN_IN`,
    /// `crate::media`).
    MediaSignIn,
    /// Keyed by member id: searches and shows opened on the podcast page (`RL_PODCASTS`). In memory
    /// only.
    Podcasts,
    /// Keyed by IP address: shows that a page asks for without the sign-in (`RL_PODCAST_FEEDS`). In
    /// memory only.
    PodcastFeeds,
}

fn limiter(l: Limit) -> DefaultKeyedRateLimiter<String> {
    let burst = NonZeroU32::new(l.limit.max(1)).expect("max(1) is non-zero");
    let every = Duration::from_millis((l.period.max(1) * 1000) / u64::from(burst.get()));
    let quota = Quota::with_period(every.max(Duration::from_millis(1)))
        .expect("period is non-zero")
        .allow_burst(burst);
    RateLimiter::keyed(quota)
}

impl Limiters {
    pub fn new(limits: RateLimits) -> Limiters {
        Limiters {
            auth: limiter(limits.auth),
            msg: limiter(limits.msg),
            token: limiter(limits.token),
            send_site: limiter(limits.send_site),
            slowed: limiter(limits.slowed),
            doorbell: limiter(limits.doorbell),
            site_read: limiter(limits.site_read),
            drop: limiter(limits.drop_leave),
            game: limiter(limits.game),
            drop_kib: limiter(limits.drop_kib),
            take: limiter(limits.drop_take),
            media_sign_in: limiter(limits.media_sign_in),
            podcasts: limiter(limits.podcasts),
            podcast_feeds: limiter(limits.podcast_feeds),
            link_bytes: Sent::new(limits.link_mib),
            links_bytes: Sent::new(limits.links_mib),
            site_limit: limits.send_site.limit,
            share: Mutex::new(Share::default()),
            share_per_member: crate::limits::MailLimits::default().share_per_member,
            short_days: crate::limits::MailLimits::default().short_alert_days,
            short_window: crate::limits::MailLimits::default().short_alert_window_days,
        }
    }

    /// The share and its alert as the operator set them (`limits.mail`).
    pub fn with_mail(mut self, l: &crate::limits::MailLimits) -> Limiters {
        self.share_per_member = l.share_per_member;
        self.short_days = l.short_alert_days;
        self.short_window = l.short_alert_window_days;
        self
    }

    fn share(&self) -> std::sync::MutexGuard<'_, Share> {
        self.share
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// D-54: may this member send, given the day's fair share? Always yes until the day's
    /// site-wide count passes half of `RL_SEND_SITE`; then each member gets
    /// `SHARE_PER_MEMBER` more. Callers never ask for admins.
    pub fn share_allows(&self, user: i64, day: i64) -> bool {
        let mut s = self.share();
        s.roll(day);
        let short = u64::from(s.sent) * 2 > u64::from(self.site_limit);
        !short || s.since_short.get(&user).copied().unwrap_or(0) < self.share_per_member
    }

    /// Count one member send (admins' count toward the site's total, never toward a share).
    /// Returns true when the operator should be told: the share has come into force on
    /// `short_days` of the last `short_window` days, and no alert went out in that window.
    pub fn share_record(&self, user: i64, admin: bool, day: i64) -> bool {
        let mut s = self.share();
        s.roll(day);
        if u64::from(s.sent) * 2 > u64::from(self.site_limit) && !admin {
            *s.since_short.entry(user).or_insert(0) += 1;
        }
        s.sent = s.sent.saturating_add(1);
        if u64::from(s.sent) * 2 <= u64::from(self.site_limit) || s.short_days.contains(&day) {
            return false;
        }
        s.short_days.push(day);
        s.short_days.retain(|d| *d > day - self.short_window);
        let due = s.short_days.len() >= self.short_days
            && s.last_alert.is_none_or(|a| day - a >= self.short_window);
        if due {
            s.last_alert = Some(day);
        }
        due
    }

    /// The days the share came into force and the last alert day, for RS-140's file.
    pub fn short_record(&self) -> (Vec<i64>, Option<i64>) {
        let s = self.share();
        (s.short_days.clone(), s.last_alert)
    }

    /// Restore a record read from disk. Days outside `short_window` of the newest are dropped,
    /// as `share_record` would drop them on the next short day.
    pub fn restore_short(&self, days: Vec<i64>, last_alert: Option<i64>) {
        let mut s = self.share();
        let newest = days.iter().copied().max();
        s.short_days = days
            .into_iter()
            .filter(|d| newest.is_some_and(|n| *d > n - self.short_window))
            .collect();
        s.last_alert = last_alert;
    }

    /// `allow()`: true if this client (an IP, or for `Token` a `client_id`) may proceed.
    pub fn allow(&self, bucket: Bucket, client: &str) -> bool {
        let l = match bucket {
            Bucket::Auth => &self.auth,
            Bucket::Msg => &self.msg,
            Bucket::Token => &self.token,
            Bucket::SendSite => &self.send_site,
            Bucket::Slowed => &self.slowed,
            Bucket::Doorbell => &self.doorbell,
            Bucket::SiteRead => &self.site_read,
            Bucket::Drop => &self.drop,
            Bucket::Game => &self.game,
            Bucket::Take => &self.take,
            Bucket::MediaSignIn => &self.media_sign_in,
            Bucket::Podcasts => &self.podcasts,
            Bucket::PodcastFeeds => &self.podcast_feeds,
        };
        l.check_key(&bucket_key(client)).is_ok()
    }

    /// May this member leave `bytes` more at the Sneakernet drop this hour? Counted in KiB
    /// against `RL_DROP_KIB` (audit 2026-12-23 §3.1). Like `Drop`, it is
    /// in memory and keyed by member id, so no record of who left what outlives an hour. A
    /// refused post spends nothing.
    pub fn allow_drop_bytes(&self, member: i64, bytes: u64) -> bool {
        let kib = u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX);
        let Some(n) = NonZeroU32::new(kib) else {
            return true;
        };
        matches!(
            self.drop_kib.check_key_n(&format!("m{member}"), n),
            Ok(Ok(()))
        )
    }

    /// May a file go out through a link of this member now? `RL_LINK_MIB` is for the links of one member, and
    /// `RL_LINKS_MIB` for all links, because anyone can have a link and the operator pays for the traffic.
    pub fn link_open(&self, owner: i64) -> bool {
        self.link_bytes.left(owner) && self.links_bytes.left(0)
    }

    /// Count what went out. A request that takes nothing counts for nothing, so nobody can use up the limit
    /// without the traffic.
    pub fn link_sent(&self, owner: i64, bytes: usize) {
        self.link_bytes.add(owner, bytes);
        self.links_bytes.add(0, bytes);
    }

    /// Drop the keys nothing has touched since their last window and give their memory back
    /// (audit 2026-11-11 §7.8). Called hourly from the server's cleanup loop; never in test
    /// mode, where a reset rebuilds the limiters anyway.
    pub fn shrink(&self) {
        for l in [
            &self.auth,
            &self.msg,
            &self.token,
            &self.send_site,
            &self.slowed,
            &self.doorbell,
            &self.site_read,
            &self.drop,
            &self.game,
            &self.drop_kib,
            &self.take,
            &self.media_sign_in,
            &self.podcasts,
            &self.podcast_feeds,
        ] {
            l.retain_recent();
            l.shrink_to_fit();
        }
    }
}

/// The rate-limit key for a client string. A whole IPv6 /64 shares one budget: one machine
/// can claim 2⁶⁴ addresses, so without this the limiter would never forget a key (audit
/// 2026-11-11 §7.8). Everything else is one client already and passes through unchanged: a
/// plain IPv4, a mapped IPv4 (`::ffff:a.b.c.d`), an OIDC `client_id`, a member id, `"site"`.
pub(crate) fn bucket_key(client: &str) -> String {
    match client.parse::<Ipv6Addr>() {
        Ok(ip) if ip.to_ipv4_mapped().is_none() => {
            let s = ip.segments();
            format!(
                "{}/64",
                Ipv6Addr::from([s[0], s[1], s[2], s[3], 0, 0, 0, 0])
            )
        }
        _ => client.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Limit, RateLimits};

    #[test]
    fn ipv6_clients_share_their_slash_64() {
        assert_eq!(bucket_key("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::/64");
        assert_eq!(bucket_key("2001:DB8:1:2::9"), "2001:db8:1:2::/64");
        assert_eq!(bucket_key("::ffff:192.0.2.1"), "::ffff:192.0.2.1");
        assert_eq!(bucket_key("192.0.2.1"), "192.0.2.1");
        assert_eq!(bucket_key("client-abc"), "client-abc");
        assert_eq!(bucket_key("42"), "42");
        assert_eq!(bucket_key("site"), "site");
    }

    #[test]
    fn two_addresses_in_one_slash_64_share_a_budget() {
        let limits = RateLimits {
            auth: Limit {
                limit: 1,
                period: 60,
            },
            ..RateLimits::default()
        };
        let l = Limiters::new(limits);
        assert!(l.allow(Bucket::Auth, "2001:db8:1:2:3:4:5:6"));
        assert!(!l.allow(Bucket::Auth, "2001:DB8:1:2::9"), "same /64");
        assert!(l.allow(Bucket::Auth, "192.0.2.1"), "own key");
    }

    #[test]
    fn site_reads_are_per_client_with_ipv6_by_slash_64() {
        let l = Limiters::new(RateLimits {
            site_read: Limit {
                limit: 2,
                period: 60,
            },
            ..RateLimits::default()
        });
        assert!(l.allow(Bucket::SiteRead, "2001:db8:1:2:3:4:5:6"));
        assert!(l.allow(Bucket::SiteRead, "2001:db8:1:2::9"));
        assert!(!l.allow(Bucket::SiteRead, "2001:db8:1:2::a"), "same /64");
        assert!(l.allow(Bucket::SiteRead, "192.0.2.1"), "own key");
        assert_eq!(RateLimits::default().site_read.limit, 600);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("n3xu5-short-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_record_written_and_read_back_keeps_the_days_and_alert() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("mail-short-days.json");
        save_short(&path, &[100, 101, 102], Some(101)).unwrap();
        let (days, last) = load_short(&path);
        assert_eq!(days, [100, 101, 102]);
        assert_eq!(last, Some(101));
        let l = Limiters::new(RateLimits::default());
        l.restore_short(days, last);
        assert_eq!(l.short_record(), (vec![100, 101, 102], Some(101)));
        assert!(
            !path.with_extension("json.tmp").exists(),
            "the temp file is renamed into place"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_corrupt_file_starts_empty() {
        let dir = temp_dir("missing");
        let path = dir.join("mail-short-days.json");
        assert_eq!(load_short(&path), (Vec::new(), None));
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(load_short(&path), (Vec::new(), None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_drops_days_outside_the_window() {
        let l = Limiters::new(RateLimits::default());
        l.restore_short(vec![1, 50, 100], Some(50));
        assert_eq!(l.short_record(), (vec![100], Some(50)));
        // A record that already fits the window is kept whole.
        l.restore_short(vec![98, 99, 100], Some(99));
        assert_eq!(l.short_record(), (vec![98, 99, 100], Some(99)));
    }
}
