//! Children's profiles (`docs/design/MEDIA-LINKS.md` §11): a Jellyfin account that belongs to an
//! adult on the link, with the limits they set. A child has no n3xu5 account and no session here,
//! so there is nothing for one to change.
//!
//! Jellyfin holds the age rating. The hours and the day's minutes are held here: [`watch`] asks
//! each Jellyfin once a minute what is playing, counts, and says when it's over; the proxy then
//! refuses films ([`Kid::resting`]) until there is time again.

use std::time::Duration;

use sqlx::SqlitePool;

use super::jellyfin::Playing;
use super::{Link, Media};
use crate::state::AppState;
use crate::util::now_secs;

/// `minutes` for no limit.
pub const ALL_DAY: i64 = 1440;
/// Minutes left when a child is told that it's nearly over.
const SOON: i64 = 5;
/// The longest that telling a link's devices may take.
const TELLING: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Kid {
    pub id: i64,
    pub link_id: i64,
    pub user_id: i64,
    pub jf_user: String,
    pub name: String,
    pub rating: i64,
    pub opens: i64,
    pub closes: i64,
    pub minutes: i64,
    pub ahead: i64,
    pub day: i64,
    pub used: i64,
}

/// Why nothing plays now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resting {
    /// Outside the hours.
    Closed,
    /// The day's minutes are used.
    Used,
}

impl Resting {
    fn words(self) -> &'static str {
        match self {
            Resting::Closed => "It's closed for now.",
            Resting::Used => "That's all for today.",
        }
    }
}

impl Kid {
    /// The day and the minute of it where the child is.
    fn clock(&self, now: u64) -> (i64, i64) {
        let there = now.cast_signed().div_euclid(60) + self.ahead;
        (there.div_euclid(ALL_DAY), there.rem_euclid(ALL_DAY))
    }

    pub fn used_today(&self, now: u64) -> i64 {
        if self.day == self.clock(now).0 {
            self.used
        } else {
            0
        }
    }

    pub fn resting(&self, now: u64) -> Option<Resting> {
        let (_, minute) = self.clock(now);
        let open = if self.opens <= self.closes {
            self.opens == self.closes || (self.opens..self.closes).contains(&minute)
        } else {
            !(self.closes..self.opens).contains(&minute)
        };
        if !open {
            Some(Resting::Closed)
        } else if self.minutes < ALL_DAY && self.used_today(now) >= self.minutes {
            Some(Resting::Used)
        } else {
            None
        }
    }
}

const KID: &str = "SELECT id, link_id, user_id, jf_user, name, rating, opens, closes, minutes, ahead, day, used FROM media_kids";

/// The profile whose Jellyfin account this is.
pub async fn of_account(
    db: &SqlitePool,
    link: i64,
    jf_user: &str,
) -> Result<Option<Kid>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{KID} WHERE link_id = ? AND jf_user = ?"
    )))
    .bind(link)
    .bind(jf_user)
    .fetch_optional(db)
    .await
}

/// One adult's profiles, on every link they are on.
pub async fn of_member(db: &SqlitePool, user: i64) -> Result<Vec<Kid>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{KID} WHERE user_id = ? ORDER BY link_id, name"
    )))
    .bind(user)
    .fetch_all(db)
    .await
}

/// Count and enforce, every minute, for as long as the server runs, if profiles are on.
pub async fn watch(state: AppState) {
    if state.0.media.as_ref().is_none_or(|m| !m.kids) {
        return;
    }
    let mut minute = tokio::time::interval(Duration::from_secs(60));
    minute.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        minute.tick().await;
        if let Err(e) = tick(&state, now_secs()).await {
            tracing::warn!(error = %e, "media: children's time not counted");
        }
    }
}

/// One minute's count on every link that has profiles. Links are asked side by side and each has
/// less than a minute, so one whose computer is slow, or does it on purpose, holds up nobody else's.
pub async fn tick(state: &AppState, now: u64) -> Result<(), sqlx::Error> {
    let Some(media) = state.0.media.as_ref().filter(|m| m.kids) else {
        return Ok(());
    };
    let db = state.db().await;
    let links: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT link_id FROM media_kids")
        .fetch_all(&db)
        .await?;
    let all = links.into_iter().map(|id| {
        let one = one_link(state, media, &db, id, now);
        async move {
            if let Err(e) = one.await {
                tracing::warn!(link = id, error = %e, "media: children's time not counted");
            }
        }
    });
    futures_util::future::join_all(all).await;
    Ok(())
}

async fn one_link(
    state: &AppState,
    media: &Media,
    db: &SqlitePool,
    link: i64,
    now: u64,
) -> Result<(), sqlx::Error> {
    let on = match Link::by_id(db, link).await {
        Ok(Some(l)) if l.open() => l.api_key(state).map(|key| (l.upstream, key)),
        _ => None,
    };
    // A computer that is off is showing nobody a film.
    let playing = match &on {
        Some((up, key)) => media.playing(up, key).await.unwrap_or_default(),
        None => Vec::new(),
    };
    let kids: Vec<Kid> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{KID} WHERE link_id = ?")))
        .bind(link)
        .fetch_all(db)
        .await?;
    let (mut tell, mut rest) = (Vec::new(), Vec::new());
    for mut kid in kids {
        let on: Vec<&Playing> = playing.iter().filter(|p| p.user == kid.jf_user).collect();
        if !on.is_empty() && kid.resting(now).is_none() {
            // Two screens at once are one minute, as it is for the child.
            kid.used = kid.used_today(now) + 1;
            kid.day = kid.clock(now).0;
            sqlx::query("UPDATE media_kids SET day = ?, used = ? WHERE id = ?")
                .bind(kid.day)
                .bind(kid.used)
                .bind(kid.id)
                .execute(db)
                .await?;
        }
        let over = kid.resting(now);
        let words = match over {
            Some(why) => why.words(),
            None if kid.minutes < ALL_DAY && kid.minutes - kid.used == SOON => {
                "Five more minutes today."
            }
            None => continue,
        };
        for p in on {
            tell.push((p, kid.name.clone(), words, over.is_some()));
        }
        if over.is_some() {
            rest.push(kid.jf_user);
        }
    }
    if let Some((up, key)) = &on {
        let told = async {
            for (p, name, words, stop) in tell {
                // Said first: some apps drop what is on the screen when they stop.
                let _ = media.say(up, key, &p.session, &name, words).await;
                if stop {
                    let _ = media.stop(up, key, &p.session).await;
                }
            }
        };
        let _ = tokio::time::timeout(TELLING, told).await;
    }
    // Whatever the app or the Jellyfin made of that, and whether or not either said it was playing.
    for account in rest {
        media.end_films(link, &account);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-24 00:00 UTC, and minutes.
    const DAY: u64 = 1_798_070_400;
    const MIN: u64 = 60;

    fn kid(opens: i64, closes: i64, minutes: i64, ahead: i64) -> Kid {
        Kid {
            id: 1,
            link_id: 1,
            user_id: 1,
            jf_user: String::new(),
            name: "Robin".into(),
            rating: 7,
            opens,
            closes,
            minutes,
            ahead,
            day: 0,
            used: 0,
        }
    }

    #[test]
    fn hours_are_the_child_s_own_clock() {
        assert_eq!(DAY % 86_400, 0);
        let (open, closed) = (None, Some(Resting::Closed));
        for (opens, closes, ahead, at, want) in [
            // 8:00 to 19:30, five hours behind.
            (480, 1170, -300, 12 * 60 + 59, closed),
            (480, 1170, -300, 13 * 60, open),
            (480, 1170, -300, 24 * 60 + 29, open),
            (480, 1170, -300, 24 * 60 + 30, closed),
            // Ahead of UTC, over its midnight.
            (480, 1170, 600, 21 * 60 + 59, closed),
            (480, 1170, 600, 22 * 60, open),
            // Past the child's own midnight.
            (1200, 60, 0, 23 * 60, open),
            (1200, 60, 0, 59, open),
            (1200, 60, 0, 60, closed),
            (1200, 60, 0, 1199, closed),
            // All day.
            (0, 0, 0, 180, open),
            (600, 600, 0, 599, open),
        ] {
            assert_eq!(
                kid(opens, closes, ALL_DAY, ahead).resting(DAY + at * MIN),
                want,
                "{opens}-{closes}, {ahead} ahead, at {at}"
            );
        }
    }

    #[test]
    fn the_day_turns_at_the_child_s_midnight() {
        let midnight = DAY + 5 * 60 * MIN;
        let mut k = kid(0, 0, 60, -300);
        (k.day, k.used) = (k.clock(midnight - 1).0, 60);
        assert_eq!(k.resting(midnight - 1), Some(Resting::Used));
        assert_eq!(k.resting(midnight), None);
        assert_eq!(k.used_today(midnight), 0);
        k.used = 59;
        assert_eq!(k.resting(midnight - 1), None, "one minute left");
        (k.minutes, k.used) = (ALL_DAY, 2000);
        assert_eq!(k.resting(midnight - 1), None, "no limit");
    }
}
