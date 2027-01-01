//! Who may do what to a member-owned object (D-57, `docs/design/SHARING.md` §3.5): the one
//! place that reads `shares`, and (RS-145 step 4) the one place that changes who may see what.
//!
//! The answer is a role, `0` (none) up to `4` (manage), computed by **one SQL expression per
//! kind of object**. [`can`] evaluates it for one object; lists (the events of a calendar, say)
//! put the same expression in their `WHERE` through [`role_sql`], so a list and a single read
//! can't disagree (SHARING §1, finding 1). Every expression takes the same numbered
//! parameters, bound by [`Binds`]: `?1` the member's id (NULL when anonymous), `?2` a link's
//! secret hash (NULL when none), `?3` now.
//!
//! The rules (SHARING §2.3, §3.3): the owner manages; a container's shares reach what it holds,
//! never less; `anyone` and `members` read; a person or group share gives its role, except that
//! a `write` or `manage` invitation to a site counts only once accepted (§5); a link gives its
//! role while it hasn't expired. Being an admin gives nothing here (Nova, 2026-12-24): on a project's
//! calendar they are its crew or a stranger, like anyone.
//! Drive and group files keep their managed sharing in the group tree (§5). A file in My Drive can
//! have links (§4.3), and nothing else: the key travels in the link, and the server never has it.

use sqlx::{SqliteConnection, SqlitePool};

use crate::session::Session;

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
    Member(i64),
    /// Someone holding a link: the SHA-256 (hex) of the secret they presented.
    Link(&'a str),
}

impl<'a> Caller<'a> {
    /// The caller for a request: a member when signed in, else anonymous. A guest who hasn't
    /// finished joining (`Stage::Watch`) is no member: whoever invited them can sign in as them.
    pub fn of(session: Option<&Session>) -> Caller<'a> {
        match session {
            Some(s) if !s.unfinished => Caller::Member(s.user_id.0),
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
    /// A file in a member's own Drive.
    DriveFile(i64),
}

/// The values every expression's numbered parameters take.
#[derive(Debug, Clone)]
pub struct Binds<'a> {
    pub member: Option<i64>,
    pub link: Option<&'a str>,
    pub now: i64,
}

impl<'a> Binds<'a> {
    pub fn new(caller: Caller<'a>, now: i64) -> Self {
        match caller {
            Caller::Anonymous => Binds {
                member: None,
                link: None,
                now,
            },
            Caller::Member(id) => Binds {
                member: Some(id),
                link: None,
                now,
            },
            Caller::Link(hash) => Binds {
                member: None,
                link: Some(hash),
                now,
            },
        }
    }

    /// Binds `?1` to `?3` on a query whose text came from [`role_sql`].
    pub fn bind<'q, O>(
        &self,
        q: sqlx::query::QueryScalar<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments>,
    ) -> sqlx::query::QueryScalar<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments> {
        q.bind(self.member)
            .bind(self.link.map(str::to_owned))
            .bind(self.now)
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
    }

    /// [`Binds::bind`] for a plain `query`.
    pub fn bind_q<'q>(
        &self,
        q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    ) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
        q.bind(self.member)
            .bind(self.link.map(str::to_owned))
            .bind(self.now)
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
    /// `user_files f`
    DriveFile,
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
        // In the trash, and when its owner's account is closed, its links open nothing.
        Kind::DriveFile => format!(
            "max(CASE WHEN f.user_id = ?1 THEN 4 ELSE 0 END, \
                 CASE WHEN f.deleted_at IS NULL AND EXISTS (SELECT 1 FROM users o \
                        WHERE o.id = f.user_id AND o.disabled = 0) THEN {} ELSE 0 END)",
            shares_sql("drive_file", "CAST(f.id AS TEXT)")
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
                "SELECT {} FROM projects p WHERE p.id = ?4",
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
                "SELECT {} FROM user_pages up WHERE up.user_id = ?4 AND up.slug = ?5",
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
        | ObjectRef::Feed(id)
        | ObjectRef::DriveFile(id) => {
            let (kind, from) = match obj {
                ObjectRef::Event(_) => (Kind::Event, "events e WHERE e.id = ?4"),
                ObjectRef::Site(_) => (Kind::Site, "sites s WHERE s.id = ?4"),
                ObjectRef::SiteVersion(_) => (
                    Kind::SiteVersion,
                    "site_versions v JOIN sites s ON s.id = v.site_id WHERE v.id = ?4",
                ),
                ObjectRef::DriveFile(_) => (Kind::DriveFile, "user_files f WHERE f.id = ?4"),
                _ => (Kind::Feed, "users u WHERE u.id = ?4"),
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
            Kind::DriveFile => "drive_file",
        }
    }
}

/// A member page's object id (`<user id>:<slug>`; the homepage's slug is empty).
pub fn page_id(user: i64, slug: &str) -> String {
    format!("{user}:{slug}")
}

impl ObjectRef {
    /// The `object_kind` and `object_id` its shares are stored under.
    pub fn key(&self) -> (&'static str, String) {
        match self {
            ObjectRef::Calendar(id) => (Kind::Calendar.name(), id.clone()),
            ObjectRef::Event(id) => (Kind::Event.name(), id.to_string()),
            ObjectRef::Page { user, slug } => (Kind::Page.name(), page_id(*user, slug)),
            ObjectRef::Site(id) => (Kind::Site.name(), id.to_string()),
            ObjectRef::SiteVersion(id) => (Kind::SiteVersion.name(), id.to_string()),
            ObjectRef::Feed(id) => (Kind::Feed.name(), id.to_string()),
            ObjectRef::DriveFile(id) => (Kind::DriveFile.name(), id.to_string()),
        }
    }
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

// ── changing who may see what (RS-145 step 4) ─────────────────────────────────────────────
//
// Every write that opens or closes an object goes through here: the share sheet
// (`apps::share`), the JSON routes and the connector. Until step 6 the grants the old columns
// can say (a public event or page, an event shared with a person, a site's people, a live site)
// are written there, and migration 0038's mirror triggers put them in `shares` in the same
// statement, so going back to the build before this one loses nothing and opens nothing. The
// old columns can't say the rest (`members`, groups, links with labels), which goes straight
// into `shares`. Step 6 drops the old columns and changes only the functions below.
//
// They don't ask who is calling: the route checks [`role`] first.

/// One share on an object, as its sheet lists it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Share {
    pub id: i64,
    pub grantee: String,
    pub grantee_id: Option<i64>,
    /// The person's handle, for a person's share.
    pub handle: Option<String>,
    pub role: String,
    pub label: String,
    pub expires_at: Option<i64>,
    pub created_at: i64,
    pub accepted_at: Option<i64>,
}

impl Share {
    /// Names this share in a form. The row's id alone could name a newer share by the time the
    /// form is sent, because SQLite gives a freed id out again.
    pub fn token(&self) -> String {
        format!("{}.{}", self.id, self.created_at)
    }

    /// An invitation to work on a site that hasn't been accepted: it opens nothing yet.
    pub fn unanswered(&self) -> bool {
        self.grantee == "person"
            && matches!(self.role.as_str(), "write" | "manage")
            && self.accepted_at.is_none()
    }

    pub fn live(&self, now: i64) -> bool {
        self.expires_at.is_none_or(|t| t > now)
    }
}

/// Every share on the object, widest first, ended links included.
pub async fn shares_on(db: &SqlitePool, obj: &ObjectRef) -> Result<Vec<Share>, sqlx::Error> {
    let (kind, id) = obj.key();
    sqlx::query_as(
        "SELECT s.id, s.grantee, s.grantee_id, u.handle, s.role, s.label, s.expires_at,
                s.created_at, s.accepted_at
           FROM shares s LEFT JOIN users u ON s.grantee = 'person' AND u.id = s.grantee_id
          WHERE s.object_kind = ? AND s.object_id = ?
          ORDER BY CASE s.grantee WHEN 'anyone' THEN 0 WHEN 'members' THEN 1 WHEN 'link' THEN 2
                                  WHEN 'group' THEN 3 ELSE 4 END, u.handle COLLATE NOCASE, s.id",
    )
    .bind(kind)
    .bind(id)
    .fetch_all(db)
    .await
}

/// The event or page behind a share made to this member by name, and that share, by the token their
/// own list gave it: so they can end it themselves.
pub async fn given_to(
    db: &SqlitePool,
    member: i64,
    token: &str,
) -> Result<Option<(ObjectRef, Share)>, sqlx::Error> {
    let Some((id, created)) = token.split_once('.') else {
        return Ok(None);
    };
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT object_kind, object_id FROM shares
          WHERE CAST(id AS TEXT) = ? AND CAST(created_at AS TEXT) = ? AND grantee = 'person'
            AND grantee_id = ? AND object_kind IN ('event', 'page')",
    )
    .bind(id)
    .bind(created)
    .bind(member)
    .fetch_optional(db)
    .await?;
    let obj = row.and_then(|(kind, key)| {
        if kind == "event" {
            return key.parse().ok().map(ObjectRef::Event);
        }
        let (user, slug) = key.split_once(':')?;
        Some(ObjectRef::Page {
            user: user.parse().ok()?,
            slug: slug.into(),
        })
    });
    let Some(obj) = obj else { return Ok(None) };
    let share = shares_on(db, &obj)
        .await?
        .into_iter()
        .find(|s| s.token() == token);
    Ok(share.map(|s| (obj, s)))
}

/// Who a new share is for (links have [`add_link`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grantee {
    Anyone,
    Members,
    Group(i64),
    Person(i64),
}

/// The SQL for "the object `?2` can still be shared", asked by the statement that adds the share: it
/// may have been deleted or closed since the caller looked, and a share left behind would open whatever
/// gets a deleted row's id next.
fn still_there(obj: &ObjectRef) -> &'static str {
    match obj {
        ObjectRef::Event(_) => "EXISTS (SELECT 1 FROM events WHERE id = ?2)",
        ObjectRef::Page { .. } => {
            "EXISTS (SELECT 1 FROM user_pages WHERE user_id = CAST(?2 AS INTEGER)
                AND user_id || ':' || slug = ?2)"
        }
        ObjectRef::SiteVersion(_) => {
            "EXISTS (SELECT 1 FROM site_versions WHERE id = ?2 AND state = 'draft')"
        }
        ObjectRef::Site(_) => "EXISTS (SELECT 1 FROM sites WHERE id = ?2)",
        ObjectRef::Feed(_) => "EXISTS (SELECT 1 FROM users WHERE id = ?2)",
        ObjectRef::Calendar(_) => "EXISTS (SELECT 1 FROM projects WHERE id = ?2)",
        // `?11` is the key that the link carries: a save with a different one came first.
        ObjectRef::DriveFile(_) => {
            "EXISTS (SELECT 1 FROM user_files WHERE id = ?2 AND deleted_at IS NULL AND key_ct = ?11)"
        }
    }
}

/// Open the object to `to`. `false` when they had it already (their role stays as it was), or when
/// the object, or the member's own group, is gone.
/// `role` matters for a site's people only: `Manage` an owner, else an editor. Everyone else
/// reads. A site is opened to anyone by its approval page alone (`apps::site_pages`, D-53).
pub async fn grant(
    db: &mut SqliteConnection,
    obj: &ObjectRef,
    to: Grantee,
    role: Role,
    by: i64,
) -> Result<bool, sqlx::Error> {
    let (kind, key) = obj.key();
    let q = match (obj, to) {
        (ObjectRef::Site(_), Grantee::Anyone | Grantee::Members | Grantee::Group(_))
        | (ObjectRef::DriveFile(_), _) => {
            return Ok(false);
        }
        (ObjectRef::Event(id), Grantee::Anyone) => sqlx::query(
            "UPDATE events SET visibility = 'public' WHERE id = ? AND visibility != 'public'",
        )
        .bind(*id),
        (ObjectRef::Page { user, slug }, Grantee::Anyone) => sqlx::query(
            "UPDATE user_pages SET published = 1 WHERE user_id = ? AND slug = ? AND published != 1",
        )
        .bind(*user)
        .bind(slug.clone()),
        (ObjectRef::Event(id), Grantee::Person(with)) => sqlx::query(
            "INSERT INTO calendar_shares (event_id, shared_by, shared_with) VALUES (?, ?, ?)
             ON CONFLICT (event_id, shared_with) DO NOTHING",
        )
        .bind(*id)
        .bind(by)
        .bind(with),
        (ObjectRef::Site(id), Grantee::Person(with)) => sqlx::query(
            "INSERT INTO site_people (site_id, user_id, role, invited_by) VALUES (?, ?, ?, ?)
             ON CONFLICT (site_id, user_id) DO NOTHING",
        )
        .bind(*id)
        .bind(with)
        .bind(if role == Role::Manage {
            "owner"
        } else {
            "editor"
        })
        .bind(by),
        _ => {
            let (grantee, id) = match to {
                Grantee::Anyone => ("anyone", None),
                Grantee::Members => ("members", None),
                Grantee::Group(g) => ("group", Some(g)),
                Grantee::Person(p) => ("person", Some(p)),
            };
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO shares (object_kind, object_id, grantee, grantee_id, created_by)
                 SELECT ?1, ?2, ?3, ?4, ?5
                  WHERE {} AND (?3 != 'group'
                         OR EXISTS (SELECT 1 FROM groups WHERE id = ?4 AND owner_id = ?5))
                 ON CONFLICT DO NOTHING",
                still_there(obj)
            )))
            .bind(kind)
            .bind(key)
            .bind(grantee)
            .bind(id)
            .bind(by)
        }
    };
    Ok(q.execute(db).await?.rows_affected() > 0)
}

/// A new link to the object. The caller made the secret and shows it once; this keeps `hash`.
#[derive(Debug)]
pub struct NewLink<'a> {
    pub hash: &'a str,
    pub label: &'a str,
    /// `Read` or `Comment`: a link never lets anyone change a thing (SHARING §2.2).
    pub role: Role,
    pub expires_at: i64,
    pub by: i64,
    /// For a sealed thing only, and always for one.
    pub sealed: Option<SealedLink<'a>>,
}

/// What a link to a sealed thing keeps (SHARING §4.3). The member's own device made all of it, and the
/// server can open none of it.
#[derive(Debug, Clone, Copy)]
pub struct SealedLink<'a> {
    /// The thing's key, sealed with the key in the link's fragment.
    pub key_wrapped: &'a str,
    /// The link itself, sealed with its maker's data key.
    pub owner_ct: &'a str,
    /// The thing's key as its row has it, so that the link is for the key that the thing has now.
    pub item_key: &'a str,
}

/// Add a link, unless the object or the member already has as many live ones as the operator
/// allows (`limits.shares`), or the object was deleted or closed: then `false`, and nothing is added.
pub async fn add_link(
    db: &mut SqliteConnection,
    obj: &ObjectRef,
    link: &NewLink<'_>,
    limits: &crate::limits::ShareLimits,
    now: i64,
) -> Result<bool, sqlx::Error> {
    let (kind, id) = obj.key();
    let done = sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, label, expires_at,
                             created_by, link_key_wrapped, owner_ct)
         SELECT ?1, ?2, 'link', ?3, ?4, ?5, ?6, ?7, ?12, ?13
          WHERE {}
            AND (SELECT COUNT(*) FROM shares WHERE object_kind = ?1 AND object_id = ?2
                    AND grantee = 'link' AND expires_at > ?8) < ?9
            AND (SELECT COUNT(*) FROM shares WHERE created_by = ?7
                    AND grantee = 'link' AND expires_at > ?8) < ?10",
        still_there(obj)
    )))
    .bind(kind)
    .bind(id)
    .bind(if link.role == Role::Comment {
        "comment"
    } else {
        "read"
    })
    .bind(link.hash)
    .bind(link.label)
    .bind(link.expires_at)
    .bind(link.by)
    .bind(now)
    .bind(limits.links_per_object)
    .bind(limits.links_per_member)
    .bind(link.sealed.map(|s| s.item_key))
    .bind(link.sealed.map(|s| s.key_wrapped))
    .bind(link.sealed.map(|s| s.owner_ct))
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// How many live links to anything this member made.
pub async fn links_of(db: &SqlitePool, member: i64, now: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM shares WHERE created_by = ? AND grantee = 'link' AND expires_at > ?",
    )
    .bind(member)
    .bind(now)
    .fetch_one(db)
    .await
}

/// What a link to a sealed thing opens, for the page that it leads to.
#[derive(Debug, sqlx::FromRow)]
pub struct Opened {
    pub id: i64,
    pub key_wrapped: String,
    pub expires_at: i64,
}

/// The file that a live link opens, by the SHA-256 (hex) of the presented secret.
pub async fn linked_file(
    db: &SqlitePool,
    hash: &str,
    now: i64,
) -> Result<Option<Opened>, sqlx::Error> {
    let sql = format!(
        "SELECT f.id AS id, sh.link_key_wrapped AS key_wrapped, sh.expires_at AS expires_at
           FROM shares sh JOIN user_files f ON f.id = CAST(sh.object_id AS INTEGER)
          WHERE sh.object_kind = 'drive_file' AND sh.grantee = 'link' AND sh.secret_hash = ?2
            AND sh.link_key_wrapped IS NOT NULL AND {} >= 1",
        role_sql(Kind::DriveFile)
    );
    Binds::new(Caller::Link(hash), now)
        .bind_as(sqlx::query_as(sqlx::AssertSqlSafe(sql)))
        .fetch_optional(db)
        .await
}

/// A live link to a file as its maker's own device reads it.
#[derive(Debug, sqlx::FromRow)]
pub struct OwnLink {
    /// As [`Share::token`] names it.
    pub token: String,
    pub file: i64,
    pub expires_at: i64,
    pub owner_ct: Option<String>,
}

/// Every live link to a file in this member's Drive.
pub async fn file_links(
    db: &SqlitePool,
    owner: i64,
    now: i64,
) -> Result<Vec<OwnLink>, sqlx::Error> {
    sqlx::query_as(
        "SELECT sh.id || '.' || sh.created_at AS token, f.id AS file, sh.expires_at, sh.owner_ct
           FROM shares sh JOIN user_files f ON sh.object_id = CAST(f.id AS TEXT)
          WHERE sh.object_kind = 'drive_file' AND sh.grantee = 'link' AND sh.expires_at > ?
            AND f.user_id = ? ORDER BY sh.id",
    )
    .bind(now)
    .bind(owner)
    .fetch_all(db)
    .await
}

/// Say who asked for the link WebCraft was just given: the mirror can only name whoever made the
/// version, and a link ends with its maker's place on the site.
pub async fn link_made_by(
    db: &mut SqliteConnection,
    hash: &str,
    by: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE shares SET created_by = ? WHERE grantee = 'link' AND secret_hash = ?")
        .bind(by)
        .bind(hash)
        .execute(db)
        .await?;
    Ok(())
}

/// Stop one share. It counts from the next request: nothing remembers who could see a thing.
/// Stopping a live site's `anyone` share takes the site off its address; the version stays, and
/// putting it back needs the approval page again.
pub async fn revoke(
    db: &mut SqliteConnection,
    obj: &ObjectRef,
    share: &Share,
) -> Result<(), sqlx::Error> {
    match (obj, share.grantee.as_str()) {
        (ObjectRef::Event(_) | ObjectRef::Page { .. }, "anyone") => {
            return set_public(db, obj, false, 0).await;
        }
        (ObjectRef::Site(id), "anyone") => {
            sqlx::query(
                "UPDATE site_versions SET live_until = unixepoch()
                  WHERE id = (SELECT live_version FROM sites WHERE id = ?)",
            )
            .bind(id)
            .execute(&mut *db)
            .await?;
            sqlx::query("UPDATE sites SET live_version = NULL WHERE id = ?")
                .bind(id)
                .execute(&mut *db)
                .await?;
        }
        (ObjectRef::Event(id), "person") => {
            sqlx::query("DELETE FROM calendar_shares WHERE event_id = ? AND shared_with = ?")
                .bind(id)
                .bind(share.grantee_id)
                .execute(&mut *db)
                .await?;
        }
        (ObjectRef::Site(id), "person") => {
            sqlx::query("DELETE FROM site_people WHERE site_id = ? AND user_id = ?")
                .bind(id)
                .bind(share.grantee_id)
                .execute(&mut *db)
                .await?;
            // They still have the draft links they made, so those end too.
            sqlx::query(
                "DELETE FROM shares WHERE grantee = 'link' AND object_kind = 'site_version'
                    AND created_by = ?1
                    AND object_id IN (SELECT CAST(id AS TEXT) FROM site_versions WHERE site_id = ?2)",
            )
            .bind(share.grantee_id)
            .bind(id)
            .execute(&mut *db)
            .await?;
        }
        _ => {}
    }
    let (kind, id) = obj.key();
    sqlx::query("DELETE FROM shares WHERE id = ? AND object_kind = ? AND object_id = ?")
        .bind(share.id)
        .bind(kind)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Make an event or a page public, or stop that: the JSON routes' and the connector's word for
/// the `anyone` share.
pub async fn set_public(
    db: &mut SqliteConnection,
    obj: &ObjectRef,
    on: bool,
    by: i64,
) -> Result<(), sqlx::Error> {
    if on {
        grant(db, obj, Grantee::Anyone, Role::Read, by).await?;
        return Ok(());
    }
    // Written before anything is read, so two of these at once wait for each other.
    match obj {
        ObjectRef::Event(id) => {
            sqlx::query("UPDATE events SET visibility = 'crew' WHERE id = ?")
                .bind(id)
                .execute(&mut *db)
                .await?;
        }
        ObjectRef::Page { user, slug } => {
            sqlx::query("UPDATE user_pages SET published = 0 WHERE user_id = ? AND slug = ?")
                .bind(user)
                .bind(slug)
                .execute(&mut *db)
                .await?;
        }
        _ => {}
    }
    let (kind, id) = obj.key();
    sqlx::query(
        "DELETE FROM shares WHERE object_kind = ? AND object_id = ? AND grantee = 'anyone'",
    )
    .bind(kind)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}
