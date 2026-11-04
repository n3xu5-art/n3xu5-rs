//! The disk guard (PLAN-2026-11, before launch): with open sign-up, many members' quotas add up
//! to more than the disk. Uploads are refused while free space is below `[files]
//! min_free_bytes`, so a full disk never takes the database (or the backups) down with it.

use std::path::Path;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::error::AppError;
use crate::state::AppState;

/// Whether `incoming` bytes may be written now. `available` is the free space for unprivileged
/// writers; the guard keeps `min_free` back. `min_free` 0 disables it.
pub fn room_for(available: u64, incoming: u64, min_free: u64) -> bool {
    min_free == 0 || available.saturating_sub(incoming) >= min_free
}

/// Free bytes on the filesystem holding `dir`, or `None` if it can't be read (no such
/// directory, as in in-memory test mode).
pub fn available(dir: &Path) -> Option<u64> {
    let s = rustix::fs::statvfs(dir).ok()?;
    Some(s.f_bavail.saturating_mul(s.f_frsize))
}

/// `None` when the write may go ahead; otherwise the 507 to send. Fails open (with a warning)
/// only when the data directory can't be read at all.
pub fn refuse(state: &AppState, incoming: u64) -> Option<Response> {
    let cfg = &state.0.config;
    let min_free = cfg.files.min_free_bytes;
    if min_free == 0 {
        return None;
    }
    let Some(avail) = available(&cfg.data_dir) else {
        tracing::warn!("disk guard: can't read free space for the data directory; allowing");
        return None;
    };
    if room_for(avail, incoming, min_free) {
        return None;
    }
    tracing::warn!(
        avail,
        incoming,
        "disk guard: refusing a write, the disk is nearly full"
    );
    Some(
        AppError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "the server is nearly full, so uploads are paused for now; please try again later",
        )
        .into_response(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_keeps_the_floor_back() {
        let gib = 1024 * 1024 * 1024;
        assert!(room_for(10 * gib, gib, 2 * gib));
        assert!(room_for(3 * gib, gib, 2 * gib), "exactly the floor left");
        assert!(!room_for(3 * gib, gib + 1, 2 * gib));
        assert!(!room_for(gib, 10, 2 * gib), "already below the floor");
        assert!(room_for(0, gib, 0), "0 turns it off");
    }

    #[test]
    fn a_missing_directory_has_no_reading() {
        assert!(available(Path::new("/nonexistent/n3xu5")).is_none());
        assert!(available(Path::new("/")).is_some());
    }
}
