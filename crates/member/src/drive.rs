//! The member's Drive: folders and files, their names and bodies sealed under the data key.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::parts::Parts;
use crate::sync::{cannot, is_litter};
use crate::{MemberError, Result, Unlocked, b64_decode, fail, host_of};

/// What sealing adds to a file: the IV before it and the tag after it.
pub(crate) const SEAL: i64 = 12 + 16;
/// More than any server takes in one piece, and still what a computer can hold.
pub(crate) const MOST: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Item {
    Folder(i64),
    File(i64),
}

impl Item {
    pub(crate) fn parts(self) -> (&'static str, i64) {
        match self {
            Item::Folder(id) => ("folder", id),
            Item::File(id) => ("file", id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: i64,
    /// The folder it's in; `None` is the top.
    pub parent: Option<i64>,
    /// `None` when the name doesn't open.
    pub name: Option<String>,
    pub trashed: bool,
}

/// What a folder of this computer holds, on its way to Drive.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Going {
    pub files: Vec<(PathBuf, Option<i64>)>,
    /// Things that can't go.
    pub left: usize,
}

impl Going {
    /// Make `root` and the folders in it, but not those that are `there` already.
    pub(crate) fn make(
        root: &Path,
        parent: Option<i64>,
        there: impl FnOnce() -> Result<Vec<Folder>>,
        new: impl Fn(&str, Option<i64>) -> Result<i64>,
    ) -> Result<Going> {
        let mut going = Going::default();
        // Each folder comes after the one it is in.
        let mut folders = vec![(root.to_path_buf(), 0)];
        let mut files = Vec::new();
        let mut at = 0;
        while let Some((folder, _)) = folders.get(at).cloned() {
            let entries = std::fs::read_dir(&folder).map_err(|e| cannot("read", &folder, &e))?;
            for entry in entries {
                let entry = entry.map_err(|e| cannot("read", &folder, &e))?;
                let kind = entry.file_type().map_err(|e| cannot("read", &folder, &e))?;
                let name = entry.file_name();
                match name.to_str() {
                    Some(name) if is_litter(name) => {}
                    Some(_) if kind.is_dir() => folders.push((entry.path(), at)),
                    Some(_) if kind.is_file() => files.push((entry.path(), at)),
                    _ => going.left += 1,
                }
            }
            at += 1;
        }
        let there = there()?;
        let mut ids: Vec<Option<i64>> = Vec::new();
        for (path, inside) in &folders {
            let name = (path.file_name().and_then(|n| n.to_str()))
                .ok_or_else(|| fail("The app cannot use the name of this folder."))?;
            let parent = ids.get(*inside).copied().unwrap_or(parent);
            let same =
                |f: &&Folder| !f.trashed && f.parent == parent && f.name.as_deref() == Some(name);
            ids.push(Some(match there.iter().find(same) {
                Some(f) => f.id,
                None => new(name, parent)?,
            }));
        }
        going.files = files
            .into_iter()
            .map(|(path, at)| (path, ids[at]))
            .collect();
        Ok(going)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub id: i64,
    pub folder: Option<i64>,
    pub name: Option<String>,
    /// Bytes, as the member knows the file.
    pub size: i64,
    pub uploaded_at: i64,
    pub trashed: bool,
    /// Another one after each change of what is in it.
    pub version: String,
    /// Kept in parts, as a folder with this `id`.
    pub parts: Option<Parts>,
}

impl File {
    /// What to rename, move or trash.
    pub fn item(&self) -> Item {
        match self.parts {
            Some(_) => Item::Folder(self.id),
            None => Item::File(self.id),
        }
    }
}

/// Everything in it, the trash too.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Drive {
    pub folders: Vec<Folder>,
    pub files: Vec<File>,
    pub used: i64,
    pub quota: i64,
}

/// How far a transfer has come, shared with whoever shows it, and the way to stop it.
#[derive(Debug, Default)]
pub struct Progress {
    pub(crate) done: AtomicU64,
    pub(crate) total: AtomicU64,
    pub(crate) waiting: AtomicBool,
    stop: AtomicBool,
}

impl Progress {
    /// Bytes moved, and bytes in all (0 while that isn't known).
    pub fn so_far(&self) -> (u64, u64) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    /// How far something is that this crate does not move.
    pub fn at(&self, done: u64, total: u64) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Counts what is read through it, and breaks off when asked to stop.
struct Counted<R> {
    inner: R,
    progress: std::sync::Arc<Progress>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.progress.stopped() {
            return Err(std::io::Error::other("stopped"));
        }
        let n = self.inner.read(buf)?;
        self.progress.done.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

pub(crate) const STOPPED: &str = "You stopped it.";

impl Unlocked {
    fn seal_name(&self, name: &str) -> Result<String> {
        Ok(URL_SAFE_NO_PAD.encode(n3xu5_client::seal_blob(&self.udk, name.as_bytes())?))
    }

    fn open_name(&self, sealed: &serde_json::Value) -> Option<String> {
        let plain = n3xu5_client::open_blob(&self.udk, &b64_decode(sealed.as_str()?)?).ok()?;
        String::from_utf8(plain).ok()
    }

    pub fn drive(&self) -> Result<Drive> {
        let mut drive = self.rows()?;
        crate::parts::gather(&mut drive);
        Ok(drive)
    }

    /// Every folder and file as the server has them, with each part of a large file.
    pub(crate) fn rows(&self) -> Result<Drive> {
        let list = self.member.get_json("/api/drive/list")?;
        // An answer without them isn't an empty Drive.
        let rows = |k: &str| {
            let rows = list[k].as_array().cloned();
            rows.ok_or_else(|| fail("n3xu5 did not send the list of your files."))
        };
        Ok(Drive {
            folders: rows("folders")?
                .iter()
                .map(|f| Folder {
                    id: f["id"].as_i64().unwrap_or_default(),
                    parent: f["parent_id"].as_i64(),
                    name: self.open_name(&f["name_ct"]),
                    trashed: !f["deleted_at"].is_null(),
                })
                .collect(),
            files: rows("files")?
                .iter()
                .map(|f| File {
                    id: f["id"].as_i64().unwrap_or_default(),
                    folder: f["folder_id"].as_i64(),
                    name: self.open_name(&f["name_ct"]),
                    size: (f["size"].as_i64().unwrap_or_default() - SEAL).max(0),
                    uploaded_at: f["uploaded_at"].as_i64().unwrap_or_default(),
                    trashed: !f["deleted_at"].is_null(),
                    version: f["version"].as_str().unwrap_or_default().to_string(),
                    parts: None,
                })
                .collect(),
            used: list["used"].as_i64().unwrap_or_default(),
            quota: list["quota"].as_i64().unwrap_or_default(),
        })
    }

    pub fn new_folder(&self, name: &str, parent: Option<i64>) -> Result<i64> {
        let reply = self.member.post_json(
            "/api/drive/folders",
            serde_json::json!({ "name_ct": self.seal_name(name)?, "parent_id": parent }),
        )?;
        reply["id"]
            .as_i64()
            .ok_or_else(|| fail("n3xu5 did not say which folder it made"))
    }

    /// Make a folder of this computer in Drive, with the folders in it: what is there with the same
    /// name is used. Gives each file with the folder it goes to, and how many things can't go: links,
    /// and names that are no text. Nothing is made if a part can't be read.
    pub fn make_folders(&self, root: &Path, parent: Option<i64>) -> Result<Going> {
        let there = || Ok(self.drive()?.folders);
        Going::make(root, parent, there, |name, parent| {
            self.new_folder(name, parent)
        })
    }

    pub fn rename(&self, item: Item, name: &str) -> Result<()> {
        let (kind, id) = item.parts();
        let body = serde_json::json!({ "kind": kind, "id": id, "name_ct": self.seal_name(name)? });
        self.member.post_json("/api/drive/rename", body).map(drop)
    }

    pub fn move_to(&self, item: Item, folder: Option<i64>) -> Result<()> {
        let (kind, id) = item.parts();
        let body = serde_json::json!({ "kind": kind, "id": id, "folder_id": folder });
        self.member.post_json("/api/drive/move", body).map(drop)
    }

    /// Into the trash, where it stays 30 days. A folder takes what's in it along.
    pub fn trash(&self, item: Item) -> Result<()> {
        if let Item::Folder(id) = item {
            self.empty_of_others(id)?;
        }
        let path = match item {
            Item::Folder(_) => "/api/drive/trash",
            Item::File(_) => "/api/files/del",
        };
        let body = serde_json::json!({ "id": item.parts().1 });
        self.member.post_json(path, body).map(drop)
    }

    pub fn restore(&self, item: Item) -> Result<()> {
        let (kind, id) = item.parts();
        let body = serde_json::json!({ "kind": kind, "id": id });
        self.member.post_json("/api/drive/restore", body).map(drop)
    }

    /// Delete something in the trash forever: a folder with everything in it.
    pub fn purge(&self, item: Item) -> Result<()> {
        let (kind, id) = item.parts();
        let path = match item {
            Item::Folder(_) => "/api/drive/purge",
            Item::File(_) => "/api/files/purge",
        };
        let body = serde_json::json!({ "kind": kind, "id": id });
        self.member.post_json(path, body).map(drop)
    }

    pub fn empty_trash(&self) -> Result<()> {
        let all = serde_json::json!({ "all": true });
        self.member.post_json("/api/files/purge", all).map(drop)
    }

    /// Download a file and open it.
    pub fn download(&self, id: i64, progress: &std::sync::Arc<Progress>) -> Result<Vec<u8>> {
        self.fetch_with(id, b"", MOST, progress, |length| {
            progress.total.store(length, Ordering::Relaxed);
        })
    }

    /// The same, for one part of what `progress` counts.
    pub(crate) fn fetch(
        &self,
        id: i64,
        what: &[u8],
        most: u64,
        progress: &std::sync::Arc<Progress>,
    ) -> Result<Vec<u8>> {
        self.fetch_with(id, what, most, progress, |_| {})
    }

    fn fetch_with(
        &self,
        id: i64,
        what: &[u8],
        most: u64,
        progress: &std::sync::Arc<Progress>,
        length: impl FnOnce(u64),
    ) -> Result<Vec<u8>> {
        let blob = self.sealed(&format!("/api/files/dl?id={id}"), most, progress, length)?;
        Ok(n3xu5_client::open_as(&self.udk, what, &blob)?)
    }

    /// The bytes at `path` as the server has them, at most `most` when they are open.
    pub(crate) fn sealed(
        &self,
        path: &str,
        most: u64,
        progress: &std::sync::Arc<Progress>,
        length: impl FnOnce(u64),
    ) -> Result<Vec<u8>> {
        let member = &self.member;
        let response = member.send(path, member.http.get(member.url(path)))?;
        length(response.content_length().unwrap_or(0));
        let mut blob = Vec::new();
        let most = most.saturating_add(SEAL.cast_unsigned());
        Counted {
            inner: response,
            progress: progress.clone(),
        }
        .take(most.saturating_add(1))
        .read_to_end(&mut blob)
        .map_err(|_| self.broke(progress))?;
        if blob.len() as u64 > most {
            return Err(fail("n3xu5 sent more than the file has."));
        }
        Ok(blob)
    }

    /// Seal a file, its name too, and upload it into `folder`. The server only sees sealed bytes.
    pub fn upload(
        &self,
        name: &str,
        bytes: &[u8],
        folder: Option<i64>,
        progress: &std::sync::Arc<Progress>,
    ) -> Result<i64> {
        let length = (bytes.len() as i64 + SEAL) as u64;
        progress.total.store(length, Ordering::Relaxed);
        self.send_file(name, b"", bytes, folder, progress)
    }

    pub(crate) fn send_file(
        &self,
        name: &str,
        what: &[u8],
        bytes: &[u8],
        folder: Option<i64>,
        progress: &std::sync::Arc<Progress>,
    ) -> Result<i64> {
        let mut path = format!("/api/files?name={}", self.seal_name(name)?);
        if let Some(id) = folder {
            path.push_str(&format!("&folder={id}"));
        }
        let body = n3xu5_client::seal_as(&self.udk, what, bytes)?;
        self.post_sealed(&path, body, progress)
    }

    /// Send sealed bytes to `path`, one upload at a time. Gives the number of the new file.
    pub(crate) fn post_sealed(
        &self,
        path: &str,
        body: Vec<u8>,
        progress: &std::sync::Arc<Progress>,
    ) -> Result<i64> {
        let length = body.len() as u64;
        let member = &self.member;
        let request = member
            .http
            .post(member.url(path))
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(reqwest::blocking::Body::sized(
                Counted {
                    inner: Cursor::new(body),
                    progress: progress.clone(),
                },
                length,
            ));
        let _turn = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
        let reply = match member.send(path, request) {
            Err(_) if progress.stopped() => return Err(fail(STOPPED)),
            other => crate::json_of(other?, "/api/files")?,
        };
        reply["id"]
            .as_i64()
            .ok_or_else(|| fail("n3xu5 did not say that it kept the file"))
    }

    fn broke(&self, progress: &Progress) -> MemberError {
        if progress.stopped() {
            fail(STOPPED)
        } else {
            MemberError::Offline(host_of(&self.member.eps.site).to_string())
        }
    }
}
