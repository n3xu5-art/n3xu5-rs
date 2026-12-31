//! The member's files: a folder at a time, a trash, and what is on its way.

use std::path::PathBuf;

use egui::{
    Align, Button, CentralPanel, Id, Layout, Modal, Panel, ProgressBar, RichText, ScrollArea, Ui,
    vec2,
};
use n3xu5_core::words::{self, size};
use n3xu5_member::{Gone, Item, Person};

use super::{dim, entered, field, focus_first, line, line_to, main_button, row, search};
use crate::app::{App, Naming, Of, shown_name};
use crate::look;
use crate::work::Ask;

pub fn new_folder(app: &mut App) {
    if !app.files.in_trash && !lists_shares(app) {
        app.files.naming = Some(Naming {
            share: None,
            item: None,
            name: String::new(),
        });
        app.focus = true;
    }
}

/// The list of the shared folders is on screen, and no folder.
fn lists_shares(app: &App) -> bool {
    app.files.shared.is_some() && app.share().is_none()
}

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.files.sync.is_some() {
        Panel::bottom("sync").show(ui, |ui| synced(app, ui));
    }
    Panel::left("places")
        .default_size(180.0)
        .size_range(140.0..=300.0)
        .show(ui, |ui| places(app, ui));
    CentralPanel::default().show(ui, |ui| {
        tools(app, ui);
        if lists_shares(app) {
            shares(app, ui);
        } else {
            list(app, ui);
        }
    });
    if !app.files.in_trash && !lists_shares(app) {
        let paths = dragged_in(ui, "Drop files or folders here to upload them");
        if !paths.is_empty() {
            app.upload(app.share(), paths, app.tree().1);
        }
    }
    people(app, ui);
    parting(app, ui);
    naming(app, ui);
    moving(app, ui);
    purging(app, ui);
}

/// The list at the side, as on the website.
fn places(app: &mut App, ui: &mut Ui) {
    ui.add_space(4.0);
    let (shared, nowhere) = (app.files.shared.is_some(), lists_shares(app));
    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
        let new = Button::new(words::NEW).fill(look::of(ui).accent.gamma_multiply(0.2));
        let menu = |ui: &mut Ui| {
            if ui.button(words::NEW_FOLDER).clicked() {
                app.files.in_trash = false;
                new_folder(app);
            }
            if ui.button(words::UPLOAD_FILES).clicked() {
                app.files.in_trash = false;
                app.ask_here(Ask::ChooseFiles(app.tree().1));
            }
            if ui.button(words::UPLOAD_FOLDER).clicked() {
                app.files.in_trash = false;
                app.ask_here(Ask::ChooseFolder(app.tree().1));
            }
            if !shared
                && app.files.sync.is_none()
                && ui
                    .button("sync this folder")
                    .on_hover_text("Keep a folder on this computer the same as this one")
                    .clicked()
            {
                app.files.in_trash = false;
                app.ask(Ask::ChooseSync(app.files.folder));
            }
        };
        ui.add_enabled_ui(!nowhere, |ui| {
            egui::containers::menu::MenuButton::from_button(new).ui(ui, menu);
        });
        ui.add_space(8.0);
        // A shared folder has a trash of its own.
        let trash = app.files.in_trash && !shared;
        let mine = !trash && !shared;
        if ui.selectable_label(mine, words::MY_DRIVE).clicked() {
            app.files.shared = None;
            app.files.in_trash = false;
            app.files.folder = None;
            app.files.find.clear();
        }
        if ui.selectable_label(shared, words::SHARED_FILES).clicked() {
            app.open_shared(None);
        }
        if ui.selectable_label(trash, words::TRASH).clicked() {
            app.files.shared = None;
            app.files.in_trash = true;
            app.files.find.clear();
        }
        let Some(d) = &app.files.drive else { return };
        let used = (d.used as f64 / d.quota.max(1) as f64) as f32;
        ui.add_space(8.0);
        ui.label(dim(
            ui,
            format!("{} of {} used", size(d.used), size(d.quota)),
        ));
        ui.add(ProgressBar::new(used).desired_height(8.0));
    });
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
            if ui.button("make it the same").clicked() {
                app.sync(Gone::Agree(n));
            }
            if ui.button("bring them back").clicked() {
                app.sync(Gone::PutBack);
            }
        }
        if !left.is_empty() {
            ui.menu_button(format!("files that did not sync: {}", left.len()), |ui| {
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for (path, why) in &left {
                        ui.label(format!("{path}: {why}"));
                    }
                });
            });
        }
        if ui.button("open the folder").clicked() {
            app.ask(Ask::ShowFolder(root));
        }
        if ui
            .button("stop the sync")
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
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let width = (ui.available_width() / 2.0).clamp(80.0, 220.0);
            search(ui, words::SEARCH_FILES, &mut app.files.find, width);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| way(app, ui));
        });
    });
    if app.files.in_trash {
        let mine = app.files.drive.as_ref().filter(|_| app.share().is_none());
        let any = mine.is_some_and(|d| {
            d.files.iter().any(|f| f.trashed) || d.folders.iter().any(|f| f.trashed)
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(dim(ui, words::KEPT_30_DAYS));
            if any && ui.button(words::EMPTY_TRASH).clicked() {
                app.files.purging = Some(None);
            }
        });
    }
}

/// Where this folder is, each step a way back.
fn way(app: &mut App, ui: &mut Ui) {
    let (shared, trash) = (app.share().is_some(), app.files.in_trash);
    if trash && !shared || !app.files.find.trim().is_empty() {
        return;
    }
    let path = if trash { Vec::new() } else { app.path() };
    let top = app.top();
    ui.horizontal_wrapped(|ui| {
        let mut go = None;
        if shared {
            if ui.link(words::SHARED_FILES).clicked() {
                app.open_shared(None);
                return;
            }
            ui.label("/");
        }
        if path.is_empty() && !trash {
            ui.strong(top);
        } else if ui.link(top).clicked() {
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
        if trash {
            ui.label("/");
            ui.strong(words::TRASH);
        } else if shared {
            ui.add_space(12.0);
            let open = app.files.shared.as_ref().and_then(|s| s.open.clone());
            if ui.link(words::PEOPLE).clicked()
                && let Some(share) = open
            {
                app.open_people(Of::Share(share));
            }
            let link = ui.link(words::TRASH);
            ui.ctx().accesskit_node_builder(link.id, |node| {
                node.set_label("trash of this shared folder");
            });
            app.files.in_trash = link.clicked();
        }
        if let Some(folder) = go {
            app.open_folder(folder);
        }
    });
}

const HEIGHT: f32 = 36.0;
const SIZES: f32 = 90.0;
const DAYS: f32 = 110.0;

/// The room for the buttons of a row.
fn menu(in_trash: bool) -> f32 {
    if in_trash { 240.0 } else { 84.0 }
}

/// What a line needs, whether it's a folder or a file.
struct Line {
    item: Item,
    folder: bool,
    name: String,
    size: String,
    day: String,
}

/// What to do with a shared folder.
enum To {
    People,
    Rename,
    Part,
}

enum Do {
    Share(Item, String),
    Open(Item),
    Download(Item),
    Rename(Item, String),
    Move(Item),
    Trash(Item),
    Restore(Item),
    Purge(Item, String),
}

/// The folders that several members share.
fn shares(app: &mut App, ui: &mut Ui) {
    let all = app.files.shared.as_ref().and_then(|s| s.list.clone());
    let Some(mut all) = all else {
        ui.label(dim(ui, "Your shared files are on their way."));
        return;
    };
    let find = app.files.find.trim().to_lowercase();
    all.retain(|s| shown_name(&s.name).to_lowercase().contains(&find));
    let (mut open, mut what) = (None, None);
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for s in &all {
            let whose = if s.owner { "yours" } else { "shared with you" };
            let name = shown_name(&s.name);
            ui.horizontal(|ui| {
                ui.allocate_ui(vec2(ui.available_width() - menu(false), HEIGHT), |ui| {
                    let r = row(ui, HEIGHT, false, &format!("Folder. {name}. {whose}"));
                    let rect = r.rect.shrink2(vec2(8.0, 8.0));
                    icon(ui, rect.left_center() + vec2(9.0, 0.0), true);
                    let at = rect.min + vec2(28.0, 0.0);
                    line(ui, at, rect.width() - 168.0, RichText::new(&name));
                    line_to(ui, rect.right_top(), 130.0, dim(ui, whose));
                    if r.on_hover_text("Opens the folder").clicked() {
                        open = Some(s.clone());
                    }
                });
                let more = ui.menu_button("more", |ui| {
                    if ui.button(words::PEOPLE).clicked() {
                        what = Some((s.clone(), To::People));
                    }
                    if s.owner && ui.button(words::RENAME).clicked() {
                        what = Some((s.clone(), To::Rename));
                    }
                    let part = if s.owner {
                        words::DELETE_FOR_EVERYONE
                    } else {
                        words::LEAVE
                    };
                    if ui.button(part).clicked() {
                        what = Some((s.clone(), To::Part));
                    }
                });
                ui.ctx().accesskit_node_builder(more.response.id, |node| {
                    node.set_label(format!("actions for {name}"));
                });
            });
        }
        if all.is_empty() {
            ui.add_space(24.0);
            ui.label(dim(
                ui,
                if find.is_empty() {
                    "Nothing shared yet."
                } else {
                    words::NOTHING_MATCHES
                },
            ));
        }
    });
    match what {
        Some((share, To::People)) => app.open_people(Of::Share(share)),
        Some((share, To::Rename)) => {
            app.files.naming = Some(Naming {
                share: Some(share.id),
                item: None,
                name: share.name.unwrap_or_default(),
            });
            app.focus = true;
        }
        Some((share, To::Part)) => app.files.parting = Some(share),
        None => {}
    }
    if open.is_some() {
        app.open_shared(open);
    }
}

fn list(app: &mut App, ui: &mut Ui) {
    if app.tree().0.is_none() {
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
                    words::NOTHING_MATCHES
                } else if app.files.in_trash {
                    words::TRASH_IS_EMPTY
                } else {
                    words::DROP_HERE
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
        .chain(files.iter().map(|f| Line {
            item: f.item(),
            folder: false,
            name: shown_name(&f.name),
            size: size(f.size),
            day: match &f.parts {
                Some(p) if !p.finished() => "not finished".to_string(),
                _ => app.day_text(f.uploaded_at),
            },
        }))
        .collect();
    heads(ui, app.files.in_trash);
    let mut what = None;
    let mine = app.share().is_none();
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, HEIGHT, lines.len(), |ui, range| {
            for l in &lines[range] {
                what = file_row(ui, l, app.files.in_trash, mine).or(what.take());
            }
        });
    match what {
        Some(Do::Open(item) | Do::Download(item)) => {
            if let Some(f) = files.iter().find(|f| f.item() == item) {
                app.download(f);
            } else if let Item::Folder(id) = item {
                app.open_folder(Some(id));
            }
        }
        Some(Do::Rename(item, name)) => {
            app.files.naming = Some(Naming {
                share: None,
                item: Some(item),
                name,
            });
            app.focus = true;
        }
        Some(Do::Share(item, name)) => app.open_people(Of::Item(item, name)),
        Some(Do::Move(item)) => app.files.moving = Some(item),
        Some(Do::Trash(item)) => app.ask_here(Ask::Trash(item)),
        Some(Do::Restore(item)) => app.ask_here(Ask::Restore(item)),
        Some(Do::Purge(item, name)) => app.files.purging = Some(Some((item, name))),
        None => {}
    }
}

/// The names of the columns, as on the website.
fn heads(ui: &mut Ui, in_trash: bool) {
    let wide = vec2(ui.available_width() - menu(in_trash), 20.0);
    let (rect, _) = ui.allocate_exact_size(wide, egui::Sense::hover());
    let rect = rect.shrink2(vec2(8.0, 0.0));
    let head = |text: &str| RichText::new(text).small().color(look::of(ui).accent);
    let (name, day, size) = (head(words::NAME), head(words::MODIFIED), head(words::SIZE));
    line(ui, rect.min + vec2(28.0, 0.0), 100.0, name);
    line_to(ui, rect.right_top() - vec2(SIZES, 0.0), DAYS - 8.0, day);
    line_to(ui, rect.right_top(), SIZES - 8.0, size);
}

fn file_row(ui: &mut Ui, l: &Line, in_trash: bool, mine: bool) -> Option<Do> {
    let mut what = None;
    let folder = l.folder;
    let kind = if folder { "Folder" } else { "File" };
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(ui.available_width() - menu(in_trash), HEIGHT), |ui| {
            let says = [kind, l.name.as_str(), &l.day, &l.size];
            let said: Vec<&str> = says.into_iter().filter(|s| !s.is_empty()).collect();
            let r = row(ui, HEIGHT, false, &said.join(". "));
            let rect = r.rect.shrink2(vec2(8.0, 8.0));
            icon(ui, rect.left_center() + vec2(9.0, 0.0), folder);
            let name = RichText::new(&l.name);
            let at = rect.min + vec2(28.0, 0.0);
            line(ui, at, rect.width() - 28.0 - SIZES - DAYS, name);
            let at = rect.right_top() - vec2(SIZES, 0.0);
            line_to(ui, at, DAYS - 8.0, dim(ui, &l.day));
            line_to(ui, rect.right_top(), SIZES - 8.0, dim(ui, &l.size));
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
            if ui.button(words::RESTORE).clicked() {
                what = Some(Do::Restore(l.item));
            }
            if ui.button(words::DELETE_FOREVER).clicked() {
                what = Some(Do::Purge(l.item, l.name.clone()));
            }
            return;
        }
        let more = ui.menu_button("more", |ui| {
            if !folder && ui.button(words::DOWNLOAD).clicked() {
                what = Some(Do::Download(l.item));
            }
            if mine && ui.button(words::SHARE).clicked() {
                what = Some(Do::Share(l.item, l.name.clone()));
            }
            if ui.button(words::RENAME).clicked() {
                what = Some(Do::Rename(l.item, l.name.clone()));
            }
            if ui.button(words::MOVE).clicked() {
                what = Some(Do::Move(l.item));
            }
            if ui.button(words::MOVE_TO_TRASH).clicked() {
                what = Some(Do::Trash(l.item));
            }
        });
        ui.ctx().accesskit_node_builder(more.response.id, |node| {
            node.set_label(format!("actions for {}", l.name));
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

/// The files just dropped on the window. While some are held over it, the window says so.
pub fn dragged_in(ui: &mut Ui, says: &str) -> Vec<PathBuf> {
    let (over, paths) = ui.input(|i| {
        let dropped = i.raw.dropped_files.iter();
        let paths: Vec<_> = dropped.map(|f| f.path().to_path_buf()).collect();
        (!i.raw.hovered_files.is_empty(), paths)
    });
    if over {
        let p = look::of(ui);
        let rect = ui.ctx().content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("drop"));
        let painter = ui.ctx().layer_painter(layer);
        painter.rect_filled(rect, 0.0, p.bg.gamma_multiply(0.85));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            says,
            egui::FontId::proportional(22.0),
            p.fg,
        );
    }
    paths
}

/// Who can open a shared folder, or who shall open what the member shares now.
fn people(app: &mut App, ui: &mut Ui) {
    let Some(mut p) = app.files.people.take() else {
        return;
    };
    enum Next {
        Find,
        LetIn,
        Out(Person),
    }
    let (title, owner) = match &p.of {
        Of::Item(_, name) => (format!("Share {name}"), true),
        Of::Share(s) => ("People with access".to_string(), s.owner),
    };
    let busy = app.busy();
    let (mut next, mut close) = (None, false);
    let modal = Modal::new(Id::unique("people")).show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        ui.heading(title);
        if let Some(who) = &p.out {
            ui.label(format!(
                "Take {} out? They keep what they saved, but they cannot read what comes next.",
                who.handle
            ));
            ui.horizontal(|ui| {
                if main_button(ui, "keep them").clicked() {
                    close = true;
                }
                let out = ui.add_enabled(!busy, Button::new("take them out"));
                if out.clicked() {
                    next = Some(Next::Out(who.clone()));
                }
            });
            return;
        }
        match (&p.of, &p.now) {
            (Of::Item(..), _) => {
                ui.label(dim(
                    ui,
                    "It moves to your shared files. Only you and these people can read it.",
                ));
            }
            (Of::Share(_), None) => {
                ui.label(dim(ui, "The list is on its way."));
            }
            (Of::Share(_), Some(now)) => {
                let mut out = None;
                ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for who in now {
                        ui.horizontal(|ui| {
                            let role = if who.owner { " (owner)" } else { "" };
                            ui.strong(format!("{}{role}", who.handle));
                            if owner && !who.owner {
                                let r = ui.button(words::REMOVE);
                                ui.ctx().accesskit_node_builder(r.id, |node| {
                                    node.set_label(format!("remove {}", who.handle));
                                });
                                if r.clicked() {
                                    out = Some(who.clone());
                                }
                            }
                        });
                        ui.label(dim(ui, key_of(who)));
                    }
                });
                p.out = out;
            }
        }
        if let Some(found) = &p.found {
            for who in found {
                ui.strong(&who.handle);
                ui.label(dim(ui, key_of(who)));
            }
            ui.label(
                "To be sure that nobody else reads it, compare the key with this person in a call.",
            );
        } else if owner {
            let r = field(
                ui,
                "names of members, with commas between them",
                &mut p.typed,
            );
            focus_first(&mut app.focus, &r);
            if entered(ui, &r) {
                next = Some(Next::Find);
            }
        }
        ui.horizontal(|ui| {
            if owner {
                let (says, then) = match (&p.found, &p.of) {
                    (None, _) => ("find them", Next::Find),
                    (Some(_), Of::Item(..)) => (words::SHARE, Next::LetIn),
                    (Some(_), Of::Share(_)) => ("let them in", Next::LetIn),
                };
                if ui
                    .add_enabled_ui(!busy, |ui| main_button(ui, says))
                    .inner
                    .clicked()
                {
                    next = Some(then);
                }
            }
            let done = matches!(p.of, Of::Share(_)) && p.found.is_none();
            let back = if done { "close" } else { words::CANCEL };
            close |= ui.button(back).clicked();
        });
    });
    // Back from the question to the list, and from the list to the files.
    close |= modal.should_close();
    if !close || p.out.take().is_some() || p.found.take().is_some() {
        app.files.people = Some(p);
    }
    match next {
        Some(Next::Find) => app.find_people(),
        Some(Next::LetIn) => app.let_in(),
        Some(Next::Out(who)) => app.take_out(who),
        None => {}
    }
}

/// The fingerprint of somebody's key, in groups that a person can read aloud.
fn key_of(who: &Person) -> String {
    let Some(all) = &who.fingerprint else {
        return "The app cannot read their key.".to_string();
    };
    let digits: Vec<char> = all.chars().collect();
    let groups: Vec<String> = digits.chunks(4).map(|c| c.iter().collect()).collect();
    format!("key {}", groups.join(" "))
}

fn parting(app: &mut App, ui: &mut Ui) {
    let Some(share) = app.files.parting.clone() else {
        return;
    };
    let name = shown_name(&share.name);
    let (title, says, button, ask) = if share.owner {
        (
            format!("Delete {name} for everyone?"),
            "Everything in it goes, for everyone. You cannot undo it.",
            words::DELETE_FOR_EVERYONE,
            Ask::DeleteShare,
        )
    } else {
        (
            format!("Leave {name}?"),
            "You cannot open it after that.",
            words::LEAVE,
            Ask::LeaveShare,
        )
    };
    let mut close = false;
    let modal = Modal::new(Id::unique("parting")).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.heading(title);
        ui.label(says);
        ui.horizontal(|ui| {
            close = main_button(ui, "keep it").clicked();
            if ui.button(button).clicked() {
                app.ask(ask.within(Some(share.id)));
                close = true;
            }
        });
    });
    if close || modal.should_close() {
        app.files.parting = None;
    }
}

fn purging(app: &mut App, ui: &mut Ui) {
    let Some(what) = app.files.purging.clone() else {
        return;
    };
    let (title, says, button) = match &what {
        Some((_, name)) => (
            "Delete it forever?",
            format!("This deletes {name} forever. You cannot undo it."),
            words::DELETE_FOREVER,
        ),
        None => (
            "Empty the trash?",
            "This deletes everything in it forever. You cannot undo it.".to_string(),
            words::EMPTY_TRASH,
        ),
    };
    let mut close = false;
    let modal = Modal::new(Id::unique("purging")).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.heading(title);
        ui.label(says);
        ui.horizontal(|ui| {
            if main_button(ui, "keep it").clicked() {
                close = true;
            }
            if ui.button(button).clicked() {
                app.ask_here(Ask::Purge(what.as_ref().map(|(item, _)| *item)));
                close = true;
            }
        });
    });
    if close || modal.should_close() {
        app.files.purging = None;
    }
}

fn naming(app: &mut App, ui: &mut Ui) {
    let Some(mut n) = app.files.naming.take() else {
        return;
    };
    let (title, button) = match (n.item, n.share) {
        (None, None) => (words::NEW_FOLDER, "make it"),
        _ => (words::RENAME, words::RENAME),
    };
    let (mut done, mut keep) = (false, true);
    let modal = Modal::new(Id::unique("naming")).show(ui.ctx(), |ui| {
        ui.set_width(360.0);
        ui.heading(title);
        let r = field(ui, words::NAME, &mut n.name);
        focus_first(&mut app.focus, &r);
        done = entered(ui, &r);
        ui.horizontal(|ui| {
            done |= main_button(ui, button).clicked();
            keep = !ui.button(words::CANCEL).clicked();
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
        ui.heading(words::MOVE);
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
        ui.button(words::CANCEL).clicked()
    });
    if let Some(folder) = to {
        app.ask_here(Ask::Move(item, folder));
    }
    if to.is_some() || modal.inner || modal.should_close() {
        app.files.moving = None;
    }
}

/// What goes up and comes down, on every tab, so that it can always be stopped.
/// Transfers that have a line of their own.
const LINES: usize = 30;

pub fn transfers(app: &mut App, ui: &mut Ui) {
    let mut gone = None;
    let mut stop_all = false;
    let all = app.files.transfers.len();
    if all > 3 {
        ui.horizontal(|ui| {
            ui.label(format!("{all} files are on their way."));
            stop_all = ui.button("stop all uploads").clicked();
        });
    }
    ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
        for t in app.files.transfers.iter().take(LINES) {
            ui.horizontal(|ui| {
                let (sent, whole) = t.progress.so_far();
                let verb = if t.up { "Upload" } else { "Download" };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = if t.failed.is_some() {
                        "close"
                    } else {
                        words::STOP
                    };
                    if ui.button(button).clicked() {
                        gone = Some(t.id);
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
    if let Some(id) = gone {
        app.stop_transfer(id);
    }
    if stop_all {
        app.stop_uploads();
    }
    // The bars move by themselves only while something does.
    if app.files.transfers.iter().any(|t| t.failed.is_none()) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
}
