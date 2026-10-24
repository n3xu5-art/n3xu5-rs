//! n3xu5-store — Object storage (mail, pages, files, media) behind object_store, R2-compatible key layout.

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;
use std::path::Path as FsPath;
use std::sync::Arc;

use bytes::Bytes;
use object_store::local::LocalFileSystem;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Namespace {
    Mail,
    Pages,
    Files,
    Media,
}

impl Namespace {
    pub fn as_str(self) -> &'static str {
        match self {
            Namespace::Mail => "mail",
            Namespace::Pages => "pages",
            Namespace::Files => "files",
            Namespace::Media => "media",
        }
    }

    fn all() -> [Namespace; 4] {
        [
            Namespace::Mail,
            Namespace::Pages,
            Namespace::Files,
            Namespace::Media,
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
        let mut buf = [0u8; 32];
        getrandom::getrandom(&mut buf).expect("OS RNG unavailable");
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf);
        Key(format!("u/{user_id}/{token}.bin"))
    }
}

#[derive(Clone)]
pub struct Store {
    inner: Arc<dyn ObjectStore>,
}

impl Store {
    pub fn local(root: &FsPath) -> Result<Store, StoreError> {
        std::fs::create_dir_all(root).map_err(Store::io_error)?;
        for ns in Namespace::all() {
            std::fs::create_dir_all(root.join(ns.as_str())).map_err(Store::io_error)?;
        }
        let inner = LocalFileSystem::new_with_prefix(root)?;
        Ok(Store {
            inner: Arc::new(inner),
        })
    }

    pub fn memory() -> Store {
        Store {
            inner: Arc::new(InMemory::new()),
        }
    }

    pub async fn put(&self, ns: Namespace, key: &Key, bytes: Bytes) -> Result<(), StoreError> {
        let location = Store::location(ns, key)?;
        self.inner.put(&location, bytes.into()).await?;
        Ok(())
    }

    pub async fn get(&self, ns: Namespace, key: &Key) -> Result<Option<Bytes>, StoreError> {
        let location = Store::location(ns, key)?;
        match self.inner.get(&location).await {
            Ok(result) => Ok(Some(result.bytes().await?)),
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
        let base = Path::from(ns.as_str());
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

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("invalid key: {0}")]
    InvalidKey(String),
    #[error("range past end of object")]
    InvalidRange,
    #[error(transparent)]
    Backend(#[from] object_store::Error),
}
