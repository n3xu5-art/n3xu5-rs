//! Files too large to seal in one piece: a folder of parts and a list (docs/design/DESKTOP.md §4).
//!
//! Each part is an ordinary sealed file, so the server and the seal are what they were. The list,
//! sealed too, has the SHA-256 of every part in order: a part that is changed, moved, repeated or
//! missing doesn't open as this file. The list goes up last, so a file without one isn't finished,
//! and the parts that are there say where to continue.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::drive::{Drive, File, Item, Progress};
use crate::{MemberError, Result, Unlocked, fail, safe_file_name, write_new_file};

/// How much of a file one part holds: a part has to fit in memory, and under the server's limit.
pub const PART: u64 = 64 * 1024 * 1024;

/// The largest file that goes up in one piece. A browser can open those too.
pub const WHOLE: u64 = 96 * 1024 * 1024;

/// What each piece is sealed as, so that the server can't give a part as a full file.
const SEALED_PART: &[u8] = b"n3xu5 file part v1";
const LIST: &[u8] = b"n3xu5 file list v1";
/// The hashes of 60 TB.
const MOST_LIST: u64 = 64 * 1024 * 1024;

/// By place, from 1, and SHA-256: the file that holds the part.
type Kept = BTreeMap<(u64, String), i64>;

/// A file kept in parts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parts {
    /// The list, once every part is there.
    list: Option<i64>,
    parts: Kept,
}

impl Parts {
    pub fn finished(&self) -> bool {
        self.list.is_some()
    }
}

/// Read in the browser too, which shows the folder and doesn't know the format yet.
fn list_name(size: u64) -> String {
    format!("One large file, {size} bytes. Open it with the n3xu5 desktop app.json")
}

fn listed_size(name: &str) -> Option<u64> {
    let (size, _) = name.strip_prefix("One large file, ")?.split_once(' ')?;
    let size = size.parse().ok()?;
    (name == list_name(size)).then_some(size)
}

fn part_name(n: u64, of: u64, sha: &str) -> String {
    format!("part {n:05} of {of:05} {sha}")
}

fn part_of(name: &str) -> Option<(u64, String)> {
    let words: Vec<&str> = name.split(' ').collect();
    let ["part", n, "of", of, sha] = words[..] else {
        return None;
    };
    let (n, of) = (n.parse().ok()?, of.parse().ok()?);
    (n > 0 && sha.len() == 64 && name == part_name(n, of, sha)).then(|| (n, sha.to_string()))
}

impl Parts {
    /// Those among the files of one folder. Of two lists the older counts, on every computer.
    fn among<'a>(files: impl Iterator<Item = &'a File>) -> (Parts, Option<u64>) {
        let (mut parts, mut size) = (Parts::default(), None);
        for f in files {
            let name = f.name.as_deref().unwrap_or_default();
            if let Some(part) = part_of(name) {
                parts.parts.insert(part, f.id);
            } else if let Some(whole) = listed_size(name)
                && parts.list.is_none_or(|id| f.id < id)
            {
                (parts.list, size) = (Some(f.id), Some(whole));
            }
        }
        (parts, size)
    }
}

fn is_ours(f: &File) -> bool {
    let name = f.name.as_deref().unwrap_or_default();
    part_of(name).is_some() || listed_size(name).is_some()
}

/// Show each folder of parts as the one file it is. What else somebody put into it shows beside it.
pub(crate) fn gather(drive: &mut Drive) {
    let mut inside: BTreeMap<Option<i64>, Vec<&File>> = BTreeMap::new();
    for f in &drive.files {
        inside.entry(f.folder).or_default().push(f);
    }
    let mut big = BTreeMap::new();
    for folder in &drive.folders {
        let files = inside.get(&Some(folder.id)).into_iter().flatten().copied();
        let here: Vec<&File> = files.filter(|f| f.trashed == folder.trashed).collect();
        let (parts, size) = Parts::among(here.iter().copied());
        if parts.parts.is_empty() {
            continue;
        }
        let have = here.iter().filter(|f| is_ours(f)).map(|f| f.size).sum();
        let file = File {
            id: folder.id,
            folder: folder.parent,
            name: folder.name.clone(),
            size: size.and_then(|s| i64::try_from(s).ok()).unwrap_or(have),
            uploaded_at: here.iter().map(|f| f.uploaded_at).max().unwrap_or(0),
            trashed: folder.trashed,
            version: parts.list.map(|id| id.to_string()).unwrap_or_default(),
            parts: Some(parts),
        };
        big.insert(folder.id, file);
    }
    // Out of a folder of parts, and of the ones that it is in.
    let beside = |mut at: Option<i64>| {
        let mut out = None;
        for _ in 0..=big.len() {
            let Some(b) = at.and_then(|id| big.get(&id)) else {
                break;
            };
            at = b.folder;
            out = Some(at);
        }
        out
    };
    drive
        .files
        .retain(|f| beside(f.folder).is_none() || !is_ours(f));
    drive.folders.retain(|f| !big.contains_key(&f.id));
    for f in &mut drive.files {
        f.folder = beside(f.folder).unwrap_or(f.folder);
    }
    for f in &mut drive.folders {
        f.parent = beside(f.parent).unwrap_or(f.parent);
    }
    let moved: Vec<File> = big
        .values()
        .map(|b| File {
            folder: beside(b.folder).unwrap_or(b.folder),
            ..b.clone()
        })
        .collect();
    drive.files.extend(moved);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// What the list says.
#[derive(Debug, PartialEq, Eq)]
struct List {
    size: u64,
    part: u64,
    sha256: Vec<String>,
}

impl List {
    fn write(&self) -> String {
        serde_json::json!({ "v": 1, "size": self.size, "part": self.part, "sha256": self.sha256 })
            .to_string()
    }

    fn read(json: &[u8]) -> Result<List> {
        let v: serde_json::Value = serde_json::from_slice(json).unwrap_or_default();
        if v["v"].as_u64().is_some_and(|v| v > 1) {
            return Err(fail(
                "A newer n3xu5 app sent this file. Update this app to open it.",
            ));
        }
        let list = List {
            size: v["size"].as_u64().unwrap_or(0),
            part: v["part"].as_u64().unwrap_or(0),
            sha256: v["sha256"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| s.as_str().unwrap_or_default().to_string())
                .collect(),
        };
        // A part is held in memory, whatever a list says.
        let sound = v["v"] == 1
            && (1..=1 << 30).contains(&list.part)
            && list.size > 0
            && list.size.div_ceil(list.part) == list.sha256.len() as u64;
        sound.then_some(list).ok_or_else(damaged)
    }

    /// The hash of the part at this place, from 1.
    fn at(&self, n: u64) -> Option<&String> {
        self.sha256.get(usize::try_from(n - 1).ok()?)
    }

    fn length(&self, n: u64) -> u64 {
        (self.size - n * self.part).min(self.part)
    }
}

fn damaged() -> MemberError {
    fail("This file is damaged at the server. The app did not save it.")
}

pub(crate) fn cannot_read(path: &Path, e: &std::io::Error) -> MemberError {
    fail(format!("The app cannot read {}: {e}", path.display()))
}

pub(crate) fn name_of(path: &Path) -> Result<&str> {
    let name = path.file_name().and_then(|n| n.to_str());
    name.ok_or_else(|| {
        fail(format!(
            "The app cannot use the name of {}.",
            path.display()
        ))
    })
}

pub(crate) fn saved_name(file: &File) -> String {
    safe_file_name(file.name.as_deref().unwrap_or("file"))
}

/// As much of `from` as fits in `n` bytes.
fn read_part(from: &mut impl Read, n: u64) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    from.take(n).read_to_end(&mut out)?;
    Ok(out)
}

impl Unlocked {
    /// Send the file at `path` into `folder`: whole, or in parts when it's larger than [`WHOLE`].
    pub fn send_path(
        &self,
        path: &Path,
        folder: Option<i64>,
        progress: &Arc<Progress>,
    ) -> Result<Item> {
        let cannot = |e| cannot_read(path, &e);
        if std::fs::metadata(path).map_err(cannot)?.len() > WHOLE {
            return self
                .upload_in_parts(path, folder, progress, PART)
                .map(Item::Folder);
        }
        let bytes = std::fs::read(path).map_err(cannot)?;
        self.upload(name_of(path)?, &bytes, folder, progress)
            .map(Item::File)
    }

    /// Save a file as a new one in `dir`, whichever way it's kept.
    pub fn save_into(&self, file: &File, dir: &Path, progress: &Arc<Progress>) -> Result<PathBuf> {
        if file.parts.is_some() {
            return self.download_in_parts(file, dir, progress);
        }
        let bytes = self.download(file.id, progress)?;
        write_new_file(dir, &saved_name(file), &bytes)
    }

    /// Send a file in parts of `part` bytes ([`PART`]) into `folder`. When the connection breaks,
    /// it waits and continues. After a stop, or on another day, the same file sent to the same
    /// folder continues with the parts that are missing.
    pub fn upload_in_parts(
        &self,
        path: &Path,
        folder: Option<i64>,
        progress: &Arc<Progress>,
        part: u64,
    ) -> Result<i64> {
        let cannot = |e| cannot_read(path, &e);
        let name = name_of(path)?;
        let mut file = std::fs::File::open(path).map_err(cannot)?;
        let before = file.metadata().map_err(cannot)?;
        let size = before.len();
        progress.total.store(size, Ordering::Relaxed);

        let (home, mut there) = progress.keep_trying(|| self.begun(name, folder, size))?;
        let of = size.div_ceil(part);
        let mut sha256 = Vec::new();
        for n in 1..=of {
            let bytes = read_part(&mut file, part).map_err(cannot)?;
            let hash = sha(&bytes);
            let at = (n - 1) * part;
            let mut asked = false;
            progress.keep_trying(|| {
                // The connection can break after the server kept the part and before it said so.
                if std::mem::replace(&mut asked, true) {
                    there = self.parts_in(home)?.parts;
                }
                progress.done.store(at, Ordering::Relaxed);
                if there.contains_key(&(n, hash.clone())) {
                    return Ok(());
                }
                let name = part_name(n, of, &hash);
                self.send_file(&name, SEALED_PART, &bytes, Some(home), progress)
                    .map(drop)
            })?;
            let done = at + bytes.len() as u64;
            progress.done.store(done, Ordering::Relaxed);
            sha256.push(hash);
        }
        let after = std::fs::metadata(path).map_err(cannot)?;
        if after.len() != size || after.modified().ok() != before.modified().ok() {
            return Err(fail(format!(
                "{name} changed while the app sent it. Upload it again, and the app sends only what changed."
            )));
        }
        let list = List { size, part, sha256 };
        progress.keep_trying(|| self.finish(home, &list, progress))?;
        progress.done.store(size, Ordering::Relaxed);
        Ok(home)
    }

    /// Send the list, when every part that it names is there. Another computer can send a file with
    /// the same name into the same folder at the same time: the first list there counts.
    fn finish(&self, home: i64, list: &List, progress: &Arc<Progress>) -> Result<()> {
        let json = list.write();
        let there = self.parts_in(home)?;
        if there.list.is_none() {
            let missing = |(n, sha): (u64, &String)| !there.parts.contains_key(&(n, sha.clone()));
            if (1..).zip(&list.sha256).any(missing) {
                return Err(fail(
                    "Some parts of this file are gone from the server. Upload it again to continue.",
                ));
            }
            let name = list_name(list.size);
            self.send_file(&name, LIST, json.as_bytes(), Some(home), progress)?;
        }
        // This one, or the one that was faster.
        let there = self.parts_in(home)?;
        let first = there.list.ok_or_else(damaged)?;
        let first = List::read(&self.fetch(first, LIST, MOST_LIST, progress)?)?;
        // What no list names: an older version, or what came too late. It's only housekeeping: what
        // stays takes some space, and the file is good.
        for ((n, sha), id) in &there.parts {
            if first.at(*n) != Some(sha) {
                let _ = self.trash(Item::File(*id));
            }
        }
        if first == *list {
            return Ok(());
        }
        Err(fail(
            "Another computer sent a file with this name at the same time. Upload this one again.",
        ))
    }

    /// Before a folder goes to the trash: when it's a large file, what somebody put beside the parts
    /// moves out, because the window shows it beside the file.
    pub(crate) fn empty_of_others(&self, folder: i64) -> Result<()> {
        let drive = self.rows()?;
        let live = |f: &&File| f.folder == Some(folder) && !f.trashed;
        let files: Vec<&File> = drive.files.iter().filter(live).collect();
        let Some(home) = drive.folders.iter().find(|f| f.id == folder) else {
            return Ok(());
        };
        if Parts::among(files.iter().copied()).0.parts.is_empty() {
            return Ok(());
        }
        for f in files.iter().filter(|f| !is_ours(f)) {
            self.move_to(Item::File(f.id), home.parent)?;
        }
        let inside = |f: &&crate::Folder| f.parent == Some(folder) && !f.trashed;
        for f in drive.folders.iter().filter(inside) {
            self.move_to(Item::Folder(f.id), home.parent)?;
        }
        Ok(())
    }

    /// The folder of an upload that isn't finished, and the parts in it, or a new folder.
    fn begun(&self, name: &str, folder: Option<i64>, size: u64) -> Result<(i64, Kept)> {
        let drive = self.drive()?;
        let begun = drive.files.iter().find(|f| {
            f.folder == folder
                && !f.trashed
                && f.name.as_deref() == Some(name)
                && f.parts.as_ref().is_some_and(|p| !p.finished())
        });
        let have = begun.map_or(0, |f| f.size);
        let needs = i64::try_from(size).unwrap_or(i64::MAX) - have;
        if drive.quota > 0 && needs > drive.quota - drive.used {
            return Err(fail("You do not have enough space for this file."));
        }
        if let Some(File {
            id, parts: Some(p), ..
        }) = begun
        {
            return Ok((*id, p.parts.clone()));
        }
        // It may have stopped before the first part was there.
        let empty = drive.folders.iter().find(|f| {
            f.parent == folder
                && !f.trashed
                && f.name.as_deref() == Some(name)
                && !drive.folders.iter().any(|g| g.parent == Some(f.id))
                && !drive.files.iter().any(|g| g.folder == Some(f.id))
        });
        let home = match empty {
            Some(f) => f.id,
            None => self.new_folder(name, folder)?,
        };
        Ok((home, Kept::new()))
    }

    fn parts_in(&self, folder: i64) -> Result<Parts> {
        let files = self.rows()?.files;
        let here = files
            .iter()
            .filter(|f| f.folder == Some(folder) && !f.trashed);
        Ok(Parts::among(here).0)
    }

    /// Save a file that is in parts as a new file in `dir`. What came before a stop or a break is
    /// checked and used.
    fn download_in_parts(
        &self,
        file: &File,
        dir: &Path,
        progress: &Arc<Progress>,
    ) -> Result<PathBuf> {
        let parts = file.parts.clone().unwrap_or_default();
        let list = parts.list.ok_or_else(|| {
            fail("The upload of this file is not finished. Upload the file again to continue.")
        })?;
        let json = progress.keep_trying(|| self.fetch(list, LIST, MOST_LIST, progress))?;
        let list = List::read(&json)?;
        progress.total.store(list.size, Ordering::Relaxed);
        progress.done.store(0, Ordering::Relaxed);

        let name = saved_name(file);
        // The same file continues, and another one of the same name does not.
        let half = dir.join(format!("{name}.{}.unfinished", &sha(&json)[..12]));
        let cannot = |e: std::io::Error| fail(format!("The app cannot save {name}: {e}"));
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut out = options.open(&half).map_err(cannot)?;
        // Some file systems have no locks.
        if matches!(out.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
            return Err(fail("The app already downloads this file."));
        }
        let mut at = 0;
        let mut whole = true;
        for (n, expected) in (0..).zip(&list.sha256) {
            if progress.stopped() {
                return Err(fail(crate::drive::STOPPED));
            }
            let length = list.length(n);
            if whole {
                let here = read_part(&mut out, length).map_err(cannot)?;
                whole = here.len() as u64 == length && sha(&here) == *expected;
            }
            if !whole {
                out.seek(SeekFrom::Start(at)).map_err(cannot)?;
                out.set_len(at).map_err(cannot)?;
                let part = parts.parts.get(&(n + 1, expected.clone()));
                let id = part.ok_or_else(damaged)?;
                let bytes = progress.keep_trying(|| {
                    progress.done.store(at, Ordering::Relaxed);
                    self.fetch(*id, SEALED_PART, length, progress)
                })?;
                if bytes.len() as u64 != length || sha(&bytes) != *expected {
                    return Err(damaged());
                }
                out.write_all(&bytes).map_err(cannot)?;
            }
            at += length;
            progress.done.store(at, Ordering::Relaxed);
        }
        out.set_len(at).map_err(cannot)?;
        out.sync_all().map_err(cannot)?;
        drop(out);
        let place = write_new_file(dir, &name, b"")?;
        std::fs::rename(&half, &place).map_err(cannot)?;
        Ok(place)
    }
}

impl Progress {
    /// Whether it waits for the connection to come back.
    pub fn waiting(&self) -> bool {
        self.waiting.load(Ordering::Relaxed)
    }

    /// Do it, and while nothing answers or the server is busy, wait and do it again, until the member stops it.
    pub(crate) fn keep_trying<T>(&self, mut it: impl FnMut() -> Result<T>) -> Result<T> {
        let mut pause = 1;
        loop {
            let done = if self.stopped() {
                Err(fail(crate::drive::STOPPED))
            } else {
                it()
            };
            if !matches!(done, Err(MemberError::Offline(_) | MemberError::Busy(_))) {
                self.waiting.store(false, Ordering::Relaxed);
                return done;
            }
            self.waiting.store(true, Ordering::Relaxed);
            for _ in 0..pause * 10 {
                if self.stopped() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            pause = (pause * 2).min(60);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::Folder;

    fn file(id: i64, folder: Option<i64>, name: &str, trashed: bool) -> File {
        File {
            id,
            folder,
            name: Some(name.to_string()),
            size: 10,
            uploaded_at: id,
            trashed,
            version: String::new(),
            parts: None,
        }
    }

    fn folder(id: i64, parent: Option<i64>, name: &str) -> Folder {
        Folder {
            id,
            parent,
            name: Some(name.to_string()),
            trashed: false,
        }
    }

    #[test]
    fn names_are_read_as_they_are_written_and_nothing_else_is() {
        let sha = "a".repeat(64);
        assert_eq!(listed_size(&list_name(0)), Some(0));
        assert_eq!(listed_size(&list_name(u64::MAX)), Some(u64::MAX));
        assert_eq!(part_of(&part_name(7, 120, &sha)), Some((7, sha.clone())));
        assert_eq!(
            part_of(&part_name(123_456, 200_000, &sha)).unwrap().0,
            123_456
        );
        for name in [
            "part 7 of 120",
            "One large file, x bytes",
            "",
            &format!("part 7 of 120 {sha}"),
            &format!("{} copy", part_name(7, 120, &sha)),
            &format!("{}.txt", list_name(5)),
            "One large file, 5 bytes. Open it",
        ] {
            assert_eq!((part_of(name), listed_size(name)), (None, None), "{name}");
        }
    }

    #[test]
    fn a_folder_of_parts_is_one_file_and_other_folders_stay() {
        let sha = |c: &str| c.repeat(64);
        let part = |n, c| part_name(n, 2, &sha(c));
        let mut drive = Drive {
            folders: vec![
                folder(1, None, "film.mkv"),
                folder(2, Some(9), "half.mkv"),
                folder(3, None, "mine"),
                folder(4, None, "empty"),
                folder(9, None, "videos"),
            ],
            files: vec![
                file(10, Some(1), &part(1, "a"), false),
                file(11, Some(1), &part(2, "b"), false),
                file(12, Some(1), &list_name(17), false),
                // An old part that a newer one replaced.
                file(13, Some(1), &part(2, "c"), true),
                file(20, Some(2), &part(1, "d"), false),
                file(30, Some(3), &part(1, "e"), false),
                file(31, Some(3), "notes.txt", false),
                file(40, None, "letter.txt", false),
            ],
            ..Drive::default()
        };
        gather(&mut drive);
        let left: Vec<i64> = drive.folders.iter().map(|f| f.id).collect();
        assert_eq!(left, [4, 9]);
        let big: Vec<&File> = drive.files.iter().filter(|f| f.parts.is_some()).collect();
        // The third was "mine": the start of a file, and a note that somebody put there.
        assert_eq!(big.len(), 3);
        assert!(!big[2].parts.as_ref().unwrap().finished());
        assert_eq!((big[0].size, big[0].folder), (17, None));
        assert!(big[0].parts.as_ref().unwrap().finished());
        assert_eq!(big[0].parts.as_ref().unwrap().parts[&(2, sha("b"))], 11);
        assert_eq!((big[1].size, big[1].folder), (10, Some(9)));
        assert!(!big[1].parts.as_ref().unwrap().finished());
        let beside: Vec<i64> = drive.files.iter().map(|f| f.id).collect();
        assert_eq!(
            beside,
            [31, 40, 1, 2, 3],
            "the parts are not beside the file"
        );
    }

    #[test]
    fn what_somebody_puts_into_a_finished_file_shows_beside_it() {
        let sha = "a".repeat(64);
        let mut drive = Drive {
            folders: vec![
                folder(1, None, "videos"),
                folder(2, Some(1), "film.mkv"),
                folder(3, Some(2), "extra"),
                folder(4, Some(2), "inside.mkv"),
            ],
            files: vec![
                file(10, Some(2), &part_name(1, 1, &sha), false),
                // The older list counts, wherever it is in the answer.
                file(12, Some(2), &list_name(99), false),
                file(11, Some(2), &list_name(10), false),
                file(13, Some(2), "note.txt", false),
                file(14, Some(3), "deep.txt", false),
                file(20, Some(4), &part_name(1, 1, &sha), false),
                file(21, Some(4), &list_name(10), false),
            ],
            ..Drive::default()
        };
        drive.files[3].name = None;
        gather(&mut drive);
        let folders: Vec<_> = drive.folders.iter().map(|f| (f.id, f.parent)).collect();
        assert_eq!(folders, [(1, None), (3, Some(1))]);
        let files: Vec<_> = drive
            .files
            .iter()
            .map(|f| (f.id, f.folder, f.size))
            .collect();
        let expected = [
            (13, Some(1), 10),
            (14, Some(3), 10),
            (2, Some(1), 10),
            (4, Some(1), 10),
        ];
        assert_eq!(files, expected);
        assert_eq!(drive.files[2].parts.as_ref().unwrap().list, Some(11));
    }

    #[test]
    fn a_list_that_does_not_add_up_is_refused() {
        let good = List {
            size: 25,
            part: 10,
            sha256: vec!["x".into(), "y".into(), "z".into()],
        };
        assert_eq!(List::read(good.write().as_bytes()).unwrap(), good);
        assert_eq!((good.length(0), good.length(2)), (10, 5));
        for bad in [
            r#"{"v":1,"size":25,"part":10,"sha256":["x","y"]}"#,
            r#"{"v":1,"size":25,"part":0,"sha256":[]}"#,
            r#"{"v":1,"size":0,"part":10,"sha256":[]}"#,
            r#"{"v":1,"size":99999999999,"part":99999999999,"sha256":["x"]}"#,
            r#"{"size":10,"part":10,"sha256":["x"]}"#,
            "not json",
        ] {
            let said = List::read(bad.as_bytes()).unwrap_err().to_string();
            assert!(said.contains("damaged"), "{bad}: {said}");
        }
        let newer = List::read(br#"{"v":2}"#).unwrap_err().to_string();
        assert!(newer.contains("newer"), "{newer}");
    }
}
