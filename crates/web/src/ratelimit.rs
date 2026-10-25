//! Per-client-IP rate limits (the reference's `RL_AUTH` / `RL_MSG` bindings).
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Auth,
    Msg,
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
        }
    }

    /// `allow()`: true if this client may proceed.
    pub fn allow(&self, bucket: Bucket, client: &str) -> bool {
        let l = match bucket {
            Bucket::Auth => &self.auth,
            Bucket::Msg => &self.msg,
        };
        l.check_key(&client.to_string()).is_ok()
    }
}
