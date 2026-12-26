//! `/project`: crew self-administration of their own projects (RS-25), byte-identical to the
//! reference's `projectWeb` / `projectIndexPage` / `projectPage` and the `project*` ops.
//!
//! A project's manager is whoever holds `crew:<project>` at level `manage` (admins manage
//! everything). The reference's hard boundaries hold by construction: every grant written here
//! is `crew:<project>` at `read` or `write`, nothing touches `users.role`, a `manage` grant can't
//! be removed here, and groups and aliases are namespaced `<project>` or `<project>-<sub>`.
//!
//! `/project/login` and `/project/logout` are the IdP sign-in routes (`crate::rp`), not the
//! reference's password form.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{OriginalUri, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::any;
use n3xu5_core::Role;
use sqlx::SqlitePool;

use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::Session;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/project", any(web))
        .route("/project/", any(web))
        .route("/project/{*rest}", any(web))
}

fn page(body: &str, status: StatusCode, sess: &Session) -> Response {
    super::doc("project", body, status, Some(sess), "")
}

fn valid_id(id: &str) -> bool {
    (2..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `projectScopeOk`: `^<project>(-[a-z0-9_]{1,32})?$`.
fn scope_ok(project: &str, name: &str) -> bool {
    match name.strip_prefix(project) {
        Some("") => true,
        Some(rest) => rest.strip_prefix('-').is_some_and(|sub| {
            (1..=32).contains(&sub.len())
                && sub
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        }),
        None => false,
    }
}

async fn is_manager(db: &SqlitePool, sess: &Session, project: &str) -> Result<bool, AppError> {
    if sess.role == Role::Admin {
        return Ok(true);
    }
    let level: Option<String> =
        sqlx::query_scalar("SELECT level FROM grants WHERE user_id = ? AND scope = ?")
            .bind(sess.user_id.0)
            .bind(format!("crew:{project}"))
            .fetch_optional(db)
            .await?;
    Ok(level.as_deref() == Some("manage"))
}

async fn managed_ids(db: &SqlitePool, sess: &Session) -> Result<Vec<String>, AppError> {
    Ok(if sess.role == Role::Admin {
        sqlx::query_scalar("SELECT id FROM projects WHERE id NOT LIKE 'me:%' ORDER BY id")
            .fetch_all(db)
            .await?
    } else {
        sqlx::query_scalar(
            "SELECT substr(scope, 6) AS id FROM grants WHERE user_id = ? AND scope LIKE 'crew:%' AND level = 'manage' ORDER BY scope",
        )
        .bind(sess.user_id.0)
        .fetch_all(db)
        .await?
    })
}

async fn user_id(db: &SqlitePool, handle: &str) -> Result<Option<i64>, AppError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM users WHERE handle = ? AND unfinished = 0")
            .bind(handle)
            .fetch_optional(db)
            .await?,
    )
}

async fn group_id(db: &SqlitePool, name: &str) -> Result<Option<i64>, AppError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM mail_groups WHERE name = ?")
            .bind(name)
            .fetch_optional(db)
            .await?,
    )
}

fn is_unique(e: &sqlx::Error) -> bool {
    let m = e.to_string();
    m.contains("UNIQUE") || m.contains("PRIMARY")
}

/// An op's outcome: `Ok` shows "done.", `Err` shows "error: …".
type OpResult = Result<Result<(), String>, AppError>;

async fn member_add(
    db: &SqlitePool,
    sess: &Session,
    project: &str,
    handle: &str,
    level: &str,
) -> OpResult {
    if level != "read" && level != "write" {
        return Ok(Err(
            "level: read or write only — manage grants are admin-issued".into(),
        ));
    }
    let Some(uid) = user_id(db, handle).await? else {
        return Ok(Err("no such user".into()));
    };
    let scope = format!("crew:{project}");
    let existing: Option<String> =
        sqlx::query_scalar("SELECT level FROM grants WHERE user_id = ? AND scope = ?")
            .bind(uid)
            .bind(&scope)
            .fetch_optional(db)
            .await?;
    if existing.as_deref() == Some("manage") {
        return Ok(Err(
            "that member manages this project; only an admin changes that".into(),
        ));
    }
    if sess.role == Role::Admin {
        let did = format!("add to a project: member {uid}");
        super::admin_tickets::record(db, sess, &did).await?;
    }
    sqlx::query(
        "INSERT INTO grants (user_id, scope, level, granted_by) VALUES (?, ?, ?, ?)
         ON CONFLICT (user_id, scope) DO UPDATE SET level = excluded.level
         WHERE grants.level != 'manage'",
    )
    .bind(uid)
    .bind(format!("crew:{project}"))
    .bind(level)
    .bind(sess.user_id.0)
    .execute(db)
    .await?;
    Ok(Ok(()))
}

async fn member_remove(db: &SqlitePool, sess: &Session, project: &str, handle: &str) -> OpResult {
    let Some(uid) = user_id(db, handle).await? else {
        return Ok(Err("no such user".into()));
    };
    let scope = format!("crew:{project}");
    let level: Option<String> =
        sqlx::query_scalar("SELECT level FROM grants WHERE user_id = ? AND scope = ?")
            .bind(uid)
            .bind(&scope)
            .fetch_optional(db)
            .await?;
    match level.as_deref() {
        None => return Ok(Err("not a member of this project".into())),
        Some("manage") => {
            return Ok(Err(
                "manage grants are admin-issued — ask an admin to revoke one".into(),
            ));
        }
        Some(_) => {}
    }
    if sess.role == Role::Admin {
        let did = format!("take off a project: member {uid}");
        super::admin_tickets::record(db, sess, &did).await?;
    }
    sqlx::query("DELETE FROM grants WHERE user_id = ? AND scope = ?")
        .bind(uid)
        .bind(&scope)
        .execute(db)
        .await?;
    Ok(Ok(()))
}

async fn group_create(db: &SqlitePool, project: &str, name: &str) -> OpResult {
    let name = name.to_lowercase();
    let shape = (2..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !shape {
        return Ok(Err("name: 2-32 chars, alnum/_/-".into()));
    }
    if !scope_ok(project, &name) {
        return Ok(Err(format!(
            "group must be named for this project: {project} or {project}-<sub>"
        )));
    }
    match sqlx::query("INSERT INTO mail_groups (name) VALUES (?)")
        .bind(&name)
        .execute(db)
        .await
    {
        Ok(_) => Ok(Ok(())),
        Err(e) if e.to_string().contains("UNIQUE") => Ok(Err("group exists".into())),
        Err(_) => Ok(Err("failed".into())),
    }
}

async fn group_member(
    db: &SqlitePool,
    project: &str,
    group: &str,
    handle: &str,
    remove: bool,
) -> OpResult {
    let group = group.to_lowercase();
    if !scope_ok(project, &group) {
        return Ok(Err("that group is not part of this project".into()));
    }
    let Some(gid) = group_id(db, &group).await? else {
        return Ok(Err("no such group".into()));
    };
    let user: Option<(i64, Option<String>)> =
        sqlx::query_as("SELECT id, pgp_pubkey FROM users WHERE handle = ? AND unfinished = 0")
            .bind(handle)
            .fetch_optional(db)
            .await?;
    let Some((uid, key)) = user else {
        return Ok(Err("no such user".into()));
    };
    if remove {
        sqlx::query("DELETE FROM group_members WHERE group_id = ? AND user_id = ?")
            .bind(gid)
            .bind(uid)
            .execute(db)
            .await?;
    } else {
        if key.as_deref().is_none_or(str::is_empty) {
            return Ok(Err("member needs a pgp key to receive group mail".into()));
        }
        sqlx::query("INSERT OR IGNORE INTO group_members (group_id, user_id) VALUES (?, ?)")
            .bind(gid)
            .bind(uid)
            .execute(db)
            .await?;
    }
    Ok(Ok(()))
}

async fn alias(
    db: &SqlitePool,
    project: &str,
    group: &str,
    address: &str,
    remove: bool,
) -> OpResult {
    let group = group.to_lowercase();
    let address = address.to_lowercase();
    let local = address.split('@').next().unwrap_or("");
    if remove {
        if !scope_ok(project, local) {
            return Ok(Err("that alias is not part of this project".into()));
        }
        let owner: Option<String> = sqlx::query_scalar(
            "SELECT g.name FROM group_aliases a JOIN mail_groups g ON g.id = a.group_id WHERE a.address = ?",
        )
        .bind(&address)
        .fetch_optional(db)
        .await?;
        let Some(owner) = owner else {
            return Ok(Err("no such alias".into()));
        };
        if !scope_ok(project, &owner) {
            return Ok(Err("that alias belongs to another project".into()));
        }
        sqlx::query("DELETE FROM group_aliases WHERE address = ?")
            .bind(&address)
            .execute(db)
            .await?;
        return Ok(Ok(()));
    }
    if !scope_ok(project, &group) {
        return Ok(Err("that group is not part of this project".into()));
    }
    let Some(gid) = group_id(db, &group).await? else {
        return Ok(Err("no such group".into()));
    };
    if !address.contains('@') || !scope_ok(project, local) {
        return Ok(Err(format!(
            "alias must look like {project}@<domain> or {project}-<sub>@<domain>"
        )));
    }
    match sqlx::query("INSERT INTO group_aliases (address, group_id) VALUES (?, ?)")
        .bind(&address)
        .bind(gid)
        .execute(db)
        .await
    {
        Ok(_) => Ok(Ok(())),
        Err(e) if is_unique(&e) => Ok(Err("address taken".into())),
        Err(_) => Ok(Err("failed".into())),
    }
}

/// The reference's `decodeURIComponent`, `None` where it would throw.
fn decode_uri_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

async fn web(
    app: App,
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let Some(sess) = app.session.as_ref() else {
        return Ok(super::sign_in(&app.site, "/project"));
    };
    let db = state.db().await;
    let p = uri.path();
    let id = p
        .split('/')
        .nth(2)
        .and_then(decode_uri_component)
        .unwrap_or_default();
    if id.is_empty() {
        return index_page(&db, sess).await;
    }
    let no_such = "<h1>project</h1><p class=\"err\">no such project</p>";
    if !valid_id(&id) {
        return Ok(page(no_such, StatusCode::NOT_FOUND, sess));
    }
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM projects WHERE id = ?")
        .bind(&id)
        .fetch_optional(&db)
        .await?;
    if exists.is_none() {
        return Ok(page(no_such, StatusCode::NOT_FOUND, sess));
    }
    if !is_manager(&db, sess, &id).await? {
        return Ok(page(
            &format!(
                "<h1>project — {}</h1><p class=\"err\">you are not a manager of that project.</p><p><a href=\"/project\">← your projects</a></p>",
                esc(&id)
            ),
            StatusCode::FORBIDDEN,
            sess,
        ));
    }
    if method == Method::POST {
        if !origin_ok(&headers) {
            return Ok(page(
                "<p class=\"err\">bad origin</p>",
                StatusCode::FORBIDDEN,
                sess,
            ));
        }
        let mut f = std::collections::HashMap::new();
        for (k, v) in url::form_urlencoded::parse(&body) {
            f.entry(k.into_owned()).or_insert_with(|| v.into_owned());
        }
        let get = |k: &str| f.get(k).map(String::as_str).unwrap_or("");
        let base = format!("/project/{id}");
        let r = match p.strip_prefix(base.as_str()).unwrap_or("") {
            "/member" => member_add(&db, sess, &id, get("handle"), get("level")).await?,
            "/member/remove" => member_remove(&db, sess, &id, get("handle")).await?,
            "/group" => group_create(&db, &id, get("name")).await?,
            "/group/member" => group_member(&db, &id, get("group"), get("handle"), false).await?,
            "/group/member/remove" => {
                group_member(&db, &id, get("group"), get("handle"), true).await?
            }
            "/alias" => alias(&db, &id, get("group"), get("address"), false).await?,
            "/alias/delete" => alias(&db, &id, "", get("address"), true).await?,
            _ => {
                return Ok(page(
                    "<p class=\"err\">not found</p>",
                    StatusCode::NOT_FOUND,
                    sess,
                ));
            }
        };
        let msg = match r {
            Ok(()) => "done.".to_string(),
            Err(e) => format!("error: {e}"),
        };
        return project_page(&db, sess, &id, &msg).await;
    }
    let msg = crate::util::query_pairs(&uri)
        .into_iter()
        .find(|(k, _)| k == "msg")
        .map(|(_, v)| v)
        .unwrap_or_default();
    project_page(&db, sess, &id, &msg).await
}

async fn index_page(db: &SqlitePool, sess: &Session) -> Result<Response, AppError> {
    let mut list = Vec::new();
    for id in managed_ids(db, sess).await? {
        let name: Option<String> = sqlx::query_scalar("SELECT name FROM projects WHERE id = ?")
            .bind(&id)
            .fetch_optional(db)
            .await?;
        let suffix = match name {
            Some(n) if n != id => format!(" — {}", esc(&n)),
            _ => String::new(),
        };
        list.push(format!(
            "<p><a href=\"/project/{0}\">{0}</a>{suffix}</p>",
            esc(&id)
        ));
    }
    let list = if list.is_empty() {
        "<p class=\"hint\">you don't manage any projects yet — ask an admin for a <code>crew:&lt;project&gt;</code> grant at level <code>manage</code>.</p>".to_string()
    } else {
        list.join("\n")
    };
    Ok(page(
        &format!("<h1>your projects</h1>\n{list}"),
        StatusCode::OK,
        sess,
    ))
}

async fn project_page(
    db: &SqlitePool,
    sess: &Session,
    project: &str,
    msg: &str,
) -> Result<Response, AppError> {
    let members: Vec<(String, String)> = sqlx::query_as(
        "SELECT u.handle, g.level FROM grants g JOIN users u ON u.id = g.user_id
          WHERE g.scope = ? ORDER BY (g.level = 'manage') DESC, u.handle COLLATE NOCASE",
    )
    .bind(format!("crew:{project}"))
    .fetch_all(db)
    .await?;
    let groups: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, name FROM mail_groups WHERE name = ? OR name LIKE ? ORDER BY name",
    )
    .bind(project)
    .bind(format!("{project}-%"))
    .fetch_all(db)
    .await?;
    let joined = |v: &[String]| {
        if v.is_empty() {
            "—".to_string()
        } else {
            v.iter().map(|x| esc(x)).collect::<Vec<_>>().join(", ")
        }
    };
    let mut glist = String::new();
    for (gid, name) in &groups {
        let mem: Vec<String> = sqlx::query_scalar(
            "SELECT u.handle FROM group_members gm JOIN users u ON u.id = gm.user_id WHERE gm.group_id = ? ORDER BY u.handle COLLATE NOCASE",
        )
        .bind(gid)
        .fetch_all(db)
        .await?;
        let al: Vec<String> = sqlx::query_scalar(
            "SELECT address FROM group_aliases WHERE group_id = ? ORDER BY address",
        )
        .bind(gid)
        .fetch_all(db)
        .await?;
        glist.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td></tr>",
            esc(name),
            joined(&mem),
            joined(&al)
        ));
    }
    let p = esc(project);
    let member_rows: String = members
        .iter()
        .map(|(handle, level)| {
            let action = if level == "manage" {
                "<span class=\"hint\">owner</span>".to_string()
            } else {
                format!(
                    "<form method=\"post\" action=\"/project/{p}/member/remove\" style=\"display:inline\"><input type=\"hidden\" name=\"handle\" value=\"{}\"><input type=\"submit\" value=\"remove\"></form>",
                    esc(handle)
                )
            };
            format!(
                "<tr><td>{}</td><td>{}</td><td>{action}</td></tr>",
                esc(handle),
                esc(level)
            )
        })
        .collect();
    let note = if msg.is_empty() {
        String::new()
    } else {
        format!("<p class=\"ok\">{}</p>", esc(msg))
    };
    let members_html = if members.is_empty() {
        "<p class=\"hint\">no members yet.</p>".to_string()
    } else {
        format!("<table><tr><th>handle</th><th>level</th><th></th></tr>{member_rows}</table>")
    };
    let groups_html = if glist.is_empty() {
        "<p class=\"hint\">no groups for this project yet.</p>".to_string()
    } else {
        format!("<table><tr><th>group</th><th>members</th><th>aliases</th></tr>{glist}</table>")
    };
    let body = format!(
        "<h1>project — {p}</h1>
{note}
<p class=\"hint\">You manage this project (<code>crew:{p}</code> at level <code>manage</code>). You can add and remove members and manage groups/aliases for it. Everything outside this project stays admin-only.</p>
<h2>members</h2>
{members_html}
<form method=\"post\" action=\"/project/{p}/member\">
  <label>add a member</label><input aria-label=\"add a member\" name=\"handle\" required placeholder=\"handle\">
  <label>level</label><select aria-label=\"level\" name=\"level\"><option value=\"read\">read</option><option value=\"write\">write</option></select>
  <input type=\"submit\" value=\"add member →\"></form>
<p class=\"hint\">Members get <code>crew:&lt;project&gt;</code> at read or write. <code>manage</code> grants (ownership) are admin-issued only, so a project always has someone accountable for it.</p>
<h2>groups &amp; aliases</h2>
{groups_html}
<form method=\"post\" action=\"/project/{p}/group\">
  <label>new group</label><input aria-label=\"new group\" name=\"name\" placeholder=\"{p} or {p}-events\" required>
  <input type=\"submit\" value=\"create group →\"></form>
<form method=\"post\" action=\"/project/{p}/group/member\">
  <label>handle</label><input aria-label=\"handle\" name=\"handle\" required><label>group</label><input aria-label=\"group\" name=\"group\" required placeholder=\"{p}-events\">
  <input type=\"submit\" value=\"add member →\"></form>
<form method=\"post\" action=\"/project/{p}/group/member/remove\">
  <label>handle</label><input aria-label=\"handle\" name=\"handle\" required><label>group</label><input aria-label=\"group\" name=\"group\" required placeholder=\"{p}-events\">
  <input type=\"submit\" value=\"remove member →\"></form>
<form method=\"post\" action=\"/project/{p}/alias\">
  <label>alias address</label><input aria-label=\"alias address\" name=\"address\" placeholder=\"{p}@n3xu5.art\" required><label>group</label><input aria-label=\"group\" name=\"group\" required placeholder=\"{p}-events\">
  <input type=\"submit\" value=\"create alias →\"></form>
<form method=\"post\" action=\"/project/{p}/alias/delete\">
  <label>alias address</label><input aria-label=\"alias address\" name=\"address\" placeholder=\"{p}@n3xu5.art\" required>
  <input type=\"submit\" value=\"delete alias →\"></form>
<p class=\"hint\">Groups and aliases are scoped to this project by name: <code>{p}</code> or <code>{p}-&lt;sub&gt;</code>. An alias like <code>{p}@n3xu5.art</code> fans inbound mail out to the group's members.</p>
<p><a href=\"/project\">← all your projects</a></p>"
    );
    Ok(page(&body, StatusCode::OK, sess))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_is_the_project_or_a_sub_name() {
        assert!(scope_ok("zines", "zines"));
        assert!(scope_ok("zines", "zines-events_1"));
        assert!(!scope_ok("zines", "zines2"));
        assert!(!scope_ok("zines", "zines-"));
        assert!(!scope_ok("zines", "zines-a-b"));
        assert!(!scope_ok("zines", "zines-Events"));
        assert!(!scope_ok("zines", &format!("zines-{}", "a".repeat(33))));
    }

    #[test]
    fn decode_like_js() {
        assert_eq!(decode_uri_component("a%2Db").as_deref(), Some("a-b"));
        assert_eq!(decode_uri_component("%E2%9C%93").as_deref(), Some("✓"));
        assert_eq!(decode_uri_component("%zz"), None);
        assert_eq!(decode_uri_component("%FF"), None);
    }
}
