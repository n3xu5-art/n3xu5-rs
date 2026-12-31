//! Who can open a shared folder (`docs/design/GROUPS.md`). To share, to add people and to take them
//! out makes keys for them: that is all here, and nowhere else in the app.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use n3xu5_pgp::{Cert, Format, Payload};
use serde_json::json;

use crate::parts::WHOLE;
use crate::shared::Keys;
use crate::{File, Item, MemberError, Progress, Result, Shared, Unlocked, fail};

/// Somebody who can open a shared folder, or soon can.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: i64,
    pub handle: String,
    pub owner: bool,
    /// Of their public key, read from the key itself: the server's word for it proves nothing.
    /// `None` when they have no key that can be read.
    pub fingerprint: Option<String>,
    /// The key itself, armored.
    pub key: String,
}

impl Person {
    fn read(row: &serde_json::Value) -> Option<Person> {
        let key = row["data_pubkey"].as_str().unwrap_or_default().to_string();
        Some(Person {
            id: row["user_id"].as_i64()?,
            handle: row["handle"].as_str()?.to_string(),
            owner: row["role"] == "owner",
            fingerprint: Cert::from_armored(&key).ok().map(|c| c.fingerprint()),
            key,
        })
    }

    /// The key of a folder, locked so that only this person opens it.
    fn lock(&self, raw: &[u8; 32]) -> Result<String> {
        let cert = Cert::from_armored(&self.key)
            .map_err(|_| fail(format!("The key of {} cannot be read.", self.handle)))?;
        lock_to(&cert, raw)
    }
}

fn new_key() -> Result<[u8; 32]> {
    let mut raw = [0; 32];
    getrandom::getrandom(&mut raw).map_err(|_| fail("This computer gave no random numbers."))?;
    Ok(raw)
}

fn lock_to(cert: &Cert, raw: &[u8; 32]) -> Result<String> {
    let now = jiff::Timestamp::now().as_second();
    let locked = n3xu5_pgp::encrypt(&[cert], Payload::Binary(raw), Format::Armored, now);
    let locked = locked.ok().and_then(|l| String::from_utf8(l).ok());
    locked.ok_or_else(|| fail("The app cannot lock the key of this folder for somebody."))
}

/// What a share did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedNow {
    pub id: i64,
    /// The original is in the trash.
    pub trashed: bool,
}

impl Unlocked {
    /// Members by their names: all of them, or the first one that is not there.
    pub fn find_people(&self, handles: &[String]) -> Result<Vec<Person>> {
        let find = |handle: &String| {
            let nobody = || {
                fail(format!(
                    "The app cannot find {handle}. They need an account, and they must open mail or drive one time."
                ))
            };
            let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
            if !handle.chars().all(plain) {
                return Err(nobody());
            }
            let path = format!("/api/groups/pubkey?handle={handle}");
            let row = match self.member.get_json(&path) {
                Err(MemberError::Failed(_)) => return Err(nobody()),
                other => other?,
            };
            let same = |p: &Person| p.handle.eq_ignore_ascii_case(handle);
            Person::read(&row)
                .filter(|p| same(p) && p.fingerprint.is_some())
                .ok_or_else(nobody)
        };
        handles.iter().map(find).collect()
    }

    /// Move a file or a folder into a new shared folder that these people can open. The original
    /// goes to the trash only when all of it is there; before that, a problem leaves it as it was.
    pub fn share_item(
        &self,
        item: Item,
        people: &[Person],
        progress: &Arc<Progress>,
    ) -> Result<SharedNow> {
        let others = || people.iter().filter(|p| p.id != self.member.id);
        if others().next().is_none() {
            return Err(fail("Add a person other than yourself."));
        }
        let (name, folders, files) = self.inside(item)?;
        let raw = new_key()?;
        // Her own key comes from this computer, not from the server.
        let mine = lock_to(&self.mail_key()?.public(), &raw)?;
        let sealed = URL_SAFE_NO_PAD.encode(n3xu5_client::seal_blob(&raw, name.as_bytes())?);
        let body = json!({ "kind": "shared", "name_ct": sealed, "wrapped": mine });
        let reply = self.member.post_json("/api/groups", body)?;
        let id =
            (reply["id"].as_i64()).ok_or_else(|| fail("n3xu5 did not say which folder it made"))?;
        let fill = || {
            // Not with a key that comes back from the server: nothing shows who made that one.
            let shared = Shared {
                me: self,
                id,
                keys: Keys(vec![(1, raw)]),
                version: 1,
                made_here: true,
            };
            others().try_for_each(|p| shared.add(p))?;
            // Each folder comes after the one it is in.
            let mut there = BTreeMap::new();
            for (folder, parent, name) in &folders {
                let parent = parent.and_then(|p| there.get(&p).copied());
                there.insert(*folder, shared.new_folder(name, parent)?);
            }
            for file in &files {
                progress.at(0, 0);
                let bytes = self.download(file.id, progress)?;
                let folder = file.folder.and_then(|f| there.get(&f).copied());
                let name = file.name.as_deref().unwrap_or_default();
                shared.send(name, &bytes, folder, progress)?;
            }
            Ok(())
        };
        if let Err(why) = fill() {
            let gone = self.share(id).and_then(|s| s.delete()).is_ok();
            return Err(match why {
                MemberError::SignedOut => why,
                _ if gone => fail(format!("It is not shared, and nothing changed. {why}")),
                _ => fail(format!(
                    "It is not shared. Your own files did not change, but a new shared folder with a part of it is there. Delete that folder. {why}"
                )),
            });
        }
        let trashed = self.trash(item).is_ok();
        Ok(SharedNow { id, trashed })
    }

    /// The name of something in Drive, the folders below it and the files in all of them.
    #[allow(clippy::type_complexity)]
    fn inside(&self, item: Item) -> Result<(String, Vec<(i64, Option<i64>, String)>, Vec<File>)> {
        let drive = self.drive()?;
        let not_there = || fail("It is not in your files now.");
        let unreadable = || fail("A name in it does not open, so the app cannot share it.");
        let mut files: Vec<File> = drive.files.into_iter().filter(|f| !f.trashed).collect();
        let mut below = Vec::new();
        let name = if let Some(at) = files.iter().position(|f| f.item() == item) {
            files = vec![files.swap_remove(at)];
            files[0].name.clone()
        } else {
            let Item::Folder(top) = item else {
                return Err(not_there());
            };
            let mut folders = drive.folders.iter().filter(|f| !f.trashed);
            let this = folders.find(|f| f.id == top).ok_or_else(not_there)?;
            let mut inside = vec![top];
            let mut at = 0;
            while let Some(&parent) = inside.get(at) {
                for f in &drive.folders {
                    if f.parent == Some(parent) && !f.trashed && !inside.contains(&f.id) {
                        inside.push(f.id);
                        let name = f.name.clone().ok_or_else(unreadable)?;
                        below.push((f.id, f.parent, name));
                    }
                }
                at += 1;
            }
            files.retain(|f| f.folder.is_some_and(|p| inside.contains(&p)));
            this.name.clone()
        };
        if files.iter().any(|f| f.name.is_none()) {
            return Err(unreadable());
        }
        if (files.iter()).any(|f| f.parts.is_some() || f.size.unsigned_abs() > WHOLE) {
            return Err(fail(
                "A file in a shared folder cannot be larger than 96 MB, so the app cannot share this.",
            ));
        }
        Ok((name.ok_or_else(unreadable)?, below, files))
    }
}

impl Shared<'_> {
    /// Everybody who can open it.
    pub fn people(&self) -> Result<Vec<Person>> {
        let group = self
            .me
            .member
            .get_json(&format!("/api/groups/{}", self.id))?;
        let rows = group["members"].as_array();
        let people: Option<_> = rows.map(|r| r.iter().filter_map(Person::read).collect());
        people.ok_or_else(|| fail("n3xu5 did not send the list of the people."))
    }

    /// Let somebody in. They get each key, so they can also read what is there already.
    pub fn add(&self, person: &Person) -> Result<()> {
        let lock = |(version, raw): &(i64, [u8; 32])| {
            Ok(json!({ "version": version, "wrapped": person.lock(raw)? }))
        };
        let keys: Vec<_> = self.keys.0.iter().map(lock).collect::<Result<_>>()?;
        let body = json!({ "user_id": person.id, "keys": keys });
        self.post("members", body).map(drop)
    }

    /// Take somebody out. The people who stay get a new key for what comes next, but only those in
    /// `seen`, with the same keys: nobody gets in here without a look.
    pub fn remove(&self, who: i64, seen: &[Person]) -> Result<()> {
        let mut stay = self.people()?;
        stay.retain(|p| p.id != who);
        if !stay.iter().all(|p| seen.contains(p)) {
            return Err(fail(
                "The people in this folder are different now. Look at the list again.",
            ));
        }
        let raw = new_key()?;
        let lock = |p: &Person| Ok(json!({ "user_id": p.id, "wrapped": p.lock(&raw)? }));
        let rekey: Vec<_> = stay.iter().map(lock).collect::<Result<_>>()?;
        let body = json!({ "user_id": who, "rekey": rekey });
        self.post("members/remove", body).map(drop)
    }

    /// Give the shared folder a new name, for everybody in it.
    pub fn call_it(&self, name: &str) -> Result<()> {
        let body = json!({ "name_ct": self.seal_name(name)?, "name_version": self.version });
        self.post("name", body).map(drop)
    }

    pub fn leave(&self) -> Result<()> {
        self.post("leave", json!({})).map(drop)
    }

    /// Delete it with everything in it, for everybody. There is no trash for this.
    pub fn delete(&self) -> Result<()> {
        self.post("delete", json!({})).map(drop)
    }
}
