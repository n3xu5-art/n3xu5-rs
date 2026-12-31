//! Podcasts (docs/design/PODCASTS.md, row 91): the search in our own list of shows, and the feeds of
//! their publishers. The pages are `apps::podcasts`. Off without `[podcasts]` in the config.

pub mod feeds;
pub mod index;

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};

use crate::config::{Config, PodcastsConfig, TenantKind};
use crate::net::{Ours, Outside};

pub struct Podcasts {
    pub index: index::Index,
    pub feeds: feeds::Feeds,
    /// How many answers each member, or each IP address, waits for now, by what it is.
    waiting: Mutex<HashMap<(String, &'static str), usize>>,
    /// Makes the passes. New at each start, and then each page gets a new pass by itself.
    secret: String,
}

/// In seconds.
const DAY: i64 = 86_400;

/// Answers that one of them can wait for at a time, so that nobody fills the room for reads.
const AT_A_TIME: usize = 4;

/// One answer that somebody waits for.
pub struct Waits<'a>(&'a Podcasts, (String, &'static str));

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        let mut all = self
            .0
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = all.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                all.remove(&self.1);
            }
        }
    }
}

impl Podcasts {
    pub fn new(config: &Config, podcasts: &PodcastsConfig) -> Result<Self, String> {
        let path = (podcasts.index.clone())
            .unwrap_or_else(|| config.data_dir.join("podcasts").join("index.db"));
        if podcasts.own_addresses.is_empty() && !config.test_mode {
            tracing::warn!(
                "[podcasts] own_addresses is empty: a feed can point at this server's own public address"
            );
        }
        let agent = agent(config).ok_or("needs a kind = \"coop\" tenant")?;
        let outside = Outside::new(ours(config, &podcasts.own_addresses), &agent)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            index: index::Index::new(path),
            feeds: feeds::Feeds::new(outside, podcasts.cache_bytes),
            waiting: Mutex::default(),
            secret: crate::idp::new_token(),
        })
    }

    /// The pass of a day: the same for all members, so it shows "a member" and not which one.
    fn pass_of(&self, day: i64) -> String {
        crate::session::sha256_hex(&format!("{} {day}", self.secret))
    }

    pub fn pass(&self, now: i64) -> String {
        self.pass_of(now / DAY)
    }

    /// Good on its day and on the next one.
    pub fn pass_ok(&self, pass: &str, now: i64) -> bool {
        let is = |day| n3xu5_auth::ct_eq(self.pass_of(day).as_bytes(), pass.as_bytes());
        is(now / DAY) || is(now / DAY - 1)
    }

    /// `who`: a member's id, or an IP address. `None`: they wait for enough of these already.
    pub fn wait(&self, who: &str, what: &'static str) -> Option<Waits<'_>> {
        let key = (crate::ratelimit::bucket_key(who), what);
        let mut all = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let n = all.entry(key.clone()).or_default();
        (*n < AT_A_TIME).then(|| {
            *n += 1;
            Waits(self, key)
        })
    }
}

/// Publishers see who asks, and where to complain.
pub(crate) fn agent(config: &Config) -> Option<String> {
    let site = config.tenants.iter().find(|t| t.kind == TenantKind::Coop)?;
    Some(format!("n3xu5-podcasts/1 (+https://{}/)", site.domain))
}

/// No feed may lead back to this server.
fn ours(config: &Config, addresses: &[IpAddr]) -> Ours {
    Ours {
        domains: config.tenants.iter().map(|t| t.domain.clone()).collect(),
        addresses: addresses.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_feed_leads_back_to_this_server() {
        let config = Config::from_toml(
            r#"
            listen = "127.0.0.1:0"
            static_dir = "x"
            [[tenant]]
            domain = "sso.ours.example"
            kind = "idp"
            [[tenant]]
            domain = "ours.example"
            kind = "coop"
            idp = "sso.ours.example"
            [podcasts]
            own_addresses = ["203.0.113.7"]
            "#,
        )
        .unwrap();
        let podcasts = config.podcasts.as_ref().unwrap();
        assert_eq!(
            ours(&config, &podcasts.own_addresses).addresses,
            podcasts.own_addresses
        );
        assert_eq!(
            agent(&config).unwrap(),
            "n3xu5-podcasts/1 (+https://ours.example/)"
        );
        let all = Podcasts::new(&config, podcasts).unwrap();
        for at in [
            "https://ours.example/x",
            "https://bob.ours.example/feed",
            "http://SSO.ours.example/",
        ] {
            let e = all.feeds.get(at, 0).await.err();
            assert_eq!(
                e,
                Some(feeds::Trouble::Refused(crate::net::Refused::Address)),
                "{at}"
            );
        }
    }
}
