//! A new version of the app (`docs/design/SWARM.md` §13, S-2): which file is the one for this computer, where it goes,
//! and how it starts. `n3xu5-release` examines the list and the file. A package of apt, dnf or pacman gets its new
//! version from the system, so it has none of this.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use n3xu5_member::Progress;
use n3xu5_release::{File, List};

/// How this app was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Windows,
    Mac,
    /// The AppImage that runs now.
    AppImage(PathBuf),
}

/// What the app knows about a new version. The window shows it on each screen.
#[derive(Debug, Clone)]
pub struct Fresh {
    /// What it is a new version of, and which version is here now.
    pub name: String,
    pub now: String,
    pub list: List,
    pub file: File,
    pub kind: Kind,
    pub state: State,
}

#[derive(Debug, Clone)]
pub enum State {
    Offered,
    Coming(Arc<Progress>),
    Here(PathBuf),
}

impl PartialEq for Fresh {
    fn eq(&self, other: &Fresh) -> bool {
        (&self.list, &self.file, &self.kind) == (&other.list, &other.file, &other.kind)
    }
}

impl Kind {
    /// `exe` is the program that runs. An AppImage gives its two names to each program that it starts, so they count
    /// only if this program is inside the one that they name.
    pub fn of_this(appimage: Option<PathBuf>, appdir: Option<PathBuf>, exe: &Path) -> Option<Kind> {
        if cfg!(windows) {
            Some(Kind::Windows)
        } else if cfg!(target_os = "macos") {
            Some(Kind::Mac)
        } else {
            appdir.filter(|dir| dir.is_absolute() && exe.starts_with(dir))?;
            appimage.map(Kind::AppImage)
        }
    }

    /// `image` is the start of the name of an AppImage that has add-ons too.
    pub fn file_name(&self, image: Option<&str>) -> String {
        let image = image.unwrap_or("n3xu5");
        match self {
            Kind::Windows => "n3xu5-windows-setup.exe".to_string(),
            Kind::Mac => "n3xu5-macos.dmg".to_string(),
            Kind::AppImage(_) => format!("{image}-linux-{}.AppImage", std::env::consts::ARCH),
        }
    }

    /// Where the new file goes: an installer to Downloads with its version in its name, and an AppImage beside the old
    /// one, whose place it takes in [`Kind::finish`].
    pub fn place(&self, name: &str, version: &str, downloads: &Path) -> PathBuf {
        match self {
            Kind::AppImage(old) => {
                let mut name = old.as_os_str().to_owned();
                name.push(".new");
                PathBuf::from(name)
            }
            _ => {
                let (stem, end) = name.rsplit_once('.').unwrap_or((name, ""));
                downloads.join(format!("{stem}-{version}.{end}"))
            }
        }
    }

    /// The file is good and at its place. An AppImage takes the place of the old one now.
    pub fn finish(&self, at: PathBuf) -> std::io::Result<PathBuf> {
        let Kind::AppImage(old) = self else {
            return Ok(at);
        };
        std::fs::set_permissions(&at, std::fs::metadata(old)?.permissions())?;
        std::fs::rename(&at, old)?;
        Ok(old.clone())
    }

    /// Start the installer, or show what is in the disk image.
    pub fn open(&self, at: &Path) -> std::io::Result<()> {
        let mut run = match self {
            Kind::Windows => std::process::Command::new(at),
            Kind::Mac => {
                let mut open = std::process::Command::new("open");
                open.arg(at);
                open
            }
            Kind::AppImage(_) => return Ok(()),
        };
        let mut child = run.spawn()?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_gets_its_own_file_at_its_own_place() {
        let downloads = Path::new("/home/sam/Downloads");
        let image = Kind::AppImage(PathBuf::from("/home/sam/apps/n3xu5.AppImage"));
        let at = |kind: &Kind| {
            let place = kind.place(&kind.file_name(None), "2027.1.6", downloads);
            place.display().to_string()
        };
        assert_eq!(
            at(&Kind::Windows),
            "/home/sam/Downloads/n3xu5-windows-setup-2027.1.6.exe"
        );
        assert_eq!(
            at(&Kind::Mac),
            "/home/sam/Downloads/n3xu5-macos-2027.1.6.dmg"
        );
        assert_eq!(at(&image), "/home/sam/apps/n3xu5.AppImage.new");
        assert!(image.file_name(None).starts_with("n3xu5-linux-"));
        let more = image.file_name(Some("n3xu5-with-extra"));
        assert!(more.starts_with("n3xu5-with-extra-linux-"));
        // The system updates its own packages.
        #[cfg(target_os = "linux")]
        {
            let of = |dir: Option<&str>, exe: &str| {
                let old = Some("/home/sam/apps/n3xu5.AppImage".into());
                Kind::of_this(old, dir.map(PathBuf::from), Path::new(exe))
            };
            let inside = "/tmp/.mount_n3x/usr/bin/n3xu5";
            assert_eq!(Kind::of_this(None, None, Path::new(inside)), None);
            assert_eq!(of(Some("/tmp/.mount_n3x"), inside), Some(image));
            // Started from the terminal of another AppImage: that one is not ours to replace.
            assert_eq!(of(Some("/tmp/.mount_editor"), "/usr/bin/n3xu5"), None);
            assert_eq!(of(None, inside), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_new_appimage_takes_the_place_of_the_old_one() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("n3xu5-fresh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("my n3xu5.AppImage");
        std::fs::write(&old, "old").unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
        let kind = Kind::AppImage(old.clone());
        let new = kind.place("x", "2027.1.6", &dir);
        std::fs::write(&new, "new").unwrap();
        assert_eq!(kind.finish(new.clone()).unwrap(), old);
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "new");
        assert_eq!(
            std::fs::metadata(&old).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert!(!new.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
