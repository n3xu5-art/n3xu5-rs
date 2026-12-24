//! Abuse reports slow a member down (D-52, queue row 39, `docs/design/ABUSE-SLOWDOWN.md`).
//!
//! Limits protect security, not usage, so no member's mail is capped. Instead, when enough
//! different members report the same member, that member's outbound mail slows (to one message
//! a minute by default, `rate_limits.RL_SLOWED`; not stopped) until an admin clears or upholds
//! the reports on `/admin/members`.
//!
//! A report counts only when its reporter is signed in, isn't the member reported, and has an
//! account at least `limits.abuse.reporter_min_age_days` old (sign-up is open, so new accounts
//! can't add weight). Each reporter counts once per member. Whether a member is slowed is
//! worked out from `report_targets` each time, never stored. The numbers are the operator's
//! (`limits.abuse`); their defaults are the agent's, not Nova's (design note §9).

use sqlx::SqlitePool;

use crate::config::Limit;
use crate::error::AppError;
use crate::limits::AbuseLimits;
use crate::ratelimit::Bucket;
use crate::state::AppState;

const DAY: i64 = 86_400;

/// What a slowed member is told, for the operator's `RL_SLOWED`. It never says who reported
/// them, or how many.
pub fn slowed_note(rate: Limit) -> String {
    format!(
        "Reports about this account are waiting for an admin. Until then you can send {}.",
        slowed_rate(rate)
    )
}

/// `RL_SLOWED` in words: "one message a minute".
pub fn slowed_rate(rate: Limit) -> String {
    let n = if rate.limit == 1 {
        "one message".to_string()
    } else {
        format!("{} messages", rate.limit)
    };
    let every = match rate.period {
        60 => "a minute".to_string(),
        3600 => "an hour".to_string(),
        86_400 => "a day".to_string(),
        s => format!("every {s} seconds"),
    };
    format!("{n} {every}")
}

/// The reports that count: upheld ones, and undecided ones inside the window (bound as `?`).
/// A macro so the queries stay literal SQL.
macro_rules! live {
    () => {
        "(decision = 'upheld' OR (decision IS NULL AND created_at > unixepoch() - ?))"
    };
}

/// The distinct counted reporters whose reports on `user` are live.
pub async fn reporters(db: &SqlitePool, l: &AbuseLimits, user: i64) -> Result<i64, AppError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT COUNT(DISTINCT reporter_id) FROM report_targets WHERE user_id = ? AND ",
        live!()
    ))
    .bind(user)
    .bind(l.window_days.saturating_mul(DAY))
    .fetch_one(db)
    .await?)
}

pub async fn slowed(db: &SqlitePool, l: &AbuseLimits, user: i64) -> Result<bool, AppError> {
    Ok(reporters(db, l, user).await? >= l.reporters)
}

/// Whether `user` may send a message now: always, unless slowed and their one message this
/// minute is spent.
pub async fn may_send(state: &AppState, user: i64) -> Result<bool, AppError> {
    Ok(
        !slowed(&state.db().await, &state.0.config.limits.abuse, user).await?
            || state
                .limiters()
                .await
                .allow(Bucket::Slowed, &user.to_string()),
    )
}

/// Every member's live report count, for `/admin/members`.
pub async fn all_reporters(db: &SqlitePool, l: &AbuseLimits) -> Result<Vec<(i64, i64)>, AppError> {
    Ok(sqlx::query_as(concat!(
        "SELECT user_id, COUNT(DISTINCT reporter_id) FROM report_targets WHERE ",
        live!(),
        " GROUP BY user_id"
    ))
    .bind(l.window_days.saturating_mul(DAY))
    .fetch_all(db)
    .await?)
}

/// The tickets behind a member's live reports, for the admin's links.
pub async fn tickets(db: &SqlitePool, l: &AbuseLimits, user: i64) -> Result<Vec<String>, AppError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT token FROM tickets WHERE id IN
           (SELECT ticket_id FROM report_targets WHERE user_id = ? AND ",
        live!(),
        ") ORDER BY id"
    ))
    .bind(user)
    .bind(l.window_days.saturating_mul(DAY))
    .fetch_all(db)
    .await?)
}

/// Record report `ticket_id` by signed-in `reporter` against every member its "where" names,
/// if the reporter counts. Alerts the operator, naming no one, when a member first becomes
/// slowed.
pub async fn record(
    state: &AppState,
    db: &SqlitePool,
    ticket_id: i64,
    reporter: i64,
    where_: &str,
) -> Result<(), AppError> {
    let l = &state.0.config.limits.abuse;
    let old_enough: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM users WHERE id = ? AND created_at <= unixepoch() - ? AND disabled = 0",
    )
    .bind(reporter)
    .bind(l.reporter_min_age_days.saturating_mul(DAY))
    .fetch_optional(db)
    .await?;
    if old_enough.is_none() {
        return Ok(());
    }
    let mut members: Vec<i64> = Vec::new();
    for (uid, _) in crate::apps::safety::named_members(state, db, where_).await? {
        if uid != reporter && !members.contains(&uid) {
            members.push(uid);
        }
    }
    for uid in members {
        let before = slowed(db, l, uid).await?;
        sqlx::query(
            "INSERT OR IGNORE INTO report_targets (ticket_id, user_id, reporter_id) VALUES (?, ?, ?)",
        )
        .bind(ticket_id)
        .bind(uid)
        .bind(reporter)
        .execute(db)
        .await?;
        if !before && slowed(db, l, uid).await? {
            crate::alerts::notify(
                state,
                "n3xu5: a member is slowed by reports",
                "Several members reported the same member, whose mail is now slowed. Clear or uphold the reports at /admin/members.".into(),
            );
        }
    }
    Ok(())
}

/// An admin's decision on `user`'s reports. `uphold`: open reports become upheld, and the
/// slow-down stays until cleared. Otherwise clear: every live report becomes cleared, and the
/// slow-down lifts. Returns how many reports changed.
pub async fn decide(db: &SqlitePool, user: i64, admin: i64, uphold: bool) -> Result<u64, AppError> {
    let q = if uphold {
        "UPDATE report_targets SET decision = 'upheld', decided_by = ?, decided_at = unixepoch()
          WHERE user_id = ? AND decision IS NULL"
    } else {
        "UPDATE report_targets SET decision = 'cleared', decided_by = ?, decided_at = unixepoch()
          WHERE user_id = ? AND (decision IS NULL OR decision = 'upheld')"
    };
    Ok(sqlx::query(q)
        .bind(admin)
        .bind(user)
        .execute(db)
        .await?
        .rows_affected())
}
