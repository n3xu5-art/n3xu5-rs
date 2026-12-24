//! Who may do what to a member-owned object (D-57, `docs/design/SHARING.md` §3.5): the one
//! place that reads `shares`.
//!
//! The answer is a role, `0` (none) up to `4` (manage), computed by **one SQL expression per
//! kind of object**. [`can`] evaluates it for one object; lists (the events of a calendar, say)
//! put the same expression in their `WHERE` through [`role_sql`], so a list and a single read
//! can't disagree (SHARING §1, finding 1). Every expression takes the same numbered
//! parameters, bound by [`Binds`]: `?1` the member's id (NULL when anonymous), `?2` a link's
//! secret hash (NULL when none), `?3` now, `?4` 1 for an admin.
//!
//! The rules (SHARING §2.3, §3.3): the owner manages; a container's shares reach what it holds,
//! never less; `anyone` and `members` read; a person or group share gives its role, except that
//! a `write` or `manage` invitation to a site counts only once accepted (§5); a link gives its
//! role while it hasn't expired; admins manage project calendars and what's in them, and nothing personal.
//! Drive and group files keep their managed sharing in the group tree (§5); their link shares
//! come with RS-145 step 5.

use sqlx::SqlitePool;

use crate::session::Session;
use n3xu5_core::roles::Role as AccountRole;

/// Now, in unix seconds, for callers that don't keep their own clock.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// What a share allows, weakest first (SHARING §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Read = 1,
    Comment = 2,
    Write = 3,
    Manage = 4,
}

/// Who is asking.
#[derive(Debug, Clone, Copy)]
pub enum Caller<'a> {
    Anonymous,
    Member {
        id: i64,
        admin: bool,
    },
    /// Someone holding a link: the SHA-256 (hex) of the secret they presented.
    Link(&'a str),
}

impl<'a> Caller<'a> {
    /// The caller for a request: a member when signed in, else anonymous. A guest who hasn't
    /// finished joining (`Stage::Watch`) is no member: whoever invited them can sign in as them.
    pub fn of(session: Option<&Session>) -> Caller<'a> {
        match session {
            Some(s) if !s.unfinished => Caller::Member {
                id: s.user_id.0,
                admin: s.role == AccountRole::Admin,
            },
            _ => Caller::Anonymous,
        }
    }
}

/// An object shares can name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectRef {
    /// A project's calendar by its id, or a member's own, `me:<user id>`.
    Calendar(String),
    Event(i64),
    Page {
        user: i64,
        slug: String,
    },
    Site(i64),
    SiteVersion(i64),
    /// A member's calendar feed, by their user id.
    Feed(i64),
}

/// The values every expression's numbered parameters take.
#[derive(Debug, Clone)]
pub struct Binds<'a> {
    pub member: Option<i64>,
    pub link: Option<&'a str>,
    pub now: i64,
    pub admin: bool,
}

impl<'a> Binds<'a> {
    pub fn new(caller: Caller<'a>, now: i64) -> Self {
        match caller {
            Caller::Anonymous => Binds {
                member: None,
                link: None,
                now,
                admin: false,
            },
            Caller::Member { id, admin } => Binds {
                member: Some(id),
                link: None,
                now,
                admin,
            },
            Caller::Link(hash) => Binds {
                member: None,
                link: Some(hash),
                now,
                admin: false,
            },
        }
    }

    /// Binds `?1` to `?4` on a query whose text came from [`role_sql`].
    pub fn bind<'q, O>(
        &self,
        q: sqlx::query::QueryScalar<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments>,
    ) -> sqlx::query::QueryScalar<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments> {
        q.bind(self.member)
            .bind(self.link.map(str::to_owned))
            .bind(self.now)
            .bind(i64::from(self.admin))
    }
}

impl Binds<'_> {
    /// [`Binds::bind`] for a `query_as`.
    pub fn bind_as<'q, O>(
        &self,
        q: sqlx::query::QueryAs<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments>,
    ) -> sqlx::query::QueryAs<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments> {
        q.bind(self.member)
            .bind(self.link.map(str::to_owned))
            .bind(self.now)
            .bind(i64::from(self.admin))
    }

    /// [`Binds::bind`] for a plain `query`.
    pub fn bind_q<'q>(
        &self,
        q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    ) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
        q.bind(self.member)
            .bind(self.link.map(str::to_owned))
            .bind(self.now)
            .bind(i64::from(self.admin))
    }
}

/// The kinds of object, with the table each lives in and the alias [`role_sql`] expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `projects p` (a member's own calendar, `me:<id>`, has its row there too)
    Calendar,
    /// `events e`
    Event,
    /// `user_pages up`
    Page,
    /// `sites s`
    Site,
    /// `site_versions v JOIN sites s ON s.id = v.site_id`
    SiteVersion,
    /// `users u`
    Feed,
}

/// The caller's best role from shares on one object, `0` when none: live shares only.
fn shares_sql(kind: &str, id: &str) -> String {
    format!(
        "COALESCE((SELECT MAX(CASE sh.role WHEN 'read' THEN 1 WHEN 'comment' THEN 2 \
                                          WHEN 'write' THEN 3 WHEN 'manage' THEN 4 END) \
           FROM shares sh WHERE sh.object_kind = '{kind}' AND sh.object_id = {id} \
            AND (sh.expires_at IS NULL OR sh.expires_at > ?3) \
            AND (sh.grantee = 'anyone' \
                 OR (sh.grantee = 'members' AND ?1 IS NOT NULL) \
                 OR (sh.grantee = 'person' AND sh.grantee_id = ?1 \
                     AND (sh.object_kind != 'site' OR sh.accepted_at IS NOT NULL \
                          OR sh.role IN ('read', 'comment'))) \
                 OR (sh.grantee = 'group' AND EXISTS (SELECT 1 FROM key_group_members gm \
                       WHERE gm.group_id = sh.grantee_id AND gm.user_id = ?1)) \
                 OR (sh.grantee = 'link' AND sh.secret_hash = ?2))), 0)"
    )
}

/// The caller's role on a calendar whose id is the SQL expression `cal`.
fn calendar_sql(cal: &str) -> String {
    format!(
        "max(CASE WHEN {cal} = 'me:' || ?1 THEN 4 ELSE 0 END, \
             CASE WHEN ?4 = 1 AND {cal} NOT LIKE 'me:%' THEN 4 ELSE 0 END, \
             {})",
        shares_sql("calendar", cal)
    )
}

fn site_sql() -> String {
    format!(
        "max(CASE WHEN s.host_user = ?1 THEN 4 ELSE 0 END, {})",
        shares_sql("site", "CAST(s.id AS TEXT)")
    )
}

/// The SQL expression for the caller's role (`0` to `4`) on the row of `kind` in scope, under
/// the alias [`Kind`] names. Use it in a `SELECT` or a `WHERE … >= n`, with [`Binds`].
pub fn role_sql(kind: Kind) -> String {
    match kind {
        Kind::Calendar => calendar_sql("p.id"),
        Kind::Event => format!(
            "max(CASE WHEN e.created_by = ?1 THEN 4 ELSE 0 END, {}, {})",
            calendar_sql("e.project"),
            shares_sql("event", "CAST(e.id AS TEXT)")
        ),
        Kind::Page => format!(
            "max(CASE WHEN up.user_id = ?1 THEN 4 ELSE 0 END, {})",
            shares_sql("page", "CAST(up.user_id AS TEXT) || ':' || up.slug")
        ),
        Kind::Site => site_sql(),
        Kind::SiteVersion => format!(
            "max({}, {})",
            site_sql(),
            shares_sql("site_version", "CAST(v.id AS TEXT)")
        ),
        Kind::Feed => format!(
            "max(CASE WHEN u.id = ?1 THEN 4 ELSE 0 END, {})",
            shares_sql("feed", "CAST(u.id AS TEXT)")
        ),
    }
}

/// The caller's role on one object, `None` when they have none or it doesn't exist.
pub async fn role(
    db: &SqlitePool,
    caller: Caller<'_>,
    obj: &ObjectRef,
    now: i64,
) -> Result<Option<Role>, sqlx::Error> {
    let binds = Binds::new(caller, now);
    let n: Option<i64> = match obj {
        ObjectRef::Calendar(id) => {
            let sql = format!(
                "SELECT {} FROM projects p WHERE p.id = ?5",
                role_sql(Kind::Calendar)
            );
            binds
                .bind(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)))
                .bind(id)
                .fetch_optional(db)
                .await?
        }
        ObjectRef::Page { user, slug } => {
            let sql = format!(
                "SELECT {} FROM user_pages up WHERE up.user_id = ?5 AND up.slug = ?6",
                role_sql(Kind::Page)
            );
            binds
                .bind(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)))
                .bind(user)
                .bind(slug)
                .fetch_optional(db)
                .await?
        }
        ObjectRef::Event(id)
        | ObjectRef::Site(id)
        | ObjectRef::SiteVersion(id)
        | ObjectRef::Feed(id) => {
            let (kind, from) = match obj {
                ObjectRef::Event(_) => (Kind::Event, "events e WHERE e.id = ?5"),
                ObjectRef::Site(_) => (Kind::Site, "sites s WHERE s.id = ?5"),
                ObjectRef::SiteVersion(_) => (
                    Kind::SiteVersion,
                    "site_versions v JOIN sites s ON s.id = v.site_id WHERE v.id = ?5",
                ),
                _ => (Kind::Feed, "users u WHERE u.id = ?5"),
            };
            let sql = format!("SELECT {} FROM {from}", role_sql(kind));
            binds
                .bind(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)))
                .bind(id)
                .fetch_optional(db)
                .await?
        }
    };
    Ok(match n.unwrap_or(0) {
        1 => Some(Role::Read),
        2 => Some(Role::Comment),
        3 => Some(Role::Write),
        4 => Some(Role::Manage),
        _ => None,
    })
}

/// May the caller do what `need` allows to `obj`? Routes answer 404, not 403, when they may not
/// read at all, so a stranger learns nothing (SHARING §2.3 rule 3).
pub async fn can(
    db: &SqlitePool,
    caller: Caller<'_>,
    obj: &ObjectRef,
    need: Role,
    now: i64,
) -> Result<bool, sqlx::Error> {
    Ok(role(db, caller, obj, now).await?.is_some_and(|r| r >= need))
}

// ── links and names ───────────────────────────────────────────────────────────────────────
//
// Until RS-145 step 6 the old columns (`events.visibility`, `calendar_shares`, `crew:` grants,
// `users.cal_token`, `user_pages.published`, `site_people`, `sites.live_version`, the drafts'
// secrets) are where writes go, and migration 0038's mirror triggers keep `shares` in step in
// the same statement. Readers read only here.

impl Kind {
    /// The `object_kind` this kind is stored as.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Calendar => "calendar",
            Kind::Event => "event",
            Kind::Page => "page",
            Kind::Site => "site",
            Kind::SiteVersion => "site_version",
            Kind::Feed => "feed",
        }
    }
}

/// A member page's object id (`<user id>:<slug>`; the homepage's slug is empty).
pub fn page_id(user: i64, slug: &str) -> String {
    format!("{user}:{slug}")
}

/// The object a live link of this kind opens, by the SHA-256 (hex) of the presented secret.
pub async fn link_target(
    db: &SqlitePool,
    kind: Kind,
    hash: &str,
    now: i64,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT object_id FROM shares WHERE grantee = 'link' AND object_kind = ?
           AND secret_hash = ? AND expires_at > ?",
    )
    .bind(kind.name())
    .bind(hash)
    .bind(now)
    .fetch_optional(db)
    .await
}

/// The object a link of this kind names, expired or not, while its row is kept: for reports
/// about a link (moderation finds what was linked even after the link stopped working).
pub async fn link_named(
    db: &SqlitePool,
    kind: Kind,
    hash: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT object_id FROM shares WHERE grantee = 'link' AND object_kind = ? AND secret_hash = ?",
    )
    .bind(kind.name())
    .bind(hash)
    .fetch_optional(db)
    .await
}

/// Whether the object has a live link.
pub async fn has_link(
    db: &SqlitePool,
    kind: Kind,
    id: &str,
    now: i64,
) -> Result<bool, sqlx::Error> {
    let n: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM shares WHERE grantee = 'link' AND object_kind = ? AND object_id = ?
           AND expires_at > ? LIMIT 1",
    )
    .bind(kind.name())
    .bind(id)
    .bind(now)
    .fetch_optional(db)
    .await?;
    Ok(n.is_some())
}
