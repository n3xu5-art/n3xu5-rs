//! The n3xu5 desktop app (`docs/design/DESKTOP.md`): mail, calendar and files in one window,
//! opened on this computer. All Rust, no web view.
//!
//! [`app`] is what the window knows and [`view`] is what it looks like. Everything that waits is
//! in [`work`], on threads of its own, and it is a thin layer on [`n3xu5_member`].

// No console window beside the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod addons;
mod app;
mod fresh;
mod look;
mod view;
mod work;

use jiff::tz::TimeZone;
use n3xu5_member::{Endpoints, Keep};

use crate::app::App;
use crate::fresh::Kind;
use crate::work::{Source, Work};

/// The day this download was made, or that it wasn't one. `packaging/desktop` sets it.
pub const VERSION: &str = match option_env!("N3XU5_APP_VERSION") {
    Some(version) => version,
    None => "built from source",
};

struct Window {
    app: App,
    /// The question about closing is on screen.
    closing: bool,
}

impl Window {
    /// Something would be lost if the window closed now.
    fn unfinished(&self) -> bool {
        let moving = self.app.files.transfers.iter().any(|t| t.failed.is_none());
        let writing = self.app.mail.writing.as_ref();
        moving || writing.is_some_and(app::Writing::has_words)
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.app.catch_up();
        // Often enough to look at the inbox when it's time, with nobody at the mouse.
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
        let asked = ctx.input(|i| i.viewport().close_requested());
        if asked && !self.closing && self.unfinished() {
            self.closing = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        view::show(&mut self.app, ui);
        if self.closing {
            match view::closing(&self.app, ui) {
                Some(true) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                Some(false) => self.closing = false,
                None => {}
            }
        }
    }
}

/// Whether times are read with AM and PM, from how the computer is set. Windows and macOS don't
/// say so in the environment, so there it's the 12-hour clock.
fn twelve_hours(set: impl Fn(&str) -> Option<String>) -> bool {
    let set = ["LC_ALL", "LC_TIME", "LANG"].iter().find_map(|k| set(k));
    let set = set.unwrap_or_default();
    let place = set.split(['.', '@']).next().unwrap_or("");
    let twelve = ["US", "CA", "AU", "NZ", "PH", "IN", "MX", "CO", "EG", "SA"];
    match place.split_once('_') {
        Some((_, country)) => twelve.contains(&country),
        None => true,
    }
}

fn main() -> std::process::ExitCode {
    if std::env::args().any(|a| a == "--version") {
        println!("n3xu5 {VERSION}");
        return std::process::ExitCode::SUCCESS;
    }
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let site = var("N3XU5_SITE").unwrap_or_else(|| "n3xu5.art".to_string());
    let idp = var("N3XU5_IDP").unwrap_or_else(|| "sso.n3xu5.art".to_string());
    let eps = Endpoints::new(&site, &idp);
    let keep = Keep::for_site(&eps.site);
    let exe = std::env::current_exe().unwrap_or_default();
    let addons = addons::find(&exe);
    let source = Source {
        address: var("N3XU5_FILES").unwrap_or_else(|| n3xu5_release::SITE.to_string()),
        kind: Kind::of_this(
            var("APPIMAGE").map(Into::into),
            var("APPDIR").map(Into::into),
            &exe,
        ),
        addons: addons.clone(),
        version: VERSION.to_string(),
    };
    let zone = TimeZone::system();
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(zone.clone())
        .date();

    let icon = include_bytes!("../../../packaging/desktop/icon.png");
    let icon = eframe::icon_data::from_png_bytes(icon).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("n3xu5")
            .with_app_id("art.n3xu5.desktop")
            .with_icon(icon)
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    let opened = eframe::run_native(
        "n3xu5",
        options,
        Box::new(move |cc| {
            look::install(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let work = Work::new(eps, keep, source, zone.clone(), move || {
                ctx.request_repaint()
            });
            let mut app = App::new(work, zone, twelve_hours(var), today);
            app.addons = addons;
            Ok(Box::new(Window {
                app,
                closing: false,
            }))
        }),
    );
    if let Err(e) = opened {
        eprintln!("n3xu5 could not open its window: {e}");
        // Somebody who pressed an icon sees no terminal.
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("n3xu5")
            .set_description(format!(
                "n3xu5 cannot open its window. Update your graphics driver, then try again.\n\n{e}"
            ))
            .show();
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests;
