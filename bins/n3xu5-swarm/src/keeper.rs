//! What a n3xu5 app starts: `stay`, and `get <name>`. It decides if a worker may run, and ends it when that changes.
//!
//! The keeper is not in a box, so it takes little from the worker: short lines ([`Word`]) and nothing from its folder.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{IpAddr, ToSocketAddrs as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use n3xu5_swarm_base::folder::{Folder, GETTING, NODE, Status};
use n3xu5_swarm_base::gate::{Settings, Wait};
use n3xu5_swarm_base::wire;

use crate::node::host;
use crate::order::{Ask, Order, Start, Ticket, Word, got};
use crate::system::{System, within};

/// The app writes the pass to it, and the window reads it when no app is open.
const PASS: &str = "pass.json";
const LOOK: Duration = Duration::from_millis(500);
/// After a worker ended by itself.
const REST: Duration = Duration::from_secs(60);
/// The number with which a worker says that its box is open.
pub const OPEN_BOX: u8 = 3;
/// No word of a worker is longer.
const LINE: u64 = 1024;
/// How long the system may look for the address of our server.
const FIND: Duration = Duration::from_secs(5);

fn seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Our server for files.
fn files() -> String {
    let set = std::env::var("N3XU5_FILES").ok().filter(|v| !v.is_empty());
    set.unwrap_or_else(|| n3xu5_release::SITE.to_string())
}

/// The addresses of our server. The system finds them, as for each app.
fn find(files: &str) -> Vec<IpAddr> {
    let files = files.to_string();
    let found = within(FIND, move || {
        let all = host(&files)?.to_socket_addrs().ok()?;
        Some(all.map(|a| a.ip()).collect::<Vec<_>>())
    });
    let mut all = found.flatten().unwrap_or_default();
    all.retain(|ip| matches!(ip, IpAddr::V4(ip) if wire::is_public(*ip)));
    all
}

/// The last words of a worker.
#[derive(Default)]
struct Heard {
    now: Option<Word>,
    got: bool,
}

struct Worker {
    folder: Folder,
    order: Order,
    child: Child,
    input: Option<ChildStdin>,
    heard: Arc<Mutex<Heard>>,
    hears: JoinHandle<()>,
    /// The bytes of it that are in the count of the month.
    counted: u64,
}

impl Worker {
    fn start(folder: &Folder, order: Order) -> std::io::Result<Worker> {
        let start = Start {
            used: folder.month(),
            server: find(&order.files),
            order,
        };
        let mut run = command(&start.order)?;
        run.env_clear();
        for name in ["HOME", "PATH", "SystemRoot", "TZ"] {
            if let Some(is) = std::env::var_os(name) {
                run.env(name, is);
            }
        }
        let mut child = run.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        let mut input = child.stdin.take();
        if let Some(input) = &mut input {
            let mut line = serde_json::to_vec(&start)?;
            line.push(b'\n');
            input.write_all(&line)?;
        }
        let heard = Arc::new(Mutex::new(Heard::default()));
        let (hear, out) = (heard.clone(), child.stdout.take());
        let hears = std::thread::spawn(move || {
            let Some(out) = out else { return };
            let mut out = BufReader::new(out);
            loop {
                let mut line = Vec::new();
                let read = out.by_ref().take(LINE).read_until(b'\n', &mut line);
                // The end, or something that is not a word.
                let (Ok(_), Ok(word)) = (read, serde_json::from_slice(&line)) else {
                    return;
                };
                let mut heard = hear.lock().unwrap_or_else(PoisonError::into_inner);
                match word {
                    Word::Got => heard.got = true,
                    now => heard.now = Some(now),
                }
            }
        });
        Ok(Worker {
            folder: folder.clone(),
            order: start.order,
            child,
            input,
            heard,
            hears,
            counted: 0,
        })
    }

    fn ended(&mut self) -> Option<Option<i32>> {
        self.child.try_wait().ok().flatten().map(|s| s.code())
    }

    fn got(&self) -> bool {
        let heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        heard.got
    }

    /// Put what the worker said into the count of the month and the state that the window shows.
    fn note(&mut self) {
        let now = {
            let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
            heard.now.take()
        };
        let Some(Word::Now {
            ready,
            speed,
            people,
            kept,
            moved,
        }) = now
        else {
            return;
        };
        let new = moved.saturating_sub(self.counted);
        if new > 0 && self.folder.count(&crate::node::month(), new).is_ok() {
            self.counted = moved;
        }
        let _ = self.folder.set_status(&Status {
            at: seconds(),
            waits: (!ready).then_some(Wait::Server),
            speed,
            people,
            kept,
        });
    }
}

impl Drop for Worker {
    /// Its input ends, so it says goodbye. If it does not, the system ends it.
    fn drop(&mut self) {
        drop(self.input.take());
        let end = Instant::now() + Duration::from_millis(300);
        while self.ended().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        while !self.hears.is_finished() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.note();
    }
}

/// On Linux, this is the program that runs now, also after an update of the package put another one in its place.
#[cfg(target_os = "linux")]
fn command(_: &Order) -> std::io::Result<Command> {
    use std::os::unix::process::CommandExt as _;
    let mut run = Command::new("/proc/self/exe");
    run.arg0("n3xu5-swarm").arg("work");
    Ok(run)
}

/// Windows puts a program in the box by a label on its file. So the worker is a second copy of this program, and the
/// installer gives that one the label.
#[cfg(windows)]
fn command(_: &Order) -> std::io::Result<Command> {
    let mut run = Command::new(std::env::current_exe()?.with_file_name("n3xu5-swarm-work.exe"));
    run.arg("work");
    // No black window.
    std::os::windows::process::CommandExt::creation_flags(&mut run, 0x0800_0000);
    Ok(run)
}

/// A Mac: the worker reads nothing of any user but its own folder, writes only that, starts nothing, and asks no other
/// program for anything but the certificates of the system.
#[cfg(target_os = "macos")]
fn command(order: &Order) -> std::io::Result<Command> {
    const BOX: &str = r#"(version 1)
(allow default)
(deny file-read-data (subpath "/Users") (subpath "/Volumes"))
(deny file-write*)
(allow file-read-data file-write* (subpath (param "FOLDER")))
(allow file-read-data (literal (param "EXE")))
(allow file-write* (literal "/dev/null"))
(deny process-fork)
(deny process-exec*)
(allow process-exec* (literal (param "EXE")))
(deny process-info* (target others))
(deny signal (target others))
(deny lsopen)
(deny appleevent-send)
(deny iokit-open*)
(deny mach-register)
(deny mach-lookup)
(allow mach-lookup
  (global-name "com.apple.SecurityServer")
  (global-name "com.apple.trustd")
  (global-name "com.apple.trustd.agent"))"#;
    let real = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let exe = real(&std::env::current_exe()?);
    let mut run = Command::new("/usr/bin/sandbox-exec");
    run.arg("-D")
        .arg(format!("FOLDER={}", real(&order.folder).display()));
    run.arg("-D").arg(format!("EXE={}", exe.display()));
    run.args(["-p", BOX]).arg(exe).arg("work");
    Ok(run)
}

/// What the app writes to our input. When it ends, the app is gone.
fn app() -> Receiver<Ticket> {
    let (tell, hears) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(ticket) = serde_json::from_str::<Ticket>(&line)
                && tell.send(ticket).is_err()
            {
                break;
            }
        }
    });
    hears
}

/// What the owner permits at this moment.
fn order(
    folder: &Folder,
    settings: &Settings,
    system: &mut System,
    get: Option<&str>,
) -> Result<Order, Wait> {
    let (now, way) = system.look();
    let used = folder.month();
    // A new month, or a clock that is right again.
    if used.with(&now.month, 0) != used {
        let _ = folder.count(&now.month, 0);
    }
    let ticket: Option<Ticket> = folder.read(PASS);
    let ask = Ask {
        settings,
        now: &now,
        way: way.as_ref(),
        ticket: ticket.as_ref(),
        seconds: seconds(),
        folder: folder.work(),
        files: &files(),
    };
    match get {
        Some(name) => ask.get(name),
        None => ask.node(folder.month().used(&now.month)),
    }
}

/// Be there for one app, as long as its input is open. While the owner permits it, and no other app has one, this
/// computer is a node.
pub fn stay(folder: &Folder) {
    let hears = app();
    let mut system = System::default();
    let mut ticket: Option<Ticket> = None;
    let mut new = false;
    // The lock is the node. It outlives the worker, so that two apps do not take turns.
    let mut lock = None;
    let mut worker: Option<Worker> = None;
    let mut rest: Option<(Instant, Wait)> = None;
    loop {
        match hears.recv_timeout(LOOK) {
            Ok(t) => {
                ticket = Some(t);
                new = true;
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            // The app is gone.
            Err(RecvTimeoutError::Disconnected) => return drop(worker),
        }
        let settings = folder.settings();
        // Another app can have a newer one. The folder has the newest.
        if new && (settings.help || settings.get) {
            new = folder.write(PASS, &ticket).is_err();
        }
        if !settings.help {
            worker = None;
            lock = None;
            continue;
        }
        if lock.is_none() {
            lock = folder.lock(NODE).ok().flatten();
        }
        if lock.is_none() {
            continue;
        }
        let order = order(folder, &settings, &mut system, None);
        if let Some(w) = &mut worker {
            w.note();
            if order.as_ref().is_ok_and(|o| *o == w.order) {
                match w.ended() {
                    None => continue,
                    Some(code) if code == Some(OPEN_BOX.into()) => {
                        rest = Some((Instant::now(), Wait::Box));
                    }
                    Some(_) => rest = Some((Instant::now(), Wait::Server)),
                }
            }
            worker = None;
        }
        let resting = rest
            .filter(|(at, _)| at.elapsed() < REST)
            .map(|(_, why)| why);
        let waits = match (order, resting) {
            (Err(why), _) | (Ok(_), Some(why)) => why,
            (Ok(order), None) => match Worker::start(folder, order) {
                Ok(w) => {
                    worker = Some(w);
                    continue;
                }
                Err(_) => {
                    rest = Some((Instant::now(), Wait::Box));
                    Wait::Box
                }
            },
        };
        let _ = folder.set_status(&Status {
            at: seconds(),
            waits: Some(waits),
            kept: folder.status().kept,
            ..Status::default()
        });
    }
}

/// Get one of our files from nodes and from our server, and say where it is. `None` if the owner did not turn this on, or
/// if it does not work now: the app then uses our server by itself. The app must examine the file while it makes its own
/// copy.
pub fn get(folder: &Folder, name: &str) -> Option<PathBuf> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
    if !name.starts_with("n3xu5") || !name.bytes().all(plain) {
        return None;
    }
    let hears = app();
    let mut system = System::default();
    let settings = folder.settings();
    let first = order(folder, &settings, &mut system, Some(name)).ok()?;
    let _lock = folder.lock(GETTING).ok()??;
    let mut worker = Worker::start(folder, first).ok()?;
    let mut looked = Instant::now();
    while !worker.got() {
        std::thread::sleep(Duration::from_millis(50));
        if worker.ended().is_some() && worker.hears.is_finished() && !worker.got() {
            return None;
        }
        if looked.elapsed() < LOOK {
            continue;
        }
        looked = Instant::now();
        let app_is_gone = matches!(
            hears.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        );
        // The owner turned it off, or the computer is in another network.
        let now = order(folder, &folder.settings(), &mut system, Some(name));
        if app_is_gone || now.as_ref() != Ok(&worker.order) {
            return None;
        }
    }
    let path = folder.work().join(got(name));
    drop(worker);
    std::fs::symlink_metadata(&path)
        .is_ok_and(|is| is.is_file())
        .then_some(path)
}
