//! Rate limits: per client IP (the reference's `RL_AUTH` / `RL_MSG` bindings), and per OIDC
//! client for code redemption (`RL_TOKEN`, D-31).
//!
//! The reference fails *open* when a binding is missing; here limits are always configured.
//! `governor`'s GCRA admits a burst of `limit` and then refills one every `period/limit`.
//! That's the same "the 6th try inside a minute is refused" behaviour scenarios can see,
//! though not byte-for-byte Cloudflare's window. Keys are the client IP string.

use std::net::Ipv6Addr;
use std::num::NonZeroU32;
use std::time::Duration;

use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};

use crate::config::{Limit, RateLimits};

pub struct Limiters {
    auth: DefaultKeyedRateLimiter<String>,
    msg: DefaultKeyedRateLimiter<String>,
    token: DefaultKeyedRateLimiter<String>,
    send_site: DefaultKeyedRateLimiter<String>,
    slowed: DefaultKeyedRateLimiter<String>,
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
        }
    }

    /// `allow()`: true if this client (an IP, or for `Token` a `client_id`) may proceed.
    pub fn allow(&self, bucket: Bucket, client: &str) -> bool {
        let l = match bucket {
            Bucket::Auth => &self.auth,
            Bucket::Msg => &self.msg,
            Bucket::Token => &self.token,
            Bucket::SendSite => &self.send_site,
            Bucket::Slowed => &self.slowed,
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
}
