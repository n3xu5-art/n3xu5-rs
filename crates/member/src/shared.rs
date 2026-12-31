//! Folders that several members share (`docs/design/GROUPS.md`). Each has a key of its own, and the
//! server has it only locked to each member. This side reads and changes what is in them. Who can
//! open them is in `people.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;

use crate::drive::{MOST, SEAL};
use crate::parts::{WHOLE, cannot_read, name_of, saved_name};
use crate::{
    Drive, File, Folder, Going, Item, MemberError, Progress, Result, Unlocked, b64_decode, fail,
    write_new_file,
};

/// One shared folder. Its keys stay behind [`Unlocked`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub id: i64,
    /// `None` when the name doesn't open.
    pub name: Option<String>,
    /// The member made it.
    pub owner: bool,
}

/// The keys of one, each with its version, the newest first. A new one comes when somebody leaves,
/// and what was there before keeps the old one.
pub(crate) struct Keys(pub(crate) Vec<(i64, [u8; 32])>);

impl Keys {
    /// AES-GCM opens with the right key only, so the keys are tried in turn.
    fn open(&self, blob: &[u8]) -> Option<Vec<u8>> {
        let open = |(_, k): &(i64, [u8; 32])| n3xu5_client::open_blob(k, blob).ok();
        self.0.iter().find_map(open)
    }

    fn text(&self, sealed: &serde_json::Value) -> Option<String> {
        String::from_utf8(self.open(&b64_decode(sealed.as_str()?)?)?).ok()
    }
}

/// What the server answers when the key changed since this side asked for it.
const STALE: &str = "stale key_version";

/// One shared folder with its keys open, to read it and to change what is in it.
pub struct Shared<'a> {
    pub(crate) me: &'a Unlocked,
    pub(crate) id: i64,
    pub(crate) keys: Keys,
    /// The key that seals what is new.
    pub(crate) version: i64,
    /// The key was made here a moment ago, so no other key is right, whatever the server says.
    pub(crate) made_here: bool,
}

impl Unlocked {
    fn groups(&self) -> Result<Vec<(Share, Shared<'_>)>> {
        let list = self.member.get_json("/api/groups")?;
        let mine = self.mail_key()?;
        let groups = (list["groups"].as_array())
            .ok_or_else(|| fail("n3xu5 did not send the list of your shared files."))?;
        // The same list has the private boards.
        let shared = groups.iter().filter(|g| g["kind"] == "shared");
        Ok(shared
            .map(|g| {
                let wrapped = g["keys"].as_array().map_or(&[][..], Vec::as_slice);
                let open = |k: &serde_json::Value| {
                    let locked = k["wrapped"].as_str()?.as_bytes();
                    let raw = n3xu5_pgp::decrypt_binary(locked, &mine, "").ok()?;
                    Some((k["version"].as_i64()?, raw.try_into().ok()?))
                };
                // The server lists them by version.
                let keys = Keys(wrapped.iter().rev().filter_map(open).collect());
                let share = Share {
                    id: g["id"].as_i64().unwrap_or_default(),
                    name: keys.text(&g["name_ct"]),
                    owner: g["role"] == "owner",
                };
                let shared = Shared {
                    me: self,
                    id: share.id,
                    keys,
                    version: g["key_version"].as_i64().unwrap_or_default(),
                    made_here: false,
                };
                (share, shared)
            })
            .collect())
    }

    /// One of them, with the keys that it has now.
    pub fn share(&self, id: i64) -> Result<Shared<'_>> {
        let all = self.groups()?;
        let this = all.into_iter().find(|(s, _)| s.id == id);
        this.map(|(_, shared)| shared)
            .ok_or_else(|| fail("This folder is not shared with you now."))
    }

    /// The folders that others share with the member, and those that the member shares.
    pub fn shares(&self) -> Result<Vec<Share>> {
        Ok(self.groups()?.into_iter().map(|(share, _)| share).collect())
    }
}

impl Shared<'_> {
    fn at(&self, what: &str) -> String {
        format!("/api/groups/{}/{what}", self.id)
    }

    pub(crate) fn post(&self, what: &str, body: serde_json::Value) -> Result<serde_json::Value> {
        self.me.member.post_json(&self.at(what), body)
    }

    fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        let newest = self.keys.0.iter().find(|(v, _)| *v == self.version);
        let (_, key) = newest.ok_or_else(|| {
            fail("You do not have the newest key of this folder, so you cannot add to it.")
        })?;
        Ok(n3xu5_client::seal_blob(key, bytes)?)
    }

    pub(crate) fn seal_name(&self, name: &str) -> Result<String> {
        Ok(URL_SAFE_NO_PAD.encode(self.seal(name.as_bytes())?))
    }

    /// Do it, and one more time with the new key if somebody left in between.
    fn sealing<T>(&self, it: impl Fn(&Shared<'_>) -> Result<T>) -> Result<T> {
        match it(self) {
            Err(MemberError::Failed(why)) if why == STALE && !self.made_here => {
                it(&self.me.share(self.id)?)
            }
            other => other,
        }
    }

    /// Everything in it, the trash too. Its space counts for its owner.
    pub fn drive(&self) -> Result<Drive> {
        let tree = self.me.member.get_json(&self.at("tree"))?;
        let keys = &self.keys;
        let rows = |k: &str| {
            let rows = tree[k].as_array().cloned();
            rows.ok_or_else(|| fail("n3xu5 did not send the list of the files in this folder."))
        };
        Ok(Drive {
            folders: rows("folders")?
                .iter()
                .map(|f| Folder {
                    id: f["id"].as_i64().unwrap_or_default(),
                    parent: f["parent_id"].as_i64(),
                    name: keys.text(&f["name_ct"]),
                    trashed: !f["deleted_at"].is_null(),
                })
                .collect(),
            files: rows("files")?
                .iter()
                .map(|f| File {
                    id: f["id"].as_i64().unwrap_or_default(),
                    folder: f["folder_id"].as_i64(),
                    name: keys.text(&f["name_ct"]),
                    size: (f["size"].as_i64().unwrap_or_default() - SEAL).max(0),
                    uploaded_at: f["updated_at"].as_i64().unwrap_or_default(),
                    trashed: !f["deleted_at"].is_null(),
                    version: f["rev"].to_string(),
                    parts: None,
                })
                .collect(),
            ..Drive::default()
        })
    }

    pub fn new_folder(&self, name: &str, parent: Option<i64>) -> Result<i64> {
        let reply = self.sealing(|now| {
            let name = now.seal_name(name)?;
            let body = json!({ "name_ct": name, "key_version": now.version, "parent_id": parent });
            now.post("folders", body)
        })?;
        reply["id"]
            .as_i64()
            .ok_or_else(|| fail("n3xu5 did not say which folder it made"))
    }

    /// As [`Unlocked::make_folders`].
    pub fn make_folders(&self, root: &Path, parent: Option<i64>) -> Result<Going> {
        let there = || Ok(self.drive()?.folders);
        Going::make(root, parent, there, |name, parent| {
            self.new_folder(name, parent)
        })
    }

    pub fn rename(&self, item: Item, name: &str) -> Result<()> {
        let (kind, id) = item.parts();
        self.sealing(|now| {
            let name = now.seal_name(name)?;
            let body =
                json!({ "kind": kind, "id": id, "name_ct": name, "key_version": now.version });
            now.post("rename", body).map(drop)
        })
    }

    pub fn move_to(&self, item: Item, folder: Option<i64>) -> Result<()> {
        let (kind, id) = item.parts();
        let body = json!({ "kind": kind, "id": id, "folder_id": folder });
        self.post("move", body).map(drop)
    }

    /// Into the trash of this folder, where all its members see it.
    pub fn trash(&self, item: Item) -> Result<()> {
        let (kind, id) = item.parts();
        self.post("trash", json!({ "kind": kind, "id": id }))
            .map(drop)
    }

    pub fn restore(&self, item: Item) -> Result<()> {
        let (kind, id) = item.parts();
        self.post("restore", json!({ "kind": kind, "id": id }))
            .map(drop)
    }

    /// Delete something in the trash forever. The server says who may.
    pub fn purge(&self, item: Item) -> Result<()> {
        let (kind, id) = item.parts();
        match self.post("purge", json!({ "kind": kind, "id": id })) {
            Err(MemberError::Failed(why)) if why.starts_with("only the ") => {
                Err(fail(match item {
                    Item::Folder(_) => {
                        "Only the owner of the shared folder can delete a folder forever."
                    }
                    Item::File(_) => {
                        "Only the person who uploaded this file, or the owner of the shared folder, can delete it forever."
                    }
                }))
            }
            other => other.map(drop),
        }
    }

    /// Seal the file at `path`, its name too, and upload it into `folder`. The space counts for the
    /// owner, and so does the turn: while another member uploads, this one waits.
    pub fn send_path(
        &self,
        path: &Path,
        folder: Option<i64>,
        progress: &Arc<Progress>,
    ) -> Result<i64> {
        let cannot = |e| cannot_read(path, &e);
        if std::fs::metadata(path).map_err(cannot)?.len() > WHOLE {
            return Err(fail(
                "A file in a shared folder cannot be larger than 96 MB.",
            ));
        }
        let bytes = std::fs::read(path).map_err(cannot)?;
        self.send(name_of(path)?, &bytes, folder, progress)
    }

    pub(crate) fn send(
        &self,
        name: &str,
        bytes: &[u8],
        folder: Option<i64>,
        progress: &Arc<Progress>,
    ) -> Result<i64> {
        self.sealing(|now| {
            let body = now.seal(bytes)?;
            let (sealed, version) = (now.seal_name(name)?, now.version);
            let mut path = now.at(&format!("files?name={sealed}&key_version={version}"));
            if let Some(id) = folder {
                path.push_str(&format!("&folder={id}"));
            }
            // Not again when the connection broke: the file may be there.
            progress.keep_trying(|| {
                progress.at(0, body.len() as u64);
                match now.me.post_sealed(&path, body.clone(), progress) {
                    Err(MemberError::Busy(why)) => Err(MemberError::Busy(why)),
                    done => Ok(done),
                }
            })?
        })
    }

    /// Save a file of it as a new file in `dir`.
    pub fn save_into(&self, file: &File, dir: &Path, progress: &Arc<Progress>) -> Result<PathBuf> {
        let path = self.at(&format!("files/{}", file.id));
        let sealed = |all| progress.at(0, all);
        let blob = self.me.sealed(&path, MOST, progress, sealed)?;
        let bytes = self
            .keys
            .open(&blob)
            .ok_or_else(|| fail("This file does not open with your keys."))?;
        write_new_file(dir, &saved_name(file), &bytes)
    }
}
