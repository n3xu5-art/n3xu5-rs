//! RS-145 step 2: `access::can`, the one answer to who may do what (SHARING §3.5). The rules
//! one by one, then a seeded random check that the SQL agrees with a plain model of the rules,
//! and that a list and single reads agree.

use n3xu5_web::access::{self, Binds, Caller, Kind, ObjectRef, Role};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use sqlx::SqlitePool;

const NOW: i64 = 2_000_000_000;

async fn db() -> SqlitePool {
    n3xu5_db::open_memory().await.unwrap()
}

async fn exec(db: &SqlitePool, sql: &str) {
    if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(db)
        .await
    {
        panic!("{sql}: {e}");
    }
}

/// Users 1 (ana, owner of most things), 2 (bo), 3 (cy), 4 (an admin); project `zines`;
/// event 10 in `zines` by ana, event 11 in ana's own calendar.
async fn base(db: &SqlitePool) {
    exec(db, "INSERT INTO users (id, handle, pass_hash, role) VALUES
        (1, 'ana', 'x', 'user'), (2, 'bo', 'x', 'user'), (3, 'cy', 'x', 'user'), (4, 'root', 'x', 'admin')").await;
    exec(
        db,
        "INSERT INTO projects (id, name) VALUES ('zines', 'Zines'), ('me:1', 'me')",
    )
    .await;
    exec(
        db,
        "INSERT INTO events (id, project, title, starts_at, uid, created_by) VALUES
        (10, 'zines', 'Crew', 0, 'u10', 1), (11, 'me:1', 'Mine', 0, 'u11', 1)",
    )
    .await;
}

fn member<'a>(id: i64) -> Caller<'a> {
    Caller::Member { id, admin: id == 4 }
}

async fn role(db: &SqlitePool, caller: Caller<'_>, obj: &ObjectRef) -> Option<Role> {
    access::role(db, caller, obj, NOW).await.unwrap()
}

#[tokio::test]
async fn owners_admins_and_strangers() {
    let db = db().await;
    base(&db).await;
    let crew_event = ObjectRef::Event(10);
    let own_event = ObjectRef::Event(11);
    assert_eq!(
        role(&db, member(1), &crew_event).await,
        Some(Role::Manage),
        "the maker"
    );
    assert_eq!(role(&db, member(2), &crew_event).await, None, "a stranger");
    assert_eq!(role(&db, Caller::Anonymous, &crew_event).await, None);
    assert_eq!(
        role(&db, member(4), &crew_event).await,
        Some(Role::Manage),
        "admins: project calendars"
    );
    assert_eq!(
        role(&db, member(4), &own_event).await,
        None,
        "admins: nothing personal"
    );
    assert_eq!(
        role(&db, member(1), &ObjectRef::Calendar("me:1".into())).await,
        Some(Role::Manage)
    );
    assert_eq!(
        role(&db, member(2), &ObjectRef::Calendar("me:1".into())).await,
        None
    );
    assert_eq!(
        role(&db, member(1), &ObjectRef::Event(99)).await,
        None,
        "no such event"
    );
    assert_eq!(
        role(&db, member(1), &ObjectRef::Calendar("me:99".into())).await,
        None,
        "no such member"
    );
}

#[tokio::test]
async fn containers_reach_down_and_never_narrow() {
    let db = db().await;
    base(&db).await;
    exec(
        &db,
        "INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role)
               VALUES ('calendar', 'zines', 'person', 2, 'write')",
    )
    .await;
    exec(
        &db,
        "INSERT INTO shares (object_kind, object_id, grantee) VALUES ('event', '10', 'anyone')",
    )
    .await;
    assert_eq!(
        role(&db, member(2), &ObjectRef::Event(10)).await,
        Some(Role::Write),
        "crew keep write"
    );
    assert_eq!(
        role(&db, Caller::Anonymous, &ObjectRef::Event(10)).await,
        Some(Role::Read)
    );
    assert_eq!(
        role(&db, member(3), &ObjectRef::Event(10)).await,
        Some(Role::Read)
    );
    assert_eq!(
        role(&db, member(3), &ObjectRef::Calendar("zines".into())).await,
        None,
        "an event's share doesn't open its calendar"
    );
}

#[tokio::test]
async fn members_invitations_groups_and_links() {
    let db = db().await;
    base(&db).await;
    exec(
        &db,
        "INSERT INTO user_pages (user_id, slug, r2_key, published) VALUES (1, 'notes', 'k', 0)",
    )
    .await;
    let page = ObjectRef::Page {
        user: 1,
        slug: "notes".into(),
    };
    exec(&db, "INSERT INTO shares (object_kind, object_id, grantee) VALUES ('page', '1:notes', 'members')").await;
    assert_eq!(role(&db, member(3), &page).await, Some(Role::Read));
    assert_eq!(
        role(&db, Caller::Anonymous, &page).await,
        None,
        "members only"
    );

    // An editor's invitation counts once accepted.
    exec(
        &db,
        "INSERT INTO sites (id, host_user, name) VALUES (20, 1, 'shop')",
    )
    .await;
    exec(
        &db,
        "INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role)
               VALUES ('site', '20', 'person', 2, 'write')",
    )
    .await;
    assert_eq!(role(&db, member(2), &ObjectRef::Site(20)).await, None);
    exec(
        &db,
        "UPDATE shares SET accepted_at = 1 WHERE object_kind = 'site'",
    )
    .await;
    assert_eq!(
        role(&db, member(2), &ObjectRef::Site(20)).await,
        Some(Role::Write)
    );

    // A group share reaches the group's members.
    exec(
        &db,
        "INSERT INTO groups (id, kind, owner_id, name_ct) VALUES (60, 'shared', 1, 'n')",
    )
    .await;
    exec(
        &db,
        "INSERT INTO key_group_members (group_id, user_id) VALUES (60, 3)",
    )
    .await;
    exec(
        &db,
        "INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role)
               VALUES ('event', '11', 'group', 60, 'comment')",
    )
    .await;
    assert_eq!(
        role(&db, member(3), &ObjectRef::Event(11)).await,
        Some(Role::Comment)
    );
    assert_eq!(role(&db, member(2), &ObjectRef::Event(11)).await, None);

    // A draft's link: its role while live, nothing once expired, nothing for another secret.
    exec(
        &db,
        "INSERT INTO site_versions (id, site_id) VALUES (31, 20), (32, 20)",
    )
    .await;
    let live = "a".repeat(64);
    let old = "b".repeat(64);
    sqlx::query(
        "INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, expires_at)
                 VALUES ('site_version', '31', 'link', 'comment', ?, ?),
                        ('site_version', '32', 'link', 'comment', ?, ?)",
    )
    .bind(&live)
    .bind(NOW + 60)
    .bind(&old)
    .bind(NOW - 1)
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(
        role(&db, Caller::Link(&live), &ObjectRef::SiteVersion(31)).await,
        Some(Role::Comment)
    );
    assert_eq!(
        role(&db, Caller::Link(&old), &ObjectRef::SiteVersion(32)).await,
        None,
        "expired"
    );
    assert_eq!(
        role(&db, Caller::Link(&live), &ObjectRef::SiteVersion(32)).await,
        None,
        "another draft"
    );
    assert_eq!(
        role(&db, Caller::Link(&live), &ObjectRef::Site(20)).await,
        None,
        "a draft's link doesn't open the site"
    );
    assert_eq!(
        role(&db, member(2), &ObjectRef::SiteVersion(31)).await,
        Some(Role::Write),
        "site people reach every draft"
    );
    assert!(
        access::can(
            &db,
            member(2),
            &ObjectRef::SiteVersion(31),
            Role::Comment,
            NOW
        )
        .await
        .unwrap()
    );
    assert!(
        !access::can(
            &db,
            member(2),
            &ObjectRef::SiteVersion(31),
            Role::Manage,
            NOW
        )
        .await
        .unwrap()
    );
}

/// One random share, as the model sees it.
#[derive(Debug, Clone)]
struct Share {
    event: Option<i64>, // Some: on this event; None: on `calendar`
    calendar: String,
    grantee: &'static str, // anyone, members, person, group, link
    grantee_id: Option<i64>,
    role: i64,
    secret: Option<String>,
    expired: bool,
    accepted: bool,
}

const ROLES: [&str; 5] = ["", "read", "comment", "write", "manage"];

/// The rules in plain Rust: what SHARING §2 and §3.3 say the caller's role on an event is.
fn model(
    caller: &Caller<'_>,
    event: (i64, &str, i64),
    shares: &[Share],
    groups: &[(i64, i64)],
) -> i64 {
    let (id, cal, by) = event;
    let mut best = 0;
    if let Caller::Member { id: me, admin } = caller
        && (by == *me || cal == format!("me:{me}") || (*admin && !cal.starts_with("me:")))
    {
        best = 4;
    }
    for s in shares {
        let on = match s.event {
            Some(e) => e == id,
            None => s.calendar == cal,
        };
        if !on || s.expired {
            continue;
        }
        let me = match caller {
            Caller::Member { id, .. } => Some(*id),
            _ => None,
        };
        let applies = match s.grantee {
            "anyone" => true,
            "members" => me.is_some(),
            "person" => me == s.grantee_id, // site invitations aren't events' concern
            "group" => me.is_some_and(|m| groups.contains(&(s.grantee_id.unwrap(), m))),
            _ => matches!(caller, Caller::Link(h) if Some(h.to_string()) == s.secret),
        };
        if applies {
            best = best.max(s.role);
        }
    }
    best
}

#[tokio::test]
async fn the_sql_agrees_with_the_rules_and_lists_agree_with_single_reads() {
    let mut rng = StdRng::seed_from_u64(145);
    for round in 0..12 {
        let db = db().await;
        exec(&db, "INSERT INTO users (id, handle, pass_hash, role) VALUES
            (1, 'a', 'x', 'user'), (2, 'b', 'x', 'user'), (3, 'c', 'x', 'user'), (4, 'd', 'x', 'admin')").await;
        exec(
            &db,
            "INSERT INTO projects (id, name) VALUES ('p', 'P'), ('q', 'Q'), ('me:1', 'm'), ('me:2', 'm'), ('me:3', 'm')",
        )
        .await;
        exec(&db, "INSERT INTO groups (id, kind, owner_id, name_ct) VALUES (60, 'shared', 1, 'n'), (61, 'board', 2, 'n')").await;
        let calendars = ["p", "q", "me:1", "me:2", "me:3"];
        let mut groups = Vec::new();
        for g in [60, 61] {
            for u in 1..=4 {
                if rng.gen_bool(0.4) {
                    groups.push((g, u));
                    exec(
                        &db,
                        &format!(
                            "INSERT INTO key_group_members (group_id, user_id) VALUES ({g}, {u})"
                        ),
                    )
                    .await;
                }
            }
        }
        let mut events = Vec::new();
        for id in 1..=8 {
            let cal = calendars[rng.gen_range(0..calendars.len())];
            let by = rng.gen_range(1..=4);
            events.push((id, cal, by));
            exec(
                &db,
                &format!(
                    "INSERT INTO events (id, project, title, starts_at, uid, created_by)
                 VALUES ({id}, '{cal}', 't', 0, 'u{id}', {by})"
                ),
            )
            .await;
        }
        let secrets: Vec<String> = ["1", "2", "3"].iter().map(|c| c.repeat(64)).collect();
        let mut shares: Vec<Share> = Vec::new();
        for n in 0..14 {
            let on_event = rng.gen_bool(0.5);
            let event = on_event.then(|| rng.gen_range(1..=8));
            let calendar = calendars[rng.gen_range(0..calendars.len())].to_string();
            let grantee = ["anyone", "members", "person", "group", "link"][rng.gen_range(0..5)];
            let grantee_id = match grantee {
                "person" => Some(rng.gen_range(1..=4)),
                "group" => Some(60 + rng.gen_range(0..2)),
                _ => None,
            };
            let role = match grantee {
                "anyone" | "members" => 1,
                "link" => rng.gen_range(1..=2),
                _ => rng.gen_range(1..=4),
            };
            let secret = (grantee == "link").then(|| format!("{n:064}"));
            let secret = secret.map(|s| {
                if rng.gen_bool(0.5) {
                    secrets[n % 3].clone()
                } else {
                    s
                }
            });
            let expired = rng.gen_bool(0.2);
            let accepted = rng.gen_bool(0.5);
            let s = Share {
                event,
                calendar,
                grantee,
                grantee_id,
                role,
                secret,
                expired,
                accepted,
            };
            let (kind, obj) = match s.event {
                Some(e) => ("event", e.to_string()),
                None => ("calendar", s.calendar.clone()),
            };
            let expires: Option<i64> = if s.expired {
                Some(NOW - 5)
            } else if grantee == "link" || rng.gen_bool(0.3) {
                Some(NOW + 5)
            } else {
                None
            };
            let ok = sqlx::query(
                "INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, secret_hash, expires_at, accepted_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(kind).bind(obj).bind(grantee).bind(s.grantee_id).bind(ROLES[role as usize])
            .bind(&s.secret).bind(expires).bind(s.accepted.then_some(1))
            .execute(&db)
            .await;
            // The unique indexes refuse a second grant to the same grantee; the model skips it too.
            if ok.is_ok() {
                shares.push(s);
            }
        }

        let mut callers = vec![Caller::Anonymous];
        callers.extend((1..=4).map(member));
        callers.extend(secrets.iter().map(|s| Caller::Link(s)));
        for caller in &callers {
            let list_sql = format!(
                "SELECT e.id FROM events e WHERE {} >= 1 ORDER BY e.id",
                access::role_sql(Kind::Event)
            );
            let listed: Vec<i64> = Binds::new(*caller, NOW)
                .bind(sqlx::query_scalar(sqlx::AssertSqlSafe(list_sql)))
                .fetch_all(&db)
                .await
                .unwrap();
            let mut single = Vec::new();
            for ev in &events {
                let got = access::role(&db, *caller, &ObjectRef::Event(ev.0), NOW)
                    .await
                    .unwrap()
                    .map_or(0, |r| r as i64);
                let want = model(caller, *ev, &shares, &groups);
                assert_eq!(
                    got, want,
                    "round {round}, {caller:?}, event {ev:?}, shares {shares:#?}"
                );
                if got >= 1 {
                    single.push(ev.0);
                }
            }
            assert_eq!(
                listed, single,
                "round {round}, {caller:?}: the list and single reads"
            );
        }
    }
}
