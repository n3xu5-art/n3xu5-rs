//! The disk guard (PLAN-2026-11, before launch): with open sign-up, many members' quotas add up
//! to more than the disk. Uploads are refused while free space is below `[files]
//! min_free_bytes`, so a full disk never takes the database (or the backups) down with it.
//!
//! An upload that streams in asks for all its room first ([`reserve`]), counting what others still
//! have to send, and looks again as it goes, since anything else may be filling the disk meanwhile.

use std::path::Path;
use std::sync::atomic::Ordering;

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

/// The 507 a write gets when there's no room for it.
pub fn full() -> AppError {
    AppError::new(
        StatusCode::INSUFFICIENT_STORAGE,
        "the server is nearly full, so uploads are paused for now; please try again later",
    )
}

/// `None` when the write may go ahead; otherwise the 507 to send.
pub fn refuse(state: &AppState, incoming: u64) -> Option<Response> {
    check(state, incoming)
        .err()
        .map(IntoResponse::into_response)
}

/// Fails open (with a warning) only when the data directory can't be read at all.
fn check(state: &AppState, incoming: u64) -> Result<(), AppError> {
    let cfg = &state.0.config;
    let min_free = cfg.files.min_free_bytes;
    if min_free == 0 {
        return Ok(());
    }
    let Some(avail) = free(state) else {
        tracing::warn!("disk guard: can't read free space for the data directory; allowing");
        return Ok(());
    };
    if room_for(avail, incoming, min_free) {
        return Ok(());
    }
    tracing::warn!(
        avail,
        incoming,
        "disk guard: refusing a write, the disk is nearly full"
    );
    Err(full())
}

/// Room kept on the disk for one upload; what it hasn't used comes back on drop.
pub struct Room {
    state: AppState,
    left: u64,
    unchecked: u64,
}

/// Whether the disk is close enough to the guard that files should leave it now.
pub fn nearly_full(state: &AppState) -> bool {
    let floor = state.0.config.files.min_free_bytes;
    free(state).is_some_and(|avail| !room_for(avail, 0, floor.saturating_mul(4)))
}

/// Free bytes on the disk with the data directory, or what a test pretends.
fn free(state: &AppState) -> Option<u64> {
    let pretend = *(state.0.pretend_free.lock()).unwrap_or_else(|p| p.into_inner());
    pretend.or_else(|| available(&state.0.config.data_dir))
}

/// How much an upload writes between two looks at the disk.
const LOOK_EVERY: u64 = 4 * 1024 * 1024;

/// Keep room for `bytes` more, on top of what other uploads still have to send.
pub fn reserve(state: &AppState, bytes: u64) -> Result<Room, AppError> {
    let ahead = state.0.arriving.fetch_add(bytes, Ordering::SeqCst);
    let room = Room {
        state: state.clone(),
        left: bytes,
        unchecked: 0,
    };
    check(state, ahead.saturating_add(bytes))?;
    Ok(room)
}

impl Room {
    /// `n` of the bytes are on their way to the disk. Refused once something else has filled it.
    pub fn used(&mut self, n: u64) -> Result<(), AppError> {
        self.give_back(n);
        self.unchecked += n;
        if self.unchecked < LOOK_EVERY {
            return Ok(());
        }
        self.unchecked = 0;
        check(&self.state, 0)
    }

    fn give_back(&mut self, n: u64) {
        let n = n.min(self.left);
        self.left -= n;
        self.state.0.arriving.fetch_sub(n, Ordering::SeqCst);
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.give_back(self.left);
    }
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
