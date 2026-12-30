//! A folder on the computer and one in Drive that hold the same (docs/design/DESKTOP.md §6).
//!
//! One pass looks at three things: the files here, the files in Drive, and what both were after the
//! last pass. What changed on one side goes to the other. What changed on both sides is kept twice.
//! Nothing is lost by it: Drive has its trash, and what goes from here goes to `.n3xu5/removed`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use jiff::civil::Date;

use crate::drive::{Drive, File, Folder, Item, Progress};
use crate::{MemberError, Result, Unlocked, fail};

/// What sync keeps for itself in the folder. With it gone, this isn't the folder that was synced,
/// for example because its disk isn't connected, and "everything was deleted" would be wrong.
const OWN: &str = ".n3xu5";
/// How long what was removed or replaced here stays in [`OWN`], as in Drive's trash.
const KEPT_DAYS: i32 = 30;
/// More deletions than this in one day are always worth a question.
const MANY_A_DAY: usize = 100;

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

impl Step {
    /// Where it was, for one that moves.
    fn path(&self) -> &str {
        let (Step::Send(p)
        | Step::Get(p)
        | Step::MoveThere(p, _)
        | Step::MoveHere(p, _)
        | Step::TrashThere(p)
        | Step::RemoveHere(p)
        | Step::Both(p)
        | Step::Forget(p)) = self;
        p
    }
}

/// What has to happen so that both sides hold the same.
fn plan(here: &Here, there: &InDrive, before: &Before) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut settled = BTreeSet::new();
    // A file that only moved doesn't travel again.
    let new_there: Vec<_> = there
        .iter()
        .filter(|(p, _)| !before.contains_key(*p))
        .collect();
    let mut new_here: BTreeMap<Stamp, Vec<&String>> = BTreeMap::new();
    for (path, stamp) in here.iter().filter(|(p, _)| !before.contains_key(*p)) {
        new_here.entry(*stamp).or_default().push(path);
    }
    let mut lost_here: BTreeMap<Stamp, usize> = BTreeMap::new();
    for (_, was) in before.iter().filter(|(p, _)| !here.contains_key(*p)) {
        *lost_here.entry(was.here).or_default() += 1;
    }
    for (path, was) in before {
        let same_here = here.get(path) == Some(&was.here);
        let same_there = there.get(path) == Some(&was.there);
        let to = if same_there && !here.contains_key(path) {
            // Two new files or two old ones that look the same: it isn't clear which one it is.
            match new_here.get(&was.here).map(Vec::as_slice) {
                Some([to]) if !there.contains_key(*to) && lost_here[&was.here] == 1 => {
                    Some((*to, true))
                }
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

/// What to do with a large number of files that are gone or different on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// Leave them, and say how many they are.
    Ask,
    /// Make the other side the same, for as many files as the member was asked about.
    Agree(usize),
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
    /// So many files are gone or different on one side that the member has to say it's meant: how
    /// many. The pass did the rest.
    pub gone: Option<usize>,
    /// Files that stay as they are, and why.
    pub left: Vec<(String, String)>,
}

struct State {
    member: i64,
    folder: Option<i64>,
    files: Before,
    /// The sync starts again after a stop. What changed since then on either side is no deletion.
    again: bool,
    /// The last day that something was removed, and how much, without a question.
    removed: (String, usize),
    /// Deletions wait for the member's answer, on the next day too.
    asked: bool,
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
            "v": 1, "member": self.member, "folder": self.folder, "files": files,
            "again": self.again, "removed": self.removed, "asked": self.asked
        });
        let new = root.join(OWN).join("state.new");
        std::fs::File::create(&new)
            .and_then(|mut f| {
                f.write_all(state.to_string().as_bytes())?;
                f.sync_all()
            })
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
            again: v["again"] == true,
            asked: v["asked"] == true,
            removed: (
                v["removed"][0].as_str().unwrap_or_default().to_string(),
                v["removed"][1]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(0),
            ),
        })
    }
}

pub(crate) fn cannot(what: &str, path: &Path, e: &std::io::Error) -> MemberError {
    fail(format!("The app cannot {what} {}: {e}", path.display()))
}

/// Files that systems and programs leave for themselves.
pub(crate) fn is_litter(name: &str) -> bool {
    // `film.mkv.0123456789ab.unfinished`, which a download makes.
    let half = name
        .strip_suffix(".unfinished")
        .and_then(|n| n.rsplit_once('.'))
        .is_some_and(|(_, id)| id.len() == 12 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    half || matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
        || name.eq_ignore_ascii_case(OWN)
        || name.starts_with("~$")
        || name.starts_with("._")
}

/// Why a name can't be the same on this computer and in Drive. Anything but one plain name could lead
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

/// Every file in the folder, and what is there but can't sync. It fails when a part of it can't be read: a file that isn't seen would
/// count as deleted.
fn look_here(root: &Path) -> Result<(Here, Vec<(String, String)>)> {
    let (mut out, mut left) = (Here::new(), Vec::new());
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
            if let Some(why) = unfit(name, cfg!(windows)) {
                left.push((path, why.to_string()));
                continue;
            }
            let kind = entry
                .file_type()
                .map_err(|e| cannot("read", &entry.path(), &e))?;
            if kind.is_dir() {
                folders.push((entry.path(), format!("{path}/")));
            } else if kind.is_symlink() {
                left.push((
                    path,
                    "It is a link. The app does not sync links.".to_string(),
                ));
            } else if kind.is_file() {
                let meta = entry.metadata().and_then(|m| stamp(&m));
                out.insert(path, meta.map_err(|e| cannot("read", &entry.path(), &e))?);
            }
        }
    }
    Ok((out, left))
}

/// What Drive has in the synced folder.
struct Looked<'a> {
    /// By path, with the synced folder as the empty one.
    folders: BTreeMap<String, Option<i64>>,
    files: BTreeMap<String, &'a File>,
    /// Files that had the name of a newer one, with the path that they get instead.
    doubles: Vec<(Item, String)>,
    /// What is there but can't be shown here: it isn't deleted.
    hidden: BTreeSet<Item>,
    left: Vec<(String, String)>,
}

fn look_there(drive: &Drive, top: Option<i64>) -> Looked<'_> {
    let mut looked = Looked {
        folders: BTreeMap::from([(String::new(), top)]),
        files: BTreeMap::new(),
        doubles: Vec::new(),
        hidden: BTreeSet::new(),
        left: Vec::new(),
    };
    let mut files: BTreeMap<Option<i64>, Vec<&File>> = BTreeMap::new();
    for f in drive.files.iter().filter(|f| !f.trashed) {
        files.entry(f.folder).or_default().push(f);
    }
    let mut folders: BTreeMap<Option<i64>, Vec<&Folder>> = BTreeMap::new();
    for f in drive.folders.iter().filter(|f| !f.trashed) {
        folders.entry(f.parent).or_default().push(f);
    }
    let mut by_path: BTreeMap<String, Vec<&File>> = BTreeMap::new();
    // `None` for the path of a folder that can't be here: what is in it is only not deleted.
    let mut path_of = |before: &Option<String>, name: &Option<String>| {
        let before = before.as_ref()?;
        let path = format!("{before}{}", name.as_deref().unwrap_or("(no name)"));
        let why = match name {
            None => "The name does not open.",
            Some(n) if is_litter(n) => return None,
            Some(n) => match unfit(n, cfg!(windows)) {
                None => return Some(path),
                Some(why) => why,
            },
        };
        looked.left.push((path, why.to_string()));
        None
    };
    let mut stack = vec![(top, Some(String::new()))];
    // Each folder one time, whatever ring the answer has.
    let mut seen = BTreeSet::from([top]);
    while let Some((id, before)) = stack.pop() {
        for f in files.get(&id).into_iter().flatten() {
            // One that is still on its way, from here or from another computer.
            let on_its_way = f.parts.as_ref().is_some_and(|p| !p.finished());
            match path_of(&before, &f.name).filter(|_| !on_its_way) {
                Some(path) => by_path.entry(path).or_default().push(f),
                None => drop(looked.hidden.insert(f.item())),
            }
        }
        // Two computers can each make a folder with one name. Together they are one here.
        for f in folders.get(&id).into_iter().flatten() {
            if seen.insert(Some(f.id)) {
                let path = path_of(&before, &f.name);
                if let Some(path) = &path {
                    let first = looked.folders.entry(path.clone()).or_insert(Some(f.id));
                    *first = (*first).min(Some(f.id));
                }
                stack.push((Some(f.id), path.map(|p| format!("{p}/"))));
            }
        }
    }
    // Of two files with one name the newer keeps it, and both stay.
    let mut older = Vec::new();
    for (path, mut files) in by_path {
        files.sort_by_key(|f| (f.uploaded_at, f.id));
        if let Some(newest) = files.pop() {
            looked.files.insert(path.clone(), newest);
        }
        older.extend(files.into_iter().map(|f| (path.clone(), f)));
    }
    for (path, f) in older {
        let day = jiff::Timestamp::from_second(f.uploaded_at).unwrap_or_default();
        let day = day
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .to_string();
        let taken = |p: &String| looked.files.contains_key(p);
        let names = (1..).map(|n| second_name(&path, &day, n));
        if let Some(other) = names.into_iter().find(|p| !taken(p)) {
            looked.doubles.push((f.item(), other.clone()));
            looked.files.insert(other, f);
        }
    }
    looked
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
    /// What the member may still send, but for large files, which look at what is there already.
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

    fn path_is_free(&self, path: &str) -> Result<()> {
        match self.path(path).symlink_metadata() {
            Ok(_) => Err(fail(MOVED_ON)),
            Err(_) => Ok(()),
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

    /// Whether what came is what is here already. Then it isn't needed.
    fn same(&self, got: &Path, path: &str) -> Result<bool> {
        let mine = self.path(path);
        let same = same_bytes(got, &mine).map_err(|e| cannot("read", &mine, &e))?;
        if same {
            let _ = std::fs::remove_file(got);
        }
        Ok(same)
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
                if stamp.size > self.space && stamp.size <= crate::WHOLE {
                    return Err(fail("You do not have enough space for this file."));
                }
                let folder = self.folder_for(path)?;
                let old = self.files.get(path).copied();
                let item = self.me.send_path(&self.path(path), folder, self.progress)?;
                self.space = self.space.saturating_sub(stamp.size);
                if let Some(old) = old {
                    match self.me.trash(old.item()) {
                        // Another computer was faster. The next pass finds its file.
                        Err(e) if e.to_string() == "not found" => {}
                        done => done?,
                    }
                }
                // Its version isn't known before the next list, and the item is new anyway.
                let version = String::new();
                self.settle(path, stamp, There { item, version });
            }
            Step::Get(path) => {
                self.unchanged(path)?;
                let (got, there) = self.fetch(path)?;
                if let Some(stamp) = self.here.get(path).copied() {
                    let same = self.same(&got, path)?;
                    self.unchanged(path)?;
                    if same {
                        self.settle(path, stamp, there);
                        return Ok(());
                    }
                    self.put_away(path)?;
                }
                self.path_is_free(path)?;
                let stamp = self.move_here(&got, path)?;
                self.settle(path, stamp, there);
            }
            Step::Both(path) => {
                self.unchanged(path)?;
                let (got, there) = self.fetch(path)?;
                let mine = self.path(path);
                let same = self.same(&got, path)?;
                self.unchanged(path)?;
                if same {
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

/// One window at a time, for as long as the answer is held.
fn alone(root: &Path) -> Result<std::fs::File> {
    let lock = root.join(OWN).join("lock");
    let lock = std::fs::File::create(&lock).map_err(|e| cannot("write", &lock, &e))?;
    // Some file systems have no locks.
    if matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
        return Err(fail("Another n3xu5 window syncs this folder now."));
    }
    Ok(lock)
}

/// Forget what was removed more than [`KEPT_DAYS`] ago, and what came and found no place.
fn clean(root: &Path, today: Date) {
    let came = std::fs::read_dir(root.join(OWN).join("incoming"));
    for file in came.into_iter().flatten().flatten().map(|f| f.path()) {
        let old = file.metadata().and_then(|m| m.modified()).ok();
        let old = old
            .and_then(|t| t.elapsed().ok())
            .map(|age| age.as_secs() / 86_400);
        // One that isn't finished continues, but not for ever.
        let half = file.extension().is_some_and(|e| e == "unfinished");
        if !half || old.is_some_and(|days| days > KEPT_DAYS.unsigned_abs().into()) {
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
        let mut maker = std::fs::DirBuilder::new();
        maker.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            maker.mode(0o700);
        }
        maker.create(&own).map_err(|e| cannot("write", root, &e))?;
        let _alone = alone(root)?;
        let before = State::read(root).ok();
        let before = before.filter(|s| (s.member, s.folder) == (member, folder));
        State {
            member,
            folder,
            files: before.map(|s| s.files).unwrap_or_default(),
            again: true,
            removed: Default::default(),
            asked: false,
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
        State::read(root)?;
        let _alone = alone(root)?;
        // Read again, because the other window can have changed it before the lock was free.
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
        let mut looked = look_there(&drive, state.folder);
        for (item, path) in std::mem::take(&mut looked.doubles) {
            let name = path.rsplit('/').next().unwrap_or(&path);
            match self.rename(item, name) {
                Ok(()) => done.moved += 1,
                // It went a moment ago. The next pass sees what is there then.
                Err(MemberError::Failed(_)) => {
                    looked.files.remove(&path);
                    looked.hidden.insert(item);
                }
                Err(e) => return Err(e),
            }
        }
        let (here, not_here) = look_here(root)?;
        done.left.append(&mut looked.left);
        let there: InDrive = looked
            .files
            .iter()
            .map(|(path, f)| (path.clone(), version_of(f)))
            .collect();
        let day = today.to_string();
        let mut pass = Pass {
            me: self,
            root,
            day: day.clone(),
            folders: looked.folders,
            here,
            files: looked.files,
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
        if std::mem::take(&mut pass.state.again) {
            let here = &pass.here;
            pass.state.files.retain(|path, same| {
                here.get(path) == Some(&same.here) && there.get(path) == Some(&same.there)
            });
        }
        if pass.state.removed.0 != day && !pass.state.asked {
            pass.state.removed = (day, 0);
        }

        let mut steps = plan(&pass.here, &there, &pass.state.files);
        // A link, or a name that Drive can't have, isn't a deletion of what was there.
        steps.retain(|s| {
            let path = s.path();
            let under = |p: &str| path == p || path.starts_with(&format!("{p}/"));
            !not_here.iter().any(|(p, _)| under(p))
        });
        done.left.extend(not_here);
        let before = &pass.state.files;
        steps.retain(|s| {
            let hidden =
                matches!(s, Step::RemoveHere(p) if looked.hidden.contains(&before[p].there.item));
            if hidden {
                let why = "It is in your files, but the app cannot show it here.".to_string();
                done.left.push((s.path().to_string(), why));
            }
            !hidden
        });

        let deletes = |s: &Step| matches!(s, Step::TrashThere(_) | Step::RemoveHere(_));
        let here = pass.here.clone();
        let replaces = |s: &Step| matches!(s, Step::Get(p) if here.contains_key(p));
        let count = |which: &dyn Fn(&Step) -> bool| steps.iter().filter(|s| which(s)).count();
        let (gone, other) = (count(&deletes), count(&replaces));
        let asked = pass.state.asked;
        let many_deleted = {
            let all = pass.state.files.len();
            // Some at a time is many too.
            let today = pass.state.removed.1 + gone;
            let most = (all + pass.state.removed.1) / 4;
            // A question stays open until the member answers it.
            gone > 0
                && (asked
                    || today > MANY_A_DAY
                    || (today > 10 && today > most)
                    || (gone == all && all > 1))
        };
        let many_replaced = other > 10 && other > pass.state.files.len() / 2;
        let held = |s: &Step| (many_deleted && deletes(s)) || (many_replaced && replaces(s));
        let many = count(&held);
        let agreed = matches!(many_gone, Gone::Agree(n) if many <= n);
        pass.state.asked = false;
        if many_gone == Gone::PutBack {
            for step in &mut steps {
                if !deletes(step) && !held(step) {
                    continue;
                }
                // Without what was before, they are new on the side that has them. So they also come
                // back when this pass ends early.
                pass.state.files.remove(step.path());
                *step = match step.clone() {
                    Step::TrashThere(path) => Step::Get(path),
                    Step::RemoveHere(path) | Step::Get(path) => Step::Send(path),
                    other => other,
                };
            }
        } else if agreed && many_deleted {
            // They looked at these, so the count starts again.
            pass.state.removed.1 = 0;
        } else if !agreed && many > 0 {
            done.gone = Some(many);
            pass.state.asked = many_deleted;
            steps.retain(|s| !held(s));
        }
        let counts = !(agreed && many_deleted);
        let mut saved = std::time::Instant::now();
        let mut over = Ok(());
        for step in &steps {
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
                    _ => {
                        done.moved += 1;
                        pass.state.removed.1 += usize::from(counts && deletes(step));
                    }
                },
                // One that doesn't open doesn't stop the others.
                Err(e @ (MemberError::Failed(_) | MemberError::Keys(_))) if !progress.stopped() => {
                    done.left.push((step.path().to_string(), e.to_string()));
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
        // Two old ones that looked the same: which of them has the new name isn't clear.
        let twins = before(&[("a", 1, 1), ("b", 1, 2)]);
        let steps = plan(&here(&[("c", 1)]), &there(&[("a", 1), ("b", 2)]), &twins);
        let expected = [
            step(Step::TrashThere, "a"),
            step(Step::TrashThere, "b"),
            step(Step::Send, "c"),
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
    fn only_what_programs_leave_behind_is_litter() {
        for name in [
            ".n3xu5",
            ".N3xu5",
            ".DS_Store",
            "~$letter.docx",
            "film.mkv.0123456789ab.unfinished",
        ] {
            assert!(is_litter(name), "{name}");
        }
        for name in ["Novel.unfinished", "a.b.unfinished", "n3xu5", ".env"] {
            assert!(!is_litter(name), "{name}");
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
