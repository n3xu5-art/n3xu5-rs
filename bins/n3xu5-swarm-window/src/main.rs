//! The window of the swarm add-on (`docs/design/SWARM.md` §4, §5 and §11). It changes the choices of the owner, and shows
//! what the node says. While it is open, the node can run, as with an app of n3xu5.

// No console window beside it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

/// The look of the app, from the same file.
#[path = "../../n3xu5-app/src/look.rs"]
#[allow(dead_code)]
mod look;
mod swarm;

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use n3xu5_swarm_base::folder::Folder;

use crate::swarm::Swarm;

/// The day this download was made, or that it wasn't one. `packaging` sets it.
const VERSION: &str = match option_env!("N3XU5_APP_VERSION") {
    Some(version) => version,
    None => "built from source",
};

/// The helper, which is beside this program.
fn helper(what: &str) -> std::io::Result<Command> {
    let name = format!("n3xu5-swarm{}", std::env::consts::EXE_SUFFIX);
    let mut run = Command::new(std::env::current_exe()?.with_file_name(name));
    run.arg(what);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut run, 0x0800_0000);
    Ok(run)
}

/// What the helper sees of this computer.
fn look() -> Option<swarm::Here> {
    let said = helper("look").ok()?.stdin(Stdio::null()).output().ok()?;
    serde_json::from_slice(&said.stdout).ok()
}

struct Window {
    swarm: Swarm,
    looks: std::sync::mpsc::Receiver<Option<swarm::Here>>,
    /// Its input stays open as long as this window.
    _node: Option<Child>,
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(here) = self.looks.try_recv() {
            self.swarm.here = here;
        }
        self.swarm.refresh(now(), month());
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        swarm::show(&mut self.swarm, ui);
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn month() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m").to_string()
}

fn main() -> std::process::ExitCode {
    if std::env::args().any(|a| a == "--version") {
        println!("n3xu5-swarm-window {VERSION}");
        return std::process::ExitCode::SUCCESS;
    }
    let folder = match Folder::of_user() {
        Ok(folder) => folder,
        Err(e) => {
            eprintln!("swarm: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let icon = include_bytes!("../../../packaging/desktop/icon.png");
    let icon = eframe::icon_data::from_png_bytes(icon).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("n3xu5 swarm")
            .with_app_id("art.n3xu5.swarm")
            .with_icon(icon)
            .with_inner_size([680.0, 760.0])
            .with_min_inner_size([420.0, 400.0]),
        ..Default::default()
    };
    let opened = eframe::run_native(
        "n3xu5 swarm",
        options,
        Box::new(move |cc| {
            look::install(&cc.egui_ctx);
            let (tell, looks) = std::sync::mpsc::channel();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                while tell.send(look()).is_ok() {
                    ctx.request_repaint();
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
            let node = helper("stay")
                .and_then(|mut run| run.stdin(Stdio::piped()).stdout(Stdio::null()).spawn());
            Ok(Box::new(Window {
                swarm: Swarm::new(folder),
                looks,
                _node: node.ok(),
            }))
        }),
    );
    match opened {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("swarm could not open its window: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
