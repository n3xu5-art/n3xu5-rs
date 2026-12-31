//! What the window looks like. Everything here reads [`App`] and calls its methods; it keeps no
//! state of its own. Each control has a name that a screen reader says.

mod calendar;
mod files;
mod mail;
mod markdown;
mod start;

use egui::{
    Align, Button, CentralPanel, Color32, Event, Frame, Id, Key, KeyboardShortcut, Layout, Margin,
    Modal, Modifiers, Panel, Response, RichText, TextEdit, Ui, ViewportCommand, WidgetText, vec2,
};

use n3xu5_core::words;

use crate::app::{App, Screen, Tab, Then};
use crate::fresh::{Kind, State};
use crate::look;
use crate::work::Ask;

pub fn show(app: &mut App, ui: &mut Ui) {
    if let Some((theme, size)) = app.look.take() {
        look::choose(ui.ctx(), theme);
        ui.ctx().set_zoom_factor(size.scale());
    }
    fresh(app, ui);
    if app.screen != Screen::Home {
        note(app, ui);
        CentralPanel::default().show(ui, |ui| start::show(app, ui));
        return;
    }
    shortcuts(app, ui);
    Panel::top("top").show(ui, |ui| bar(app, ui));
    note(app, ui);
    if !app.files.transfers.is_empty() {
        Panel::bottom("transfers").show(ui, |ui| files::transfers(app, ui));
    }
    match app.tab {
        Tab::Mail => mail::show(app, ui),
        Tab::Calendar => calendar::show(app, ui),
        Tab::Files => files::show(app, ui),
    }
}

/// The question before the window closes on something unfinished: `Some(true)` to close it.
pub fn closing(app: &App, ui: &Ui) -> Option<bool> {
    let what = if app.files.transfers.iter().any(|t| t.failed.is_none()) {
        "Files are still on their way. If you close n3xu5 now, they stop."
    } else {
        "You did not send the message that you wrote. If you close n3xu5 now, you lose it."
    };
    let mut answer = None;
    let modal = Modal::new(Id::unique("closing")).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.heading("Close n3xu5?");
        ui.label(what);
        ui.horizontal(|ui| {
            if main_button(ui, "keep it open").clicked() {
                answer = Some(false);
            }
            if ui.button("close n3xu5").clicked() {
                answer = Some(true);
            }
        });
    });
    if modal.should_close() {
        answer = Some(false);
    }
    answer
}

fn shortcuts(app: &mut App, ui: &Ui) {
    // A window over the window has the keyboard to itself.
    if ui.ctx().memory(|m| m.top_modal_layer().is_some()) {
        return;
    }
    let pressed = |modifiers, key| {
        ui.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
    };
    for (key, tab) in [
        (Key::Num1, Tab::Mail),
        (Key::Num2, Tab::Calendar),
        (Key::Num3, Tab::Files),
    ] {
        if pressed(Modifiers::COMMAND, key) {
            app.tab = tab;
        }
    }
    if pressed(Modifiers::COMMAND, Key::N) {
        match app.tab {
            Tab::Mail => app.write(),
            Tab::Calendar => app.new_event(),
            Tab::Files => files::new_folder(app),
        }
    }
    if pressed(Modifiers::NONE, Key::F5) {
        app.refresh_all();
    }
}

fn bar(app: &mut App, ui: &mut Ui) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let mail = match app.unread() {
            0 => words::MAIL.to_string(),
            n => format!("{} ({n})", words::MAIL),
        };
        for (at, name, keys) in [
            (Tab::Mail, mail.as_str(), "Ctrl+1"),
            (Tab::Calendar, words::CALENDAR, "Ctrl+2"),
            (Tab::Files, words::DRIVE, "Ctrl+3"),
        ] {
            let r = tab(ui, app.tab == at, name);
            if r.on_hover_text(hint(keys)).clicked() {
                app.tab = at;
            }
        }
        if ui
            .add(Button::new(dim(ui, "forum")).frame_when_inactive(false))
            .on_hover_text("Opens the forum in your browser")
            .clicked()
        {
            app.ask(Ask::Forum);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.menu_button(words::ACCOUNT, |ui| {
                if ui.button("settings in the browser").clicked() {
                    app.ask(Ask::Page("/account"));
                }
                if ui
                    .button("report a problem or an image")
                    .on_hover_text("Opens the report page in your browser")
                    .clicked()
                {
                    app.ask(Ask::Page("/report"));
                }
                for addon in app.addons.clone() {
                    let open = ui.add_enabled(addon.trouble().is_none(), Button::new(&addon.name));
                    let open = match addon.trouble() {
                        Some(why) => {
                            ui.label(dim(ui, why));
                            open
                        }
                        None => open.on_hover_text("Opens its own window"),
                    };
                    if open.clicked() {
                        app.ask(Ask::OpenAddon(Box::new(addon)));
                    }
                }
                if ui.button("lock").clicked() {
                    app.ask(Ask::Lock);
                }
                if ui.button(words::SIGN_OUT).clicked() {
                    app.ask(Ask::SignOut);
                }
                ui.label(dim(ui, format!("n3xu5 {}", crate::VERSION)));
            });
            if ui.button("refresh").on_hover_text("F5").clicked() {
                app.refresh_all();
            }
            if app.busy() {
                ui.spinner();
            }
        });
    });
}

/// One of a row of names, as in the website's menus: a line under the one that is open.
fn tab(ui: &mut Ui, on: bool, name: &str) -> Response {
    let p = look::of(ui);
    let text = RichText::new(name).color(if on { p.accent } else { p.dim });
    // The keyboard and the mouse still show a frame.
    let r = ui.add(Button::new(text).frame_when_inactive(false));
    ui.ctx()
        .accesskit_node_builder(r.id, |node| node.set_toggled(on.into()));
    if on {
        let y = r.rect.bottom() - 2.0;
        ui.painter().hline(r.rect.x_range(), y, (1.0, p.accent));
    }
    r
}

fn hint(keys: &str) -> String {
    if cfg!(target_os = "macos") {
        keys.replace("Ctrl+", "⌘")
    } else {
        keys.to_string()
    }
}

/// The line about a new version of this app, until the person has it or puts it away.
fn fresh(app: &mut App, ui: &mut Ui) {
    if let Some(why) = app.warning.clone() {
        Panel::bottom("warning").show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("close the warning").clicked() {
                    app.warning = None;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let words = RichText::new(why).color(look::of(ui).bad);
                    let r = ui.add(egui::Label::new(words).wrap());
                    ui.ctx().accesskit_node_builder(r.id, |node| {
                        node.set_live(egui::accesskit::Live::Assertive);
                    });
                });
            });
        });
    }
    let Some(new) = app.fresh.clone() else { return };
    let (name, version) = (&new.name, &new.list.version);
    let image = matches!(new.kind, Kind::AppImage(_));
    let says = match &new.state {
        State::Offered => format!("{name} {version} is here. You use {}.", new.now),
        State::Coming(progress) => {
            let (done, all) = progress.so_far();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
            format!(
                "{name} {version} is on its way: {}%",
                done * 100 / all.max(1)
            )
        }
        State::Here(_) if image => {
            format!("n3xu5 {version} is in its place. Close n3xu5 and open it again.")
        }
        State::Here(_) => format!("{name} {version} is in your Downloads folder, and it is ours."),
    };
    Panel::bottom("fresh").show(ui, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            match &new.state {
                State::Offered => {
                    if ui.button("not now").clicked() {
                        app.fresh = None;
                    }
                    if main_button(ui, "get the new version").clicked() {
                        app.get_new();
                    }
                }
                State::Coming(progress) => {
                    if ui.button("stop the new version").clicked() {
                        progress.stop();
                    }
                }
                State::Here(at) => {
                    if ui.button("put this away").clicked() {
                        app.fresh = None;
                    }
                    if !image && main_button(ui, "open the new version").clicked() {
                        app.ask(Ask::OpenNew(Box::new(new.clone()), at.clone()));
                    }
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let r = ui.add(egui::Label::new(says).wrap());
                ui.ctx().accesskit_node_builder(r.id, |node| {
                    if !matches!(new.state, State::Coming(_)) {
                        node.set_live(egui::accesskit::Live::Polite);
                    }
                });
            });
        });
    });
}

/// The line at the bottom. A screen reader says it when it changes.
fn note(app: &mut App, ui: &mut Ui) {
    let Some(note) = app.note.clone() else { return };
    let p = look::of(ui);
    let edge = if note.bad { p.bad } else { p.ok };
    let frame = Frame::new()
        .fill(p.bg2)
        .stroke((1.0, edge))
        .inner_margin(Margin::symmetric(12, 8));
    Panel::bottom("note").frame(frame).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("close").clicked() {
                    app.note = None;
                }
                let button = note.then.as_ref().map(|then| match then {
                    Then::Undo(_) => words::UNDO,
                    Then::ShowFolder(_) => "open the folder",
                });
                if let (Some(button), Some(then)) = (button, &note.then)
                    && ui.button(button).clicked()
                {
                    app.then(then.clone());
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let r = ui.add(egui::Label::new(&note.text).wrap());
                    ui.ctx().accesskit_node_builder(r.id, |node| {
                        node.set_live(if note.bad {
                            egui::accesskit::Live::Assertive
                        } else {
                            egui::accesskit::Live::Polite
                        });
                    });
                });
            });
        });
    });
}

/// The button that a person most likely wants: the only one with a color behind it.
fn main_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text).fill(look::of(ui).accent.gamma_multiply(0.2)))
}

/// A named field on a line of its own.
fn field(ui: &mut Ui, name: &str, value: &mut String) -> Response {
    let label = ui.label(name);
    let edit = TextEdit::singleline(value).desired_width(f32::INFINITY);
    one_line(ui, edit, &ALL).labelled_by(label.id)
}

/// The menu of a field. A password has only the last of it.
const ALL: [&str; 3] = ["cut", "copy", "paste"];

/// A field of one line. The line break that a password manager or a terminal copies along with
/// the words is not part of them, and egui would paste it as a space.
fn one_line(ui: &mut Ui, edit: TextEdit<'_>, menu: &[&str]) -> Response {
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    let before = ui.ctx().read_response(id).map(|r| r.rect);
    let here = ui.memory(|m| m.has_focus(id));
    ui.input_mut(|i| {
        for event in &mut i.events {
            match event {
                Event::Paste(text) if here => cut_line_breaks(text),
                Event::MiddleClickPaste { pos, text }
                    if before.is_some_and(|r| r.contains(*pos)) =>
                {
                    cut_line_breaks(text);
                }
                _ => {}
            }
        }
    });
    with_clipboard(ui, id, menu, |ui| ui.add(edit.id(id)))
}

fn cut_line_breaks(text: &mut String) {
    text.truncate(text.trim_end_matches(['\r', '\n']).len());
}

/// What the fields of other programs have and egui's don't: Shift+Insert and Ctrl+Insert, and a
/// menu under the other mouse button, which leaves the chosen words chosen.
fn with_clipboard(
    ui: &mut Ui,
    id: Id,
    menu: &[&str],
    add: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    let chosen = TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
    // What a person types is text, and not a button's word.
    let p = look::of(ui);
    let button = ui.visuals().widgets.inactive;
    let field = &mut ui.visuals_mut().widgets.inactive;
    field.fg_stroke.color = p.fg;
    field.bg_stroke.color = p.edge;
    let r = add(ui);
    ui.visuals_mut().widgets.inactive = button;
    let other_button = ui.input(|i| i.pointer.secondary_down() || i.pointer.secondary_released());
    if (other_button || r.context_menu_opened())
        && let Some(chosen) = chosen.filter(|c| !c.is_empty())
        && let Some(mut state) = TextEdit::load_state(ui.ctx(), id)
    {
        state.cursor.set_char_range(Some(chosen));
        state.store(ui.ctx(), id);
    }
    let ask = |name: &str| {
        ui.ctx().send_viewport_cmd(match name {
            "cut" => ViewportCommand::RequestCut,
            "copy" => ViewportCommand::RequestCopy,
            _ => ViewportCommand::RequestPaste,
        });
    };
    if r.has_focus() {
        for (held, name) in [(Modifiers::SHIFT, "paste"), (Modifiers::CTRL, "copy")] {
            if ui.input_mut(|i| i.consume_key(held, Key::Insert)) {
                ask(name);
            }
        }
    }
    r.context_menu(|ui| {
        for name in menu {
            if ui.button(*name).clicked() {
                r.request_focus();
                ask(name);
                ui.close();
            }
        }
    });
    r
}

/// Enter was pressed in a field of one line.
fn entered(ui: &Ui, r: &Response) -> bool {
    r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// A small field to search with; its name is in it while it's empty.
fn search(ui: &mut Ui, name: &str, value: &mut String, width: f32) -> Response {
    let edit = TextEdit::singleline(value)
        .hint_text(name)
        .desired_width(width);
    let r = one_line(ui, edit, &ALL);
    ui.ctx()
        .accesskit_node_builder(r.id, |node| node.set_label(name));
    r
}

/// Put the keyboard here if the screen has just opened.
fn focus_first(focus: &mut bool, r: &Response) {
    if std::mem::take(focus) {
        r.request_focus();
    }
}

fn dim(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).color(look::of(ui).dim)
}

/// A line to press, drawn by hand: a filled box when it's chosen, an edge when the keyboard is on
/// it. `says` is all of it in words.
fn row(ui: &mut Ui, height: f32, chosen: bool, says: &str) -> Response {
    let size = vec2(ui.available_width(), height);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let role = egui::accesskit::Role::Button;
    r.widget_info(|| egui::WidgetInfo::selected(role, true, chosen, says));
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    let p = look::of(ui);
    let fill = if chosen {
        p.accent.gamma_multiply(0.22)
    } else if r.hovered() {
        p.accent.gamma_multiply(0.1)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    if r.has_focus() {
        let edge = egui::Stroke::new(2.0, p.accent);
        let inside = egui::StrokeKind::Inside;
        ui.painter().rect_stroke(rect, 0.0, edge, inside);
    }
    r
}

/// One line of text at a place, cut short with an ellipsis past `width`.
fn line(ui: &Ui, at: egui::Pos2, width: f32, text: RichText) {
    let galley = galley(ui, width, text);
    ui.painter().galley(at, galley, look::of(ui).fg);
}

/// The same, with its end at a place.
fn line_to(ui: &Ui, end: egui::Pos2, width: f32, text: RichText) {
    let galley = galley(ui, width, text);
    let at = end - vec2(galley.size().x, 0.0);
    ui.painter().galley(at, galley, look::of(ui).fg);
}

fn galley(ui: &Ui, width: f32, text: RichText) -> std::sync::Arc<egui::Galley> {
    let wrap = Some(egui::TextWrapMode::Truncate);
    WidgetText::from(text).into_galley(ui, wrap, width.max(0.0), egui::TextStyle::Body)
}
