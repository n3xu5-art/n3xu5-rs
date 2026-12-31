//! Add-ons (`docs/design/SWARM.md` §16.2): programs of n3xu5 that a person installs beside the app, and that go away
//! without it. The app knows only that they exist. It looks for them in one place, which has the same protection as the
//! app, and believes nothing that they say without its own check.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Duration;

use n3xu5_release::{File, Trouble};
use serde::Deserialize;

/// Changes only when the words between the app and an add-on change.
const INTERFACE: u32 = 1;
const PAPER: &str = "addon.json";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Addon {
    pub interface: u32,
    pub name: String,
    pub version: String,
    /// Its two programs, by name: the window, and the helper.
    window: String,
    helper: String,
    /// What the list of new versions calls its installer, if it has one of its own.
    #[serde(default)]
    pub file: Option<String>,
    /// The start of the name of the AppImage that has the app and this.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(skip)]
    programs: PathBuf,
}

/// All add-ons for the app that runs as `exe`.
pub fn find(exe: &Path) -> Vec<Addon> {
    // Each folder with a paper, and where the programs of that add-on are.
    let mut places: Vec<(PathBuf, PathBuf)> = Vec::new();
    let inside = |dir: Option<&Path>| -> Vec<PathBuf> {
        let all = dir.and_then(|d| std::fs::read_dir(d).ok());
        all.into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect()
    };
    let up = |n| exe.ancestors().nth(n);
    let beside = |dir: &Path, end: &str| {
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        name.starts_with("n3xu5 ") && name.ends_with(end)
    };
    if cfg!(target_os = "macos") {
        // /Applications/n3xu5.app/Contents/MacOS/n3xu5, and beside it "n3xu5 <name>.app".
        for app in inside(up(4)).into_iter().filter(|d| beside(d, ".app")) {
            let contents = app.join("Contents");
            places.push((contents.join("Resources"), contents.join("MacOS")));
        }
    } else if cfg!(windows) {
        // …\Programs\n3xu5\n3xu5.exe, and beside it "n3xu5 <name>".
        for dir in inside(up(2)).into_iter().filter(|d| beside(d, "")) {
            places.push((dir.clone(), dir));
        }
    } else {
        // /usr/bin/n3xu5 and /usr/lib/n3xu5/addons/<name>, also in an AppImage.
        let addons = up(2).map(|usr| usr.join("lib/n3xu5/addons"));
        for dir in inside(addons.as_deref()) {
            places.push((dir.clone(), dir));
        }
    }
    let mut found: Vec<Addon> = places
        .into_iter()
        .filter_map(|(paper, programs)| Addon::read(&paper, programs))
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

impl Addon {
    fn read(paper: &Path, programs: PathBuf) -> Option<Addon> {
        let text = std::fs::read(paper.join(PAPER)).ok()?;
        let is: Addon = serde_json::from_slice(&text).ok()?;
        let plain = |name: &str| {
            !name.is_empty()
                && !name.starts_with('.')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        (plain(&is.window) && plain(&is.helper)).then_some(Addon { programs, ..is })
    }

    /// What to do if this app and this add-on do not know each other's words.
    pub fn trouble(&self) -> Option<String> {
        let (name, app) = (&self.name, crate::VERSION);
        match self.interface.cmp(&INTERFACE) {
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Less => Some(format!(
                "Your {name} ({}) is too old for this n3xu5 ({app}). Get the new version of {name}.",
                self.version
            )),
            std::cmp::Ordering::Greater => Some(format!(
                "Your n3xu5 ({app}) is too old for {name} ({}). Get the new version of n3xu5.",
                self.version
            )),
        }
    }

    fn run(&self, program: &str) -> Command {
        let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
        let mut run = Command::new(self.programs.join(name));
        // No black window of a terminal.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut run, 0x0800_0000);
        run.stdin(Stdio::null());
        run
    }

    pub fn open(&self) -> std::io::Result<()> {
        let mut child = self.run(&self.window).spawn()?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// Get this file, if the helper has a way to it. `to` is our own copy, and each piece of it is examined on its way
    /// there: the helper could change its own file after a look at it. `stop` ends the helper.
    pub fn get(&self, file: &File, to: &Path, stop: &dyn Fn() -> bool) -> Result<(), Trouble> {
        let failed = |e: std::io::Error| Trouble::Failed(e.to_string());
        let mut run = self.run(&self.helper);
        run.args(["get", &file.name]);
        run.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = Running(run.spawn().map_err(failed)?);
        // It stops when this closes.
        let _open = child.0.stdin.take();
        while child.0.try_wait().map_err(failed)?.is_none() {
            if stop() {
                return Err(Trouble::Stopped);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut said = String::new();
        if let Some(out) = child.0.stdout.take() {
            let mut out = BufReader::new(out.take(4096));
            out.read_line(&mut said).map_err(failed)?;
        }
        let from = Path::new(said.trim_end());
        let is_file = std::fs::symlink_metadata(from).is_ok_and(|is| is.is_file());
        if !from.is_absolute() || !is_file {
            return Err(Trouble::Failed("the helper has no such file".into()));
        }
        let mut from = std::fs::File::open(from).map_err(failed)?;
        let mut i = 0;
        file.assemble(to, || {
            let Some((_, len)) = file.span(i) else {
                return Ok(None);
            };
            let mut piece = vec![0; len];
            from.read_exact(&mut piece).map_err(failed)?;
            i += 1;
            Ok(Some((i - 1, piece)))
        })
    }
}

/// Ends with us.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The helpers that run now. Each one ends when its input closes, so also when the app ends in any way.
#[derive(Default)]
pub struct Helpers(Vec<(PathBuf, Running, ChildStdin)>);

impl Helpers {
    /// Start those that do not run, and tell all of them the pass of the day.
    pub fn tell(&mut self, addons: &[Addon], pass: &serde_json::Value) {
        self.0
            .retain_mut(|(_, child, _)| matches!(child.0.try_wait(), Ok(None)));
        for addon in addons.iter().filter(|a| a.trouble().is_none()) {
            if self.0.iter().any(|(at, ..)| *at == addon.programs) {
                continue;
            }
            let mut run = addon.run(&addon.helper);
            run.arg("stay").stdin(Stdio::piped()).stdout(Stdio::null());
            let Ok(mut child) = run.spawn() else { continue };
            if let Some(input) = child.stdin.take() {
                self.0.push((addon.programs.clone(), Running(child), input));
            }
        }
        for (.., input) in &mut self.0 {
            let _ = writeln!(input, "{pass}").and_then(|()| input.flush());
        }
    }

    /// Their input closes, and they have a moment to end.
    pub fn end(&mut self) {
        let running: Vec<_> = self.0.drain(..).map(|(_, child, _)| child).collect();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            drop(running);
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// One test at a time. If one starts a program while another writes its own, the system says "text file busy".
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn alone() -> std::sync::MutexGuard<'static, ()> {
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A place as the system has it, with the app and an add-on whose helper is this script.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str, interface: u32, helper: &str) -> Place {
            let dir =
                std::env::temp_dir().join(format!("n3xu5-addon-{}-{name}", std::process::id()));
            let (paper, programs) = if cfg!(target_os = "macos") {
                let contents = dir.join("n3xu5 extra.app/Contents");
                (contents.join("Resources"), contents.join("MacOS"))
            } else {
                let one = dir.join("usr/lib/n3xu5/addons/extra");
                (one.clone(), one)
            };
            std::fs::create_dir_all(&paper).unwrap();
            std::fs::create_dir_all(&programs).unwrap();
            let text = format!(
                r#"{{"interface":{interface},"id":"extra","name":"extra","version":"2027.1.6","window":"window","helper":"helper"}}"#
            );
            std::fs::write(paper.join(PAPER), text).unwrap();
            let helper = format!("#!/bin/sh\nD='{}'\n{helper}\n", dir.display());
            std::fs::write(programs.join("helper"), helper).unwrap();
            let run = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(programs.join("helper"), run).unwrap();
            Place(dir)
        }

        fn exe(&self) -> PathBuf {
            self.0.join(if cfg!(target_os = "macos") {
                "n3xu5.app/Contents/MacOS/n3xu5"
            } else {
                "usr/bin/n3xu5"
            })
        }

        fn until(&self, name: &str, text: &str) {
            for _ in 0..500 {
                if std::fs::read_to_string(self.0.join(name)).is_ok_and(|t| t == text) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("not in 5 seconds: {text}");
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn file(bytes: &[u8]) -> File {
        use sha2::Digest as _;
        let hash: String = sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        File {
            name: "n3xu5-macos.dmg".into(),
            size: bytes.len() as u64,
            sha256: hash.clone(),
            pieces: vec![hash],
        }
    }

    #[test]
    fn without_an_add_on_there_is_nothing_and_with_another_interface_it_does_not_run() {
        let _alone = alone();
        let place = Place::new("old", 0, "echo ran >\"$D/ran\"");
        assert!(find(Path::new("/nowhere/at/all/usr/bin/n3xu5")).is_empty());
        let old = find(&place.exe());
        assert!(
            old[0]
                .trouble()
                .unwrap()
                .contains("Get the new version of extra")
        );
        let new = Place::new("new", 2, "");
        let trouble = find(&new.exe())[0].trouble().unwrap();
        assert!(
            trouble.contains("Get the new version of n3xu5"),
            "{trouble}"
        );
        let mut helpers = Helpers::default();
        helpers.tell(&old, &serde_json::json!({}));
        assert!(helpers.0.is_empty());
        // A program somewhere else is not one of an add-on.
        let paper = place.0.join("paper");
        std::fs::create_dir(&paper).unwrap();
        let text =
            r#"{"interface":1,"name":"x","version":"1","window":"../../bin/sh","helper":"h"}"#;
        std::fs::write(paper.join(PAPER), text).unwrap();
        assert_eq!(Addon::read(&paper, paper.clone()), None);
    }

    #[test]
    fn a_helper_hears_each_pass_and_ends_with_the_app() {
        let _alone = alone();
        let place = Place::new(
            "stay",
            1,
            "[ \"$1\" = stay ] || exit 1\ncat >\"$D/heard\"\necho ended >\"$D/ended\"",
        );
        let addons = find(&place.exe());
        let mut helpers = Helpers::default();
        helpers.tell(&addons, &serde_json::json!({ "pass": "one" }));
        helpers.tell(&addons, &serde_json::json!({ "pass": "two" }));
        assert_eq!(helpers.0.len(), 1);
        place.until("heard", "{\"pass\":\"one\"}\n{\"pass\":\"two\"}\n");
        helpers.end();
        place.until("ended", "ended\n");
    }

    #[test]
    fn a_file_from_a_helper_is_examined_and_a_bad_one_does_not_arrive() {
        let _alone = alone();
        let good = b"a new version of n3xu5".as_slice();
        let place = Place::new(
            "get",
            1,
            "[ \"$1\" = get ] && [ \"$2\" = n3xu5-macos.dmg ] && echo \"$D/$(cat \"$D/which\")\"",
        );
        let addon = &find(&place.exe())[0];
        let to = place.0.join("mine");
        let get = |which: &str| {
            std::fs::write(place.0.join("which"), which).unwrap();
            addon.get(&file(good), &to, &|| false)
        };
        std::fs::write(place.0.join("bad"), "a bad version of n3xu5").unwrap();
        std::fs::write(place.0.join("short"), "a new").unwrap();
        std::fs::write(place.0.join("good"), good).unwrap();
        std::os::unix::fs::symlink(place.0.join("good"), place.0.join("link")).unwrap();
        for which in ["bad", "short", "none", "", "link"] {
            assert!(get(which).is_err(), "{which}");
            assert!(!to.exists(), "{which}");
        }
        get("good").unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), good);
    }

    #[test]
    fn a_person_can_stop_a_helper_that_hangs() {
        let _alone = alone();
        let place = Place::new("hang", 1, "sleep 60");
        let addon = &find(&place.exe())[0];
        let start = std::time::Instant::now();
        let stopped = addon.get(&file(b"x"), &place.0.join("mine"), &|| {
            start.elapsed() > Duration::from_millis(200)
        });
        assert_eq!(stopped, Err(Trouble::Stopped));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
