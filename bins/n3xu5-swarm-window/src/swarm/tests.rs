//! The window, driven as its owner drives it: by the names that a screen reader says.

use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::*;

const NOW: i64 = 1_800_000_000;
const HELP: &str = "this computer helps n3xu5";
const STOP: &str = "stop, and remove everything";

struct Window {
    w: Harness<'static, Swarm>,
    folder: Folder,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.folder.path());
    }
}

fn network(id: &str, vpn: bool) -> Option<Here> {
    Some(Here {
        network: Some(Network {
            id: id.into(),
            name: "Wi-Fi".into(),
        }),
        vpn,
    })
}

impl Window {
    fn new(name: &str) -> Window {
        let name = format!("n3xu5-window-{}-{name}", std::process::id());
        let folder = Folder::at(std::env::temp_dir().join(name));
        let mut swarm = Swarm::new(folder.clone());
        swarm.here = network("home", false);
        let w = Harness::builder()
            .with_size([680.0, 900.0])
            .with_context_setup(look::install)
            .build_ui_state(|ui, s: &mut Swarm| show(s, ui), swarm);
        let mut w = Window { w, folder };
        w.settle();
        w
    }

    fn settle(&mut self) {
        self.w.state_mut().refresh(NOW, "2027-01".into());
        self.w.run_steps(4);
        self.w.check_accessibility();
    }

    fn press(&mut self, name: &str) {
        let label = |n: &egui_kittest::Node<'_>| n.accesskit_node().role() == Role::Label;
        let all: Vec<_> = self
            .w
            .get_all_by_label(name)
            .filter(|n| !label(n))
            .collect();
        assert_eq!(all.len(), 1, "controls named {name:?}");
        all[0].click();
        drop(all);
        self.settle();
    }

    fn says(&self, text: &str) -> bool {
        self.w.query_all_by_label_contains(text).next().is_some()
    }

    fn state(&mut self, waits: Option<Wait>, speed: u32, people: u32) {
        let status = Status {
            at: NOW,
            waits,
            speed,
            people,
            kept: 92 << 20,
        };
        self.folder.set_status(&status).unwrap();
        self.settle();
    }
}

/// "With swarm installed nothing is shared before the person sees the limits and turns it on."
#[test]
fn at_the_start_all_is_off_and_the_warning_is_above_the_switch() {
    let mut w = Window::new("start");
    assert!(w.says("does not help now"));
    assert!(!w.folder.exists(), "to look at it writes nothing");
    let y = |w: &Window, text: &str| w.w.get_by_label_contains(text).rect().top();
    assert!(y(&w, "Some home internet contracts") < y(&w, "this computer helps"));
    assert!(y(&w, "see each other's internet address") < y(&w, "this computer helps"));
    for name in [HELP, "also get n3xu5's files from other members"] {
        let off = w.w.get_by_role_and_label(Role::CheckBox, name);
        assert_eq!(
            off.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::False)
        );
    }
    w.press(HELP);
    let is = w.folder.settings();
    assert!(is.help && !is.get && !is.battery && !is.metered);
    assert_eq!((is.speed, is.month, is.disk), (1000, 10, 1));
    assert_eq!(is.networks.len(), 1, "only the network of this moment");
    assert_eq!(is.networks[0].id, "home");
    w.press(HELP);
    assert!(!w.folder.settings().help);
}

#[test]
fn another_network_needs_its_own_yes_and_one_can_go() {
    let mut w = Window::new("networks");
    w.press(HELP);
    w.w.state_mut().here = network("hotel", true);
    w.settle();
    assert!(w.says("This is a VPN"));
    assert_eq!(w.folder.settings().networks.len(), 1);
    w.press("on this network (Wi-Fi)");
    assert_eq!(w.folder.settings().networks.len(), 2);
    w.press("remove network 1");
    let left = w.folder.settings().networks;
    assert_eq!((left.len(), left[0].id.as_str()), (1, "hotel"));
    w.press("on this network (Wi-Fi)");
    assert!(w.folder.settings().networks.is_empty());
    // To turn it off and on does not bring a network back.
    w.w.state_mut().here = None;
    w.settle();
    assert!(w.says("There is no connection now."));
}

#[test]
fn the_limits_can_be_typed_and_the_hours_too() {
    let mut w = Window::new("limits");
    w.press(HELP);
    let number = |w: &mut Window, name: &str, text: &str| {
        w.w.get_by_role_and_label(Role::SpinButton, name).click();
        w.settle();
        let all = egui::Modifiers::COMMAND;
        w.w.key_press_modifiers(all, Key::A);
        w.w.event(egui::Event::Text(text.to_string()));
        w.w.key_press(Key::Enter);
        w.settle();
    };
    number(&mut w, "data each month, in GB", "250");
    number(&mut w, "upload, in Mbit/s", "2.5");
    number(&mut w, "disk, in GB", "0");
    let is = w.folder.settings();
    assert_eq!((is.month, is.speed, is.disk), (250, 2500, 0));
    w.press("at all hours");
    assert_eq!(w.folder.settings().hours, Some((22 * 60, 6 * 60)));
    let field = |w: &mut Window, name: &str, text: &str| {
        w.w.get_by_role_and_label(Role::TextInput, name).focus();
        w.w.run_steps(1);
        w.w.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
        w.w.event(egui::Event::Text(text.to_string()));
        w.settle();
    };
    field(&mut w, "from", "25:00");
    assert_eq!(w.folder.settings().hours, Some((22 * 60, 6 * 60)));
    field(&mut w, "from", "1:30");
    assert_eq!(w.folder.settings().hours, Some((90, 6 * 60)));
    w.press("also without the power cable");
    assert!(w.folder.settings().battery);
}

#[test]
fn the_state_is_a_sentence_and_an_old_one_does_not_count() {
    let mut w = Window::new("state");
    w.press(HELP);
    assert!(w.says("Nothing runs now."));
    w.folder.count("2027-01", 3_100_000_000).unwrap();
    w.state(None, 600, 2);
    assert!(w.says("Now: 0.6 Mbit/s, to 2 people."));
    assert!(w.says("This month: 3.1 of 10 GB. Kept here: 92.0 MB"));
    w.state(Some(Wait::Network), 0, 0);
    assert!(w.says("you did not choose this network"));
    w.w.state_mut().refresh(NOW + 60, "2027-01".into());
    w.w.run_steps(2);
    assert!(w.says("Nothing runs now."));
}

#[test]
fn stop_asks_nothing_and_leaves_one_number() {
    let mut w = Window::new("stop");
    w.press(HELP);
    w.folder.count("2027-01", 7).unwrap();
    std::fs::create_dir(w.folder.work().join("files")).unwrap();
    w.press(STOP);
    for _ in 0..100 {
        w.settle();
        if w.says("All is off") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(w.says("All is off") && w.says("does not help now"));
    let left = std::fs::read_dir(w.folder.path()).unwrap();
    let left: Vec<_> = left.map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["month.json"]);
    // It can go on again, and the limit of the month did not start again.
    w.press(HELP);
    assert!(w.folder.settings().help);
    assert_eq!(w.folder.month().used("2027-01"), 7);
}

#[test]
fn a_choice_that_was_not_saved_does_not_show_as_made() {
    let mut w = Window::new("no-disk");
    std::fs::write(w.folder.path(), "a file in the place of the folder").unwrap();
    w.press(HELP);
    assert!(w.says("This was not saved"));
    assert!(!w.w.state().settings.help);
    std::fs::remove_file(w.folder.path()).unwrap();
}

#[test]
fn all_of_it_can_be_reached_in_the_smallest_window_and_in_both_themes() {
    let mut w = Window::new("small");
    w.press(HELP);
    w.w.set_size(egui::vec2(420.0, 400.0));
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        w.w.ctx.set_theme(theme);
        w.settle();
        let shown = [Role::Label, Role::CheckBox, Role::Button, Role::SpinButton];
        for node in w.w.query_all_by(|n| shown.contains(&n.role())) {
            assert!(node.rect().right() <= 425.0, "{node:?}");
        }
    }
}
