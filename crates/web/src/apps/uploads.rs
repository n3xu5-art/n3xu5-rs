//! What every upload shares: it streams from the request into the store, holding a few parts in
//! memory and not its length (audit 11-11 #4, queue row 89), and nothing is kept or shown unless
//! all of it came.

use axum::body::{Body, HttpBody as _};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use n3xu5_store::{Key, Namespace, Upload};
use sqlx::SqlitePool;

use crate::disk::Room;
use crate::error::AppError;
use crate::incoming::{Incoming, Stop};
use crate::state::AppState;

/// What an upload counts as when only one of a kind may run at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Anything a quota counts, by whose quota it is.
    Quota,
    /// Attachments, by who writes the letter.
    Mail,
    /// Sneakernet posts, by who leaves them.
    Sneakernet,
}

/// One upload of a kind in flight per member or quota owner (RS-111, D-47). The slot is released on
/// drop, so a failed request can't leave an owner stuck.
pub(super) struct UploadSlot {
    state: AppState,
    who: (Kind, i64),
}

impl UploadSlot {
    pub(super) fn take(state: &AppState, kind: Kind, owner: i64) -> Result<Self, AppError> {
        let who = (kind, owner);
        // A poisoned lock still holds a true set: a panic elsewhere mustn't refuse every upload.
        let mut slots = state
            .0
            .upload_slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !slots.insert(who) {
            return Err(AppError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "one upload at a time, please",
            ));
        }
        Ok(Self {
            state: state.clone(),
            who,
        })
    }
}

impl Drop for UploadSlot {
    fn drop(&mut self) {
        self.state
            .0
            .upload_slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.who);
    }
}

/// The body length a request declares: its `Content-Length`, else the body's own exact size
/// (the in-process tests and the parity runner send no header). `None` is an unknown size,
/// which is refused like a too-big body. Reading the header first also lets an over-quota
/// upload be refused before any body is read.
pub(super) fn declared_len(headers: &HeaderMap, body: &Body) -> Option<u64> {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
        .or_else(|| body.size_hint().exact())
}

/// Whether `incoming` bytes more, with `freed` of them going, would pass `quota`.
pub(super) fn over_quota(used: i64, freed: i64, incoming: u64, quota: i64) -> bool {
    let incoming = i64::try_from(incoming).unwrap_or(i64::MAX);
    (used - freed).saturating_add(incoming) > quota
}

/// The operator's limit on one file, in the reference's words ("100 MB", meaning MiB) while it is
/// whole MiB.
pub(super) fn too_big(state: &AppState) -> Response {
    let most = state.0.config.limits.files.max_upload_bytes;
    let most = if most.is_multiple_of(1 << 20) {
        format!("{} MB", most >> 20)
    } else {
        crate::util::binary_size(most)
    };
    AppError::new(
        StatusCode::BAD_REQUEST,
        format!("body must be IV||ciphertext, 16 bytes..{most}"),
    )
    .into_response()
}

/// A request's body, at most `limit` bytes of it.
pub(super) fn incoming(state: &AppState, body: Body, limit: u64) -> Incoming {
    let least = state.0.config.limits.files.upload_min_bytes_per_sec;
    Incoming::new(body, limit, idle(state), least)
}

fn idle(state: &AppState) -> std::time::Duration {
    std::time::Duration::from_secs(state.0.config.limits.files.upload_idle_secs.max(1))
}

/// `n` turns among the uploads the server takes at once (`limits.files.uploads_at_once`), or all
/// there are.
pub(super) async fn turn(
    state: &AppState,
    n: u32,
) -> Result<tokio::sync::SemaphorePermit<'_>, AppError> {
    let all = u32::try_from(state.0.config.limits.files.uploads_at_once).unwrap_or(u32::MAX);
    let turns = state.0.upload_bodies.acquire_many(n.min(all.max(1)));
    match tokio::time::timeout(idle(state), turns).await {
        Ok(permit) => permit.map_err(|e| AppError::Internal(format!("upload gate: {e}"))),
        Err(_) => Err(AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "too many uploads are running right now; please try again in a few minutes",
        )),
    }
}

/// Stream `body` into a new object at `key` as it arrives. `see` gets each piece first, for a hash.
/// `None` if more came than `declared`, and an error if less did. The object isn't made yet:
/// [`keep`] makes it, and dropping the [`Upload`] keeps nothing, on any store.
pub(super) async fn stream_to_store(
    state: &AppState,
    ns: Namespace,
    key: &Key,
    body: Body,
    declared: u64,
    mut room: Room,
    mut see: impl FnMut(&[u8]),
) -> Result<Option<Upload>, AppError> {
    let _turn = turn(state, 1).await?;
    let mut up = state.store().await.begin(ns, key).await?;
    let mut body = incoming(state, body, declared);
    loop {
        match body.next().await {
            Ok(None) if up.written() < declared => return Err(Stop::Cut.into()),
            Ok(None) => return Ok(Some(up)),
            Ok(Some(piece)) => {
                see(&piece);
                room.used(piece.len() as u64)?;
                up.write(piece).await?;
            }
            Err(Stop::TooLong) => return Ok(None),
            Err(stop) => return Err(stop.into()),
        }
    }
}

/// Make the object an upload streamed to and have `record` write its row, given the object's size.
/// If `record` returns `None` or fails, the object goes again. This runs on a task of its own,
/// since a request ends where it stands when its connection goes: one that went at the last moment
/// would leave an object that no row names and nothing sweeps.
pub(super) async fn keep<T, F>(
    state: &AppState,
    ns: Namespace,
    key: &Key,
    up: Upload,
    slot: UploadSlot,
    record: impl FnOnce(SqlitePool, i64) -> F + Send + 'static,
) -> Result<Option<T>, AppError>
where
    T: Send + 'static,
    F: Future<Output = Result<Option<T>, AppError>> + Send,
{
    let (state, key) = (state.clone(), key.clone());
    tokio::spawn(async move {
        let _slot = slot;
        let done = match up.finish().await {
            Ok(size) => record(state.db().await, size as i64).await,
            Err(e) => Err(e.into()),
        };
        if !matches!(done, Ok(Some(_)))
            && let Err(e) = state.store().await.delete(ns, &key).await
        {
            tracing::warn!(%e, "an object with no row stays (unreachable)");
        }
        done
    })
    .await
    .map_err(|e| AppError::Internal(format!("upload: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quota_holds_against_any_declared_length() {
        assert!(!over_quota(60, 0, 40, 100));
        assert!(over_quota(60, 0, 41, 100));
        assert!(
            !over_quota(60, 10, 50, 100),
            "a replaced file's size is free"
        );
        for huge in [i64::MAX as u64, i64::MAX as u64 + 1, u64::MAX] {
            assert!(over_quota(60, 0, huge, 100));
        }
    }
}
