//! The inbox on the left; the letter, or the one being written, on the right.

use egui::{CentralPanel, Panel, RichText, ScrollArea, TextEdit, Ui, vec2};
use n3xu5_member::{Letter, MailAct, MailFolder, address_of, civil, name_of};

use super::{
    ALL, dim, field, focus_first, line, line_to, main_button, row, search, with_clipboard,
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
            ui.centered_and_justified(|ui| ui.label(dim(ui, "Choose a letter to read it here.")));
        }
    });
}

fn list(app: &mut App, ui: &mut Ui) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let waiting = app.mail.writing.is_some() && app.mail.aside;
        let name = if waiting {
            "Continue your letter"
        } else {
            "Write a letter"
        };
        if main_button(ui, name).clicked() {
            app.write();
        }
        for (folder, name) in [(MailFolder::Inbox, "Inbox"), (MailFolder::Trash, "Trash")] {
            if ui
                .selectable_label(app.mail.folder == folder, name)
                .clicked()
            {
                app.open_mail_folder(folder);
            }
        }
    });
    let width = ui.available_width();
    search(
        ui,
        "Search the senders and subjects",
        &mut app.mail.find,
        width,
    );
    ui.checkbox(&mut app.mail.only_unread, "Only unread");
    let Some(all) = app.mail.letters.as_ref().map(Vec::len) else {
        ui.label(dim(ui, "Your letters are on their way."));
        return;
    };
    let letters = app.found_letters();
    let (mut open, mut older) = (None, false);
    if letters.is_empty() {
        ui.add_space(12.0);
        ui.label(dim(
            ui,
            if all == 0 && app.mail.folder == MailFolder::Trash {
                "The trash is empty."
            } else if all == 0 {
                "Your inbox is empty."
            } else {
                "No letter matches."
            },
        ));
        if app.mail.more {
            ui.label(dim(
                ui,
                format!("The app looked at the {all} newest letters."),
            ));
            older = ui.button("Look at older letters").clicked();
        }
        if older {
            app.older_letters();
        }
        return;
    }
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
                    None => older = ui.button("Show older letters").clicked(),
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

const HEIGHT: f32 = 52.0;

fn letter_row(app: &App, ui: &mut Ui, l: &Letter) -> bool {
    let from = or(name_of(&l.from), "(the sender does not open)");
    let subject = or(&l.subject, "(no subject)");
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
        Some(t) if t.year() == now.year() => t.strftime("%b %-d").to_string(),
        Some(t) => t.date().to_string(),
    }
}

fn read(app: &mut App, ui: &mut Ui) {
    let Some(id) = app.mail.chosen else { return };
    let Some((letter, attachments)) = app.mail.opened.clone() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Your letter is on its way.");
        });
        return;
    };
    ui.horizontal(|ui| {
        if app.mail.folder == MailFolder::Trash {
            if ui.button("Move to inbox").clicked() {
                app.mark(id, MailAct::Restore);
            }
            return;
        }
        if ui.button("Reply").clicked() {
            app.reply();
        }
        if ui.button("Mark unread").clicked() {
            app.mark(id, MailAct::Unread);
        }
        if ui.button("Move to trash").clicked() {
            app.mark(id, MailAct::Trash);
        }
    });
    ui.add_space(4.0);
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.heading(or(&letter.subject, "(no subject)"));
            ui.horizontal_wrapped(|ui| {
                ui.strong(name_of(&letter.from));
                ui.label(dim(ui, address_of(&letter.from)));
            });
            let received = app.mail.letters.iter().flatten().find(|l| l.id == id);
            let at = received.and_then(|l| civil(l.received_at, &app.zone).map(|t| (l, t)));
            if let Some((l, t)) = at {
                let day = t.strftime("%A, %B %-d, %Y");
                let text = format!("{day}, {}", app.clock(l.received_at));
                ui.label(dim(ui, text));
            }
            for a in &attachments {
                ui.horizontal(|ui| {
                    ui.label(format!("{} ({})", a.name, size(a.size)));
                    if ui
                        .button("Save")
                        .on_hover_text(format!("Saves {} in your Downloads folder", a.name))
                        .clicked()
                    {
                        app.ask(Ask::SaveAttachment(a.clone()));
                    }
                });
            }
            ui.separator();
            ui.add(egui::Label::new(letter.body.trim_end()).wrap());
            let links = links_in(&letter.body);
            if !links.is_empty() {
                ui.add_space(12.0);
                ui.separator();
                ui.strong("Links in this letter");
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

pub fn size(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    match b {
        b if b < 1e3 => format!("{b:.0} bytes"),
        b if b < 1e6 => format!("{:.0} KB", b / 1e3),
        b if b < 1e9 => format!("{:.1} MB", b / 1e6),
        b if b < 1e12 => format!("{:.1} GB", b / 1e9),
        b => format!("{:.2} TB", b / 1e12),
    }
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

fn write(app: &mut App, ui: &mut Ui) {
    let mut focus = std::mem::take(&mut app.focus);
    let sending = app.sending;
    let (mut check, mut send, mut discard) = (false, false, false);
    let Some(w) = &mut app.mail.writing else {
        return;
    };
    ui.heading("Write a letter");
    ui.add_enabled_ui(!sending, |ui| {
        let to = field(ui, "To", &mut w.to);
        // A reply has its address, so the keyboard goes to the words.
        if focus && w.to.is_empty() {
            focus_first(&mut focus, &to);
        }
        check = to.lost_focus();
        let known = w.encrypts.as_ref().filter(|(a, _)| a == w.to.trim());
        let p = look::of(ui);
        ui.label(match known {
            Some((_, true)) => RichText::new("Encrypted: n3xu5 locks the letter with the recipient's key before it goes out.").color(p.ok),
            Some((_, false)) => RichText::new("Not encrypted: this address has no key that n3xu5 knows. The mail servers on the way can read the letter.").color(p.fg),
            None => dim(ui, "The app checks if a letter to this address is encrypted."),
        });
        field(ui, "Subject", &mut w.subject);
        let label = ui.label("Letter");
        let room = ui.available_size() - vec2(0.0, 44.0);
        let id = ui.make_persistent_id("letter");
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
        ui.horizontal(|ui| {
            let name = if sending { "Sending" } else { "Send" };
            send |= main_button(ui, name).clicked();
            discard = ui.button("Discard").clicked();
            if sending {
                ui.spinner();
            }
        });
    });
    if check {
        app.check_address();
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

    #[test]
    fn sizes_read_like_sizes() {
        for (bytes, says) in [
            (-1, "0 bytes"),
            (999, "999 bytes"),
            (42_000, "42 KB"),
            (12_300_000, "12.3 MB"),
            (2_000_000_000_000, "2.00 TB"),
        ] {
            assert_eq!(size(bytes), says);
        }
    }
}
