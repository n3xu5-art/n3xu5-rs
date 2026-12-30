//! A folder on the computer and one in Drive that hold the same (docs/design/DESKTOP.md §6).
//!
//! One pass looks at three things: the files here, the files in Drive, and what both were after the
//! last pass. What changed on one side goes to the other. What changed on both sides is kept twice.
//! Nothing is lost by it: Drive has its trash, and what goes from here goes to `.n3xu5/removed`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use jiff::civil::Date;

use crate::drive::{Drive, File, Item, Progress};
use crate::{MemberError, Result, Unlocked, fail};

/// What sync keeps for itself in the folder. With it gone, this isn't the folder that was synced,
/// for example because its disk isn't connected, and "everything was deleted" would be wrong.
const OWN: &str = ".n3xu5";
/// How long what was removed or replaced here stays in [`OWN`], as in Drive's trash.
const KEPT_DAYS: i32 = 30;

/// Whether a file here is the one that was seen before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Stamp {
    size: u64,
    /// Nanoseconds since 1970.
    changed: i64,
}

/// The file in Drive, and which content it has.
#[derive(Debug, Clone, PartialEq, Eq)]
struct There {
    item: Item,
    version: String,
}

/// A file as it was on both sides after the last pass.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Same {
    here: Stamp,
    there: There,
}

/// By path from the folder, with `/` between the names.
type Here = BTreeMap<String, Stamp>;
type InDrive = BTreeMap<String, There>;
type Before = BTreeMap<String, Same>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Send(String),
    Get(String),
    /// From one path to another, because it moved on the other side.
    MoveThere(String, String),
    MoveHere(String, String),
    TrashThere(String),
    RemoveHere(String),
    /// Changed on both sides, or new on both.
    Both(String),
    /// Gone on both sides.
    Forget(String),
}

/// What has to happen so that both sides hold the same.
fn plan(here: &Here, there: &InDrive, before: &Before) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut settled = std::collections::BTreeSet::new();
    // A file that only moved doesn't travel again.
    let new_there: Vec<_> = there
        .iter()
        .filter(|(p, _)| !before.contains_key(*p))
        .collect();
    let mut new_here: BTreeMap<Stamp, Vec<&String>> = BTreeMap::new();
    for (path, stamp) in here.iter().filter(|(p, _)| !before.contains_key(*p)) {
        new_here.entry(*stamp).or_default().push(path);
    }
    for (path, was) in before {
        let same_here = here.get(path) == Some(&was.here);
        let same_there = there.get(path) == Some(&was.there);
        let to = if same_there && !here.contains_key(path) {
            // Two new files that look the same: it isn't clear which one it is.
            match new_here.get(&was.here).map(Vec::as_slice) {
                Some([to]) if !there.contains_key(*to) => Some((*to, true)),
                _ => None,
            }
        } else if same_here && !there.contains_key(path) {
            let moved = new_there.iter().find(|(_, t)| **t == was.there);
            moved
                .filter(|(to, _)| !here.contains_key(*to))
                .map(|(to, _)| (*to, false))
        } else {
            None
        };
        if let Some((to, moved_here)) = to
            && settled.insert(to.clone())
        {
            settled.insert(path.clone());
            let (from, to) = (path.clone(), to.clone());
            steps.push(if moved_here {
                Step::MoveThere(from, to)
            } else {
                Step::MoveHere(from, to)
            });
        }
    }
    let mut paths: Vec<&String> = here
        .keys()
        .chain(there.keys())
        .chain(before.keys())
        .collect();
    paths.sort();
    paths.dedup();
    for path in paths.into_iter().filter(|p| !settled.contains(*p)) {
        let was = before.get(path);
        let (h, t) = (here.get(path), there.get(path));
        let changed_here = h != was.map(|w| &w.here);
        let changed_there = t != was.map(|w| &w.there);
        let step = match (h, t) {
            (Some(_), Some(_)) if changed_here && changed_there => Step::Both,
            (Some(_), _) if changed_here => Step::Send,
            (_, Some(_)) if changed_there => Step::Get,
            (Some(_), Some(_)) => continue,
            (Some(_), None) => Step::RemoveHere,
            (None, Some(_)) => Step::TrashThere,
            (None, None) => Step::Forget,
        };
        steps.push(step(path.clone()));
    }
    steps
}

/// What to do with a large number of files that are gone from one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// Leave them, and say how many they are.
    Ask,
    /// Remove them from the other side too.
    Remove,
    /// Bring them back from the other side.
    PutBack,
}

/// What one pass did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Synced {
    pub sent: usize,
    pub got: usize,
    /// Moved, or gone from one side because it went from the other.
    pub moved: usize,
    /// So many files are gone from one side that the member has to say it's meant: how many. The
    /// pass did the rest.
    pub gone: Option<usize>,
    /// Files that stay as they are, and why.
    pub left: Vec<(String, String)>,
}

struct State {
    member: i64,
    folder: Option<i64>,
    files: Before,
}

impl State {
    fn write(&self, root: &Path) -> Result<()> {
        let files: BTreeMap<&String, serde_json::Value> = self
            .files
            .iter()
            .map(|(path, same)| {
                let (kind, id) = match same.there.item {
                    Item::Folder(id) => ("parts", id),
                    Item::File(id) => ("file", id),
                };
                let (size, changed) = (same.here.size, same.here.changed);
                let row = serde_json::json!([size, changed, kind, id, same.there.version]);
                (path, row)
            })
            .collect();
        let state = serde_json::json!({
            "v": 1, "member": self.member, "folder": self.folder, "files": files
        });
        let new = root.join(OWN).join("state.new");
        std::fs::write(&new, state.to_string())
            .and_then(|()| std::fs::rename(&new, root.join(OWN).join("state.json")))
            .map_err(|e| cannot("write", root, &e))
    }

    fn read(root: &Path) -> Result<State> {
        let text = std::fs::read(root.join(OWN).join("state.json")).map_err(|_| {
            fail(format!(
                "The app cannot find the synced folder {}. If it is on a different disk, connect the disk.",
                root.display()
            ))
        })?;
        let broken = || {
            fail(
                "The app cannot read its list of synced files. Stop the sync, then start it again.",
            )
        };
        let v: serde_json::Value = serde_json::from_slice(&text).map_err(|_| broken())?;
        let row = |(path, row): (&String, &serde_json::Value)| {
            let id = row[3].as_i64()?;
            let same = Same {
                here: Stamp {
                    size: row[0].as_u64()?,
                    changed: row[1].as_i64()?,
                },
                there: There {
                    item: match row[2].as_str()? {
                        "parts" => Item::Folder(id),
                        _ => Item::File(id),
                    },
                    version: row[4].as_str()?.to_string(),
                },
            };
            Some((path.clone(), same))
        };
        let files = v["files"].as_object().ok_or_else(broken)?;
        Ok(State {
            member: v["member"].as_i64().ok_or_else(broken)?,
            folder: v["folder"].as_i64(),
            files: files
                .iter()
                .map(row)
                .collect::<Option<_>>()
                .ok_or_else(broken)?,
        })
    }
}

fn cannot(what: &str, path: &Path, e: &std::io::Error) -> MemberError {
    fail(format!("The app cannot {what} {}: {e}", path.display()))
}

/// Files that systems and programs leave for themselves.
fn is_litter(name: &str) -> bool {
    matches!(name, OWN | ".DS_Store" | "Thumbs.db" | "desktop.ini")
        || name.starts_with("~$")
        || name.starts_with("._")
        || name.ends_with(".unfinished")
}

/// Why a name from Drive can't be a file on this computer. Anything but one plain name could lead
/// out of the folder.
fn unfit(name: &str, windows: bool) -> Option<&'static str> {
    let plain = !name.contains(['/', '\\', '\0'])
        && matches!(
            Path::new(name).components().collect::<Vec<_>>()[..],
            [Component::Normal(n)] if n == name
        );
    if !plain {
        return Some("This computer cannot have a file with this name.");
    }
    let base = name.split('.').next().unwrap_or(name).trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|d| base.eq_ignore_ascii_case(d))
        || (base.len() == 4
            && ["COM", "LPT"]
                .iter()
                .any(|d| base[..3].eq_ignore_ascii_case(d))
            && base.ends_with(|c: char| c.is_ascii_digit()));
    let refused = name.contains(['<', '>', ':', '"', '|', '?', '*'])
        || name.chars().any(char::is_control)
        || name.ends_with(['.', ' '])
        || device;
    (windows && refused).then_some("Windows cannot have a file with this name.")
}

fn stamp(meta: &std::fs::Metadata) -> std::io::Result<Stamp> {
    let since = meta.modified()?.duration_since(std::time::UNIX_EPOCH);
    Ok(Stamp {
        size: meta.len(),
        changed: since.map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX)),
    })
}

/// Every file in the folder. It fails when a part of it can't be read: a file that isn't seen would
/// count as deleted.
fn look_here(root: &Path, left: &mut Vec<(String, String)>) -> Result<Here> {
    let mut out = Here::new();
    let mut folders = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, before)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| cannot("read", &folder, &e))? {
            let entry = entry.map_err(|e| cannot("read", &folder, &e))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                let shown = format!("{before}{}", name.to_string_lossy());
                left.push((shown, "The app cannot use this name.".to_string()));
                continue;
            };
            if is_litter(name) {
                continue;
            }
            let path = format!("{before}{name}");
            let kind = entry
                .file_type()
                .map_err(|e| cannot("read", &entry.path(), &e))?;
            if kind.is_dir() {
                folders.push((entry.path(), format!("{path}/")));
            } else if kind.is_file() {
                let meta = entry.metadata().and_then(|m| stamp(&m));
                out.insert(path, meta.map_err(|e| cannot("read", &entry.path(), &e))?);
            }
        }
    }
    Ok(out)
}

/// Every folder under `top` by its path, with `top` as the empty one, and every file.
fn look_there<'a>(
    drive: &'a Drive,
    top: Option<i64>,
    left: &mut Vec<(String, String)>,
) -> (BTreeMap<String, Option<i64>>, BTreeMap<String, &'a File>) {
    let mut folders = BTreeMap::from([(String::new(), top)]);
    let mut files: BTreeMap<String, &File> = BTreeMap::new();
    let mut inside: BTreeMap<Option<i64>, Vec<&File>> = BTreeMap::new();
    for f in drive.files.iter().filter(|f| !f.trashed) {
        inside.entry(f.folder).or_default().push(f);
    }
    let mut stack = vec![(top, String::new())];
    let mut fits = |before: &str, name: &Option<String>| {
        let shown = name.as_deref().unwrap_or("(no name)");
        let path = format!("{before}{shown}");
        let why = match name {
            None => Some("The name does not open."),
            Some(n) if is_litter(n) => return None,
            Some(n) => unfit(n, cfg!(windows)),
        };
        match why {
            None => Some(path),
            Some(why) => {
                left.push((path, why.to_string()));
                None
            }
        }
    };
    while let Some((id, before)) = stack.pop() {
        for f in inside.get(&id).into_iter().flatten() {
            // One that is still on its way, from here or from another computer.
            if f.parts.as_ref().is_some_and(|p| !p.finished()) {
                continue;
            }
            // Of two with one name, the newer.
            if let Some(path) = fits(&before, &f.name)
                && files
                    .get(&path)
                    .is_none_or(|g| (g.uploaded_at, g.id) < (f.uploaded_at, f.id))
            {
                files.insert(path, f);
            }
        }
        for f in drive
            .folders
            .iter()
            .filter(|f| f.parent == id && !f.trashed)
        {
            if let Some(path) = fits(&before, &f.name)
                && !folders.contains_key(&path)
            {
                stack.push((Some(f.id), format!("{path}/")));
                folders.insert(path, Some(f.id));
            }
        }
    }
    (folders, files)
}

/// `notes.txt` that this computer changed while another did too.
fn second_name(path: &str, day: &str, n: usize) -> String {
    let (folder, name) = path.rsplit_once('/').map_or(("", path), |(f, n)| (f, n));
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let again = if n > 1 {
        format!(" {n}")
    } else {
        String::new()
    };
    let slash = if folder.is_empty() { "" } else { "/" };
    format!("{folder}{slash}{stem} (other copy {day}{again}){ext}")
}

fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::io::{BufReader, Read as _};
    if std::fs::metadata(a)?.len() != std::fs::metadata(b)?.len() {
        return Ok(false);
    }
    let mut a = BufReader::with_capacity(1 << 20, std::fs::File::open(a)?).bytes();
    let mut b = BufReader::with_capacity(1 << 20, std::fs::File::open(b)?).bytes();
    loop {
        match (a.next().transpose()?, b.next().transpose()?) {
            (None, None) => return Ok(true),
            (x, y) if x != y => return Ok(false),
            _ => {}
        }
    }
}

/// One pass at work.
struct Pass<'a> {
    me: &'a Unlocked,
    root: &'a Path,
    day: String,
    folders: BTreeMap<String, Option<i64>>,
    files: BTreeMap<String, &'a File>,
    here: Here,
    state: State,
    /// What the member may still send.
    space: u64,
    progress: &'a Arc<Progress>,
}

/// It changed after the pass looked. The next pass sees it as it is then.
const MOVED_ON: &str = "It changed a moment ago. The app looks at it again.";

impl Pass<'_> {
    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// Still as the pass saw it, or still not there.
    fn unchanged(&self, path: &str) -> Result<()> {
        let now = std::fs::symlink_metadata(self.path(path)).and_then(|m| stamp(&m));
        if now.ok() == self.here.get(path).copied() {
            Ok(())
        } else {
            Err(fail(MOVED_ON))
        }
    }

    fn folder_for(&mut self, path: &str) -> Result<Option<i64>> {
        let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
        if let Some(id) = self.folders.get(folder) {
            return Ok(*id);
        }
        let above = self.folder_for(folder)?;
        let name = folder.rsplit('/').next().unwrap_or(folder);
        let id = Some(self.me.new_folder(name, above)?);
        self.folders.insert(folder.to_string(), id);
        Ok(id)
    }

    fn there(&self, path: &str) -> Result<&File> {
        self.files.get(path).copied().ok_or_else(|| fail(MOVED_ON))
    }

    /// Out of the way, into today's folder of what was removed.
    fn put_away(&self, path: &str) -> Result<()> {
        let from = self.path(path);
        let to = self
            .root
            .join(OWN)
            .join("removed")
            .join(&self.day)
            .join(path);
        let parent = to.parent().unwrap_or(self.root);
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        std::fs::create_dir_all(parent).map_err(|e| cannot("make", parent, &e))?;
        // An empty file takes the name, so that an older copy with the same name stays.
        let to = crate::write_new_file(parent, &name, b"")?;
        std::fs::rename(&from, &to).map_err(|e| cannot("move", &from, &e))
    }

    fn move_here(&self, from: &Path, path: &str) -> Result<Stamp> {
        let to = self.path(path);
        // A link in the way could lead out of the folder.
        let links = to.ancestors().skip(1).take_while(|p| *p != self.root);
        if let Some(link) = links.into_iter().find(|p| p.is_symlink()) {
            return Err(fail(format!("{} is a link.", link.display())));
        }
        let done = to
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::rename(from, &to))
            .and_then(|()| std::fs::symlink_metadata(&to))
            .and_then(|m| stamp(&m));
        done.map_err(|e| cannot("write", &to, &e))
    }

    fn settle(&mut self, path: &str, here: Stamp, there: There) {
        self.state
            .files
            .insert(path.to_string(), Same { here, there });
    }

    /// The file from Drive, beside the others and not in its place yet.
    fn fetch(&self, path: &str) -> Result<(PathBuf, There)> {
        let file = self.there(path)?;
        let incoming = self.root.join(OWN).join("incoming");
        std::fs::create_dir_all(&incoming).map_err(|e| cannot("make", &incoming, &e))?;
        let got = self.me.save_into(file, &incoming, self.progress)?;
        Ok((got, version_of(file)))
    }

    fn take(&mut self, step: &Step) -> Result<()> {
        match step {
            Step::Send(path) => {
                let stamp = *self.here.get(path).ok_or_else(|| fail(MOVED_ON))?;
                if stamp.size > self.space {
                    return Err(fail("You do not have enough space for this file."));
                }
                let folder = self.folder_for(path)?;
                let old = self.files.get(path).copied();
                let item = self.me.send_path(&self.path(path), folder, self.progress)?;
                self.space -= stamp.size;
                if let Some(old) = old {
                    self.me.trash(old.item())?;
                }
                // Its version isn't known before the next list, and the item is new anyway.
                let version = String::new();
                self.settle(path, stamp, There { item, version });
            }
            Step::Get(path) => {
                let (got, there) = self.fetch(path)?;
                self.unchanged(path)?;
                if self.here.contains_key(path) {
                    self.put_away(path)?;
                }
                let stamp = self.move_here(&got, path)?;
                self.settle(path, stamp, there);
            }
            Step::Both(path) => {
                let (got, there) = self.fetch(path)?;
                self.unchanged(path)?;
                let mine = self.path(path);
                let same = same_bytes(&got, &mine).map_err(|e| cannot("read", &mine, &e))?;
                if same {
                    let _ = std::fs::remove_file(&got);
                    let stamp = *self.here.get(path).ok_or_else(|| fail(MOVED_ON))?;
                    self.settle(path, stamp, there);
                    return Ok(());
                }
                let mut n = 1;
                let other = loop {
                    let other = second_name(path, &self.day, n);
                    if self.path(&other).symlink_metadata().is_err()
                        && !self.files.contains_key(&other)
                    {
                        break other;
                    }
                    n += 1;
                };
                self.move_here(&mine, &other)?;
                let stamp = self.move_here(&got, path)?;
                self.settle(path, stamp, there);
            }
            Step::MoveThere(from, to) => {
                let item = self.there(from)?.item();
                let folder = self.folder_for(to)?;
                let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
                if name(from) != name(to) {
                    self.me.rename(item, &name(to))?;
                }
                if self.folder_for(from)? != folder {
                    self.me.move_to(item, folder)?;
                }
                if let Some(same) = self.state.files.remove(from) {
                    self.state.files.insert(to.clone(), same);
                }
            }
            Step::MoveHere(from, to) => {
                self.unchanged(from)?;
                // Where a and A are one name, the new name is taken by the file itself.
                if from.to_lowercase() != to.to_lowercase() {
                    self.unchanged(to)?;
                }
                let stamp = self.move_here(&self.path(from), to)?;
                if let Some(same) = self.state.files.remove(from) {
                    self.settle(to, stamp, same.there);
                }
            }
            Step::TrashThere(path) => {
                self.me.trash(self.there(path)?.item())?;
                self.state.files.remove(path);
            }
            Step::RemoveHere(path) => {
                self.unchanged(path)?;
                self.put_away(path)?;
                self.state.files.remove(path);
            }
            Step::Forget(path) => {
                self.state.files.remove(path);
            }
        }
        Ok(())
    }
}

fn version_of(file: &File) -> There {
    There {
        item: file.item(),
        version: file.version.clone(),
    }
}

/// Forget what was removed more than [`KEPT_DAYS`] ago, and what came and found no place.
fn clean(root: &Path, today: Date) {
    let came = std::fs::read_dir(root.join(OWN).join("incoming"));
    for file in came.into_iter().flatten().flatten().map(|f| f.path()) {
        if file.extension().is_none_or(|e| e != "unfinished") {
            let _ = std::fs::remove_file(file);
        }
    }
    let days = std::fs::read_dir(root.join(OWN).join("removed"));
    for day in days.into_iter().flatten().flatten() {
        let name = day.file_name();
        let date = name.to_str().and_then(|n| n.parse::<Date>().ok());
        if date.is_some_and(|d| (today - d).get_days() > KEPT_DAYS) {
            let _ = std::fs::remove_dir_all(day.path());
        }
    }
}

impl Unlocked {
    /// Make `root` the folder that holds what `folder` in Drive holds. What is in both stays.
    pub fn start_sync(&self, root: &Path, folder: Option<i64>) -> Result<()> {
        let member = self.member.id();
        if root.parent().is_none() {
            return Err(fail("Choose a folder for this, not a full disk."));
        }
        let own = root.join(OWN);
        std::fs::create_dir_all(&own).map_err(|e| cannot("write", root, &e))?;
        if State::read(root).is_ok_and(|s| (s.member, s.folder) == (member, folder)) {
            return Ok(());
        }
        let files = Before::new();
        State {
            member,
            folder,
            files,
        }
        .write(root)
    }

    /// One pass over `root`.
    pub fn sync(
        &self,
        root: &Path,
        today: Date,
        many_gone: Gone,
        progress: &Arc<Progress>,
    ) -> Result<Synced> {
        let state = State::read(root)?;
        if state.member != self.member.id() {
            return Err(fail("A different member syncs this folder."));
        }
        let drive = self.drive()?;
        let gone = |id| !drive.folders.iter().any(|f| f.id == id && !f.trashed);
        if state.folder.is_some_and(gone) {
            return Err(fail(
                "The folder in Drive is in the trash or gone, so the app stopped the sync. Your files on this computer stay.",
            ));
        }
        clean(root, today);
        let mut done = Synced::default();
        let (folders, files) = look_there(&drive, state.folder, &mut done.left);
        let there: InDrive = files
            .iter()
            .map(|(path, f)| (path.clone(), version_of(f)))
            .collect();
        let mut pass = Pass {
            me: self,
            root,
            day: today.to_string(),
            folders,
            here: look_here(root, &mut done.left)?,
            files,
            state,
            space: match drive.quota {
                0 => u64::MAX,
                quota => u64::try_from(quota - drive.used).unwrap_or(0),
            },
            progress,
        };
        // What went up in the last pass gets its version now. The size tells whether another
        // computer replaced it in between.
        for (path, same) in &mut pass.state.files {
            if let Some(t) = there.get(path)
                && same.there.version.is_empty()
                && pass.files[path].size.cast_unsigned() == same.here.size
                && t.item == same.there.item
            {
                same.there.version = t.version.clone();
            }
        }

        let mut steps = plan(&pass.here, &there, &pass.state.files);
        let deletes = |s: &&Step| matches!(s, Step::TrashThere(_) | Step::RemoveHere(_));
        let many = steps.iter().filter(deletes).count();
        let too_many = many > 10 && many * 4 > pass.state.files.len();
        let ask = too_many && many_gone == Gone::Ask;
        if many_gone == Gone::PutBack {
            for step in &mut steps {
                *step = match step.clone() {
                    Step::TrashThere(path) => Step::Get(path),
                    Step::RemoveHere(path) => Step::Send(path),
                    other => other,
                };
            }
        }
        done.gone = ask.then_some(many);
        let mut saved = std::time::Instant::now();
        let mut over = Ok(());
        for step in steps.iter().filter(|s| !(ask && deletes(s))) {
            if progress.stopped() {
                break;
            }
            progress.done.store(0, Ordering::Relaxed);
            progress.total.store(0, Ordering::Relaxed);
            match pass.take(step) {
                Ok(()) => match step {
                    Step::Send(_) => done.sent += 1,
                    Step::Get(_) | Step::Both(_) => done.got += 1,
                    Step::Forget(_) => {}
                    _ => done.moved += 1,
                },
                Err(e @ MemberError::Failed(_)) if !progress.stopped() => {
                    let (Step::Send(p)
                    | Step::Get(p)
                    | Step::MoveThere(p, _)
                    | Step::MoveHere(p, _)
                    | Step::TrashThere(p)
                    | Step::RemoveHere(p)
                    | Step::Both(p)
                    | Step::Forget(p)) = step;
                    done.left.push((p.clone(), e.to_string()));
                }
                Err(e) => {
                    over = Err(e);
                    break;
                }
            }
            if saved.elapsed().as_secs() >= 5 {
                pass.state.write(root)?;
                saved = std::time::Instant::now();
            }
        }
        pass.state.write(root)?;
        over.map(|()| done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(files: &[(&str, u64)]) -> Here {
        let at = |v: u64| Stamp {
            size: v,
            changed: v.cast_signed(),
        };
        files.iter().map(|(p, v)| (p.to_string(), at(*v))).collect()
    }

    fn there(files: &[(&str, i64)]) -> InDrive {
        let at = |v: i64| There {
            item: Item::File(v),
            version: format!("v{v}"),
        };
        files.iter().map(|(p, v)| (p.to_string(), at(*v))).collect()
    }

    /// Each file with what it is here and in Drive after the last pass.
    fn before(files: &[(&str, u64, i64)]) -> Before {
        let same = |h, t| Same {
            here: here(&[("", h)])[""],
            there: there(&[("", t)])[""].clone(),
        };
        files
            .iter()
            .map(|(p, h, t)| (p.to_string(), same(*h, *t)))
            .collect()
    }

    #[test]
    fn each_change_goes_to_the_other_side_and_two_changes_are_both_kept() {
        let one = |h: &[(&str, u64)], t: &[(&str, i64)], b: &[(&str, u64, i64)]| {
            plan(&here(h), &there(t), &before(b))
        };
        let a = || "a".to_string();
        let was = [("a", 1, 1)];
        for (h, t, b, expected) in [
            // here, in Drive, before
            (Some(1), Some(1), true, None),
            (Some(1), None, false, Some(Step::Send(a()))),
            (None, Some(1), false, Some(Step::Get(a()))),
            (Some(1), Some(1), false, Some(Step::Both(a()))),
            (Some(2), Some(1), true, Some(Step::Send(a()))),
            (Some(1), Some(2), true, Some(Step::Get(a()))),
            (Some(2), Some(2), true, Some(Step::Both(a()))),
            (None, Some(1), true, Some(Step::TrashThere(a()))),
            (Some(1), None, true, Some(Step::RemoveHere(a()))),
            (None, None, true, Some(Step::Forget(a()))),
            // A change wins over a deletion.
            (Some(2), None, true, Some(Step::Send(a()))),
            (None, Some(2), true, Some(Step::Get(a()))),
        ] {
            let h: Vec<_> = h.map(|v| ("a", v)).into_iter().collect();
            let t: Vec<_> = t.map(|v| ("a", v)).into_iter().collect();
            let steps = one(&h, &t, if b { &was } else { &[] });
            assert_eq!(steps, Vec::from_iter(expected), "{h:?} {t:?} {b}");
        }
    }

    #[test]
    fn a_file_that_moved_does_not_travel_again() {
        let was = before(&[("a", 1, 1), ("b", 2, 2)]);
        let moved = |from: &str, to: &str| (from.to_string(), to.to_string());
        let (from, to) = moved("a", "x/c");
        let steps = plan(
            &here(&[("x/c", 1), ("b", 2)]),
            &there(&[("a", 1), ("b", 2)]),
            &was,
        );
        assert_eq!(steps, [Step::MoveThere(from.clone(), to.clone())]);
        let steps = plan(
            &here(&[("a", 1), ("b", 2)]),
            &there(&[("x/c", 1), ("b", 2)]),
            &was,
        );
        assert_eq!(steps, [Step::MoveHere(from, to)]);

        // Not when two could be it, when it changed, or when something else took the new name.
        let steps = plan(
            &here(&[("c", 1), ("d", 1), ("b", 2)]),
            &there(&[("a", 1), ("b", 2)]),
            &was,
        );
        let step = |s: fn(String) -> Step, p: &str| s(p.to_string());
        let expected = [
            step(Step::TrashThere, "a"),
            step(Step::Send, "c"),
            step(Step::Send, "d"),
        ];
        assert_eq!(steps, expected);
        let steps = plan(
            &here(&[("a", 3), ("b", 2)]),
            &there(&[("c", 1), ("b", 2)]),
            &was,
        );
        assert_eq!(steps, [step(Step::Send, "a"), step(Step::Get, "c")]);
        let steps = plan(
            &here(&[("c", 1), ("b", 2)]),
            &there(&[("a", 1), ("c", 5), ("b", 2)]),
            &was,
        );
        assert_eq!(steps, [step(Step::TrashThere, "a"), step(Step::Both, "c")]);
    }

    #[test]
    fn a_name_from_drive_cannot_lead_out_of_the_folder() {
        for bad in [
            "",
            ".",
            "..",
            "../x",
            "/etc/passwd",
            "a/b",
            "a\\b",
            "C:\\x",
            "a\0b",
        ] {
            assert!(unfit(bad, false).is_some(), "{bad:?}");
        }
        for (name, windows) in [
            ("notes.txt", true),
            ("..hidden", true),
            ("Constance.txt", true),
            ("COMB", true),
            ("août 2027", true),
            ("a:b", false),
            ("con.txt", false),
            ("COM1", false),
            ("dot.", false),
            ("what?", false),
        ] {
            assert_eq!(unfit(name, false), None, "{name}");
            assert_eq!(unfit(name, true).is_none(), windows, "{name}");
        }
    }

    #[test]
    fn the_second_copy_keeps_its_folder_and_its_ending() {
        let name = |p, n| second_name(p, "2027-01-02", n);
        assert_eq!(
            name("a/b.c/x.tar.gz", 1),
            "a/b.c/x.tar (other copy 2027-01-02).gz"
        );
        assert_eq!(name("notes", 2), "notes (other copy 2027-01-02 2)");
        assert_eq!(name(".profile", 1), ".profile (other copy 2027-01-02)");
    }
}
