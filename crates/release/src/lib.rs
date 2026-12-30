//! The signed list of n3xu5's own files (`docs/design/SWARM.md` §13, S-1): which version is the newest, and the hash of
//! each piece of each file. `packaging/repo/list.sh` writes it, and
//! `publish.sh` signs it with the key of the packages.
//!
//! All that comes from the network is hostile until [`Trust::read`] says yes: the list from a bad server, and each piece
//! from anywhere.

mod site;

use std::fs::File as Disk;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;

use n3xu5_pgp::Cert;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub use site::{SITE, Site};

/// A piece of a file. The last one can be shorter.
pub const PIECE: u64 = 1024 * 1024;
/// More than a list can need, and little enough to read into memory.
const LIST_MAX: usize = 1024 * 1024;
/// To read a signed text takes a time that grows with the square of its lines, and ours has fewer than 100.
const LINES_MAX: usize = 1000;
const FILES_MAX: usize = 64;
const FILE_MAX: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Trouble {
    #[error(
        "The list of n3xu5's files has no good signature. Do not trust the connection that you use now."
    )]
    Signature,
    #[error("The list of n3xu5's files is older than the one that this computer saw before.")]
    Older,
    #[error(
        "The list of n3xu5's files is too old, so a new version can be missing. Look at n3xu5's website, and check the clock of this computer."
    )]
    Late,
    #[error("The list of n3xu5's files is not complete.")]
    Broken,
    #[error("A part of the file was changed on its way.")]
    Changed,
    #[error("You stopped it.")]
    Stopped,
    #[error("{0}")]
    Failed(String),
}

pub type Result<T> = std::result::Result<T, Trouble>;

fn failed(e: impl std::fmt::Display) -> Trouble {
    Trouble::Failed(e.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// The SHA-256 of each piece of [`PIECE`] bytes.
    pub pieces: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct List {
    /// It only goes up.
    pub number: u64,
    /// After this second, the list is too old to believe.
    pub until: i64,
    /// Of all files in the list, for example `2027.1.6`.
    pub version: String,
    /// The two public keys that can sign the next list: the one in use, and the spare.
    pub keys: [String; 2],
    pub files: Vec<File>,
}

/// What this computer believes: the two keys, and the number of the newest list that it saw. The app keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trust {
    pub number: u64,
    pub keys: [String; 2],
    /// The end date of the newest list that it saw, or 0.
    pub until: i64,
    /// The keys that were in the app when it began to trust. A new app can have others, and then they count.
    pub built: [String; 2],
}

impl Default for Trust {
    fn default() -> Trust {
        let keys = [
            include_str!("../../../packaging/repo/keys/stable/1.asc").to_string(),
            include_str!("../../../packaging/repo/keys/stable/2.asc").to_string(),
        ];
        Trust {
            number: 0,
            until: 0,
            built: prints(&keys).unwrap_or_default(),
            keys,
        }
    }
}

impl Trust {
    /// What the app kept, as JSON. Without it, or after an update of the app that brought other keys, it starts again.
    pub fn kept(json: Option<&[u8]>) -> Trust {
        let new = Trust::default();
        json.and_then(|j| serde_json::from_slice::<Trust>(j).ok())
            .filter(|t| t.built == new.built)
            .unwrap_or(new)
    }

    /// No good list came since the end date of the last one: somebody can hide the new versions.
    pub fn is_late(&self, now: i64) -> bool {
        self.until != 0 && self.until < now
    }

    /// The list, if a key that we trust signed it and it is not older than the last one, and what to trust from now on.
    ///
    /// Only the spare key can name new keys. Such a list also starts the number again: a thief of the first key could
    /// have signed one with a very high number, and then this computer would refuse each good list.
    pub fn read(&self, signed: &str, now: i64) -> Result<(List, Trust)> {
        if signed.len() > LIST_MAX || signed.lines().count() > LINES_MAX {
            return Err(Trouble::Broken);
        }
        let (signer, text) = (0..2)
            .find_map(|i| {
                let cert = Cert::from_armored(&self.keys[i]).ok()?;
                Some((i, cert.verify_clearsigned(signed, now).ok()?.text))
            })
            .ok_or(Trouble::Signature)?;
        let list: List = serde_json::from_str(&text).map_err(|_| Trouble::Broken)?;
        let (have, new) = (prints(&self.keys)?, prints(&list.keys)?);
        // The same keys stay as we have them. A thief of the first key could give the spare without a part that it needs.
        let mut keys = self.keys.clone();
        if have != new {
            let signs = |k: &String| Cert::from_armored(k).is_ok_and(|c| c.can_sign(now));
            if signer != 1 || new[0] == new[1] || !list.keys.iter().all(signs) {
                return Err(Trouble::Signature);
            }
            keys.clone_from(&list.keys);
        } else if list.number < self.number {
            return Err(Trouble::Older);
        }
        if list.is_late(now) {
            return Err(Trouble::Late);
        }
        if !list.whole() {
            return Err(Trouble::Broken);
        }
        let trust = Trust {
            number: list.number,
            until: list.until,
            keys,
            built: self.built.clone(),
        };
        Ok((list, trust))
    }
}

fn prints(keys: &[String; 2]) -> Result<[String; 2]> {
    let print = |k: &String| Cert::from_armored(k).map(|c| c.fingerprint());
    match (print(&keys[0]), print(&keys[1])) {
        (Ok(a), Ok(b)) => Ok([a, b]),
        _ => Err(Trouble::Broken),
    }
}

impl List {
    pub fn is_late(&self, now: i64) -> bool {
        self.until < now
    }

    pub fn file(&self, name: &str) -> Option<&File> {
        self.files.iter().find(|f| f.name == name)
    }

    /// Whether this list has a newer version than `version`. One that is not a version, as in a build from source, is
    /// never older.
    pub fn is_newer_than(&self, version: &str) -> bool {
        match (parts(&self.version), parts(version)) {
            (Some(new), Some(have)) => new > have,
            _ => false,
        }
    }

    fn whole(&self) -> bool {
        let mut names: Vec<_> = self.files.iter().map(|f| &f.name).collect();
        names.sort();
        names.dedup();
        parts(&self.version).is_some()
            && names.len() == self.files.len()
            && self.files.len() <= FILES_MAX
            && self.files.iter().all(File::whole)
    }
}

/// `2027.1.6` as numbers.
fn parts(version: &str) -> Option<Vec<u32>> {
    version
        .split('.')
        .map(|n| {
            let digits = n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| n.parse().ok()).flatten()
        })
        .collect()
}

fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl File {
    fn whole(&self) -> bool {
        // The name becomes a path and a part of an address.
        self.name.starts_with("n3xu5")
            && self.name.len() <= 100
            && !self.name.contains("..")
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && (1..=FILE_MAX).contains(&self.size)
            && is_hash(&self.sha256)
            && self.pieces.len() as u64 == self.size.div_ceil(PIECE)
            && self.pieces.iter().all(|p| is_hash(p))
    }

    /// Where piece `i` starts, and how long it is.
    pub fn span(&self, i: usize) -> Option<(u64, usize)> {
        let start = (i < self.pieces.len()).then_some(i as u64 * PIECE)?;
        usize::try_from(PIECE.min(self.size - start))
            .ok()
            .map(|len| (start, len))
    }

    pub fn is_piece(&self, i: usize, bytes: &[u8]) -> bool {
        self.span(i).is_some_and(|(_, len)| len == bytes.len())
            && hex(&Sha256::digest(bytes)) == self.pieces[i]
    }

    /// Whether the file at `path` is this one.
    pub fn is_at(&self, path: &Path) -> bool {
        let read = || -> std::io::Result<bool> {
            let mut disk = Disk::open(path)?;
            if disk.metadata()?.len() != self.size {
                return Ok(false);
            }
            let (mut hash, mut buf) = (Sha256::new(), vec![0; 64 * 1024]);
            loop {
                match disk.read(&mut buf)? {
                    0 => return Ok(hex(&hash.finalize()) == self.sha256),
                    n => hash.update(&buf[..n]),
                }
            }
        };
        read().unwrap_or(false)
    }

    /// Put the file at `to`, from pieces that come in any order. Each one is examined, and then the full file. `to`
    /// exists only when all is good. `next` gives a piece, and `None` when there are no more.
    pub fn assemble(
        &self,
        to: &Path,
        mut next: impl FnMut() -> Result<Option<(usize, Vec<u8>)>>,
    ) -> Result<()> {
        let mut part = to.as_os_str().to_owned();
        part.push(".part");
        let part = Path::new(&part);
        let done = (|| {
            let mut disk = Disk::create(part).map_err(failed)?;
            while let Some((i, bytes)) = next()? {
                let (start, _) = self.span(i).ok_or(Trouble::Changed)?;
                if !self.is_piece(i, &bytes) {
                    return Err(Trouble::Changed);
                }
                disk.seek(SeekFrom::Start(start)).map_err(failed)?;
                disk.write_all(&bytes).map_err(failed)?;
            }
            disk.sync_all().map_err(failed)?;
            drop(disk);
            if !self.is_at(part) {
                return Err(Trouble::Changed);
            }
            std::fs::rename(part, to).map_err(failed)
        })();
        if done.is_err() {
            let _ = std::fs::remove_file(part);
        }
        done
    }
}
