//! Rate limits: per client IP (the reference's `RL_AUTH` / `RL_MSG` bindings), and per OIDC
//! client for code redemption (`RL_TOKEN`, D-31).
//!
//! The reference fails *open* when a binding is missing; here limits are always configured.
//! `governor`'s GCRA admits a burst of `limit` and then refills one every `period/limit`.
//! That's the same "the 6th try inside a minute is refused" behaviour scenarios can see,
//! though not byte-for-byte Cloudflare's window. Keys are the client IP string.

use std::num::NonZeroU32;
use std::time::Duration;

use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};

use crate::config::{Limit, RateLimits};

pub struct Limiters {
    auth: DefaultKeyedRateLimiter<String>,
    msg: DefaultKeyedRateLimiter<String>,
    token: DefaultKeyedRateLimiter<String>,
    send: DefaultKeyedRateLimiter<String>,
    send_site: DefaultKeyedRateLimiter<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Auth,
    Msg,
    /// Keyed by an authenticated confidential client's `client_id`, not an IP.
    Token,
    /// Keyed by a member's user id: mail sent through the relay.
    Send,
    /// Keyed on one constant: all outbound member mail on the site. In memory, so a restart
    /// resets the count.
    SendSite,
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
            send: limiter(limits.send),
            send_site: limiter(limits.send_site),
        }
    }

    /// `allow()`: true if this client (an IP, or for `Token` a `client_id`) may proceed.
    pub fn allow(&self, bucket: Bucket, client: &str) -> bool {
        let l = match bucket {
            Bucket::Auth => &self.auth,
            Bucket::Msg => &self.msg,
            Bucket::Token => &self.token,
            Bucket::Send => &self.send,
            Bucket::SendSite => &self.send_site,
        };
        l.check_key(&client.to_string()).is_ok()
    }
}
