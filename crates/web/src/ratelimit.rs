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
    /// `RL_SEND_SITE`'s limit: "short" is more than half of it (D-54).
    site_limit: u32,
    share: Mutex<Share>,
}

/// How many more sends each member gets once the day's mail is short (D-54).
pub const SHARE_PER_MEMBER: u32 = 10;
/// The operator alert fires when the share was in force on this many of the last
/// `SHORT_WINDOW` days, and at most once per `SHORT_WINDOW` days.
const SHORT_DAYS: usize = 3;
const SHORT_WINDOW: i64 = 7;

/// The current UTC day number.
pub fn utc_day() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs() / 86_400).unwrap_or(0))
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
            slowed: limiter(Limit {
                limit: 1,
                period: crate::abuse::SEND_EVERY,
            }),
            doorbell: limiter(limits.doorbell),
            site_read: limiter(limits.site_read),
            site_limit: limits.send_site.limit,
            share: Mutex::new(Share::default()),
        }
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
        !short || s.since_short.get(&user).copied().unwrap_or(0) < SHARE_PER_MEMBER
    }

    /// Count one member send (admins' count toward the site's total, never toward a share).
    /// Returns true when the operator should be told: the share has come into force on
    /// `SHORT_DAYS` of the last `SHORT_WINDOW` days, and no alert went out in that window.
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
        s.short_days.retain(|d| *d > day - SHORT_WINDOW);
        let due = s.short_days.len() >= SHORT_DAYS
            && s.last_alert.is_none_or(|a| day - a >= SHORT_WINDOW);
        if due {
            s.last_alert = Some(day);
        }
        due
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
        };
        l.check_key(&bucket_key(client)).is_ok()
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
fn bucket_key(client: &str) -> String {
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
}
