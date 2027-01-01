//! RS-11: the generated baseline must reproduce the pinned reference schema exactly.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Schema {
    tables: BTreeMap<String, Table>,
    forum_forums_rows: i64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Table {
    columns: Vec<Column>,
    indexes: Vec<Index>,
    triggers: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Column {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    notnull: i64,
    dflt_value: Option<String>,
    pk: i64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Index {
    name: String,
    unique: i64,
    columns: Vec<Option<String>>,
}

fn quoted(name: &str) -> String {
    format!("'{}'", name.replace('\'', "''"))
}

async fn table_names(pool: &SqlitePool) -> Vec<String> {
    sqlx::query("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .fetch_all(pool)
        .await
        .expect("read sqlite_master")
        .into_iter()
        .map(|row| row.get::<String, _>("name"))
        .filter(|name| !name.starts_with("sqlite_") && name != "_sqlx_migrations")
        .collect()
}

async fn introspect(pool: &SqlitePool) -> Schema {
    let mut tables = BTreeMap::new();

    for table in table_names(pool).await {
        let columns = sqlx::query(sqlx::AssertSqlSafe(format!(
            "PRAGMA table_xinfo({})",
            quoted(&table)
        )))
        .fetch_all(pool)
        .await
        .expect("table_xinfo")
        .into_iter()
        .map(|row| Column {
            name: row.get("name"),
            ty: row.get("type"),
            notnull: row.get("notnull"),
            dflt_value: row.get("dflt_value"),
            pk: row.get("pk"),
        })
        .collect();

        let mut indexes: Vec<Index> = sqlx::query(sqlx::AssertSqlSafe(format!(
            "PRAGMA index_list({})",
            quoted(&table)
        )))
        .fetch_all(pool)
        .await
        .expect("index_list")
        .into_iter()
        .map(|row| Index {
            name: row.get("name"),
            unique: row.get("unique"),
            columns: Vec::new(),
        })
        .collect();

        for index in &mut indexes {
            index.columns = sqlx::query(sqlx::AssertSqlSafe(format!(
                "PRAGMA index_info({})",
                quoted(&index.name)
            )))
            .fetch_all(pool)
            .await
            .expect("index_info")
            .into_iter()
            .map(|row| row.get("name"))
            .collect();
        }
        indexes.sort_by(|a, b| a.name.cmp(&b.name));

        let triggers = sqlx::query(
            "SELECT name FROM sqlite_master \
             WHERE type = 'trigger' AND tbl_name = ? ORDER BY name",
        )
        .bind(&table)
        .fetch_all(pool)
        .await
        .expect("read triggers")
        .into_iter()
        .map(|row| row.get::<String, _>("name"))
        .collect();

        tables.insert(
            table,
            Table {
                columns,
                indexes,
                triggers,
            },
        );
    }

    let forum_forums_rows = sqlx::query("SELECT COUNT(*) AS n FROM forum_forums")
        .fetch_one(pool)
        .await
        .expect("count forum_forums")
        .get("n");

    Schema {
        tables,
        forum_forums_rows,
    }
}

#[tokio::test]
async fn baseline_matches_reference_schema() {
    let pool = n3xu5_db::open_memory().await.expect("open in-memory db");
    let expected: Schema =
        serde_json::from_str(include_str!("fixtures/expected-schema.json")).expect("parse fixture");
    let mut actual = introspect(&pool).await;
    // Tables added by migrations after the baseline. Each is listed by name, so a new table
    // must be acknowledged here deliberately; the baseline part stays an exact match.
    // Columns later migrations add to baseline tables, also listed by name.
    for (table, column) in POST_BASELINE_COLUMNS {
        let t = actual
            .tables
            .get_mut(*table)
            .unwrap_or_else(|| panic!("{table} missing"));
        let before = t.columns.len();
        t.columns.retain(|c| c.name != *column);
        assert_eq!(
            t.columns.len() + 1,
            before,
            "{table}.{column} is listed as post-baseline but no migration adds it"
        );
    }
    // Indexes later migrations add to baseline tables, also listed by name. Those on
    // post-baseline tables go with their table below.
    for (table, index) in POST_BASELINE_INDEXES {
        let t = actual
            .tables
            .get_mut(*table)
            .unwrap_or_else(|| panic!("{table} missing"));
        let before = t.indexes.len();
        t.indexes.retain(|i| i.name != *index);
        assert_eq!(
            t.indexes.len() + 1,
            before,
            "{table}.{index} is listed as post-baseline but no migration adds it"
        );
    }
    // Triggers later migrations add to baseline tables (0038: shares go with their object).
    for (table, trigger) in POST_BASELINE_TRIGGERS {
        let t = actual
            .tables
            .get_mut(*table)
            .unwrap_or_else(|| panic!("{table} missing"));
        let before = t.triggers.len();
        t.triggers.retain(|n| n != trigger);
        assert_eq!(
            t.triggers.len() + 1,
            before,
            "{table}.{trigger} is listed as post-baseline but no migration adds it"
        );
    }
    for later in POST_BASELINE_TABLES {
        assert!(
            actual.tables.remove(*later).is_some(),
            "{later} is listed as post-baseline but no migration creates it"
        );
    }

    assert_eq!(actual, expected);
}

/// Triggers migrations 0002+ add to reference tables (0038: a share goes with its object).
const POST_BASELINE_TRIGGERS: &[(&str, &str)] = &[
    ("projects", "shares_gone_projects"),
    ("tickets", "quiet_names_stay"),
    ("events", "shares_gone_events"),
    ("user_pages", "shares_gone_user_pages"),
    ("user_files", "shares_gone_user_files"),
    ("user_files", "user_files_gone_there"), // 0050, files in a bucket
    ("user_files", "user_files_saved_there"), // 0050
    ("user_files", "links_end_with_their_key"), // 0060
    ("user_files", "reported_file_gone"),    // 0060
    ("users", "shares_gone_users"),
    ("events", "mirror_events_insert"),
    ("events", "mirror_events_visibility"),
    ("calendar_shares", "mirror_calendar_shares_insert"),
    ("calendar_shares", "mirror_calendar_shares_delete"),
    ("grants", "mirror_grants_insert"),
    ("grants", "mirror_grants_delete"),
    ("grants", "mirror_grants_scope"),
    ("projects", "mirror_projects_insert"),
    ("users", "mirror_users_insert"),
    ("users", "mirror_users_cal_token"),
    ("user_pages", "mirror_user_pages_insert"),
    ("user_pages", "mirror_user_pages_published"),
];

/// Indexes migrations 0002+ add to reference tables (0027: the expiry sweeps).
const POST_BASELINE_INDEXES: &[(&str, &str)] = &[
    ("sessions", "idx_sessions_exp"),
    ("pgp_challenges", "idx_pgp_challenges_exp"),
    ("forum_posts", "idx_forum_posts_author"), // 0031, D-48
];

/// Columns migrations 0002+ add to reference tables.
const POST_BASELINE_COLUMNS: &[(&str, &str)] = &[
    ("pgp_challenges", "factor_id"),   // 0004, RS-22c
    ("sso_clients", "first_party"),    // 0005, RS-35
    ("sso_clients", "public"),         // 0005
    ("oidc_codes", "factors_used"),    // 0005
    ("users", "webauthn_id"),          // 0008, RS-22d
    ("sessions", "auth_time"),         // 0010, RS-24
    ("sessions", "amr"),               // 0034, RS-123
    ("oidc_codes", "first_factor"),    // 0035, RS-125
    ("sso_clients", "extra_scopes"),   // 0036, connectors
    ("sso_clients", "refresh"),        // 0036
    ("users", "last_sign_in"),         // 0011, admin member directory
    ("user_files", "deleted_at"),      // 0013, files trash
    ("users", "week_start"),           // 0014, display settings
    ("users", "clock_24h"),            // 0014
    ("users", "theme"),                // 0028, UX-OPTIONS slice 1
    ("users", "text_size"),            // 0029, UX-OPTIONS slice 3
    ("users", "udk_recovery_kdf"),     // 0015, keys without pasting
    ("users", "udk_recovery_wrapped"), // 0015
    ("users", "udk_verifier"),         // 0015
    ("sessions", "client_key"),        // 0015
    ("users", "auth_salt"),            // 0025, the password split
    ("mail_objects", "parent_id"),     // 0026, attachments
    ("users", "auth_v"),               // 0025
    ("users", "max_project_pages"),    // 0024, upgrades
    ("users", "date_format"),          // 0022, date display
    ("users", "time_zone"),            // 0022
    ("users", "calendar_system"),      // 0022
    ("users", "numerals"),             // 0022
    ("users", "udk_login_kdf"),        // 0023, one password
    ("users", "udk_login_wrapped"),    // 0023
    ("users", "udk_login_for"),        // 0023
    ("users", "joined_open"),          // 0016, open sign-up
    ("user_files", "folder_id"),       // 0020, Drive
    ("tickets", "key_link"),           // 0048, sealed tickets
    ("tickets", "key_admins"),         // 0048
    ("tickets", "head"),               // 0048
    ("users", "unfinished"),           // 0043, accounts an invitation made
    ("user_files", "key_ct"),          // 0060, links to files
];

/// Tables created by migrations 0002+ (not part of the reference schema).
const POST_BASELINE_TABLES: &[&str] = &[
    "upgrades",  // 0024
    "admin_log", // 0047
    "hidden_pages",
    "ticket_openings",
    "report_names",
    "ticket_spare_keys", // 0048
    "sealed_calendars",  // 0049
    "sealed_events",     // 0049
    "remote_objects",    // 0050
    "storage_usage",     // 0051
    "podcast_blocks",    // 0052
    "sealed_records",    // 0053
    "intimate_reports",  // 0054
    "intimate_items",    // 0054
    "report_results",    // 0055
    "report_counts",     // 0055
    "notices",           // 0056
    "role_holders",      // 0057
    "quiet_names",       // 0058
    // 0020: Drive.
    "drive_folders",
    // 0019: group keys.
    "groups",
    "key_group_members",
    "group_keys",
    "group_files",
    "group_posts",
    "idp_sessions",      // 0002, RS-22a
    "user_factors",      // 0003, RS-22b
    "recovery_codes",    // 0003, RS-22b
    "rp_logins",         // 0006, RS-22g
    "security_policies", // 0007, RS-22f
    "email_codes",       // 0009, RS-22e
    "recovery_choices",  // 0012, member-chosen password recovery
    "recovery_tokens",   // 0012
    "deleted_handles",   // 0017, account deletion
    "safety_events",     // 0030, content policy CP-11
    "content_holds",     // 0030
    "report_targets",    // 0032, D-52 abuse reports
    // 0033: member sites (RS-119, D-53).
    "sites",
    "site_people",
    "site_versions",
    "site_files",
    "site_blobs",
    "site_golive",
    "site_notes",
    "site_uploads",
    "site_gone",
    // 0035: upstream sign-in (RS-125).
    "upstream_links",
    "upstream_logins",
    "oidc_refresh",         // 0036, connectors' refresh tokens
    "instance_keys",        // 0037, the sealing key's fingerprint (review of #67)
    "shares",               // 0038, one sharing model (RS-145)
    "sneakernet_mailboxes", // 0039, SN-4b: mailboxes registered to a member
    "role_mail",            // 0040, mail to the co-op's role addresses
    "media_links",          // 0041, members' Jellyfin servers (MEDIA-LINKS.md)
    "media_people",
    "media_invites",
    "media_usage",
    "media_kids",       // 0044, children's profiles
    "account_finishes", // 0043, finishing an account an invitation made
    "media_perf",       // 0045, how well the links run (MEDIA-PERF.md)
    // 0046: games between people (GAMES-WITH-FRIENDS.md).
    "game_tables",
    "game_seats",
    "game_moves",
];

#[tokio::test]
async fn baseline_has_no_excluded_tables() {
    let pool = n3xu5_db::open_memory().await.expect("open in-memory db");

    for name in table_names(&pool).await {
        assert!(
            !name.starts_with("chat_"),
            "chat table leaked into baseline: {name}"
        );
        assert!(
            !name.starts_with("savug_"),
            "savug table leaked into baseline: {name}"
        );
        assert_ne!(
            name, "users_new",
            "0014 table swap leftover leaked into baseline"
        );
    }
}

#[tokio::test]
async fn users_roles_are_user_crew_admin_only() {
    let pool = n3xu5_db::open_memory().await.expect("open in-memory db");

    let sql: String =
        sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'users'")
            .fetch_one(&pool)
            .await
            .expect("users table exists");
    assert!(
        sql.contains("CHECK (role IN ('user','crew','admin'))"),
        "unexpected users CHECK: {sql}"
    );
    assert!(
        !sql.contains("'agent'"),
        "agent role leaked into baseline users: {sql}"
    );

    let rejected =
        sqlx::query("INSERT INTO users (handle, pass_hash, role) VALUES ('agent', 'x', 'agent')")
            .execute(&pool)
            .await;
    assert!(rejected.is_err(), "role 'agent' was accepted");

    for (i, role) in ["user", "crew", "admin"].into_iter().enumerate() {
        sqlx::query("INSERT INTO users (handle, pass_hash, role) VALUES (?, 'x', ?)")
            .bind(format!("role-test-{i}"))
            .bind(role)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("role {role} rejected: {error}"));
    }
}

#[tokio::test]
async fn sessions_has_no_label_column() {
    let pool = n3xu5_db::open_memory().await.expect("open in-memory db");

    let names: Vec<String> = sqlx::query("PRAGMA table_info('sessions')")
        .fetch_all(&pool)
        .await
        .expect("table_info sessions")
        .into_iter()
        .map(|row| row.get("name"))
        .collect();

    assert!(
        !names.iter().any(|name| name == "label"),
        "0014 sessions.label leaked: {names:?}"
    );
}

#[tokio::test]
async fn foreign_keys_are_consistent() {
    let pool = n3xu5_db::open_memory().await.expect("open in-memory db");
    let violations = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&pool)
        .await
        .expect("foreign_key_check");

    assert!(
        violations.is_empty(),
        "foreign key violations: {}",
        violations.len()
    );
}
