//! n3xu5-store — Object storage (mail, pages, files, media) behind object_store, R2-compatible key layout.

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;
use std::path::Path as FsPath;
use std::sync::Arc;

use bytes::Bytes;
use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use object_store::local::LocalFileSystem;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt, WriteMultipart};

pub mod remote;
pub mod seal;

/// A stream of an object's bytes, as `get_stream` returns it.
pub type ChunkStream = BoxStream<'static, Result<Bytes, StoreError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Namespace {
    Mail,
    Pages,
    Files,
    Media,
    /// Member sites' blobs and readers' uploads (MEMBER-SITES.md §7).
    Sites,
    /// Sneakernet bundles left at n3xu5's online drop: sealed, blind, never readable here.
    Sneakernet,
    /// Attachments between a letter's preview and its send, sealed with keys only the running
    /// server holds; `n3xu5d` empties it at start.
    Stash,
}

impl Namespace {
    pub fn as_str(self) -> &'static str {
        match self {
            Namespace::Mail => "mail",
            Namespace::Pages => "pages",
            Namespace::Files => "files",
            Namespace::Media => "media",
            Namespace::Sites => "sites",
            Namespace::Sneakernet => "sneakernet",
            Namespace::Stash => "stash",
        }
    }

    fn all() -> [Namespace; 7] {
        [
            Namespace::Mail,
            Namespace::Pages,
            Namespace::Files,
            Namespace::Media,
            Namespace::Sites,
            Namespace::Sneakernet,
            Namespace::Stash,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(String);

impl Key {
    pub fn parse(s: &str) -> Result<Key, StoreError> {
        let bytes = s.as_bytes();
        if bytes.is_empty() || bytes.len() > 1024 {
            return Err(StoreError::InvalidKey(s.to_string()));
        }
        if s.starts_with('/') || s.ends_with('/') {
            return Err(StoreError::InvalidKey(s.to_string()));
        }
        if bytes.iter().any(u8::is_ascii_control) || s.contains('\\') {
            return Err(StoreError::InvalidKey(s.to_string()));
        }
        if s.split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err(StoreError::InvalidKey(s.to_string()));
        }
        Ok(Key(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub mod keys {
    use super::{Key, StoreError};
    use base64::Engine as _;

    pub fn mail(user_id: i64, id: uuid::Uuid) -> Key {
        Key(format!("{user_id}/{id}"))
    }

    pub fn page(user_id: i64, slug: Option<&str>) -> Result<Key, StoreError> {
        let slug = slug.unwrap_or("_home");
        let valid = (1..=32).contains(&slug.len())
            && slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if !valid {
            return Err(StoreError::InvalidKey(slug.to_string()));
        }
        Ok(Key(format!("{user_id}/{slug}")))
    }

    pub fn file(user_id: i64) -> Key {
        Key(format!("u/{user_id}/{}.bin", token()))
    }

    /// Where one of a site's blobs is stored: `<site_id>/<sha256>-<random>`. The random part is
    /// new for every `site_blobs` row, so a blob swept and then uploaded again never shares an
    /// object with the one being deleted (0033_sites.sql). `sha256` is 64 lowercase hex digits.
    pub fn site_blob(site_id: i64, sha256: &str) -> Result<Key, StoreError> {
        let hex = sha256.len() == 64
            && sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !hex {
            return Err(StoreError::InvalidKey(sha256.to_string()));
        }
        Ok(Key(format!("{site_id}/{sha256}-{}", token())))
    }

    /// Where a file a draft's reader sent is stored: `<site_id>/u/<random>.bin`.
    pub fn site_upload(site_id: i64) -> Key {
        Key(format!("{site_id}/u/{}.bin", token()))
    }

    fn token() -> String {
        let mut buf = [0u8; 32];
        getrandom::getrandom(&mut buf).expect("OS RNG unavailable");
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf)
    }
}

#[derive(Clone)]
pub struct Store {
    inner: Arc<dyn ObjectStore>,
    /// Parts one [`Upload`] writes at once ([`Upload::IN_FLIGHT`] unless set).
    in_flight: usize,
    /// Bytes in one part: [`Upload::LOCAL_PART`] here, [`Upload::PART`] for an S3-style store.
    part: usize,
}

impl Store {
    pub fn local(root: &FsPath) -> Result<Store, StoreError> {
        std::fs::create_dir_all(root).map_err(Store::io_error)?;
        for ns in Namespace::all() {
            std::fs::create_dir_all(root.join(ns.as_str())).map_err(Store::io_error)?;
        }
        // Synced before an object gets its name, so a power cut can't leave a short one that a row
        // already calls whole.
        let inner = LocalFileSystem::new_with_prefix(root)?.with_fsync(true);
        Ok(Store {
            inner: Arc::new(inner),
            in_flight: Upload::IN_FLIGHT,
            part: Upload::LOCAL_PART,
        })
    }

    /// Delete what uploads were writing when the last server stopped without ending them (killed, or
    /// the power went): the `<object>#<n>` files `object_store` writes to first, which no listing
    /// shows. Only for the server's own start, before it takes requests: at any other time they
    /// belong to uploads still running. Returns how many went.
    pub fn clear_unfinished(root: &FsPath) -> std::io::Result<u64> {
        let mut gone = 0;
        let mut dirs: Vec<_> = Namespace::all()
            .iter()
            .map(|ns| root.join(ns.as_str()))
            .collect();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                // Never follows a link: `file_type` is the entry's own.
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    dirs.push(entry.path());
                } else if kind.is_file() && unfinished(&entry.file_name()) {
                    std::fs::remove_file(entry.path())?;
                    gone += 1;
                }
            }
        }
        Ok(gone)
    }

    pub fn memory() -> Store {
        Store {
            inner: Arc::new(InMemory::new()),
            in_flight: Upload::IN_FLIGHT,
            part: Upload::LOCAL_PART,
        }
    }

    /// Let each upload write `parts` parts at once (at least one). More is faster to a far
    /// store and holds that many parts per upload in memory.
    pub fn with_parts_in_flight(mut self, parts: usize) -> Store {
        self.in_flight = parts.max(1);
        self
    }

    pub async fn put(&self, ns: Namespace, key: &Key, bytes: Bytes) -> Result<(), StoreError> {
        let location = Store::location(ns, key)?;
        self.inner.put(&location, bytes.into()).await?;
        Ok(())
    }

    /// Start writing an object a piece at a time, so a large body never sits whole in memory.
    /// Nothing is at `key` until [`Upload::finish`]; [`Upload::abort`], or dropping the
    /// `Upload`, leaves nothing behind.
    pub async fn begin(&self, ns: Namespace, key: &Key) -> Result<Upload, StoreError> {
        let location = Store::location(ns, key)?;
        let upload = self.inner.put_multipart(&location).await?;
        Ok(Upload {
            parts: Some(WriteMultipart::new_with_chunk_size(upload, self.part)),
            written: 0,
            in_flight: self.in_flight,
        })
    }

    pub async fn get(&self, ns: Namespace, key: &Key) -> Result<Option<Bytes>, StoreError> {
        let location = Store::location(ns, key)?;
        match self.inner.get(&location).await {
            Ok(result) => Ok(Some(result.bytes().await?)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// The object's size and a stream of its bytes, for sending it back without holding it all
    /// in memory. A missing object is `Ok(None)`, exactly as `get` treats one.
    pub async fn get_stream(
        &self,
        ns: Namespace,
        key: &Key,
    ) -> Result<Option<(u64, ChunkStream)>, StoreError> {
        let location = Store::location(ns, key)?;
        match self.inner.get(&location).await {
            Ok(result) => {
                let size = result.meta.size;
                let stream = result
                    .into_stream()
                    .map(|chunk| chunk.map_err(StoreError::from));
                Ok(Some((size, Box::pin(stream))))
            }
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    pub async fn get_range(
        &self,
        ns: Namespace,
        key: &Key,
        range: Range<u64>,
    ) -> Result<Option<Bytes>, StoreError> {
        let location = Store::location(ns, key)?;
        let Some(size) = self.head(ns, key).await? else {
            return Ok(None);
        };
        if range.start > range.end || range.end > size {
            return Err(StoreError::InvalidRange);
        }
        Ok(Some(self.inner.get_range(&location, range).await?))
    }

    pub async fn head(&self, ns: Namespace, key: &Key) -> Result<Option<u64>, StoreError> {
        let location = Store::location(ns, key)?;
        match self.inner.head(&location).await {
            Ok(meta) => Ok(Some(meta.size)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    pub async fn delete(&self, ns: Namespace, key: &Key) -> Result<(), StoreError> {
        let location = Store::location(ns, key)?;
        match self.inner.delete(&location).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(err) => Err(err.into()),
        }
    }

    pub async fn list(&self, ns: Namespace, prefix: &str) -> Result<Vec<(Key, u64)>, StoreError> {
        // The walk starts at the prefix's folder, so listing one folder doesn't walk the whole
        // namespace (SN-4b review: one member's inbox, or the drop, among every inbox).
        let base = match prefix.rsplit_once('/') {
            // `parse`, as keys are written (`Store::location`), not `from`, which would encode.
            Some((dir, _)) if !dir.is_empty() => Path::parse(format!("{}/{dir}", ns.as_str()))
                .unwrap_or_else(|_| Path::from(ns.as_str())),
            _ => Path::from(ns.as_str()),
        };
        let namespace_prefix = format!("{}/", ns.as_str());
        let mut queue = VecDeque::from([base]);
        let mut out = Vec::new();

        while let Some(dir) = queue.pop_front() {
            let result = self.inner.list_with_delimiter(Some(&dir)).await?;
            queue.extend(result.common_prefixes);
            for meta in result.objects {
                let raw = meta.location.as_ref();
                let Some(rest) = raw.strip_prefix(&namespace_prefix) else {
                    continue;
                };
                if rest.starts_with(prefix) {
                    out.push((Key::parse(rest)?, meta.size));
                }
            }
        }

        out.sort_by(|(a, _), (b, _)| a.as_str().cmp(b.as_str()));
        Ok(out)
    }

    fn location(ns: Namespace, key: &Key) -> Result<Path, StoreError> {
        Path::parse(format!("{}/{}", ns.as_str(), key.as_str()))
            .map_err(|_| StoreError::InvalidKey(key.to_string()))
    }

    fn io_error(err: std::io::Error) -> StoreError {
        StoreError::Backend(object_store::Error::Generic {
            store: "local",
            source: Box::new(err),
        })
    }
}

/// An object being written by [`Store::begin`]. At most the store's parts in flight (by default
/// [`Upload::IN_FLIGHT`]) and one being filled are held at once, so one upload holds about 3 MiB
/// on local disk however large it is, and 15 MiB on its way to an S3-style store.
///
/// Dropped before [`Upload::finish`], it is aborted, so a refused upload keeps nothing on any
/// store. Local disk removes its staging file on drop by itself, but an S3-style store can't:
/// its parts stay until aborted (object_store's `MultipartUpload::abort`). The abort runs on the
/// current Tokio runtime; with none, the drop is all there is.
pub struct Upload {
    parts: Option<WriteMultipart>,
    written: u64,
    in_flight: usize,
}

impl Upload {
    /// 5 MiB: the smallest part S3 and R2 take (all but the last).
    pub const PART: usize = 5 * 1024 * 1024;
    /// 1 MiB, where nothing asks for more: less held for each upload.
    pub const LOCAL_PART: usize = 1024 * 1024;
    /// Parts written at once unless the operator sets otherwise
    /// ([`Store::with_parts_in_flight`]); the next `write` waits for one to finish.
    pub const IN_FLIGHT: usize = 2;

    /// Add `bytes` to the object, waiting first if the store's parts in flight are being written.
    pub async fn write(&mut self, bytes: Bytes) -> Result<(), StoreError> {
        let parts = self.parts.as_mut().ok_or(StoreError::UploadEnded)?;
        parts.wait_for_capacity(self.in_flight).await?;
        self.written += bytes.len() as u64;
        // Kept as it is only if it's of some size: a handle each for tiny pieces would come to many
        // times what they hold.
        if bytes.len() < 4096 {
            parts.write(&bytes);
        } else {
            parts.put(bytes);
        }
        Ok(())
    }

    /// Bytes written so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Write what's left and make the object; its size.
    pub async fn finish(mut self) -> Result<u64, StoreError> {
        let parts = self.parts.take().ok_or(StoreError::UploadEnded)?;
        parts.finish().await?;
        Ok(self.written)
    }

    /// Stop, keeping nothing.
    pub async fn abort(mut self) -> Result<(), StoreError> {
        let parts = self.parts.take().ok_or(StoreError::UploadEnded)?;
        parts.abort().await?;
        Ok(())
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if let Some(parts) = self.parts.take()
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            rt.spawn(async move {
                let _ = parts.abort().await;
            });
        }
    }
}

/// Whether `name` is one `object_store` writes to before an object is whole: `<name>#<digits>`,
/// split at the first `#` as its own check does. It refuses such names as objects.
fn unfinished(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|n| n.split_once('#'))
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("invalid key: {0}")]
    InvalidKey(String),
    #[error("range past end of object")]
    InvalidRange,
    /// An [`Upload`] used after it finished or was aborted; the type keeps this from happening.
    #[error("upload already ended")]
    UploadEnded,
    /// A sealed object that doesn't open: changed, cut, or not the one its key was made for.
    #[error("a stored object did not open")]
    Seal,
    #[error("a file changed length while it was read")]
    WrongLength,
    #[error("the remote store didn't answer in time")]
    Quiet,
    #[error("this server may only read from the remote store")]
    ReadOnly,
    #[error(transparent)]
    Backend(#[from] object_store::Error),
}

impl From<std::io::Error> for StoreError {
    fn from(err: std::io::Error) -> StoreError {
        Store::io_error(err)
    }
}

impl StoreError {
    /// Whether it says something of the whole store, and not of one object: a disk that is full, or a
    /// bucket that refuses or doesn't answer.
    pub fn is_the_store(&self) -> bool {
        use object_store::Error::Generic;
        match self {
            // One file on this disk that can't be read.
            StoreError::Backend(Generic { store, .. }) if *store == "LocalFileSystem" => {
                self.is_full()
            }
            StoreError::Backend(_) | StoreError::Quiet | StoreError::ReadOnly => true,
            _ => false,
        }
    }

    /// Whether the disk had no room left for it.
    pub fn is_full(&self) -> bool {
        let mut e: Option<&(dyn std::error::Error + 'static)> = Some(self);
        while let Some(err) = e {
            if let Some(io) = err.downcast_ref::<std::io::Error>() {
                return matches!(
                    io.kind(),
                    std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
                );
            }
            e = err.source();
        }
        false
    }
}

/// RS-50: loading a bucket dump (an `rclone copy` of an R2 bucket: one file per object, its key
/// being the path under the bucket's folder) into a namespace.
pub mod import {
    use std::path::Path;

    use bytes::Bytes;

    use super::{Key, Namespace, Store, StoreError};

    /// The namespace a bucket folder fills: the reference's bucket names, or ours.
    pub fn namespace_for(folder: &str) -> Option<Namespace> {
        match folder {
            "n3xu5-mail" | "mail" => Some(Namespace::Mail),
            "n3xu5-pages" | "pages" => Some(Namespace::Pages),
            "n3xu5-files" | "files" => Some(Namespace::Files),
            "media" => Some(Namespace::Media),
            "sites" => Some(Namespace::Sites),
            _ => None,
        }
    }

    /// What one folder's import did.
    #[derive(Debug, Default, PartialEq, Eq)]
    pub struct Loaded {
        pub objects: u64,
        pub bytes: u64,
        /// Paths that aren't valid keys (`..`, control characters…): reported, never written.
        pub refused: Vec<String>,
    }

    /// Put every file under `dir` into `ns`, keyed by its path relative to `dir`. Symlinks are
    /// refused rather than followed, so a dump can't point the import outside itself.
    pub async fn load_dir(store: &Store, ns: Namespace, dir: &Path) -> Result<Loaded, StoreError> {
        let mut out = Loaded::default();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let mut entries: Vec<_> = std::fs::read_dir(&d)
                .map_err(Store::io_error)?
                .collect::<Result<_, _>>()
                .map_err(Store::io_error)?;
            entries.sort_by_key(std::fs::DirEntry::path);
            for e in entries {
                let path = e.path();
                let kind = e.file_type().map_err(Store::io_error)?;
                let rel = path
                    .strip_prefix(dir)
                    .ok()
                    .and_then(|p| p.to_str())
                    .map(|s| s.replace(std::path::MAIN_SEPARATOR, "/"));
                if kind.is_symlink() {
                    out.refused.push(rel.unwrap_or_default());
                } else if kind.is_dir() {
                    stack.push(path);
                } else if let Some(key) = rel.as_deref().and_then(|r| Key::parse(r).ok()) {
                    let bytes = std::fs::read(&path).map_err(Store::io_error)?;
                    out.bytes += bytes.len() as u64;
                    out.objects += 1;
                    store.put(ns, &key, Bytes::from(bytes)).await?;
                } else {
                    out.refused.push(rel.unwrap_or_default());
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicBool, Ordering};

    use object_store::{MultipartUpload, PutPayload, PutResult, UploadPart};

    use super::*;

    /// A multipart upload that only records whether it was aborted, as S3 would need it to be.
    #[derive(Debug)]
    struct Recorded(Arc<AtomicBool>);

    impl MultipartUpload for Recorded {
        fn put_part(&mut self, _data: PutPayload) -> UploadPart {
            Box::pin(async { Ok(()) })
        }

        fn complete<'life0, 'async_trait>(
            &'life0 mut self,
        ) -> Pin<Box<dyn Future<Output = object_store::Result<PutResult>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(std::future::pending())
        }

        fn abort<'life0, 'async_trait>(
            &'life0 mut self,
        ) -> Pin<Box<dyn Future<Output = object_store::Result<()>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            self.0.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    fn recorded() -> (Upload, Arc<AtomicBool>) {
        let aborted = Arc::new(AtomicBool::new(false));
        let parts = WriteMultipart::new(Box::new(Recorded(aborted.clone())));
        (
            Upload {
                parts: Some(parts),
                written: 0,
                in_flight: Upload::IN_FLIGHT,
            },
            aborted,
        )
    }

    #[tokio::test]
    async fn an_upload_dropped_before_it_finishes_is_aborted() {
        let (mut up, aborted) = recorded();
        up.write(Bytes::from_static(b"refused after reading"))
            .await
            .unwrap();
        drop(up);
        for _ in 0..100 {
            if aborted.load(Ordering::SeqCst) {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("the dropped upload was never aborted");
    }

    #[tokio::test]
    async fn an_aborted_upload_is_not_aborted_again_on_drop() {
        let (up, aborted) = recorded();
        up.abort().await.unwrap();
        assert!(aborted.swap(false, Ordering::SeqCst));
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(!aborted.load(Ordering::SeqCst));
    }
}
