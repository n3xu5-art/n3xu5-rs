//! Where the node keeps its things: the choices of the owner, the number of the month, the pass, and n3xu5's files. It
//! is one folder that only this user can open. The window makes it when the owner turns something on, and "Stop, and
//! remove everything" empties it. **The node never makes it,** so a folder that went away with the package stays away.

use std::fs::File;
use std::io::{Error, ErrorKind, Result, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::gate::{Month, Settings, Wait};

/// The package makes it, open to all users of the computer, and deletes it with all that is in it.
const PACKAGE: &str = "/var/lib/n3xu5-swarm";

const SETTINGS: &str = "settings.json";
const MONTH: &str = "month.json";
const STATUS: &str = "status.json";
const LOCK: &str = "lock";

/// What the window shows. The node writes it each second.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Status {
    /// Seconds since 1970. An old one means that no node runs.
    pub at: i64,
    pub waits: Option<Wait>,
    /// Upload now, in kbit/s, and to how many people.
    pub speed: u32,
    pub people: u32,
    /// Bytes of n3xu5's files that it keeps.
    pub kept: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder(PathBuf);

impl Folder {
    /// The folder of this user. It may not exist.
    pub fn of_user() -> Result<Folder> {
        let var = |k| std::env::var_os(k).filter(|v| !v.is_empty());
        if let Some(set) = var("N3XU5_SWARM_FOLDER") {
            return Ok(Folder(set.into()));
        }
        let none = || Error::new(ErrorKind::NotFound, "this user has no home folder");
        let home = || var("HOME").map(PathBuf::from).ok_or_else(none);
        let base = if cfg!(windows) {
            var("LOCALAPPDATA").map(PathBuf::from).ok_or_else(none)?
        } else if cfg!(target_os = "macos") {
            home()?.join("Library/Application Support")
        } else {
            #[cfg(unix)]
            if Path::new(PACKAGE).is_dir() {
                let user = rustix::process::getuid().as_raw();
                return Ok(Folder(Path::new(PACKAGE).join(user.to_string())));
            }
            match var("XDG_DATA_HOME") {
                Some(data) => data.into(),
                None => home()?.join(".local/share"),
            }
        };
        Ok(Folder(base.join("n3xu5-swarm")))
    }

    pub fn at(path: impl Into<PathBuf>) -> Folder {
        Folder(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn exists(&self) -> bool {
        self.0.is_dir()
    }

    /// Make the folder, closed for all others. One that is there already must belong to this user: in the folder of the
    /// package, another user could have made it first.
    pub fn make(&self) -> Result<()> {
        if let Some(above) = self.0.parent().filter(|p| !p.exists()) {
            std::fs::create_dir_all(above)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
            match std::fs::DirBuilder::new().mode(0o700).create(&self.0) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
            let is = std::fs::symlink_metadata(&self.0)?;
            if !is.is_dir() || is.uid() != rustix::process::getuid().as_raw() {
                let why = format!("{} belongs to another user", self.0.display());
                return Err(Error::new(ErrorKind::PermissionDenied, why));
            }
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700))
        }
        #[cfg(not(unix))]
        {
            match std::fs::create_dir(&self.0) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
            // The node runs with "low integrity" and can write only where this label is.
            let label = std::process::Command::new("icacls")
                .arg(&self.0)
                .args(["/setintegritylevel", "(OI)(CI)low"])
                .output()?;
            if label.status.success() {
                Ok(())
            } else {
                Err(Error::other("Windows did not open the folder for the node"))
            }
        }
    }

    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&std::fs::read(self.join(name)).ok()?).ok()
    }

    /// Write a file in one step, so that nobody reads half of it. It never makes the folder.
    pub fn write(&self, name: &str, what: &impl Serialize) -> Result<()> {
        let part = self.join(&format!("{name}.part"));
        let mut file = File::create(&part)?;
        file.write_all(&serde_json::to_vec(what)?)?;
        drop(file);
        std::fs::rename(part, self.join(name))
    }

    /// The choices of the owner. No file, or one that cannot be read, is "all off".
    pub fn settings(&self) -> Settings {
        self.read(SETTINGS).unwrap_or_default()
    }

    pub fn set_settings(&self, settings: &Settings) -> Result<()> {
        self.write(SETTINGS, settings)
    }

    pub fn month(&self) -> Month {
        self.read(MONTH).unwrap_or_default()
    }

    /// Count bytes, before they go.
    pub fn count(&self, month: &str, bytes: u64) -> Result<()> {
        self.write(MONTH, &self.month().with(month, bytes))
    }

    pub fn status(&self) -> Status {
        self.read(STATUS).unwrap_or_default()
    }

    pub fn set_status(&self, status: &Status) -> Result<()> {
        self.write(STATUS, status)
    }

    /// Only the holder of the lock is the node, or empties the folder. The system lets it go when the process ends.
    pub fn lock(&self) -> Result<Option<File>> {
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        let file = options.open(self.join(LOCK))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// "Stop, and remove everything." The node ends when the choices go away. Then all goes, but for the number of the
    /// month: without it, off and on again would start the limit at zero.
    pub fn stop_and_remove(&self, patience: Duration) -> Result<()> {
        if !self.exists() {
            return Ok(());
        }
        match std::fs::remove_file(self.join(SETTINGS)) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let end = Instant::now() + patience;
        let lock = loop {
            if let Some(lock) = self.lock()? {
                break lock;
            }
            if Instant::now() > end {
                let why = "All is off, but the node did not end. Close all n3xu5 apps, then press the button again.";
                return Err(Error::new(ErrorKind::TimedOut, why));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        for entry in std::fs::read_dir(&self.0)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == MONTH || name == LOCK {
                continue;
            }
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(entry.path())?;
            } else {
                std::fs::remove_file(entry.path())?;
            }
        }
        // Windows does not delete a file that is open.
        drop(lock);
        std::fs::remove_file(self.join(LOCK))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Here(Folder);

    impl Here {
        fn new(name: &str) -> Here {
            let name = format!("n3xu5-folder-{}-{name}", std::process::id());
            Here(Folder::at(std::env::temp_dir().join(name)))
        }

        fn all(&self) -> Vec<String> {
            let names = std::fs::read_dir(self.0.path()).unwrap();
            let mut names: Vec<_> = names
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Here {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.path());
        }
    }

    #[test]
    fn after_stop_only_the_number_of_the_month_stays() {
        let here = Here::new("stop");
        let f = &here.0;
        // Nothing there yet is not a fault.
        f.stop_and_remove(Duration::ZERO).unwrap();
        assert!(!f.exists());
        f.make().unwrap();
        let on = Settings {
            help: true,
            ..Settings::default()
        };
        f.set_settings(&on).unwrap();
        assert_eq!(f.settings(), on);
        f.count("2027-01", 7).unwrap();
        f.set_status(&Status::default()).unwrap();
        f.write("pass.json", &"pass").unwrap();
        std::fs::create_dir_all(f.join("files/2027.1.6")).unwrap();
        std::fs::write(f.join("files/2027.1.6/n3xu5.exe"), "x").unwrap();

        // A node runs, and ends when it sees that the choices are gone.
        let node = f.clone();
        let (tell, ready) = std::sync::mpsc::channel();
        let running = std::thread::spawn(move || {
            let lock = node.lock().unwrap().unwrap();
            tell.send(()).unwrap();
            while node.settings().help {
                std::thread::sleep(Duration::from_millis(5));
            }
            drop(lock);
        });
        ready.recv().unwrap();
        assert!(f.lock().unwrap().is_none(), "only one can be the node");
        f.stop_and_remove(Duration::from_secs(5)).unwrap();
        running.join().unwrap();
        assert_eq!(here.all(), ["month.json"]);
        assert_eq!(f.month().used("2027-01"), 7);
        assert!(!f.settings().help);
        f.stop_and_remove(Duration::ZERO).unwrap();
        assert_eq!(here.all(), ["month.json"]);
    }

    #[test]
    fn a_node_that_hangs_is_off_and_the_person_hears_it() {
        let here = Here::new("hangs");
        let f = &here.0;
        f.make().unwrap();
        f.set_settings(&Settings::default()).unwrap();
        let _held = f.lock().unwrap().unwrap();
        let said = f.stop_and_remove(Duration::ZERO).unwrap_err().to_string();
        assert!(said.contains("Close all n3xu5 apps"));
        assert_eq!(here.all(), ["lock"]);
    }

    #[test]
    fn a_folder_that_went_away_stays_away() {
        let here = Here::new("away");
        let f = &here.0;
        assert!(f.count("2027-01", 1).is_err());
        assert!(f.set_status(&Status::default()).is_err());
        assert!(f.lock().is_err());
        assert!(!f.exists());
        assert_eq!(f.settings(), Settings::default());
    }

    #[cfg(unix)]
    #[test]
    fn it_is_closed_for_others_and_never_the_folder_of_another() {
        use std::os::unix::fs::{MetadataExt as _, symlink};
        let here = Here::new("closed");
        let f = &here.0;
        f.make().unwrap();
        f.make().unwrap();
        assert_eq!(std::fs::metadata(f.path()).unwrap().mode() & 0o777, 0o700);
        std::fs::remove_dir(f.path()).unwrap();
        // A link that another user put there first.
        symlink("/tmp", f.path()).unwrap();
        assert!(f.make().is_err());
        std::fs::remove_file(f.path()).unwrap();
    }
}
