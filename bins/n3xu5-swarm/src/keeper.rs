//! What a n3xu5 app starts: `stay`, and `get <name>`. It decides if a worker may run, and ends it when that changes.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use n3xu5_swarm_base::folder::{Folder, Status};
use n3xu5_swarm_base::gate::Wait;

use crate::order::{Ask, Order, Ticket};
use crate::system::System;

/// The app writes the pass to it, and the window reads it when no app is open.
const PASS: &str = "pass.json";
const LOOK: Duration = Duration::from_millis(500);
/// After a worker ended by itself.
const REST: Duration = Duration::from_secs(60);
/// The number with which a worker says that its box is open.
pub const OPEN_BOX: u8 = 3;

fn seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Our server for files.
fn files() -> String {
    let set = std::env::var("N3XU5_FILES").ok().filter(|v| !v.is_empty());
    set.unwrap_or_else(|| n3xu5_release::SITE.to_string())
}

struct Worker {
    order: Order,
    child: Child,
    input: Option<ChildStdin>,
}

impl Worker {
    fn start(order: Order, out: Stdio) -> std::io::Result<Worker> {
        let exe = std::env::current_exe()?;
        let mut run = command(&exe, &order);
        let mut child = run.stdin(Stdio::piped()).stdout(out).spawn()?;
        let mut input = child.stdin.take();
        if let Some(input) = &mut input {
            let mut line = serde_json::to_vec(&order)?;
            line.push(b'\n');
            input.write_all(&line)?;
        }
        Ok(Worker {
            order,
            child,
            input,
        })
    }

    fn ended(&mut self) -> Option<Option<i32>> {
        self.child.try_wait().ok().flatten().map(|s| s.code())
    }
}

impl Drop for Worker {
    /// Its input ends, so it says goodbye. If it does not, the system ends it.
    fn drop(&mut self) {
        drop(self.input.take());
        for _ in 0..30 {
            if self.ended().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(not(target_os = "macos"))]
fn command(exe: &std::path::Path, _: &Order) -> Command {
    let mut run = Command::new(exe);
    run.arg("work");
    // The names of the desktop's programs are not for it.
    run.env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    run
}

/// A Mac: the worker reads nothing of any user but its own folder, writes only that, and starts nothing.
#[cfg(target_os = "macos")]
fn command(exe: &std::path::Path, order: &Order) -> Command {
    const BOX: &str = r#"(version 1)
(allow default)
(deny file-read-data (subpath "/Users") (subpath "/Volumes"))
(deny file-write*)
(allow file-read-data file-write* (subpath (param "FOLDER")))
(allow file-read-data (literal (param "EXE")))
(allow file-write* (literal "/dev/null"))
(deny process-exec*)
(allow process-exec* (literal (param "EXE")))
(deny appleevent-send)"#;
    let real = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let mut run = Command::new("/usr/bin/sandbox-exec");
    run.arg("-D")
        .arg(format!("FOLDER={}", real(&order.folder).display()));
    run.arg("-D").arg(format!("EXE={}", real(exe).display()));
    run.args(["-p", BOX]).arg(real(exe)).arg("work");
    run
}

/// Be there for one app, as long as its input is open. While the owner permits it, and no other app has one, this
/// computer is a node.
pub fn stay(folder: &Folder) {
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
        if !(settings.help || settings.get) || !folder.exists() {
            worker = None;
            lock = None;
            continue;
        }
        // Another app can have a newer one. The folder has the newest.
        if new {
            new = folder.write(PASS, &ticket).is_err();
        }
        let ticket: Option<Ticket> = folder.read(PASS);
        if !settings.help {
            worker = None;
            lock = None;
            continue;
        }
        if lock.is_none() {
            lock = folder.lock().ok().flatten();
        }
        if lock.is_none() {
            continue;
        }
        let (now, way) = system.look();
        let ask = Ask {
            settings: &settings,
            now: &now,
            way: way.as_ref(),
            ticket: ticket.as_ref(),
            seconds: seconds(),
            folder: folder.path().to_path_buf(),
            files: &files(),
        };
        let order = ask.node(folder.month().used(&now.month));
        if let Some(w) = &mut worker {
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
            (Err(why), _) | (Ok(_), Some(why)) => Some(why),
            (Ok(order), None) => match Worker::start(order, Stdio::null()) {
                Ok(w) => {
                    worker = Some(w);
                    continue;
                }
                Err(_) => Some(Wait::Box),
            },
        };
        let before = folder.status();
        let _ = folder.set_status(&Status {
            at: seconds(),
            waits,
            kept: before.kept,
            ..Status::default()
        });
    }
}

/// Get one of our files from nodes and from our server, and say where it is. `None` if the owner did not turn this on, or
/// if it does not work now: the app then uses our server by itself.
pub fn get(folder: &Folder, name: &str) -> Option<String> {
    let settings = folder.settings();
    if !settings.get {
        return None;
    }
    let (now, way) = System::default().look();
    let ticket: Option<Ticket> = folder.read(PASS);
    let ask = Ask {
        settings: &settings,
        now: &now,
        way: way.as_ref(),
        ticket: ticket.as_ref(),
        seconds: seconds(),
        folder: folder.path().to_path_buf(),
        files: &files(),
    };
    let mut worker = Worker::start(ask.get(name).ok()?, Stdio::piped()).ok()?;
    let mut said = String::new();
    BufReader::new(worker.child.stdout.take()?)
        .read_line(&mut said)
        .ok()?;
    let said = said.trim_end();
    (!said.is_empty()).then(|| said.to_string())
}
