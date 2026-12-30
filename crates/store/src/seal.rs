//! The seal around a file that leaves the box (STORAGE.md §4): AES-256-GCM in pieces, with a key
//! that seals one object and nothing else, and zeros after the file so its length says little.
//!
//! The nonce is the piece's number and a mark on the last piece (the STREAM construction), so a
//! store can't change, drop, repeat or reorder a piece, or cut the end off, without an error. The
//! file's true length is bound to every piece as associated data.

use aes_gcm::aead::AeadInPlace as _;
use aes_gcm::{Aes256Gcm, KeyInit as _, Nonce};
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt as _;

use crate::{ChunkStream, StoreError};

/// File bytes in one piece.
pub const PIECE: usize = 256 * 1024;
const TAG: usize = 16;
/// The least a file is padded to.
const LEAST: u64 = 64 * 1024;

/// One object's key. A second object, or the same file sealed again, needs a new one: the nonces
/// start from zero.
#[derive(Clone, PartialEq, Eq)]
pub struct ObjectKey([u8; 32]);

impl ObjectKey {
    pub fn generate() -> ObjectKey {
        let mut key = [0; 32];
        getrandom::getrandom(&mut key).expect("OS RNG unavailable");
        ObjectKey(key)
    }

    pub fn from_bytes(key: [u8; 32]) -> ObjectKey {
        ObjectKey(key)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for ObjectKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ObjectKey(..)")
    }
}

/// `size` rounded up to the next Padmé length: it gives away about as much as a floating-point
/// number with a short mantissa would, for at most 3.2% more above 1 MiB.
pub fn padded(size: u64) -> u64 {
    let size = size.max(LEAST);
    let exponent = size.ilog2();
    let low_bits = exponent - (exponent.ilog2() + 1);
    // Only a length near 2^64 can't be rounded up; it stays as it is.
    size.checked_next_multiple_of(1 << low_bits).unwrap_or(size)
}

/// Bytes a file of `size` takes once sealed.
pub fn sealed_len(size: u64) -> u64 {
    let padded = padded(size);
    padded.saturating_add(padded.div_ceil(PIECE as u64).saturating_mul(TAG as u64))
}

struct Pieces {
    aes: Aes256Gcm,
    aad: [u8; 32],
    next: u32,
    ended: bool,
}

impl Pieces {
    fn new(key: &ObjectKey, size: u64) -> Pieces {
        let mut aad = *b"n3xu5 remote object v1\0\0--------";
        aad[24..].copy_from_slice(&size.to_be_bytes());
        Pieces {
            aes: Aes256Gcm::new(&key.0.into()),
            aad,
            next: 0,
            ended: false,
        }
    }

    /// The next piece's nonce. Never the same twice: after the last piece, or 2^32 of them, there
    /// is none.
    fn nonce(&mut self, last: bool) -> Result<Nonce<aes_gcm::aead::consts::U12>, StoreError> {
        if self.ended {
            return Err(StoreError::Seal);
        }
        let mut nonce = [0; 12];
        nonce[7..11].copy_from_slice(&self.next.to_be_bytes());
        nonce[11] = u8::from(last);
        match self.next.checked_add(1) {
            Some(n) => self.next = n,
            None => self.ended = true,
        }
        self.ended |= last;
        Ok(nonce.into())
    }

    fn seal(&mut self, mut piece: BytesMut, last: bool) -> Result<Bytes, StoreError> {
        let nonce = self.nonce(last)?;
        let tag = self
            .aes
            .encrypt_in_place_detached(&nonce, &self.aad, &mut piece)
            .map_err(|_| StoreError::Seal)?;
        piece.extend_from_slice(&tag);
        Ok(piece.freeze())
    }

    fn open(&mut self, mut piece: BytesMut, last: bool) -> Result<BytesMut, StoreError> {
        let nonce = self.nonce(last)?;
        let at = piece.len().checked_sub(TAG).ok_or(StoreError::Seal)?;
        let tag: [u8; TAG] = piece[at..].try_into().map_err(|_| StoreError::Seal)?;
        piece.truncate(at);
        self.aes
            .decrypt_in_place_detached(&nonce, &self.aad, &mut piece, &tag.into())
            .map_err(|_| StoreError::Seal)?;
        Ok(piece)
    }
}

/// Exactly `n` bytes of `from`, fewer only where it ends. `spare` keeps what came too early.
async fn take(from: &mut ChunkStream, spare: &mut Bytes, n: usize) -> Result<BytesMut, StoreError> {
    let mut out = BytesMut::with_capacity(n + TAG);
    while out.len() < n {
        if spare.is_empty() {
            match from.next().await {
                Some(chunk) => *spare = chunk?,
                None => break,
            }
        }
        let some = spare.split_to(spare.len().min(n - out.len()));
        out.extend_from_slice(&some);
    }
    Ok(out)
}

/// `plain`, a file of `size` bytes, sealed and padded: [`sealed_len`] bytes. An error if `plain`
/// is shorter or longer.
pub fn seal(key: &ObjectKey, size: u64, plain: ChunkStream) -> ChunkStream {
    let state = (
        Pieces::new(key, size),
        plain,
        Bytes::new(),
        size,
        padded(size),
    );
    futures_util::stream::try_unfold(
        state,
        |(mut pieces, mut plain, mut spare, file, all)| async move {
            if all == 0 {
                return Ok(None);
            }
            let piece = all.min(PIECE as u64);
            let of_file = file.min(piece);
            let mut buf = take(&mut plain, &mut spare, of_file as usize).await?;
            if buf.len() as u64 != of_file {
                return Err(StoreError::WrongLength);
            }
            buf.resize(piece as usize, 0);
            let (file, all) = (file - of_file, all - piece);
            // Before the last piece goes out, so a file that grew never looks whole.
            if all == 0 && !take(&mut plain, &mut spare, 1).await?.is_empty() {
                return Err(StoreError::WrongLength);
            }
            let sealed = pieces.seal(buf, all == 0)?;
            Ok(Some((sealed, (pieces, plain, spare, file, all))))
        },
    )
    .boxed()
}

/// The file of `size` bytes that [`seal`] sealed. Each piece is checked before any of it is given
/// out, and an object that is too short or too long is an error, not an end.
pub fn open(key: &ObjectKey, size: u64, sealed: ChunkStream) -> ChunkStream {
    let state = (
        Pieces::new(key, size),
        sealed,
        Bytes::new(),
        size,
        padded(size),
    );
    futures_util::stream::try_unfold(
        state,
        |(mut pieces, mut sealed, mut spare, file, all)| async move {
            if all == 0 {
                return Ok(None);
            }
            let piece = all.min(PIECE as u64);
            let buf = take(&mut sealed, &mut spare, piece as usize + TAG).await?;
            let all = all - piece;
            if all == 0 && !take(&mut sealed, &mut spare, 1).await?.is_empty() {
                return Err(StoreError::Seal);
            }
            let mut plain = pieces.open(buf, all == 0)?;
            let of_file = file.min(piece);
            plain.truncate(of_file as usize);
            Ok(Some((
                plain.freeze(),
                (pieces, sealed, spare, file - of_file, all),
            )))
        },
    )
    // Pieces that are only padding.
    .filter(|piece| std::future::ready(!matches!(piece, Ok(p) if p.is_empty())))
    .boxed()
}
