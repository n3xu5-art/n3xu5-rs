//! What a member hears when something of theirs is hidden, removed or shown again after a report
//! (`docs/design/NOTICES.md`).
//!
//! No place in the code that hides something writes a notice. [`tell`] compares what is hidden now (the view
//! `to_tell`) with what each owner heard last, so it also finds what the clock did. It runs after each decision, and
//! once an hour. The notice is on the account page. A letter says only that there is a notice.

use sqlx::SqlitePool;

use super::esc;
use super::support::minute;
use crate::config::TenantKind;
use crate::error::AppError;
use crate::mailer::Message;
use crate::state::AppState;

/// The rules of `/terms` that an admin can name, in the words of that page.
pub(super) const RULES: [(&str, &str); 6] = [
    (
        "intimate",
        "Nude or sexual images of a person who did not permit them, real or made by a computer.",
    ),
    ("trafficking", "Everything that helps human trafficking."),
    (
        "violence",
        "Calls to violence. Publishing violent-extremist material.",
    ),
    (
        "attack",
        "Attacks from here on the systems or accounts of other people. Hosting malware or phishing.",
    ),
    ("spam", "Spam. Harassing or threatening people."),
    (
        "private",
        "Publishing the private information of other people. Impersonating other people.",
    ),
];
/// No rule yet: an admin looks at the report.
pub(super) const CHECK: &str = "check";
/// The owner hears nothing.
pub(super) const NONE: &str = "none";

/// What a thing is called now; NULL if its owner deleted it. `$t` has its `user_id` and its `slug`.
macro_rules! name {
    ($t:literal) => {
        concat!(
            "CASE WHEN ",
            $t,
            ".slug LIKE 'site:%'
                  THEN (SELECT s.name FROM sites s WHERE 'site:' || s.id = ",
            $t,
            ".slug AND s.host_user = ",
            $t,
            ".user_id)
                  WHEN ",
            $t,
            ".slug LIKE 'file:%'
                  THEN (SELECT 'file' FROM user_files f WHERE 'file:' || f.id = ",
            $t,
            ".slug AND f.user_id = ",
            $t,
            ".user_id)
                  ELSE (SELECT p.slug FROM user_pages p WHERE p.user_id = ",
            $t,
            ".user_id AND p.slug = ",
            $t,
            ".slug)
             END"
        )
    };
}

/// Whether its owner must hear nothing about it: a report asks for this, about it or about a copy of its image.
macro_rules! quiet {
    ($t:literal) => {
        concat!(
            "(EXISTS (SELECT 1 FROM kept_quiet q
                       WHERE q.user_id = ", $t, ".user_id AND (q.slug = ", $t, ".slug OR q.slug = '*'))
              OR EXISTS (SELECT 1 FROM intimate_items i JOIN quiet_images q ON q.sha256 = i.sha256
                          WHERE i.user_id = ", $t, ".user_id AND i.slug = ", $t, ".slug
                            AND (", $t, ".path = '' OR i.path = ", $t, ".path)))"
        )
    };
}

/// The last row about the same thing as `$t`.
macro_rules! last {
    ($t:literal) => {
        concat!(
            "(SELECT MAX(n.id) FROM notices n
               WHERE n.user_id = ",
            $t,
            ".user_id AND n.slug = ",
            $t,
            ".slug AND n.path = ",
            $t,
            ".path)"
        )
    };
}

/// `$l`: things that were hidden or removed, and are not hidden now for any reason. Its rows: `l`.
macro_rules! shown {
    () => {
        concat!(
            "FROM notices l
              WHERE l.state != 'shown' AND l.id = ", last!("l"), " AND ", name!("l"), " IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM to_tell t
                                 WHERE t.user_id = l.user_id AND t.slug = l.slug AND t.path = l.path)
                AND NOT EXISTS (SELECT 1 FROM hidden_now h WHERE h.user_id = l.user_id AND h.slug = l.slug)
                AND NOT EXISTS (SELECT 1 FROM content_holds h WHERE h.lifted_at IS NULL
                                 AND h.user_id = l.user_id AND h.slug IN (l.slug, '*'))
                AND NOT EXISTS (SELECT 1 FROM blocked_images b
                                 WHERE b.slug = l.slug AND b.path = l.path)
                AND NOT EXISTS (SELECT 1 FROM sites s JOIN site_files f ON f.version_id = s.live_version
                                  JOIN blocked_images b ON b.sha256 = f.sha256
                                 WHERE l.path != '' AND 'site:' || s.id = l.slug AND f.path = l.path
                                   AND (b.only_at IS NULL OR b.only_at = l.slug))"
        )
    };
}

/// Write a notice for each thing whose state changed since its owner heard of it, and send the letters.
/// Answers how many notices are new.
///
/// If the owner must hear nothing, the row is `silent`: nobody sees it. Without it, the same change would look new
/// when the reason for the silence ends.
pub async fn tell(state: &AppState) -> Result<u64, AppError> {
    let db = state.db().await;
    // A page can also have a copy of a removed image in it, and only its text says so.
    let pages: Vec<(i64, i64, String)> = sqlx::query_as(concat!(
        "SELECT l.id, l.user_id, l.slug ",
        shown!(),
        " AND l.slug NOT LIKE '%:%'"
    ))
    .fetch_all(&db)
    .await?;
    let mut still = Vec::new();
    for (id, user, slug) in pages {
        if crate::user_pages::shows_removed(state, &db, user, &slug).await? {
            still.push(id);
        }
    }
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let mut new = 0;
    for sql in [
        concat!(
            "INSERT INTO notices (user_id, slug, path, name, state, rule, person, silent)
             SELECT t.user_id, t.slug, t.path, ",
            name!("t"),
            ", t.state, t.rule, t.person, ",
            quiet!("t"),
            "
               FROM to_tell t LEFT JOIN notices l ON l.id = ",
            last!("t"),
            "
              WHERE (l.id IS NULL OR l.state != t.state OR l.rule != t.rule) AND ?1 = ?1 AND ",
            name!("t"),
            " IS NOT NULL RETURNING silent"
        ),
        // If the owner did not hear that it was hidden, they do not hear that it is shown again.
        concat!(
            "INSERT INTO notices (user_id, slug, path, name, state, rule, person, silent)
             SELECT l.user_id, l.slug, l.path, ",
            name!("l"),
            ", 'shown', l.rule, 1, l.silent OR ",
            quiet!("l"),
            " ",
            shown!(),
            " AND l.id NOT IN (SELECT value FROM json_each(?1)) RETURNING silent"
        ),
    ] {
        let rows: Vec<bool> = sqlx::query_scalar(sql)
            .bind(serde_json::json!(still).to_string())
            .fetch_all(&mut *tx)
            .await?;
        new += rows.iter().filter(|silent| !**silent).count() as u64;
    }
    // One letter for each member. If it fails, the notice still stands.
    let mut to: Vec<i64> = sqlx::query_scalar(
        "UPDATE notices SET mailed = 1 WHERE mailed = 0 AND NOT silent RETURNING user_id",
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    to.sort_unstable();
    to.dedup();
    let task = tokio::spawn({
        let state = state.clone();
        async move {
            for user in to {
                if let Err(e) = letter(&state, user).await {
                    tracing::warn!(error = ?e, "a letter about a notice failed");
                }
            }
        }
    });
    if state.0.config.test_mode {
        let _ = task.await;
    }
    Ok(new)
}

/// [`tell`], for the end of a request that must not fail because of it. The hourly run tries again.
pub(super) async fn tell_now(state: &AppState) {
    if let Err(e) = tell(state).await {
        tracing::error!(error = ?e, "notices to members failed");
    }
}

/// An admin decided that the owner may hear about what this report names, or that a report about a child was wrong.
/// Forget what was kept from them, so that the next [`tell`] says how it is now.
pub(super) async fn no_longer_quiet(db: &SqlitePool, ticket: i64) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM notices WHERE silent AND EXISTS (
            SELECT 1 FROM (SELECT user_id, slug FROM intimate_items WHERE ticket_id = ?1
                           UNION ALL
                           SELECT c.user_id, c.slug FROM intimate_items i
                             JOIN intimate_items c ON c.sha256 = i.sha256 WHERE i.ticket_id = ?1
                           UNION ALL SELECT user_id, slug FROM report_names WHERE ticket_id = ?1
                           UNION ALL SELECT user_id, slug FROM quiet_names WHERE ticket_id = ?1) q
             WHERE q.user_id = notices.user_id AND q.slug IN (notices.slug, '*'))",
    )
    .bind(ticket)
    .execute(db)
    .await?;
    Ok(())
}

/// "There is a notice." It goes through the servers of other companies, so it says no more, and it has no link: a
/// false letter would have one.
async fn letter(state: &AppState, user: i64) -> Result<(), AppError> {
    let db = state.db().await;
    let handle: Option<String> =
        sqlx::query_scalar("SELECT handle FROM users WHERE id = ? AND disabled = 0")
            .bind(user)
            .fetch_optional(&db)
            .await?;
    let Some(handle) = handle.filter(|_| state.0.mailer.is_on()) else {
        return Ok(());
    };
    let domain = crate::mail_bridge::email_domain(state).unwrap_or("");
    // An admin can give the address of one member to a different one.
    let own = format!("{handle}@{domain}");
    let own = crate::mail_bridge::resolve(state, &db, &own)
        .await?
        .filter(|r| r.0 == user)
        .map(|_| own);
    let outside = crate::recover::outside_address(state, &db, user).await?;
    // Only if somebody reads an answer to it.
    let from =
        crate::role_mail::read_by_someone(state, &db, &format!("moderation@{domain}")).await?;
    let answer = if from.is_some() {
        "You can answer this letter, but a letter is not private. For private matters, use the support page on n3xu5: only our admins can read what you write there."
    } else {
        "Do not answer this letter. To write to us, use the support page on n3xu5: only our admins can read what you write there."
    };
    let tenants = &state.0.config.tenants;
    let site = tenants
        .iter()
        .find(|t| t.kind == TenantKind::Coop)
        .map_or("n3xu5", |t| t.domain.as_str());
    for to in own.into_iter().chain(outside) {
        let sent = state
            .0
            .mailer
            .send(Message {
                to,
                subject: "There is a notice for you on n3xu5".into(),
                text: format!(
                    "n3xu5 has a notice for you. It tells you what changed, which rule it is about, and how to ask us to look again.\n\n\
                     To read it, open {site} yourself, sign in, and go to your account page. This letter has no link, because a false letter can have one. We never ask for your password in a letter.\n\n\
                     {answer}"
                ),
                from: from.clone(),
                ..Message::default()
            })
            .await;
        if sent.is_err() {
            tracing::warn!("a letter about a notice did not go out");
        }
    }
    Ok(())
}

/// Whether a member has a notice that they did not see.
pub(super) async fn unseen(db: &SqlitePool, user: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM notices WHERE user_id = ? AND seen_at IS NULL AND NOT silent)",
    )
    .bind(user)
    .fetch_one(db)
    .await
}

#[derive(sqlx::FromRow)]
struct Notice {
    slug: String,
    path: String,
    name: String,
    state: String,
    rule: String,
    person: bool,
    at: i64,
}

impl Notice {
    fn html(&self) -> String {
        let name = esc(&self.name);
        let thing = match (self.slug.contains(':'), self.path.is_empty()) {
            // Only its owner can read its name.
            _ if self.slug.starts_with("file:") => {
                let id = esc(self.slug.trim_start_matches("file:"));
                format!("A link to <a href=\"/share/file/{id}\">a file in your drive</a>")
            }
            (true, true) => format!("Your site <strong>{name}</strong>"),
            (true, false) => format!(
                "The image <strong>{}</strong> on your site <strong>{name}</strong>",
                esc(&self.path)
            ),
            (false, _) if self.name.is_empty() => "Your <strong>homepage</strong>".into(),
            (false, _) => format!("Your page <strong>{name}</strong>"),
        };
        let (what, who) = match (self.state.as_str(), self.person) {
            ("shown", _) => ("is shown again", "An admin decided this."),
            ("removed", _) => (
                "is removed: nobody can open it",
                "An admin decided this after a report.",
            ),
            (_, true) => (
                "is hidden: nobody can open it",
                "An admin did this after a report.",
            ),
            (_, false) => (
                "is hidden: nobody can open it",
                "Our machine did this after a report. An admin decides next, and you get a notice of the decision.",
            ),
        };
        let rule = match RULES.iter().find(|(k, _)| *k == self.rule) {
            Some((_, words)) => {
                format!(
                    "The rule, from our <a href=\"/terms\">terms</a>: \"{}\"",
                    esc(words)
                )
            }
            None if self.state == "shown" => String::new(),
            None => {
                "We did not decide yet if it is against our <a href=\"/terms\">terms</a>.".into()
            }
        };
        format!(
            "<li>{} UTC: {thing} {what}. {who} {rule}</li>\n",
            minute(self.at)
        )
    }
}

/// The notices of a member, for their account page. From here on they have seen them.
pub(super) async fn panel(db: &SqlitePool, user: i64) -> Result<String, AppError> {
    let list: Vec<Notice> = sqlx::query_as(
        "SELECT slug, path, name, state, rule, person, at FROM notices WHERE user_id = ? AND NOT silent ORDER BY id DESC LIMIT 50",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    if list.is_empty() {
        return Ok(String::new());
    }
    sqlx::query("UPDATE notices SET seen_at = unixepoch() WHERE user_id = ? AND seen_at IS NULL AND NOT silent")
        .bind(user)
        .execute(db)
        .await?;
    let rows: String = list.iter().map(Notice::html).collect();
    Ok(format!(
        "<h2 id=\"notices\">notices</h2>
<ul>
{rows}</ul>
<p>If a decision is not correct, ask us to look again: write to <a href=\"/support\">support</a>. Only our admins can read what you write there. We do not tell you who sent a report.</p>
"
    ))
}
