//! The member's files: a folder at a time, a trash, and what is on its way.

use egui::{
    Align, CentralPanel, Id, Layout, Modal, Panel, ProgressBar, RichText, ScrollArea, Ui, vec2,
};
use n3xu5_member::{Gone, Item, civil};

use super::mail::size;
use super::{dim, entered, field, focus_first, line, line_to, main_button, row, search};
use crate::app::{App, Naming, shown_name};
use crate::look;
use crate::work::Ask;

pub fn new_folder(app: &mut App) {
    if !app.files.in_trash {
        app.files.naming = Some(Naming {
            item: None,
            name: String::new(),
        });
        app.focus = true;
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    Panel::bottom("space").show(ui, |ui| {
        synced(app, ui);
        if let Some(d) = &app.files.drive {
            let used = (d.used as f64 / d.quota.max(1) as f64) as f32;
            let text = format!("{} of {} used", size(d.used), size(d.quota));
            ui.horizontal(|ui| {
                ui.label(dim(ui, &text));
                ui.add(
                    ProgressBar::new(used)
                        .desired_width(180.0)
                        .desired_height(8.0),
                );
            });
        }
    });
    CentralPanel::default().show(ui, |ui| {
        tools(app, ui);
        way(app, ui);
        list(app, ui);
    });
    dropped(app, ui);
    naming(app, ui);
    moving(app, ui);
}

/// How the synced folder is, and what the member has to decide.
fn synced(app: &mut App, ui: &mut Ui) {
    let Some(sync) = &app.files.sync else {
        return;
    };
    let name = sync.root.file_name().unwrap_or(sync.root.as_os_str());
    let name = name.to_string_lossy();
    let mut bad = false;
    let says = match (&sync.running, &sync.last) {
        (Some(p), _) if p.waiting() => format!("Sync of {name} waits for the connection."),
        (Some(p), _) => match p.so_far() {
            (_, 0) => format!("Sync of {name}: looking for changes."),
            (sent, whole) => format!("Sync of {name}: {} of {}.", size_of(sent), size_of(whole)),
        },
        (None, Some(Err(why))) => {
            bad = true;
            format!("Sync of {name} did not work. {why}")
        }
        (None, Some(Ok(done))) => match done.gone {
            Some(n) => {
                bad = true;
                format!(
                    "{n} files are gone or different on one side of {name}. Make the other side the same?"
                )
            }
            None if done.left.is_empty() => format!("{name} is the same here and in your files."),
            None => format!("{name} is the same here and in your files, but not all of it."),
        },
        (None, None) => format!("Sync of {name} starts."),
    };
    if sync.running.is_some() {
        let soon = std::time::Duration::from_millis(500);
        ui.ctx().request_repaint_after(soon);
    }
    let gone = match &sync.last {
        Some(Ok(done)) if sync.running.is_none() => done.gone,
        _ => None,
    };
    let left = match &sync.last {
        Some(Ok(done)) => done.left.clone(),
        _ => Vec::new(),
    };
    let root = sync.root.clone();
    let color = if bad {
        look::of(ui).bad
    } else {
        look::of(ui).fg
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(says).color(color));
        if let Some(n) = gone {
            if ui.button("Make it the same").clicked() {
                app.sync(Gone::Agree(n));
            }
            if ui.button("Bring them back").clicked() {
                app.sync(Gone::PutBack);
            }
        }
        if !left.is_empty() {
            ui.menu_button(format!("Files that did not sync: {}", left.len()), |ui| {
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for (path, why) in &left {
                        ui.label(format!("{path}: {why}"));
                    }
                });
            });
        }
        if ui.button("Open the folder").clicked() {
            app.ask(Ask::ShowFolder(root));
        }
        if ui
            .button("Stop the sync")
            .on_hover_text("The files stay on both sides")
            .clicked()
        {
            app.stop_sync();
        }
    });
}

fn size_of(bytes: u64) -> String {
    size(i64::try_from(bytes).unwrap_or(i64::MAX))
}

fn tools(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        if app.files.in_trash {
            if ui.button("Back to my files").clicked() {
                app.files.in_trash = false;
            }
            ui.label(dim(
                ui,
                "The server deletes these 30 days after you moved them here.",
            ));
        } else {
            if main_button(ui, "Upload files").clicked() {
                app.ask(Ask::ChooseFiles(app.files.folder));
            }
            if ui.button("New folder").clicked() {
                new_folder(app);
            }
            if app.files.sync.is_none()
                && ui
                    .button("Sync this folder")
                    .on_hover_text("Keep a folder on this computer the same as this one")
                    .clicked()
            {
                app.ask(Ask::ChooseSync(app.files.folder));
            }
            if ui.button("Trash").clicked() {
                app.files.in_trash = true;
                app.files.find.clear();
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            search(ui, "Search all names", &mut app.files.find, 220.0);
        });
    });
}

/// Where this folder is, each step a way back.
fn way(app: &mut App, ui: &mut Ui) {
    if app.files.in_trash || !app.files.find.trim().is_empty() {
        return;
    }
    let path = app.path();
    ui.horizontal_wrapped(|ui| {
        let mut go = None;
        if path.is_empty() {
            ui.strong("My files");
        } else if ui.link("My files").clicked() {
            go = Some(None);
        }
        for (i, (id, name)) in path.iter().enumerate() {
            ui.label("/");
            if i + 1 == path.len() {
                ui.strong(name);
            } else if ui.link(name).clicked() {
                go = Some(Some(*id));
            }
        }
        if let Some(folder) = go {
            app.files.folder = folder;
        }
    });
}

const HEIGHT: f32 = 36.0;

/// What a line needs, whether it's a folder or a file.
struct Line {
    item: Item,
    folder: bool,
    name: String,
    size: String,
    day: String,
}

enum Do {
    Open(Item),
    Download(Item),
    Rename(Item, String),
    Move(Item),
    Trash(Item),
    Restore(Item),
}

fn list(app: &mut App, ui: &mut Ui) {
    if app.files.drive.is_none() {
        ui.label(dim(ui, "Your files are on their way."));
        return;
    }
    let (folders, files) = app.listed();
    if folders.is_empty() && files.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(dim(
                ui,
                if !app.files.find.trim().is_empty() {
                    "No name matches."
                } else if app.files.in_trash {
                    "The trash is empty."
                } else {
                    "This folder is empty. Drop files on the window, or press Upload files."
                },
            ));
        });
        return;
    }
    let lines: Vec<Line> = folders
        .iter()
        .map(|f| Line {
            item: Item::Folder(f.id),
            folder: true,
            name: shown_name(&f.name),
            size: String::new(),
            day: String::new(),
        })
        .chain(files.iter().map(|f| {
            let day = civil(f.uploaded_at, &app.zone);
            Line {
                item: f.item(),
                folder: false,
                name: shown_name(&f.name),
                size: size(f.size),
                day: match &f.parts {
                    Some(p) if !p.finished() => "Not finished".to_string(),
                    _ => day.map_or_else(String::new, |t| t.strftime("%b %-d, %Y").to_string()),
                },
            }
        }))
        .collect();
    let mut what = None;
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, HEIGHT, lines.len(), |ui, range| {
            for l in &lines[range] {
                what = file_row(ui, l, app.files.in_trash).or(what.take());
            }
        });
    match what {
        Some(Do::Open(item) | Do::Download(item)) => {
            if let Some(f) = files.iter().find(|f| f.item() == item) {
                app.download(f);
            } else if let Item::Folder(id) = item {
                app.files.folder = Some(id);
                app.files.find.clear();
            }
        }
        Some(Do::Rename(item, name)) => {
            app.files.naming = Some(Naming {
                item: Some(item),
                name,
            });
            app.focus = true;
        }
        Some(Do::Move(item)) => app.files.moving = Some(item),
        Some(Do::Trash(item)) => app.ask(Ask::Trash(item)),
        Some(Do::Restore(item)) => app.ask(Ask::Restore(item)),
        None => {}
    }
}

fn file_row(ui: &mut Ui, l: &Line, in_trash: bool) -> Option<Do> {
    let mut what = None;
    let folder = l.folder;
    let kind = if folder { "Folder" } else { "File" };
    ui.horizontal(|ui| {
        let menu = 84.0;
        ui.allocate_ui(vec2(ui.available_width() - menu, HEIGHT), |ui| {
            let says = [kind, l.name.as_str(), &l.size, &l.day];
            let said: Vec<&str> = says.into_iter().filter(|s| !s.is_empty()).collect();
            let r = row(ui, HEIGHT, false, &said.join(". "));
            let rect = r.rect.shrink2(vec2(8.0, 8.0));
            let (sizes, days) = (90.0, 110.0);
            icon(ui, rect.left_center() + vec2(9.0, 0.0), folder);
            let name = RichText::new(&l.name);
            let at = rect.min + vec2(28.0, 0.0);
            line(ui, at, rect.width() - 28.0 - sizes - days, name);
            let at = rect.right_top() - vec2(days, 0.0);
            line_to(ui, at, sizes - 8.0, dim(ui, &l.size));
            line_to(ui, rect.right_top(), days - 8.0, dim(ui, &l.day));
            let hint = if folder {
                "Opens the folder"
            } else {
                "Saves the file in your Downloads folder"
            };
            if in_trash {
                return;
            }
            if r.on_hover_text(hint).clicked() {
                what = Some(Do::Open(l.item));
            }
        });
        if in_trash {
            if ui.button("Restore").clicked() {
                what = Some(Do::Restore(l.item));
            }
            return;
        }
        let more = ui.menu_button("More", |ui| {
            if !folder && ui.button("Download").clicked() {
                what = Some(Do::Download(l.item));
            }
            if ui.button("Rename").clicked() {
                what = Some(Do::Rename(l.item, l.name.clone()));
            }
            if ui.button("Move").clicked() {
                what = Some(Do::Move(l.item));
            }
            if ui.button("Move to trash").clicked() {
                what = Some(Do::Trash(l.item));
            }
        });
        ui.ctx().accesskit_node_builder(more.response.id, |node| {
            node.set_label(format!("More for {}", l.name));
        });
    });
    what
}

/// A folder or a sheet of paper, drawn, because the font has neither.
fn icon(ui: &Ui, center: egui::Pos2, folder: bool) {
    let p = look::of(ui);
    if folder {
        let body = egui::Rect::from_center_size(center + vec2(0.0, 1.0), vec2(18.0, 12.0));
        let tab = egui::Rect::from_min_size(body.min - vec2(0.0, 3.0), vec2(8.0, 6.0));
        for part in [tab, body] {
            ui.painter().rect_filled(part, 2.0, p.accent);
        }
    } else {
        let sheet = egui::Rect::from_center_size(center, vec2(12.0, 16.0));
        let middle = egui::StrokeKind::Middle;
        ui.painter().rect_stroke(sheet, 2.0, (1.5, p.dim), middle);
    }
}

/// Files dragged in from the file manager go to the folder on screen.
fn dropped(app: &mut App, ui: &mut Ui) {
    if app.files.in_trash {
        return;
    }
    let (over, paths) = ui.input(|i| {
        let dropped = i.raw.dropped_files.iter();
        let paths: Vec<_> = dropped.map(|f| f.path().to_path_buf()).collect();
        (!i.raw.hovered_files.is_empty(), paths)
    });
    if !paths.is_empty() {
        app.upload(paths, app.files.folder);
    }
    if over {
        let p = look::of(ui);
        let rect = ui.ctx().content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("drop"));
        let painter = ui.ctx().layer_painter(layer);
        painter.rect_filled(rect, 0.0, p.bg.gamma_multiply(0.85));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop the files here to upload them",
            egui::FontId::proportional(22.0),
            p.fg,
        );
    }
}

fn naming(app: &mut App, ui: &mut Ui) {
    let Some(mut n) = app.files.naming.take() else {
        return;
    };
    let (title, button) = match n.item {
        None => ("New folder", "Make it"),
        Some(_) => ("Rename", "Rename"),
    };
    let (mut done, mut keep) = (false, true);
    let modal = Modal::new(Id::unique("naming")).show(ui.ctx(), |ui| {
        ui.set_width(360.0);
        ui.heading(title);
        let r = field(ui, "Name", &mut n.name);
        focus_first(&mut app.focus, &r);
        done = entered(ui, &r);
        ui.horizontal(|ui| {
            done |= main_button(ui, button).clicked();
            keep = !ui.button("Cancel").clicked();
        });
    });
    if keep && !modal.should_close() || done {
        app.files.naming = Some(n);
    }
    if done {
        app.name_it();
    }
}

fn moving(app: &mut App, ui: &mut Ui) {
    let Some(item) = app.files.moving else { return };
    let places = app.places(item);
    let mut to = None;
    let modal = Modal::new(Id::unique("moving")).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.heading("Move to");
        if places.is_empty() {
            ui.label("There is no other folder. Make one first.");
        }
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (id, name) in &places {
                let r = row(ui, HEIGHT, false, name);
                let rect = r.rect.shrink2(vec2(8.0, 8.0));
                line(ui, rect.min, rect.width(), RichText::new(name));
                if r.clicked() {
                    to = Some(*id);
                }
            }
        });
        ui.button("Cancel").clicked()
    });
    if let Some(folder) = to {
        app.ask(Ask::Move(item, folder));
    }
    if to.is_some() || modal.inner || modal.should_close() {
        app.files.moving = None;
    }
}

/// What goes up and comes down, on every tab, so that it can always be stopped.
pub fn transfers(app: &mut App, ui: &mut Ui) {
    let mut gone = None;
    ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
        for t in &app.files.transfers {
            ui.horizontal(|ui| {
                let (sent, whole) = t.progress.so_far();
                let verb = if t.up { "Upload" } else { "Download" };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = if t.failed.is_some() { "Close" } else { "Stop" };
                    if ui.button(button).clicked() {
                        gone = Some((t.id, t.failed.is_some()));
                    }
                    let part = sent as f32 / whole.max(1) as f32;
                    if t.failed.is_none() && whole > 0 {
                        ui.add(
                            ProgressBar::new(part)
                                .desired_width(160.0)
                                .show_percentage(),
                        );
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let color = look::of(ui).bad;
                        match &t.failed {
                            Some(why) => ui.label(
                                RichText::new(format!("{verb} of {} failed. {why}", t.name))
                                    .color(color),
                            ),
                            None if t.progress.stopped() => {
                                ui.label(format!("{verb}: {} stops", t.name))
                            }
                            None if whole == 0 => ui.label(format!("{verb}: {} waits", t.name)),
                            None if t.progress.waiting() => {
                                ui.label(format!("{verb}: {} waits for the connection", t.name))
                            }
                            None => ui.label(format!("{verb}: {}", t.name)),
                        };
                    });
                });
            });
        }
    });
    match gone {
        Some((id, true)) => app.files.transfers.retain(|t| t.id != id),
        Some((id, false)) => {
            if let Some(t) = app.files.transfers.iter().find(|t| t.id == id) {
                t.progress.stop();
            }
        }
        None => {}
    }
    // The bars move by themselves only while something does.
    if app.files.transfers.iter().any(|t| t.failed.is_none()) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
}
