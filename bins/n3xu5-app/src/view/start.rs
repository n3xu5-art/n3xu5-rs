//! Signing in and unlocking.

use egui::{Align, Layout, RichText, TextEdit, Ui, vec2};

use super::{dim, entered, focus_first, main_button};
use crate::app::{App, Screen};
use crate::work::Ask;

pub fn show(app: &mut App, ui: &mut Ui) {
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        ui.add_space(ui.available_height() * 0.18);
        ui.allocate_ui(vec2(440.0, 0.0), |ui| {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(RichText::new("n3xu5").size(34.0).strong());
                ui.add_space(8.0);
                match app.screen.clone() {
                    Screen::Starting => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("One moment.");
                        });
                    }
                    Screen::SignedOut => signed_out(app, ui),
                    Screen::SigningIn(url) => signing_in(app, ui, url),
                    Screen::Locked | Screen::Home => locked(app, ui),
                }
            });
        });
    });
}

fn signed_out(app: &mut App, ui: &mut Ui) {
    ui.heading("Your mail, calendar and files");
    ui.label("Your browser opens, and you sign in there. Then come back to this window.");
    ui.add_space(8.0);
    let r = main_button(ui, "Sign in");
    focus_first(&mut app.focus, &r);
    if r.clicked() {
        app.sign_in();
    }
    ui.add_space(16.0);
    ui.label(dim(ui, "No account yet?"));
    if ui.link("Make an account in the browser").clicked() {
        app.ask(Ask::Page("/join"));
    }
}

fn signing_in(app: &mut App, ui: &mut Ui, url: Option<String>) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.heading("Sign in with your browser");
    });
    ui.label("This window continues when you finish there.");
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if let Some(url) = url
            && ui.button("Copy the address").clicked()
        {
            ui.ctx().copy_text(url);
            app.say("The address is copied. Paste it in your browser.");
        }
        if ui.button("Cancel").clicked() {
            app.cancel_sign_in();
        }
    });
    ui.label(dim(
        ui,
        "If no browser opened, copy the address and paste it in one.",
    ));
}

fn locked(app: &mut App, ui: &mut Ui) {
    ui.heading("Unlock");
    ui.label(
        "You are signed in. Your password opens your keys, and it does not leave this computer.",
    );
    ui.add_space(8.0);
    let label = ui.label("Password or recovery phrase");
    let r = ui
        .add(
            TextEdit::singleline(&mut app.secret)
                .password(true)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id);
    focus_first(&mut app.focus, &r);
    let entered = entered(ui, &r);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let busy = app.busy();
        let pressed = ui
            .add_enabled_ui(!busy, |ui| main_button(ui, "Unlock"))
            .inner
            .clicked();
        if busy {
            ui.spinner();
        }
        if pressed || entered {
            app.unlock();
        }
        if ui.button("Sign out").clicked() {
            app.ask(Ask::SignOut);
        }
    });
    ui.add_space(16.0);
    ui.label(dim(
        ui,
        "New here, or it does not open? Your keys are made in the browser, the first time that you open your mail there.",
    ));
    if ui.link("Open my mail in the browser").clicked() {
        app.ask(Ask::Page("/mail"));
    }
}
