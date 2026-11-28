//! Abuse reports slow a member down (D-52, queue row 39, `docs/design/ABUSE-SLOWDOWN.md`).
//!
//! Limits protect security, not usage, so no member's mail is capped. Instead, when enough
//! different members report the same member, that member's outbound mail slows to one message
//! a minute (not stopped) until an admin clears or upholds the reports on `/admin/members`.
//!
//! A report counts only when its reporter is signed in, isn't the member reported, and has an
//! account at least [`REPORTER_MIN_AGE`] old (sign-up is open, so new accounts can't add
//! weight). Each reporter counts once per member. Whether a member is slowed is worked out from
//! `report_targets` each time, never stored. The defaults here are the agent's, not Nova's
//! (design note §9).

use sqlx::SqlitePool;

use crate::error::AppError;
use crate::ratelimit::Bucket;
use crate::state::AppState;

/// Distinct counted reporters that slow a member.
pub const REPORTERS: i64 = 3;
/// How long an undecided report counts. Upheld reports count until cleared.
pub const WINDOW: i64 = 30 * 86_400;
/// How old a reporter's account must be for the report to count.
pub const REPORTER_MIN_AGE: i64 = 7 * 86_400;
/// While slowed: one outbound message per this many seconds.
pub const SEND_EVERY: u64 = 60;

/// What a slowed member is told. It never says who reported them, or how many.
pub const SLOWED: &str = "Reports about this account are waiting for an admin. Until then you can send one message a minute.";

/// The reports that count: upheld ones, and undecided ones inside [`WINDOW`] (bound as `?`).
/// A macro so the queries stay literal SQL.
macro_rules! live {
    () => {
        "(decision = 'upheld' OR (decision IS NULL AND created_at > unixepoch() - ?))"
    };
}

/// The distinct counted reporters whose reports on `user` are live.
pub async fn reporters(db: &SqlitePool, user: i64) -> Result<i64, AppError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT COUNT(DISTINCT reporter_id) FROM report_targets WHERE user_id = ? AND ",
        live!()
    ))
    .bind(user)
    .bind(WINDOW)
    .fetch_one(db)
    .await?)
}

pub async fn slowed(db: &SqlitePool, user: i64) -> Result<bool, AppError> {
    Ok(reporters(db, user).await? >= REPORTERS)
}

/// Whether `user` may send a message now: always, unless slowed and their one message this
/// minute is spent.
pub async fn may_send(state: &AppState, user: i64) -> Result<bool, AppError> {
    Ok(!slowed(&state.db().await, user).await?
        || state
            .limiters()
            .await
            .allow(Bucket::Slowed, &user.to_string()))
}

/// Every member's live report count, for `/admin/members`.
pub async fn all_reporters(db: &SqlitePool) -> Result<Vec<(i64, i64)>, AppError> {
    Ok(sqlx::query_as(concat!(
        "SELECT user_id, COUNT(DISTINCT reporter_id) FROM report_targets WHERE ",
        live!(),
        " GROUP BY user_id"
    ))
    .bind(WINDOW)
    .fetch_all(db)
    .await?)
}

/// The tickets behind a member's live reports, for the admin's links.
pub async fn tickets(db: &SqlitePool, user: i64) -> Result<Vec<String>, AppError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT token FROM tickets WHERE id IN
           (SELECT ticket_id FROM report_targets WHERE user_id = ? AND ",
        live!(),
        ") ORDER BY id"
    ))
    .bind(user)
    .bind(WINDOW)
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
    let old_enough: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM users WHERE id = ? AND created_at <= unixepoch() - ? AND disabled = 0",
    )
    .bind(reporter)
    .bind(REPORTER_MIN_AGE)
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
        let before = slowed(db, uid).await?;
        sqlx::query(
            "INSERT OR IGNORE INTO report_targets (ticket_id, user_id, reporter_id) VALUES (?, ?, ?)",
        )
        .bind(ticket_id)
        .bind(uid)
        .bind(reporter)
        .execute(db)
        .await?;
        if !before && slowed(db, uid).await? {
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
