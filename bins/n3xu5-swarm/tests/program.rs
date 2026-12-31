//! The program itself in the closed box of Windows, of a Mac and of Linux: it finds our server by its name, examines the
//! certificate, reads a signed list, and keeps the file. `tests/site` is that server: this repository on GitHub.
//! `.github/workflows/swarm.yml` runs it. `scripts/swarm-homes.sh` tests how nodes meet.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use n3xu5_release::Trust;
use n3xu5_swarm::system::System;
use n3xu5_swarm_base::folder::Folder;
use n3xu5_swarm_base::gate::{Settings, Wait};

const LIST: &str = include_str!("site/app/list.asc");
const SIZE: u64 = 1_500_000;

#[derive(serde::Deserialize)]
struct Keys {
    keys: [String; 2],
}

fn trust() -> Trust {
    let (start, end) = (LIST.find('{').unwrap(), LIST.rfind('}').unwrap());
    let list: Keys = serde_json::from_str(&LIST[start..=end]).unwrap();
    Trust {
        keys: list.keys,
        ..Trust::default()
    }
}

/// Run `stay`, as an app does, until its state is `done`.
fn stay(exe: &Path, folder: &Folder, files: &str, done: impl Fn(Option<Wait>, u64) -> bool) {
    let mut helper = Command::new(exe)
        .arg("stay")
        .env("N3XU5_SWARM_FOLDER", folder.path())
        .env("N3XU5_FILES", files)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let day = jiff::Timestamp::now().as_second().div_euclid(86_400);
    // No computer has this address (RFC 5737), so there is no meeting point.
    let meet = format!(r#"{{"at":"192.0.2.1:4443","id":"{}"}}"#, "0".repeat(64));
    let mut input = helper.stdin.take().unwrap();
    writeln!(input, r#"{{"pass":"{day}.x","meet":{meet}}}"#).unwrap();
    let start = Instant::now();
    let is = loop {
        std::thread::sleep(Duration::from_millis(100));
        let is = folder.status();
        if done(is.waits, is.kept) || start.elapsed() > Duration::from_secs(60) {
            break is;
        }
    };
    // The app closes, so the helper ends.
    drop(input);
    assert!(helper.wait().unwrap().success());
    assert!(
        done(is.waits, is.kept),
        "{is:?}, and this computer is {:#?}",
        System::default().look()
    );
}

#[test]
#[ignore = "it needs the internet, and this commit on GitHub"]
fn the_node_gets_our_files_from_inside_its_box() {
    let files =
        std::env::var("N3XU5_TEST_FILES").expect("the address of tests/site on the internet");
    let dir = std::env::temp_dir().join(format!("n3xu5-program-{}", std::process::id()));
    let folder = Folder::at(dir.join("swarm"));
    folder.make().unwrap();
    std::fs::write(
        folder.work().join("trust.json"),
        serde_json::to_vec(&trust()).unwrap(),
    )
    .unwrap();
    let (now, _) = System::default().look();
    let settings = Settings {
        help: true,
        networks: vec![now.network.expect("a connection")],
        // The computers of GitHub do not say what kind of power and connection they have.
        battery: true,
        metered: true,
        ..Settings::default()
    };
    folder.set_settings(&settings).unwrap();
    let mut exe = PathBuf::from(env!("CARGO_BIN_EXE_n3xu5-swarm"));
    if cfg!(windows) {
        // The installer puts a second copy there, and gives it the label. Without the label, nothing starts.
        let (keeper, worker) = (
            dir.join("n3xu5-swarm.exe"),
            dir.join("n3xu5-swarm-work.exe"),
        );
        std::fs::copy(&exe, &worker).unwrap();
        std::fs::copy(&exe, &keeper).unwrap();
        exe = keeper;
        stay(&exe, &folder, &files, |waits, _| waits == Some(Wait::Box));
        let label = Command::new("icacls")
            .arg(&worker)
            .args(["/setintegritylevel", "low"])
            .status();
        assert!(label.unwrap().success());
    }
    if cfg!(target_os = "macos") {
        // Without the box of the keeper, the worker does not start.
        let order = format!(
            r#"{{"used":{{"month":"","bytes":0}},"server":[],"order":{{"folder":{:?},"files":"","way":{{"ip":"127.0.0.1","interface":"lo0","index":1}},"pass":"","meet":{{"at":"192.0.2.1:1","id":""}},"work":{{"Get":{{"name":"x"}}}}}}}}"#,
            folder.work()
        );
        let mut open = Command::new(&exe)
            .arg("work")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(open.stdin.take().unwrap(), "{order}").unwrap();
        let ended = open.wait().unwrap();
        assert_eq!(ended.code(), Some(n3xu5_swarm::keeper::OPEN_BOX.into()));
    }
    stay(&exe, &folder, &files, |waits, kept| {
        waits.is_none() && kept == SIZE
    });
    // All of it goes with one press.
    folder.stop_and_remove(Duration::from_secs(5)).unwrap();
    let left: Vec<_> = std::fs::read_dir(folder.path())
        .map(|all| all.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert_eq!(left, ["month.json"]);
    std::fs::remove_dir_all(dir).unwrap();
}
