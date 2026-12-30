//! A bucket at an S3-style store that isn't trusted (STORAGE.md): everything in it is sealed
//! ([`crate::seal`]) and has a random name.
//!
//! [`Remote::hide`] is the only delete. On Backblaze B2 it puts a hide marker over the object, which
//! a rule on the bucket deletes later. The key given here needs no right to delete a version, so
//! whoever steals it can't destroy members' files at once.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{StreamExt as _, TryStreamExt as _};
use hmac::{Hmac, KeyInit as _, Mac as _};
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::client::{
    CryptoProvider, DigestAlgorithm, DigestContext, HmacContext, Signer, SigningAlgorithm,
};
use object_store::path::Path;
use object_store::signer::{SignedUrlOptions, Signer as _};
use object_store::{
    ClientOptions, ObjectStore as _, ObjectStoreExt as _, PutPayload, RetryConfig, WriteMultipart,
};
use sha2::{Digest as _, Sha256};

use crate::seal::{self, ObjectKey};
use crate::{ChunkStream, StoreError, Upload};

/// An object's name in the bucket: random, so it says nothing about what or whose it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Name(String);

impl Name {
    pub fn generate() -> Name {
        let mut id = [0u8; 16];
        getrandom::getrandom(&mut id).expect("OS RNG unavailable");
        Name(id.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// 32 lowercase hex digits.
    pub fn parse(s: &str) -> Result<Name, StoreError> {
        let hex = s.len() == 32
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if hex {
            Ok(Name(s.to_string()))
        } else {
            Err(StoreError::InvalidKey(s.to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which bucket, and with which key.
#[derive(Clone)]
pub struct Bucket {
    /// `https://s3.<region>.backblazeb2.com`, or another S3-style store's address.
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub key_id: String,
    pub key: String,
    /// Refuse to write or hide, whatever the key may do: for a copy of the server (a restore test).
    pub read_only: bool,
    /// The longest one part may take to go, or one answer to say nothing: [`PATIENCE`], but for tests.
    pub patience: Duration,
}

pub const PATIENCE: Duration = Duration::from_secs(120);

impl std::fmt::Debug for Bucket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bucket")
            .field("endpoint", &self.endpoint)
            .field("bucket", &self.bucket)
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct Remote {
    s3: Arc<AmazonS3>,
    read_only: bool,
}

/// S3 takes 10,000 parts; staying below leaves room for rounding.
const MOST_PARTS: u64 = 9_000;
/// An object up to this size goes in one request, a larger one in parts of at least this.
const PART: u64 = 8 * 1024 * 1024;

impl Remote {
    pub fn new(b: &Bucket) -> Result<Remote, StoreError> {
        // Only a server on this machine may be spoken to in the open: the tests' own.
        let local = b.endpoint.starts_with("http://127.0.0.1:");
        let options = ClientOptions::new()
            .with_allow_http(local)
            .with_connect_timeout(Duration::from_secs(10))
            // A large object takes as long as it takes.
            .with_timeout_disabled()
            .with_read_timeout(b.patience);
        let s3 = AmazonS3Builder::new()
            .with_endpoint(&b.endpoint)
            .with_region(&b.region)
            .with_bucket_name(&b.bucket)
            .with_access_key_id(&b.key_id)
            .with_secret_access_key(&b.key)
            .with_client_options(options)
            .with_retry(RetryConfig {
                max_retries: 3,
                // Counted from the start of a request, a download's to its end: a member with a slow
                // connection takes hours, and the rest is still asked for if it breaks then. What
                // ends a hopeless one is `max_retries`, well before a signature is too old.
                retry_timeout: Duration::from_secs(24 * 3600),
                ..RetryConfig::default()
            })
            // DeleteObjects asks for the right to delete versions, which our key doesn't have.
            .with_disable_bulk_delete(true)
            .with_crypto_provider(Arc::new(Sha2))
            .build()?;
        Ok(Remote {
            s3: Arc::new(s3),
            read_only: b.read_only,
        })
    }

    /// Seal the `size` bytes of `plain` and store them at `name`. After an error the object may be
    /// there all the same, or still come: hide it.
    pub async fn put(
        &self,
        name: &Name,
        key: &ObjectKey,
        size: u64,
        plain: ChunkStream,
    ) -> Result<(), StoreError> {
        self.may_write()?;
        let path = Path::from(name.as_str());
        let mut sealed = seal::seal(key, size, plain);
        let len = seal::sealed_len(size);
        if len <= PART {
            let mut whole = Vec::new();
            while let Some(piece) = sealed.next().await {
                whole.push(piece?);
            }
            self.s3.put(&path, PutPayload::from_iter(whole)).await?;
            return Ok(());
        }
        let part = part_size(len);
        let parts = self.s3.put_multipart(&path).await?;
        // `Upload` aborts what it began if this returns early or is dropped.
        let mut up = Upload {
            parts: Some(WriteMultipart::new_with_chunk_size(parts, part)),
            written: 0,
            in_flight: Upload::IN_FLIGHT,
        };
        while let Some(piece) = sealed.next().await {
            up.write(piece?).await?;
        }
        up.finish().await?;
        Ok(())
    }

    /// The file at `name`, opened as it arrives; `None` if there is no such object, or it is hidden.
    pub async fn get(
        &self,
        name: &Name,
        key: &ObjectKey,
        size: u64,
    ) -> Result<Option<ChunkStream>, StoreError> {
        match self.s3.get(&Path::from(name.as_str())).await {
            Ok(found) => {
                let sealed = found.into_stream().map(|c| c.map_err(StoreError::from));
                Ok(Some(seal::open(key, size, sealed.boxed())))
            }
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Hide the object at `name`. S3 says yes for one that isn't there; "not found" is the bucket.
    pub async fn hide(&self, name: &Name) -> Result<(), StoreError> {
        self.may_write()?;
        Ok(self.s3.delete(&Path::from(name.as_str())).await?)
    }

    /// Every object that shows: its name and its stored size.
    pub async fn list(&self) -> Result<Vec<(String, u64)>, StoreError> {
        let all = self.s3.list(None);
        let all = all.map_ok(|o| (o.location.to_string(), o.size));
        Ok(all.try_collect().await?)
    }

    /// Whether this key can destroy the object at `name` for good, by trying to. It must not be able
    /// to: that is what keeps whoever steals the key from destroying members' files.
    pub async fn can_destroy(&self, name: &Name) -> Result<bool, StoreError> {
        let path = Path::from(name.as_str());
        let version = self.s3.head(&path).await?.version.unwrap_or_default();
        let options = SignedUrlOptions::default().with_query([("versionId", version)]);
        let minute = Duration::from_secs(60);
        let url = self
            .s3
            .signed_url_opts(reqwest::Method::DELETE, &path, minute, &options)
            .await?;
        // The address is signed, so it stays out of the error.
        let answer = reqwest::Client::new().delete(url).send().await;
        match answer.map(|a| a.status()) {
            Ok(s) if s.is_success() => Ok(true),
            Ok(reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::UNAUTHORIZED) => Ok(false),
            Ok(s) => Err(std::io::Error::other(format!("deleting a version: {s}")).into()),
            Err(e) => Err(std::io::Error::other(e.without_url()).into()),
        }
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    fn may_write(&self) -> Result<(), StoreError> {
        if self.read_only {
            return Err(StoreError::ReadOnly);
        }
        Ok(())
    }
}

/// The part size that keeps an object of `len` bytes within [`MOST_PARTS`], in whole MiB.
fn part_size(len: u64) -> usize {
    let part = len.div_ceil(MOST_PARTS).max(PART);
    usize::try_from(part.next_multiple_of(1 << 20)).unwrap_or(usize::MAX)
}

/// What object_store signs requests with, from the RustCrypto crates we already have. Without it,
/// the client would bring a second cryptography library in C.
#[derive(Debug)]
struct Sha2;

impl CryptoProvider for Sha2 {
    fn digest(&self, _: DigestAlgorithm) -> object_store::Result<Box<dyn DigestContext>> {
        Ok(Box::new(Hashing(Sha256::new(), [0; 32])))
    }

    fn hmac(
        &self,
        _: DigestAlgorithm,
        secret: &[u8],
    ) -> object_store::Result<Box<dyn HmacContext>> {
        let mac = Hmac::new_from_slice(secret).map_err(|e| object_store::Error::Generic {
            store: "S3",
            source: Box::new(e),
        })?;
        Ok(Box::new(Signing(mac, [0; 32])))
    }

    fn sign(&self, _: SigningAlgorithm, _: &[u8]) -> object_store::Result<Box<dyn Signer>> {
        Err(object_store::Error::NotSupported {
            source: "S3 requests aren't signed with RSA".into(),
        })
    }
}

struct Hashing(Sha256, [u8; 32]);

impl DigestContext for Hashing {
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    fn finish(&mut self) -> object_store::Result<&[u8]> {
        self.1 = self.0.finalize_reset().into();
        Ok(&self.1)
    }
}

struct Signing(Hmac<Sha256>, [u8; 32]);

impl HmacContext for Signing {
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    fn finish(&mut self) -> object_store::Result<&[u8]> {
        self.1 = self.0.clone().finalize().into_bytes().into();
        Ok(&self.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_never_too_small_and_there_are_never_too_many() {
        for len in [
            PART + 1,
            9_000 * PART,
            9_000 * PART + 1,
            1 << 40,
            5 * (1 << 40),
        ] {
            let part = part_size(len) as u64;
            assert!(part >= PART, "{len}");
            assert!(len.div_ceil(part) <= 10_000, "{len}");
        }
    }

    #[test]
    fn it_hashes_and_signs_as_the_standards_say() {
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let mut d = Sha2.digest(DigestAlgorithm::Sha256).unwrap();
        d.update(b"a");
        d.update(b"bc");
        // FIPS 180-4, "abc".
        assert_eq!(
            hex(d.finish().unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut h = Sha2.hmac(DigestAlgorithm::Sha256, b"Jefe").unwrap();
        h.update(b"what do ya want ");
        h.update(b"for nothing?");
        // RFC 4231, test case 2.
        assert_eq!(
            hex(h.finish().unwrap()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn a_name_is_random_and_nothing_else_parses() {
        let (a, b) = (Name::generate(), Name::generate());
        assert_ne!(a, b);
        assert_eq!(Name::parse(a.as_str()).unwrap(), a);
        for bad in [
            "",
            "u/7/x.bin",
            "../../etc",
            &"A".repeat(32),
            &"a".repeat(33),
        ] {
            assert!(Name::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn no_secret_shows_in_debug() {
        let b = Bucket {
            endpoint: "https://s3.example".into(),
            region: "r".into(),
            bucket: "b".into(),
            key_id: "the-key-id".into(),
            key: "the-secret".into(),
            read_only: false,
            patience: PATIENCE,
        };
        let shown = format!(
            "{b:?} {:?} {:?}",
            Remote::new(&b),
            ObjectKey::from_bytes([7; 32])
        );
        assert!(
            !shown.contains("the-secret") && !shown.contains("7, 7"),
            "{shown}"
        );
    }
}
