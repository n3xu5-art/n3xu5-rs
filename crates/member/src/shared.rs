//! Folders that several members share (`docs/design/GROUPS.md`). Each has a key of its own, and the
//! server has it only locked to each member. This side reads: what is in them, and the files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::drive::{MOST, SEAL};
use crate::parts::saved_name;
use crate::{Drive, File, Folder, Progress, Result, Unlocked, b64_decode, fail, write_new_file};

/// One shared folder. Its keys stay behind [`Unlocked`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub id: i64,
    /// `None` when the name doesn't open.
    pub name: Option<String>,
    /// The member made it.
    pub owner: bool,
}

/// The keys of one, the newest first. A new one comes when somebody leaves, and what was there
/// before keeps the old one.
struct Keys(Vec<[u8; 32]>);

impl Keys {
    /// AES-GCM opens with the right key only, so the keys are tried in turn.
    fn open(&self, blob: &[u8]) -> Option<Vec<u8>> {
        let open = |k| n3xu5_client::open_blob(k, blob).ok();
        self.0.iter().find_map(open)
    }

    fn text(&self, sealed: &serde_json::Value) -> Option<String> {
        String::from_utf8(self.open(&b64_decode(sealed.as_str()?)?)?).ok()
    }
}

impl Unlocked {
    fn groups(&self) -> Result<Vec<(Share, Keys)>> {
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
                    raw.try_into().ok()
                };
                // The server lists them by version.
                let keys = Keys(wrapped.iter().rev().filter_map(open).collect());
                let share = Share {
                    id: g["id"].as_i64().unwrap_or_default(),
                    name: keys.text(&g["name_ct"]),
                    owner: g["role"] == "owner",
                };
                (share, keys)
            })
            .collect())
    }

    fn keys_of(&self, id: i64) -> Result<Keys> {
        let all = self.groups()?;
        let this = all.into_iter().find(|(s, _)| s.id == id);
        this.map(|(_, keys)| keys)
            .ok_or_else(|| fail("This folder is not shared with you now."))
    }

    /// The folders that others share with the member, and those that the member shares.
    pub fn shares(&self) -> Result<Vec<Share>> {
        Ok(self.groups()?.into_iter().map(|(share, _)| share).collect())
    }

    /// Everything in one, the trash too. Its space counts for nobody here.
    pub fn shared_drive(&self, id: i64) -> Result<Drive> {
        let keys = self.keys_of(id)?;
        let tree = self.member.get_json(&format!("/api/groups/{id}/tree"))?;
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

    /// Save a file of one as a new file in `dir`.
    pub fn save_shared(
        &self,
        id: i64,
        file: &File,
        dir: &Path,
        progress: &Arc<Progress>,
    ) -> Result<PathBuf> {
        let keys = self.keys_of(id)?;
        let path = format!("/api/groups/{id}/files/{}", file.id);
        let blob = self.sealed(&path, MOST, progress, |all| progress.at(0, all))?;
        let bytes = keys
            .open(&blob)
            .ok_or_else(|| fail("This file does not open with your keys."))?;
        write_new_file(dir, &saved_name(file), &bytes)
    }
}
