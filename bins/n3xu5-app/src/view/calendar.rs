//! A month, the day chosen in it, and the form for an event.

use egui::{
    Align, Button, CentralPanel, ComboBox, Id, Layout, Modal, Panel, RichText, ScrollArea,
    TextEdit, Ui, vec2,
};
use jiff::civil::Date;
use n3xu5_core::words;
use n3xu5_member::{Happening, Kept, REPEATS};

use super::{ALL, dim, entered, field, focus_first, line, main_button, row, with_clipboard};
use crate::app::App;
use crate::look;
use crate::work::Ask;

pub fn show(app: &mut App, ui: &mut Ui) {
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(app.zone.clone())
        .date();
    Panel::right("day")
        .default_size(320.0)
        .size_range(240.0..=480.0)
        .show(ui, |ui| day(app, ui));
    CentralPanel::default().show(ui, |ui| {
        months(app, ui, today);
        sealed_notes(app, ui);
        month(app, ui, today);
    });
    form(app, ui);
    deleting(app, ui);
}

/// As on the website: the month in the middle, and the months beside it by name.
fn months(app: &mut App, ui: &mut Ui, today: Date) {
    let this = app.days.month;
    let turn = |app: &mut App, ui: &mut Ui, by: i64| {
        let there = this.saturating_add(jiff::Span::new().months(by));
        // The website has arrows too: they come with the letters of the system (W-2).
        let text = there.strftime("%b %Y").to_string();
        let says = if by < 0 {
            "previous month"
        } else {
            "next month"
        };
        let r = ui.add(Button::new(text).frame_when_inactive(false));
        ui.ctx()
            .accesskit_node_builder(r.id, |node| node.set_label(says));
        if r.on_hover_text(says).clicked() {
            app.turn_month(by);
        }
    };
    ui.horizontal(|ui| {
        turn(app, ui, -1);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            turn(app, ui, 1);
            if app.days.seen.is_none() {
                ui.spinner();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let heading = RichText::new(this.strftime("%B %Y").to_string()).heading();
                let wide = egui::WidgetText::from(heading.clone())
                    .into_galley(ui, None, f32::INFINITY, egui::TextStyle::Heading)
                    .size()
                    .x;
                ui.add_space(((ui.available_width() - wide - 60.0) / 2.0).max(0.0));
                ui.label(heading);
                let r = ui.add(Button::new(words::TODAY).frame_when_inactive(false));
                if r.clicked() {
                    app.go_to(today);
                }
            });
        });
    });
}

fn sealed_notes(app: &mut App, ui: &mut Ui) {
    let Some(c) = &app.days.seen else { return };
    let (plain, shut) = (c.not_sealed_yet, c.unreadable);
    if plain > 0 {
        ui.horizontal_wrapped(|ui| {
            ui.label(match plain {
                1 => "1 private event is not encrypted yet.".to_string(),
                n => format!("{n} private events are not encrypted yet."),
            });
            if ui
                .link("open the calendar in the browser to encrypt them")
                .clicked()
            {
                app.ask(Ask::Page("/cal/sealed"));
            }
        });
    }
    if shut > 0 {
        ui.label(match shut {
            1 => "1 event does not open with your key.".to_string(),
            n => format!("{n} events do not open with your key."),
        });
    }
}

fn month(app: &mut App, ui: &mut Ui, today: Date) {
    let days = app.grid();
    let gap = 4.0;
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    let width = ((ui.available_width() - 6.0 * gap) / 7.0).max(40.0);
    ui.horizontal(|ui| {
        for d in days.iter().take(7) {
            let name = RichText::new(d.strftime("%a").to_string()).color(look::of(ui).dim);
            ui.allocate_ui_with_layout(
                vec2(width, 20.0),
                Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| ui.label(name),
            );
        }
    });
    let weeks = days.len().div_ceil(7).max(1);
    let height = (ui.available_height() - gap * weeks as f32) / weeks as f32;
    let height = height.clamp(48.0, 140.0);
    let mut go = None;
    ScrollArea::vertical().show(ui, |ui| {
        for week in days.chunks(7) {
            ui.horizontal(|ui| {
                for &d in week {
                    ui.allocate_ui(vec2(width, height), |ui| {
                        if day_cell(app, ui, d, today, vec2(width, height)) {
                            go = Some(d);
                        }
                    });
                }
            });
        }
    });
    if let Some(d) = go {
        app.go_to(d);
    }
}

fn day_cell(app: &App, ui: &mut Ui, d: Date, today: Date, size: egui::Vec2) -> bool {
    let on = app.on(d);
    let count = match on.len() {
        0 => "nothing".to_string(),
        1 => "1 event".to_string(),
        n => format!("{n} events"),
    };
    let is_today = if d == today { "Today, " } else { "" };
    let says = format!("{is_today}{}, {count}", d.strftime("%A, %B %-d"));
    ui.set_width(size.x);
    let r = row(ui, size.y, d == app.days.day, &says);
    let p = look::of(ui);
    let edge = if d == today { p.accent } else { p.border };
    let inside = egui::StrokeKind::Inside;
    if !r.has_focus() {
        ui.painter().rect_stroke(r.rect, 0.0, (1.0, edge), inside);
    }
    let rect = r.rect.shrink(6.0);
    let same = d.month() == app.days.month.month();
    let number = RichText::new(d.day().to_string());
    let number = match (d == today, same) {
        (true, _) => number.strong().color(p.accent),
        (_, true) => number,
        (_, false) => number.color(p.dim),
    };
    line(ui, rect.min, rect.width(), number);
    let fit = (((rect.height() - 22.0) / 17.0).floor().max(0.0)) as usize;
    let shown = if on.len() > fit {
        fit.saturating_sub(1)
    } else {
        on.len()
    };
    let mut at = rect.min + vec2(0.0, 22.0);
    for h in &on[..shown] {
        line(ui, at, rect.width(), RichText::new(&h.event.title).small());
        at.y += 17.0;
    }
    if on.len() > shown && fit > 0 {
        let more = format!("{} more", on.len() - shown);
        line(ui, at, rect.width(), dim(ui, more).small());
    }
    r.clicked()
}

fn day(app: &mut App, ui: &mut Ui) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.heading(app.days.day.strftime("%A, %B %-d").to_string());
    });
    if main_button(ui, words::NEW_EVENT).clicked() {
        app.new_event();
    }
    let on: Vec<Happening> = app.on(app.days.day).into_iter().cloned().collect();
    if app.days.seen.is_some() && on.is_empty() {
        ui.label(dim(ui, "Nothing on this day."));
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (i, h) in on.iter().enumerate() {
            ui.push_id(i, |ui| happening(app, ui, h));
            ui.separator();
        }
    });
}

fn happening(app: &mut App, ui: &mut Ui, h: &Happening) {
    let e = &h.event;
    ui.label(RichText::new(&e.title).strong());
    let mut when = app.clock(h.starts_at);
    if let Some(end) = h.ends_at.filter(|&end| end > h.starts_at) {
        when = format!("{when} to {}", app.clock(end));
    }
    if !e.repeats.is_empty() {
        when = format!("{when}, {}", e.repeats);
    }
    ui.label(dim(ui, when));
    if !e.place.is_empty() {
        ui.label(&e.place);
    }
    if !e.notes.is_empty() {
        ui.label(&e.notes);
    }
    let Kept::Theirs(id) = h.kept else {
        ui.horizontal(|ui| {
            if ui.button(words::CHANGE).clicked() {
                app.edit_event(h.kept, e);
            }
            if ui.button(words::DELETE).clicked() {
                app.days.deleting = Some((h.kept, e.title.clone(), !e.repeats.is_empty()));
            }
        });
        return;
    };
    if h.calendar.is_empty() {
        ui.label(dim(
            ui,
            "Other people see this one. Change it in the browser.",
        ));
        if ui.link("open the calendar in the browser").clicked() {
            app.ask(Ask::Page("/cal"));
        }
        return;
    }
    ui.label(dim(ui, format!("From {}", h.calendar)));
    ui.horizontal(|ui| {
        for (answer, name) in [
            ("going", words::GOING),
            ("maybe", words::MAYBE),
            ("no", words::NOT_GOING),
        ] {
            let mine = h.answer.as_deref() == Some(answer);
            if ui.selectable_label(mine, name).clicked() && !mine {
                app.ask(Ask::AnswerEvent(id, answer));
            }
        }
    });
}

/// Which calendar a new event goes on.
fn calendars(ui: &mut Ui, others: &[(String, String)], onto: &mut Option<String>) {
    let name = |id: &Option<String>| {
        let other = others.iter().find(|(o, _)| Some(o) == id.as_ref());
        other.map_or(words::JUST_ME, |(_, name)| name)
    };
    ui.horizontal(|ui| {
        let label = ui.label(words::CALENDAR);
        ComboBox::from_id_salt("calendar")
            .selected_text(name(onto))
            .show_ui(ui, |ui| {
                ui.selectable_value(onto, None, words::JUST_ME);
                for (id, name) in others {
                    ui.selectable_value(onto, Some(id.clone()), name);
                }
            })
            .response
            .labelled_by(label.id);
    });
    if onto.is_some() {
        ui.label(dim(ui, "Everybody with this calendar sees the event."));
    }
}

fn form(app: &mut App, ui: &mut Ui) {
    let Some(mut e) = app.days.editing.take() else {
        return;
    };
    let (mut save, mut keep) = (false, true);
    let modal = Modal::new(Id::unique("event")).show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        ui.heading(if e.was.is_some() {
            words::CHANGE
        } else {
            words::NEW_EVENT
        });
        // Always there, with something in it or not: a field that is being typed in must not lose
        // the keyboard when the calendars come.
        ui.push_id("onto", |ui| {
            if e.was.is_none() && !app.days.others.is_empty() {
                calendars(ui, &app.days.others, &mut e.onto);
            }
        });
        let r = field(ui, words::TITLE, &mut e.event.title);
        focus_first(&mut app.focus, &r);
        save = entered(ui, &r);
        ui.columns(3, |c| {
            for (c, (name, value)) in c.iter_mut().zip([
                ("date", &mut e.date),
                (words::STARTS, &mut e.from),
                (words::ENDS, &mut e.to),
            ]) {
                let r = field(c, name, value);
                save |= entered(c, &r);
            }
        });
        let r = field(ui, words::LOCATION, &mut e.event.place);
        save |= entered(ui, &r);
        let label = ui.label(words::DESCRIPTION);
        let id = ui.make_persistent_id("notes");
        let edit = TextEdit::multiline(&mut e.event.notes)
            .id(id)
            .desired_rows(3)
            .desired_width(f32::INFINITY);
        with_clipboard(ui, id, &ALL, |ui| ui.add(edit)).labelled_by(label.id);
        ui.horizontal(|ui| {
            let label = ui.label(words::REPEATS);
            let now = match e.event.repeats.as_str() {
                "" => "never".to_string(),
                r => r.to_string(),
            };
            ComboBox::from_id_salt("repeats")
                .selected_text(now)
                .show_ui(ui, |ui| {
                    let chosen = &mut e.event.repeats;
                    ui.selectable_value(chosen, String::new(), "never");
                    for r in REPEATS {
                        ui.selectable_value(chosen, r.to_string(), r);
                    }
                })
                .response
                .labelled_by(label.id);
        });
        if e.was.is_some() && !e.event.repeats.is_empty() {
            ui.label(dim(ui, "This changes the event and all its repeats."));
        }
        if let Some(why) = &e.wrong {
            let r = ui.label(RichText::new(why).color(look::of(ui).bad));
            ui.ctx().accesskit_node_builder(r.id, |node| {
                node.set_live(egui::accesskit::Live::Assertive);
            });
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            save |= main_button(ui, words::SAVE).clicked();
            keep = !ui.button(words::CANCEL).clicked();
        });
    });
    // A click outside by accident does not lose what was typed; Escape and Cancel close it.
    let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if keep && !(modal.is_top_modal && escaped) {
        app.days.editing = Some(e);
    }
    if save {
        app.save_event();
    }
}

fn deleting(app: &mut App, ui: &mut Ui) {
    let Some((kept, title, repeats)) = app.days.deleting.clone() else {
        return;
    };
    let mut close = false;
    let modal = Modal::new(Id::unique("deleting")).show(ui.ctx(), |ui| {
        ui.set_width(360.0);
        ui.heading("Delete the event?");
        ui.label(if repeats {
            format!("This deletes {title} and all its repeats. You cannot undo it.")
        } else {
            format!("This deletes {title}. You cannot undo it.")
        });
        ui.horizontal(|ui| {
            if ui.button("keep it").clicked() {
                close = true;
            }
            if ui.button(words::DELETE).clicked() {
                app.ask(Ask::DeleteEvent(kept));
                close = true;
            }
        });
    });
    if close || modal.should_close() {
        app.days.deleting = None;
    }
}
