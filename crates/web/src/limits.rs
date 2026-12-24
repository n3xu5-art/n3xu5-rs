//! The operator's limits on members' Jellyfin links (`[limits.media]`). On main this file holds every
//! area's; the deploy of 2026-12-24 has only this one.

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub media: MediaLimits,
}

/// Links to members' Jellyfin servers (`media`). Speeds default to 0, which means no cap: the
/// server's own line is the limit.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MediaLimits {
    /// Megabits a second one link may send to viewers, all its streams together. 0: no cap.
    pub mbit_per_link: u32,
    /// Megabits a second all links may send together. 0: no cap.
    pub mbit_total: u32,
    /// People on one link. 0: no cap.
    pub people_per_link: i64,
    /// Days an invitation works.
    pub invite_days: i64,
}

impl Default for MediaLimits {
    fn default() -> Self {
        MediaLimits {
            mbit_per_link: 0,
            mbit_total: 0,
            people_per_link: 0,
            invite_days: 14,
        }
    }
}
