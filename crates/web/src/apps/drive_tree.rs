//! The folder tree that a member's drive (`drive.rs`) and a group's drive (`group_drive.rs`)
//! share (`docs/design/DRIVE.md` §8). Both keep folders in `drive_folders`, owned by a member
//! (`user_id`) or a group (`group_id`), and files in `user_files` or `group_files`.
//!
//! Only the tree lives here: finding a live folder, moving without making a loop, trashing a
//! folder with everything in it, restoring, and the steps of deleting a trashed folder. Who may
//! do each of these stays in the two route files, where it differs: a member owns their whole
//! drive, while in a group any member may organise and only the owner or a file's uploader may
//! delete forever.
//!
//! Every statement that changes or lists rows names the owner, so nothing here can reach another
//! member's or group's rows even if a folder id were ever written wrong. (The callers also check
//! every folder id as the owner's before writing it: `live_folder` before an upload into a
//! folder, `target` before a create or a move. The walk down a subtree follows `parent_id` and
//! relies on that; the owner in each statement is the second guard.)

use serde_json::{Map, Value};
use sqlx::SqlitePool;

use super::groups::num;
use crate::error::AppError;

/// Whose drive a request works on: a member's or a group's, by id.
#[derive(Clone, Copy)]
pub(super) enum Owner {
    Member(i64),
    Group(i64),
}

impl Owner {
    fn id(self) -> i64 {
        match self {
            Owner::Member(id) | Owner::Group(id) => id,
        }
    }
}

macro_rules! member_part {
    (OWNER) => {
        "user_id"
    };
    (FILES) => {
        "user_files"
    };
    ($l:literal) => {
        $l
    };
}

macro_rules! group_part {
    (OWNER) => {
        "group_id"
    };
    (FILES) => {
        "group_files"
    };
    ($l:literal) => {
        $l
    };
}

/// One query written once for both drives: `OWNER` becomes the owner column and `FILES` the
/// files table. The result is a `&'static str` built at compile time, so no SQL is put together
/// at run time.
macro_rules! tree_sql {
    ($o:expr; $($p:tt)+) => {
        match $o {
            Owner::Member(_) => concat!($(member_part!($p)),+),
            Owner::Group(_) => concat!($(group_part!($p)),+),
        }
    };
}

/// `t`: a folder of this owner's and everything under it (binds: folder id, owner id).
macro_rules! subtree {
    ($o:expr; $($p:tt)+) => {
        tree_sql!($o;
            "WITH RECURSIVE t(id) AS (
               SELECT id FROM drive_folders WHERE id = ? AND " OWNER " = ?
               UNION ALL
               SELECT f.id FROM drive_folders f JOIN t ON f.parent_id = t.id
             ) " $($p)+)
    };
}

/// A live folder of this owner's.
pub(super) async fn live_folder(db: &SqlitePool, o: Owner, id: i64) -> Result<bool, AppError> {
    let sql = tree_sql!(o;
        "SELECT 1 FROM drive_folders WHERE id = ? AND " OWNER " = ? AND deleted_at IS NULL");
    Ok(sqlx::query_scalar::<_, i64>(sql)
        .bind(id)
        .bind(o.id())
        .fetch_optional(db)
        .await?
        .is_some())
}

/// `folder`, or the root if it has gone.
pub(super) async fn still_there(
    db: &SqlitePool,
    o: Owner,
    folder: Option<i64>,
) -> Result<Option<i64>, AppError> {
    Ok(match folder {
        Some(id) if live_folder(db, o, id).await? => Some(id),
        _ => None,
    })
}

/// The target folder of a request: `Ok(Some(None))` is the root, `Ok(None)` an unknown folder
/// (a 404 for the caller).
pub(super) async fn target(
    db: &SqlitePool,
    o: Owner,
    b: &Map<String, Value>,
    key: &str,
) -> Result<Option<Option<i64>>, AppError> {
    match b.get(key) {
        None | Some(Value::Null) => Ok(Some(None)),
        Some(_) => match num(b, key) {
            Some(id) if live_folder(db, o, id).await? => Ok(Some(Some(id))),
            _ => Ok(None),
        },
    }
}

/// What a move came to.
pub(super) enum Moved {
    Done,
    NotFound,
    /// The folder would end up inside itself.
    Loop,
}

/// Move a live file or folder into `dest` (`None`: the root), which the caller has checked is
/// a live folder of the same owner.
pub(super) async fn move_item(
    db: &SqlitePool,
    o: Owner,
    is_file: bool,
    id: i64,
    dest: Option<i64>,
) -> Result<Moved, AppError> {
    let sql = if is_file {
        tree_sql!(o;
            "UPDATE " FILES " SET folder_id = ? WHERE id = ? AND " OWNER " = ? AND deleted_at IS NULL")
    } else {
        if !live_folder(db, o, id).await? {
            return Ok(Moved::NotFound);
        }
        // Walk up from the destination: reaching the folder itself would make a loop.
        if let Some(d) = dest {
            let inside: Option<i64> = sqlx::query_scalar(
                "WITH RECURSIVE up(id, parent_id) AS (
                   SELECT id, parent_id FROM drive_folders WHERE id = ?
                   UNION ALL
                   SELECT f.id, f.parent_id FROM drive_folders f JOIN up ON f.id = up.parent_id
                 ) SELECT 1 FROM up WHERE id = ?",
            )
            .bind(d)
            .bind(id)
            .fetch_optional(db)
            .await?;
            if inside.is_some() {
                return Ok(Moved::Loop);
            }
        }
        tree_sql!(o;
            "UPDATE drive_folders SET parent_id = ? WHERE id = ? AND " OWNER " = ? AND deleted_at IS NULL")
    };
    let done = sqlx::query(sql)
        .bind(dest)
        .bind(id)
        .bind(o.id())
        .execute(db)
        .await?
        .rows_affected();
    Ok(if done == 0 {
        Moved::NotFound
    } else {
        Moved::Done
    })
}

/// Trash a live folder and everything live inside it, all with one timestamp, so restoring
/// brings back exactly what this trashed and not what was trashed earlier on its own. `false`:
/// no such live folder.
pub(super) async fn trash_folder(
    db: &SqlitePool,
    o: Owner,
    id: i64,
    now: i64,
) -> Result<bool, AppError> {
    if !live_folder(db, o, id).await? {
        return Ok(false);
    }
    let mut tx = db.begin().await?;
    sqlx::query(subtree!(o;
        "UPDATE " FILES " SET deleted_at = ?
         WHERE " OWNER " = ? AND deleted_at IS NULL AND folder_id IN (SELECT id FROM t)"))
    .bind(id)
    .bind(o.id())
    .bind(now)
    .bind(o.id())
    .execute(&mut *tx)
    .await?;
    sqlx::query(subtree!(o;
        "UPDATE drive_folders SET deleted_at = ?
         WHERE " OWNER " = ? AND deleted_at IS NULL AND id IN (SELECT id FROM t)"))
    .bind(id)
    .bind(o.id())
    .bind(now)
    .bind(o.id())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Restore a trashed file or folder. Something whose folder is gone or still in the trash
/// comes back to the root, where it can be found. `false`: nothing trashed by that id.
pub(super) async fn restore(
    db: &SqlitePool,
    o: Owner,
    is_file: bool,
    id: i64,
) -> Result<bool, AppError> {
    if is_file {
        let done = sqlx::query(tree_sql!(o;
            "UPDATE " FILES " SET deleted_at = NULL, folder_id = (
               SELECT d.id FROM drive_folders d
               WHERE d.id = " FILES ".folder_id AND d." OWNER " = ? AND d.deleted_at IS NULL
             ) WHERE id = ? AND " OWNER " = ? AND deleted_at IS NOT NULL"))
        .bind(o.id())
        .bind(id)
        .bind(o.id())
        .execute(db)
        .await?
        .rows_affected();
        return Ok(done > 0);
    }
    let when: Option<i64> = sqlx::query_scalar(tree_sql!(o;
        "SELECT deleted_at FROM drive_folders WHERE id = ? AND " OWNER " = ? AND deleted_at IS NOT NULL"))
    .bind(id)
    .bind(o.id())
    .fetch_optional(db)
    .await?;
    let Some(when) = when else {
        return Ok(false);
    };
    let mut tx = db.begin().await?;
    sqlx::query(subtree!(o;
        "UPDATE " FILES " SET deleted_at = NULL
         WHERE " OWNER " = ? AND deleted_at = ? AND folder_id IN (SELECT id FROM t)"))
    .bind(id)
    .bind(o.id())
    .bind(o.id())
    .bind(when)
    .execute(&mut *tx)
    .await?;
    sqlx::query(subtree!(o;
        "UPDATE drive_folders SET deleted_at = NULL
         WHERE " OWNER " = ? AND deleted_at = ? AND id IN (SELECT id FROM t)"))
    .bind(id)
    .bind(o.id())
    .bind(o.id())
    .bind(when)
    .execute(&mut *tx)
    .await?;
    sqlx::query(tree_sql!(o;
        "UPDATE drive_folders SET parent_id = NULL WHERE id = ? AND " OWNER " = ? AND parent_id IN
           (SELECT id FROM drive_folders WHERE deleted_at IS NOT NULL)"))
    .bind(id)
    .bind(o.id())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// A folder of this owner's that is in the trash.
pub(super) async fn trashed_folder(db: &SqlitePool, o: Owner, id: i64) -> Result<bool, AppError> {
    let sql = tree_sql!(o;
        "SELECT 1 FROM drive_folders WHERE id = ? AND " OWNER " = ? AND deleted_at IS NOT NULL");
    Ok(sqlx::query_scalar::<_, i64>(sql)
        .bind(id)
        .bind(o.id())
        .fetch_optional(db)
        .await?
        .is_some())
}

/// The trashed files under a folder, for the caller to delete one by one (each drive deletes a
/// file's stored body its own way).
pub(super) async fn trashed_files_under(
    db: &SqlitePool,
    o: Owner,
    id: i64,
) -> Result<Vec<i64>, AppError> {
    Ok(sqlx::query_scalar(subtree!(o;
        "SELECT id FROM " FILES "
         WHERE " OWNER " = ? AND deleted_at IS NOT NULL AND folder_id IN (SELECT id FROM t)"))
    .bind(id)
    .bind(o.id())
    .bind(o.id())
    .fetch_all(db)
    .await?)
}

/// Delete a folder forever. Its children go with it (`ON DELETE CASCADE`).
pub(super) async fn delete_folder(db: &SqlitePool, o: Owner, id: i64) -> Result<(), AppError> {
    sqlx::query(tree_sql!(o; "DELETE FROM drive_folders WHERE id = ? AND " OWNER " = ?"))
        .bind(id)
        .bind(o.id())
        .execute(db)
        .await?;
    Ok(())
}
