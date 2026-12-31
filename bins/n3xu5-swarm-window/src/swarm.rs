//! What the window knows and what it looks like. Each control has a name that a screen reader says.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::{Button, CentralPanel, DragValue, RichText, ScrollArea, Ui};
use n3xu5_core::words;
use n3xu5_swarm_base::folder::{Folder, Status};
use n3xu5_swarm_base::gate::{Network, Settings, Wait};
use serde::Deserialize;

use crate::look;

/// `docs/design/SWARM.md` §11. It stands above the switch, and not behind a link.
const CONTRACT: &str = "Some home internet contracts forbid sharing like this, and a data limit can cost you money. Check your contract first. If another person pays for the internet, ask them too.";
const ADDRESSES: &str = "This computer and the other person's computer see each other's internet address. If you use a VPN, the other person sees the address of the VPN.";
/// A state that is older says nothing about now.
const OLD: i64 = 10;

/// What the helper says of this computer: `n3xu5-swarm look`.
#[derive(Debug, Clone, Deserialize)]
pub struct Here {
    pub network: Option<Network>,
    pub vpn: bool,
}

pub struct Swarm {
    folder: Folder,
    settings: Settings,
    pub here: Option<Here>,
    status: Status,
    used: u64,
    now: i64,
    /// What went wrong, or what came of a press.
    said: Option<(String, bool)>,
    stopping: Option<Receiver<Result<(), String>>>,
}

impl Swarm {
    pub fn new(folder: Folder) -> Swarm {
        Swarm {
            settings: folder.settings(),
            folder,
            here: None,
            status: Status::default(),
            used: 0,
            now: 0,
            said: None,
            stopping: None,
        }
    }

    pub fn refresh(&mut self, now: i64, month: String) {
        self.now = now;
        self.status = self.folder.status();
        self.used = self.folder.month().used(&month);
        let ended = match self.stopping.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(ended)) => ended,
            Some(Err(TryRecvError::Disconnected)) => Err("It did not end.".to_string()),
        };
        self.stopping = None;
        self.said = Some(match ended {
            Ok(()) => (
                "All is off, and all of it is removed from this computer. One number stays until the month ends: the data that you used.".to_string(),
                false,
            ),
            Err(why) => (why, true),
        });
    }

    /// The owner changed something. It counts at once.
    fn save(&mut self, new: Settings) {
        let done = self
            .folder
            .make()
            .and_then(|()| self.folder.set_settings(&new));
        match done {
            Ok(()) => {
                self.settings = new;
                self.said = None;
            }
            Err(e) => self.said = Some((format!("This was not saved: {e}"), true)),
        }
    }

    fn stop(&mut self) {
        self.settings = Settings::default();
        self.said = None;
        let (tell, hears) = channel();
        let folder = self.folder.clone();
        std::thread::spawn(move || {
            let done = folder.stop_and_remove(Duration::from_secs(10));
            let _ = tell.send(done.map_err(|e| e.to_string()));
        });
        self.stopping = Some(hears);
    }

    fn network(&self) -> Option<&Network> {
        self.here.as_ref()?.network.as_ref()
    }

    /// One sentence on what it does now.
    fn state(&self) -> String {
        if self.stopping.is_some() {
            return "It stops.".to_string();
        }
        if !self.settings.help {
            return "This computer does not help now.".to_string();
        }
        let s = &self.status;
        if self.now - s.at > OLD {
            return "Nothing runs now. Open n3xu5 or this window, and wait a moment.".to_string();
        }
        let why = match s.waits {
            None => {
                return match s.people {
                    0 => "This computer helps n3xu5. Nobody needs it at this moment.".to_string(),
                    people => format!(
                        "This computer helps n3xu5. Now: {:.1} Mbit/s, to {people} {}.",
                        f64::from(s.speed) / 1000.0,
                        if people == 1 { "person" } else { "people" }
                    ),
                };
            }
            Some(Wait::Off) => "It is off.",
            Some(Wait::Hours) => "It waits for the hours that you chose.",
            Some(Wait::Battery) => "It waits until the power cable is in.",
            Some(Wait::Metered) => {
                "It waits, because the system says that this connection is mobile or has a data limit."
            }
            Some(Wait::Network) => "It waits, because you did not choose this network.",
            Some(Wait::NoConnection) => "It waits for a connection.",
            Some(Wait::Month) => "It used all the data of this month. It goes on next month.",
            Some(Wait::Pass) => "It waits for the n3xu5 app. Open n3xu5 and sign in.",
            Some(Wait::Server) => {
                "n3xu5's server does not answer, or swarm is off there. It tries again."
            }
            Some(Wait::Box) => {
                "The system did not put the node in its closed box. So it does not run."
            }
        };
        why.to_string()
    }
}

/// `90` is `01:30`.
fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn minute(text: &str) -> Option<u16> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn show(swarm: &mut Swarm, ui: &mut Ui) {
    CentralPanel::default().show(ui, |ui| {
        ScrollArea::vertical().show(ui, |ui| {
            ui.heading("swarm");
            ui.label("This computer can help n3xu5. It sends n3xu5's own signed files, for example a new version of the app, to other members. It sends nothing of yours.");
            ui.add_space(6.0);
            let state = ui.label(RichText::new(swarm.state()).strong());
            ui.ctx().accesskit_node_builder(state.id, |node| {
                node.set_live(egui::accesskit::Live::Polite);
            });
            let month = swarm.settings.month;
            ui.label(format!(
                "This month: {:.1} of {month} GB. Kept here: {} of n3xu5's own files.",
                swarm.used as f64 / 1e9,
                words::size(i64::try_from(swarm.status.kept).unwrap_or(0)),
            ));
            ui.separator();
            ui.label(CONTRACT);
            ui.label(ADDRESSES);
            let busy = swarm.stopping.is_some();
            ui.add_enabled_ui(!busy, |ui| choices(swarm, ui));
            ui.separator();
            let stop = Button::new("stop, and remove everything");
            if ui
                .add_enabled(!busy, stop)
                .on_hover_text("It asks nothing. It ends all connections and deletes what it kept.")
                .clicked()
            {
                swarm.stop();
            }
            if let Some((said, bad)) = &swarm.said {
                let p = look::of(ui);
                let color = if *bad { p.bad } else { p.ok };
                let r = ui.label(RichText::new(said).color(color));
                ui.ctx().accesskit_node_builder(r.id, |node| {
                    node.set_live(egui::accesskit::Live::Assertive);
                });
            }
        });
    });
}

fn choices(swarm: &mut Swarm, ui: &mut Ui) {
    let mut new = swarm.settings.clone();
    let here = swarm.network().cloned();
    ui.checkbox(&mut new.help, "this computer helps n3xu5");
    ui.checkbox(&mut new.get, "also get n3xu5's files from other members");
    // The first yes is for the network of this moment. Each other one needs its own.
    let first = (new.help || new.get) && !(swarm.settings.help || swarm.settings.get);
    if first && new.networks.is_empty() {
        new.networks.extend(here.clone());
    }

    ui.add_space(6.0);
    ui.strong("where");
    match &here {
        None => {
            ui.label("There is no connection now.");
        }
        Some(network) => {
            let mut on = new.networks.iter().any(|n| n.id == network.id);
            let name = format!("on this network ({})", network.name);
            if ui.checkbox(&mut on, name).changed() {
                new.networks.retain(|n| n.id != network.id);
                if on {
                    new.networks.push(network.clone());
                }
            }
            if swarm.here.as_ref().is_some_and(|h| h.vpn) {
                ui.label("This is a VPN. It counts as one network, also when you use it in a different place, for example in a hotel.");
            }
        }
    }
    let other = |n: &Network| here.as_ref().is_none_or(|h| h.id != n.id);
    let others: Vec<Network> = new.networks.iter().filter(|n| other(n)).cloned().collect();
    for (i, network) in others.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("on another network, {} ({})", i + 1, network.name));
            if ui.button(format!("remove network {}", i + 1)).clicked() {
                new.networks.retain(|n| n.id != network.id);
            }
        });
    }
    ui.label("A new network is off until you choose it: at work, at school, in a hotel.");

    ui.add_space(6.0);
    ui.strong("how much");
    let mut mbit = f64::from(new.speed) / 1000.0;
    number(ui, &mut mbit, 0.1..=100_000.0, 0.1, "upload, in Mbit/s");
    new.speed = (mbit * 1000.0).round() as u32;
    number(
        ui,
        &mut new.month,
        0..=100_000,
        1.0,
        "data each month, in GB",
    );
    number(ui, &mut new.disk, 0..=1000, 1.0, "disk, in GB");

    ui.add_space(6.0);
    ui.strong("when");
    let mut always = new.hours.is_none();
    if ui.checkbox(&mut always, "at all hours").changed() {
        new.hours = (!always).then_some((22 * 60, 6 * 60));
    }
    if let Some((from, to)) = &mut new.hours {
        ui.horizontal(|ui| {
            time(ui, from, "from");
            time(ui, to, "to");
        });
    }
    ui.checkbox(&mut new.battery, "also without the power cable");
    ui.checkbox(
        &mut new.metered,
        "also when the system says that the connection is mobile or has a data limit",
    );
    ui.label("The hotspot of a phone often looks like normal Wi-Fi.");
    if new != swarm.settings {
        swarm.save(new);
    }
}

fn number<N: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    step: f64,
    name: &str,
) {
    ui.horizontal(|ui| {
        let label = ui.label(name);
        ui.add(DragValue::new(value).range(range).speed(step))
            .labelled_by(label.id);
    });
}

/// A time that is not one yet stays as it is typed, and does not count.
fn time(ui: &mut Ui, minutes: &mut u16, name: &str) {
    let label = ui.label(name);
    let id = ui.make_persistent_id(name);
    let mut text = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| clock(*minutes));
    let field = egui::TextEdit::singleline(&mut text).desired_width(60.0);
    let r = ui.add(field).labelled_by(label.id);
    if r.changed() {
        if let Some(good) = minute(&text) {
            *minutes = good;
        }
        ui.data_mut(|d| d.insert_temp(id, text));
    } else if r.lost_focus() {
        ui.data_mut(|d| d.remove_temp::<String>(id));
    }
}

#[cfg(test)]
mod tests;
