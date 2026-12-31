//! The inbox on the left; the letter, or the one being written, on the right.

use std::path::PathBuf;

use egui::{Button, CentralPanel, Panel, RichText, ScrollArea, TextEdit, Ui, vec2};
use n3xu5_core::words::{self, size};
use n3xu5_member::{Letter, MailAct, MailFolder, address_of, civil, name_of};

use super::{
    ALL, dim, field, focus_first, line, line_to, main_button, markdown, row, search, tab,
    with_clipboard,
};
use crate::app::App;
use crate::look;
use crate::work::Ask;

pub fn show(app: &mut App, ui: &mut Ui) {
    Panel::left("letters")
        .default_size(360.0)
        .size_range(260.0..=560.0)
        .show(ui, |ui| list(app, ui));
    CentralPanel::default().show(ui, |ui| {
        if app.mail.writing.is_some() && !app.mail.aside {
            write(app, ui);
        } else if app.mail.chosen.is_some() {
            read(app, ui);
        } else {
            ui.centered_and_justified(|ui| ui.label(dim(ui, words::CHOOSE_A_MESSAGE)));
        }
    });
}

fn list(app: &mut App, ui: &mut Ui) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let waiting = app.mail.writing.is_some() && app.mail.aside;
        let name = if waiting {
            "continue your message"
        } else {
            words::COMPOSE
        };
        if main_button(ui, name).clicked() {
            app.write();
        }
    });
    ui.horizontal_wrapped(|ui| {
        let unread = match app.unread() {
            0 => words::UNREAD.to_string(),
            n => format!("{} ({n})", words::UNREAD),
        };
        let (inbox, trash) = (MailFolder::Inbox, MailFolder::Trash);
        for (folder, only_unread, name) in [
            (inbox, false, words::INBOX),
            (inbox, true, unread.as_str()),
            (trash, false, words::TRASH),
        ] {
            let on = (app.mail.folder, app.mail.only_unread) == (folder, only_unread);
            if tab(ui, on, name).clicked() {
                app.mail.only_unread = only_unread;
                app.open_mail_folder(folder);
            }
        }
        let name = if app.mail.oldest {
            words::OLDEST_FIRST
        } else {
            words::NEWEST_FIRST
        };
        if tab(ui, false, name).clicked() {
            app.turn_letters();
        }
    });
    let width = ui.available_width();
    search(ui, words::SEARCH_MAIL, &mut app.mail.find, width);
    let Some(all) = app.mail.letters.as_ref().map(Vec::len) else {
        ui.label(dim(ui, "Your messages are on their way."));
        return;
    };
    if app.mail.oldest && app.mail.more {
        ui.label(dim(
            ui,
            format!("The app gets your older messages. It has {all}."),
        ));
        // Something stopped it.
        if !app.mail.coming && ui.button(words::LOOK_AT_OLDER).clicked() {
            app.older_letters();
        }
        return;
    }
    let letters = app.found_letters();
    let (mut open, mut older) = (None, false);
    if letters.is_empty() {
        ui.add_space(12.0);
        ui.label(dim(
            ui,
            if all == 0 && app.mail.folder == MailFolder::Trash {
                words::TRASH_IS_EMPTY
            } else if all == 0 {
                "Your inbox is empty."
            } else {
                words::NOTHING_MATCHES
            },
        ));
        if app.mail.more {
            ui.label(dim(
                ui,
                format!("The app looked at the {all} newest messages."),
            ));
            older = ui.button(words::LOOK_AT_OLDER).clicked();
        }
        if older {
            app.older_letters();
        }
        return;
    }
    picked(app, ui, &letters);
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        HEIGHT,
        letters.len() + usize::from(app.mail.more),
        |ui, range| {
            for i in range {
                match letters.get(i) {
                    Some(l) if letter_row(app, ui, l) => open = Some(l.id),
                    Some(_) => {}
                    None => older = ui.button("show older messages").clicked(),
                }
            }
        },
    );
    if older {
        app.older_letters();
    }
    if let Some(id) = open {
        app.open_letter(id);
    }
}

/// What to do with the letters that have a mark. The buttons are always there, as on the website,
/// and the count is below the list: so the list stays in its place.
fn picked(app: &mut App, ui: &mut Ui, shown: &[Letter]) {
    let on = |l: &&Letter| app.mail.picked.contains(&l.id);
    let ids: Vec<i64> = shown.iter().filter(on).map(|l| l.id).collect();
    let acts: &[_] = match app.mail.folder {
        MailFolder::Trash => &[(words::RESTORE, MailAct::Restore)],
        MailFolder::Inbox => &[
            (words::MARK_READ, MailAct::Read),
            (words::MARK_UNREAD, MailAct::Unread),
            (words::MOVE_TO_TRASH, MailAct::Trash),
        ],
    };
    let count = format!("{} selected", ids.len());
    ui.horizontal_wrapped(|ui| {
        for (name, act) in acts {
            let r = ui.add_enabled(!ids.is_empty(), Button::new(*name));
            // The open message has buttons with the same words.
            let says = format!("{name}, {count}");
            ui.ctx()
                .accesskit_node_builder(r.id, |node| node.set_label(says));
            if r.clicked() {
                app.mark(ids.clone(), *act);
            }
        }
    });
    if ids.is_empty() {
        return;
    }
    Panel::bottom("picked").show(ui, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(count);
            if ids.len() < shown.len() && ui.button("select all").clicked() {
                app.mail.picked.extend(shown.iter().map(|l| l.id));
            }
            if ui.button("select none").clicked() {
                app.mail.picked.clear();
            }
        });
        ui.add_space(4.0);
    });
}

const HEIGHT: f32 = 52.0;

fn letter_row(app: &mut App, ui: &mut Ui, l: &Letter) -> bool {
    ui.horizontal(|ui| {
        let mut on = app.mail.picked.contains(&l.id);
        let r = ui.checkbox(&mut on, "");
        let subject = or(&l.subject, words::NO_SUBJECT);
        let says = format!("select {subject}, from {}", name_of(&l.from));
        ui.ctx()
            .accesskit_node_builder(r.id, |node| node.set_label(says));
        if r.changed() && on {
            app.mail.picked.insert(l.id);
        } else if r.changed() {
            app.mail.picked.remove(&l.id);
        }
        letter_text(app, ui, l)
    })
    .inner
}

fn letter_text(app: &App, ui: &mut Ui, l: &Letter) -> bool {
    let from = or(name_of(&l.from), "(the sender does not open)");
    let subject = or(&l.subject, words::NO_SUBJECT);
    let when = when(app, l.received_at);
    let unread = if l.read { "" } else { "Unread. " };
    let says = format!("{unread}{from}. {subject}. {when}");
    let r = row(ui, HEIGHT, app.mail.chosen == Some(l.id), &says);
    let (rect, p) = (r.rect.shrink2(vec2(16.0, 6.0)), look::of(ui));
    let style = |t: &str| {
        let t = RichText::new(t);
        if l.read { t } else { t.strong() }
    };
    if !l.read {
        let at = rect.left_center() - vec2(8.0, 0.0);
        ui.painter().circle_filled(at, 3.5, p.accent);
    }
    let side = 74.0;
    line(ui, rect.min, rect.width() - side, style(from));
    let at = rect.right_top() + vec2(8.0, 2.0);
    line_to(ui, at, side, dim(ui, when).small());
    let at = rect.min + vec2(0.0, 21.0);
    let color = if l.read { p.dim } else { p.fg };
    line(ui, at, rect.width(), style(subject).color(color));
    r.clicked()
}

fn or<'a>(text: &'a str, instead: &'a str) -> &'a str {
    if text.is_empty() { instead } else { text }
}

/// The time today, the day this year, or the date.
fn when(app: &App, secs: i64) -> String {
    let now = jiff::Timestamp::now()
        .to_zoned_datetime(app.zone.clone())
        .date();
    match civil(secs, &app.zone) {
        None => String::new(),
        Some(t) if t.date() == now => app.clock(secs),
        Some(t) => match app.day_as_chosen(secs) {
            Some(day) => day,
            None if t.year() == now.year() => t.strftime("%b %-d").to_string(),
            None => app.day_text(secs),
        },
    }
}

fn read(app: &mut App, ui: &mut Ui) {
    let Some(id) = app.mail.chosen else { return };
    let Some((letter, attachments)) = app.mail.opened.clone() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Your message is on its way.");
        });
        return;
    };
    ui.horizontal(|ui| {
        let acts: &[_] = match app.mail.folder {
            MailFolder::Trash => &[(words::RESTORE, MailAct::Restore)],
            MailFolder::Inbox => {
                if ui.button(words::REPLY).clicked() {
                    app.reply();
                }
                &[
                    (words::MARK_UNREAD, MailAct::Unread),
                    (words::MOVE_TO_TRASH, MailAct::Trash),
                ]
            }
        };
        for (name, act) in acts {
            if ui.button(*name).clicked() {
                app.mark(vec![id], *act);
            }
        }
        let name = if app.mail.markdown {
            words::SHOW_PLAIN_TEXT
        } else {
            words::RENDER_MARKDOWN
        };
        if ui.button(name).clicked() {
            app.mail.markdown = !app.mail.markdown;
        }
    });
    ui.add_space(4.0);
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.heading(or(&letter.subject, words::NO_SUBJECT));
            ui.horizontal_wrapped(|ui| {
                ui.strong(name_of(&letter.from));
                ui.label(dim(ui, address_of(&letter.from)));
            });
            let received = app.mail.letters.iter().flatten().find(|l| l.id == id);
            let at = received.and_then(|l| civil(l.received_at, &app.zone).map(|t| (l, t)));
            if let Some((l, t)) = at {
                let ours = || t.strftime("%A, %B %-d, %Y").to_string();
                let day = app.day_as_chosen(l.received_at).unwrap_or_else(ours);
                let text = format!("{day}, {}", app.clock(l.received_at));
                ui.label(dim(ui, text));
            }
            for a in &attachments {
                ui.horizontal(|ui| {
                    ui.label(format!("{} ({})", a.name, size(a.size)));
                    if ui
                        .button(words::SAVE)
                        .on_hover_text(format!("Saves {} in your Downloads folder", a.name))
                        .clicked()
                    {
                        app.ask(Ask::SaveAttachment(a.clone()));
                    }
                });
            }
            ui.separator();
            if app.mail.markdown {
                markdown::show(ui, &letter.body);
            } else {
                ui.add(egui::Label::new(letter.body.trim_end()).wrap());
            }
            let links = links_in(&letter.body);
            if !links.is_empty() {
                ui.add_space(12.0);
                ui.separator();
                ui.strong("links in this message");
                ui.label(dim(ui, "Look at the address before you open one."));
                for url in links {
                    if ui
                        .add(egui::Link::new(&url))
                        .on_hover_text("Opens in your browser")
                        .clicked()
                    {
                        app.ask(Ask::Link(url));
                    }
                }
            }
        });
}

/// The web addresses in a letter, each once, whole: what is opened is what is read.
fn links_in(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in body.split(|c: char| c.is_whitespace() || "<>\"".contains(c)) {
        let at = ["https://", "http://"].iter().find_map(|s| word.find(s));
        let Some(url) = at.map(|at| &word[at..]) else {
            continue;
        };
        let mut url = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', ']']);
        // "(see https://x.example/a)", but not "https://x.example/a_(b)".
        while url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
            url = &url[..url.len() - 1];
        }
        let host = url.split_once("//").map_or("", |(_, rest)| rest);
        if !host.is_empty() && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
    }
    out
}

/// The files that go with the letter, in one line that scrolls.
fn attached(ui: &mut Ui, files: &mut Vec<PathBuf>) {
    if files.is_empty() {
        return;
    }
    let mut out = None;
    ScrollArea::horizontal().show(ui, |ui| {
        ui.horizontal(|ui| {
            for (n, path) in files.iter().enumerate() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let r = ui.button(format!("{name} ×"));
                let says = format!("take {name} out of the message");
                ui.ctx()
                    .accesskit_node_builder(r.id, |node| node.set_label(says.clone()));
                if r.on_hover_text(says).clicked() {
                    out = Some(n);
                }
            }
        });
    });
    if let Some(n) = out {
        files.remove(n);
    }
}

fn write(app: &mut App, ui: &mut Ui) {
    let mut focus = std::mem::take(&mut app.focus);
    let (sending, formats) = (app.sending, app.formats());
    let (mut check, mut send, mut discard, mut attach) = (false, false, false, false);
    let Some(w) = &mut app.mail.writing else {
        return;
    };
    ui.heading(words::COMPOSE);
    ui.add_enabled_ui(!sending, |ui| {
        let to = field(ui, words::TO, &mut w.to);
        // A reply has its address, so the keyboard goes to the words.
        if focus && w.to.is_empty() {
            focus_first(&mut focus, &to);
        }
        check = to.lost_focus();
        let known = w.encrypts.as_ref().filter(|(a, _)| a == w.to.trim());
        let p = look::of(ui);
        ui.label(match known {
            Some((_, true)) => RichText::new("Encrypted: n3xu5 locks the message with the recipient's key before it goes out.").color(p.ok),
            Some((_, false)) => RichText::new("Not encrypted: this address has no key that n3xu5 knows. The mail servers on the way can read the message.").color(p.fg),
            None => dim(ui, "The app checks if a message to this address is encrypted."),
        });
        field(ui, words::SUBJECT, &mut w.subject);
        if formats {
        ui.horizontal(|ui| {
            let mut on = !w.plain;
            ui.checkbox(&mut on, words::FORMAT_MARKDOWN);
            w.plain = !on;
            w.preview &= on;
            if on && ui.selectable_label(w.preview, words::PREVIEW).clicked() {
                w.preview = !w.preview;
            }
        });
        }
        let label = ui.label(words::MESSAGE);
        let below = 44.0 + if w.files.is_empty() { 0.0 } else { 38.0 };
        let room = ui.available_size() - vec2(0.0, below);
        if w.preview {
            ui.allocate_ui(room, |ui| {
                ScrollArea::vertical()
                    .id_salt("preview")
                    .auto_shrink(false)
                    .show(ui, |ui| markdown::show(ui, &w.body));
            });
        } else {
        let id = ui.make_persistent_id("message");
        let edit = TextEdit::multiline(&mut w.body)
            .id(id)
            .margin(vec2(10.0, 8.0));
        let body = with_clipboard(ui, id, &ALL, |ui| ui.add_sized(room, edit));
        let body = body.labelled_by(label.id);
        if focus {
            // The words go above the letter that is answered.
            let mut state = TextEdit::load_state(ui.ctx(), body.id).unwrap_or_default();
            let start = egui::text::CCursorRange::default();
            state.cursor.set_char_range(Some(start));
            state.store(ui.ctx(), body.id);
        }
        focus_first(&mut focus, &body);
        if body.has_focus() {
            let keys = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter);
            send |= ui.input_mut(|i| i.consume_shortcut(&keys));
        }
        }
        attached(ui, &mut w.files);
        ui.horizontal(|ui| {
            let name = if sending { "sending" } else { words::SEND };
            send |= main_button(ui, name).clicked();
            attach = ui.button(words::ATTACH_FILES).clicked();
            discard = ui.button("discard").clicked();
            if sending {
                ui.spinner();
            }
        });
    });
    if check {
        app.check_address();
    }
    if attach {
        app.ask(Ask::ChooseAttachments);
    }
    let paths = super::files::dragged_in(ui, "Drop the files here to send them with the message");
    if !paths.is_empty() {
        app.attach(paths);
    }
    if send {
        app.send();
    }
    if discard {
        app.discard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_whole_and_once() {
        let body = "See https://a.example/x?y=1&z=2, (https://b.example/p_(q)) and\n\
                    <http://c.example>. Again https://a.example/x?y=1&z=2! Not ftp://d.example, \
                    javascript:alert(1) or https:// alone; (https://e.example/f).";
        assert_eq!(
            links_in(body),
            [
                "https://a.example/x?y=1&z=2",
                "https://b.example/p_(q)",
                "http://c.example",
                "https://e.example/f"
            ]
        );
    }
}
