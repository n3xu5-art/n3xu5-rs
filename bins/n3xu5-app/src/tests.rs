//! The window, driven as a member drives it: by the names a screen reader says, with the answers
//! of the server put in by hand. Every look also checks that each control has a name.

use std::path::PathBuf;
use std::sync::Arc;

use egui::accesskit::Role;
use egui::{Key, Modifiers, OutputCommand, ViewportCommand};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use jiff::civil::{Date, Weekday, date, time};
use jiff::tz::TimeZone;
use n3xu5_member::{
    Calendar, Drive, Event, File, Folder, Going, Gone, Happening, Item, Kept, Letter, MailAct,
    MailFolder, Onto, Opened, Person, Settings, Share, SharedNow, Synced, seconds,
};

use crate::app::{App, Of, Screen, Tab, time_of};
use crate::look;
use crate::view;
use crate::work::{Answer, Ask, Reply, Trouble, Work};

const SECRET: &str = "password or recovery phrase";
const DAY: Date = date(2026, 12, 30);

fn zone() -> TimeZone {
    TimeZone::get("America/New_York").expect("a zone every system has")
}

fn at(d: Date, h: i8) -> i64 {
    seconds(d.to_datetime(time(h, 0, 0, 0)), &zone()).expect("a time in range")
}

type Window = Harness<'static, App>;

fn window() -> Window {
    let app = App::new(Work::Asked(Vec::new()), zone(), true, DAY);
    Harness::builder()
        .with_size([1100.0, 720.0])
        .with_context_setup(look::install)
        .build_ui_state(|ui, app: &mut App| view::show(app, ui), app)
}

/// What was asked since the last look.
fn asked(w: &mut Window) -> Vec<Ask> {
    match &mut w.state_mut().work {
        Work::Asked(asked) => std::mem::take(asked),
        Work::Real { .. } => Vec::new(),
    }
}

fn names(asks: &[Ask]) -> Vec<String> {
    asks.iter().map(|a| format!("{a:?}")).collect()
}

fn answer(w: &mut Window, ask: Ask, answer: Answer) {
    w.state_mut().take(Reply {
        ask,
        answer: Ok(answer),
    });
    settle(w);
}

fn refuse(w: &mut Window, ask: Ask, trouble: Trouble) {
    w.state_mut().take(Reply {
        ask,
        answer: Err(trouble),
    });
    settle(w);
}

/// A few frames: a spinner never settles.
fn settle(w: &mut Window) {
    w.run_steps(4);
    w.check_accessibility();
}

fn press(w: &mut Window, name: &str) {
    let label = egui::accesskit::Role::Label;
    let is_control = |n: &egui_kittest::Node<'_>| n.accesskit_node().role() != label;
    let named: Vec<_> = w.get_all_by_label(name).filter(is_control).collect();
    assert_eq!(named.len(), 1, "controls named {name:?}");
    named[0].click();
    drop(named);
    settle(w);
}

fn type_in(w: &mut Window, name: &str, text: &str) {
    let role = match name {
        "message" => egui::accesskit::Role::MultilineTextInput,
        _ => egui::accesskit::Role::TextInput,
    };
    w.get_by_role_and_label(role, name).focus();
    w.run_steps(1);
    w.key_press_modifiers(Modifiers::COMMAND, Key::A);
    w.run_steps(1);
    w.event(egui::Event::Text(text.to_string()));
    settle(w);
}

fn says(w: &Window, text: &str) -> bool {
    w.query_all_by_label_contains(text).next().is_some()
}

fn letter(id: i64, from: &str, subject: &str, read: bool) -> Letter {
    Letter {
        id,
        from: from.to_string(),
        subject: subject.to_string(),
        received_at: at(DAY, 9) - id,
        read,
        size: 10,
    }
}

fn inbox() -> Ask {
    Ask::Letters(MailFolder::Inbox, None)
}

fn letters() -> Vec<Letter> {
    vec![
        letter(1, "Rosa <rosa@example.net>", "Dinner on Friday?", false),
        letter(2, "City Library <lib@example.org>", "A book is here", true),
    ]
}

fn event(title: &str, starts: i64, ends: Option<i64>) -> Event {
    let mut e = Event::default();
    e.title = title.to_string();
    (e.starts_at, e.ends_at) = (starts, ends);
    e
}

fn happening(kept: Kept, e: Event) -> Happening {
    Happening {
        kept,
        starts_at: e.starts_at,
        ends_at: e.ends_at,
        event: e,
        calendar: "the choir".to_string(),
        answer: None,
    }
}

fn drive() -> Drive {
    let folder = |id, parent, name: &str, trashed| Folder {
        id,
        parent,
        name: Some(name.to_string()),
        trashed,
    };
    let file = |id, folder, name: Option<&str>, trashed| File {
        id,
        folder,
        name: name.map(str::to_string),
        size: 1000,
        uploaded_at: at(DAY, 9),
        trashed,
        version: String::new(),
        parts: None,
    };
    Drive {
        folders: vec![
            folder(1, None, "photos", false),
            folder(2, Some(1), "Boat", false),
            folder(3, None, "Archive", false),
            folder(4, None, "old", true),
        ],
        files: vec![
            file(10, None, Some("notes.txt"), false),
            file(11, Some(1), Some("cat.jpg"), false),
            file(12, None, None, false),
            file(13, Some(4), Some("in old.txt"), true),
            file(14, None, Some("gone.txt"), true),
        ],
        used: 5000,
        quota: 10_000,
    }
}

/// A window with the member's things in it.
fn home() -> Window {
    let mut w = window();
    answer(&mut w, Ask::Start, Answer::Unlocked(7));
    answer(&mut w, Ask::Settings, Answer::Nothing);
    answer(&mut w, inbox(), Answer::Letters(letters()));
    answer(&mut w, Ask::Drive, Answer::Drive(drive()));
    answer(&mut w, Ask::FindSync, Answer::SyncFolder(None));
    let (from, to) = match &asked(&mut w)[..] {
        [.., Ask::Calendar(from, to), Ask::FindSync] => (*from, *to),
        other => panic!("the calendar was not asked for: {other:?}"),
    };
    let calendar = Calendar {
        sealed: true,
        happenings: vec![
            happening(
                Kept::Sealed(5),
                event("Dentist", at(DAY, 14), Some(at(DAY, 15))),
            ),
            happening(Kept::Theirs(6), event("Practice", at(DAY, 19), None)),
        ],
        not_sealed_yet: 2,
        unreadable: 0,
    };
    answer(
        &mut w,
        Ask::Calendar(from, to),
        Answer::Calendar(from, calendar),
    );
    w
}

fn tab(w: &mut Window, tab: Tab) {
    w.state_mut().tab = tab;
    settle(w);
}

// ── getting in and out ──────────────────────────────────────

#[test]
fn a_new_member_gets_in_with_the_keyboard_alone() {
    let mut w = window();
    assert_eq!(names(&asked(&mut w)), ["Start", "LookForNew"]);
    answer(&mut w, Ask::Start, Answer::SignedOut);
    w.key_press(Key::Tab);
    w.run_steps(1);
    w.key_press(Key::Enter);
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), ["SignIn"]);
    // The address comes before the end of the sign-in, to copy if no browser opened.
    let page = Answer::SignInPage("https://sso.example/authorize".to_string());
    answer(&mut w, Ask::SignIn, page);
    assert!(w.query_by_label("copy the address").is_some());
    answer(&mut w, Ask::SignIn, Answer::Locked);
    // The keyboard is in the password already.
    w.event(egui::Event::Text("a good password".to_string()));
    w.run_steps(1);
    w.key_press(Key::Enter);
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), [r#"Unlock("a good password")"#]);
    assert_eq!(w.state().secret, "", "the password is not kept");
    answer(&mut w, Ask::Unlock(String::new()), Answer::Unlocked(7));
    assert_eq!(w.state().screen, Screen::Home);
    let all = asked(&mut w);
    assert_eq!(all.len(), 5);
    assert!(matches!(all[0], Ask::Settings));
}

/// What the window asked of the system since the last frame: a paste comes back as an event.
fn wants(w: &Window) -> Vec<ViewportCommand> {
    let views = w.output().viewport_output.values();
    views.flat_map(|v| v.commands.clone()).collect()
}

fn copied(w: &Window) -> Vec<OutputCommand> {
    w.output().platform_output.commands.clone()
}

/// Down only: each event is a frame of its own, and the frame of the key going up says nothing.
fn key_down(w: &mut Window, modifiers: Modifiers, key: Key) {
    w.event(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    w.run_steps(1);
}

/// The other mouse button on a field, then a line of the menu, and the answer of the system.
fn paste_from_the_menu(w: &mut Window, role: Role, field: &str, text: &str) {
    w.get_by_role_and_label(role, field).click_secondary();
    w.run_steps(2);
    w.get_by_label("paste").click();
    w.run_steps(1);
    let mut asked = wants(w);
    for _ in 0..3 {
        w.run_steps(1);
        asked.extend(wants(w));
    }
    assert_eq!(asked, [ViewportCommand::RequestPaste], "{field}");
    w.event(egui::Event::Paste(text.to_string()));
    settle(w);
}

const HARD: &str = "  xK9$\\~`\"'<>&%{}|^é e\u{301} Ж 漢字 🦊👩\u{200d}🚀 ß\u{a0}-_=+  ";

#[test]
fn a_password_from_a_password_manager_arrives_as_it_is() {
    // Each character as it was, spaces at the ends too, and only the line break after it is gone.
    for (pasted, sent) in [
        (HARD.to_string(), HARD.to_string()),
        (format!("{HARD}\n"), HARD.to_string()),
        (format!("{HARD}\r\n"), HARD.to_string()),
        ("two words\n\n".to_string(), "two words".to_string()),
    ] {
        let mut w = window();
        answer(&mut w, Ask::Start, Answer::Locked);
        asked(&mut w);
        w.event(egui::Event::Paste(pasted.clone()));
        settle(&mut w);
        assert_eq!(w.state().secret, sent);
        // What was there and is selected gives way.
        w.key_press_modifiers(Modifiers::COMMAND, Key::A);
        w.run_steps(1);
        paste_from_the_menu(&mut w, Role::PasswordInput, SECRET, &pasted);
        w.key_press(Key::Enter);
        settle(&mut w);
        let [Ask::Unlock(got)] = &asked(&mut w)[..] else {
            panic!("the password went out one time");
        };
        assert_eq!(*got, sent);
    }
}

#[test]
fn a_password_does_not_go_to_the_clipboard() {
    let mut w = window();
    answer(&mut w, Ask::Start, Answer::Locked);
    w.event(egui::Event::Paste("a good password".to_string()));
    w.run_steps(1);
    w.get_by_role_and_label(Role::PasswordInput, SECRET)
        .click_secondary();
    w.run_steps(2);
    assert!(w.query_by_label("paste").is_some());
    assert!(w.query_by_label("copy").is_none() && w.query_by_label("cut").is_none());
    w.key_press(Key::Escape);
    w.run_steps(2);
    w.get_by_role_and_label(Role::PasswordInput, SECRET).focus();
    w.run_steps(1);
    w.key_press_modifiers(Modifiers::COMMAND, Key::A);
    w.run_steps(1);
    for event in [egui::Event::Copy, egui::Event::Cut] {
        w.event(event);
        w.run_steps(1);
        assert!(copied(&w).is_empty(), "{:?}", copied(&w));
    }
}

#[test]
fn each_field_takes_a_paste_from_the_keys_and_from_the_menu() {
    let mut w = home();
    press(&mut w, "compose");
    asked(&mut w);
    for (field, role, many) in [
        ("to", Role::TextInput, false),
        ("subject", Role::TextInput, false),
        ("message", Role::MultilineTextInput, true),
    ] {
        let now = |w: &Window| {
            let l = w.state().mail.writing.as_ref().unwrap();
            match field {
                "to" => l.to.clone(),
                "subject" => l.subject.clone(),
                _ => l.body.clone(),
            }
        };
        w.get_by_role_and_label(role, field).focus();
        w.run_steps(1);
        key_down(&mut w, Modifiers::SHIFT, Key::Insert);
        assert_eq!(wants(&w), [ViewportCommand::RequestPaste], "{field}");
        w.event(egui::Event::Paste("one\n".to_string()));
        settle(&mut w);
        let end = if many { "\n" } else { "" };
        assert_eq!(now(&w), format!("one{end}"));
        paste_from_the_menu(&mut w, role, field, "é Ж\n");
        assert!(now(&w).contains(&format!("é Ж{end}")), "{:?}", now(&w));
        // Out again, with the keys and the menu.
        w.key_press_modifiers(Modifiers::COMMAND, Key::A);
        w.run_steps(1);
        let all = now(&w);
        w.get_by_role_and_label(role, field).click_secondary();
        w.run_steps(2);
        w.get_by_label("copy").click();
        w.run_steps(3);
        w.event(egui::Event::Copy);
        w.run_steps(1);
        let copies = copied(&w);
        assert!(
            copies.contains(&OutputCommand::CopyText(all.clone())),
            "{field}: {copies:?}"
        );
        key_down(&mut w, Modifiers::CTRL, Key::Insert);
        assert_eq!(wants(&w), [ViewportCommand::RequestCopy], "{field}");
    }
}

#[test]
fn a_password_that_does_not_open_the_keys_says_why_and_can_be_typed_again() {
    let mut w = window();
    answer(&mut w, Ask::Start, Answer::Locked);
    press(&mut w, "unlock");
    assert!(says(&w, "Enter your password"), "an empty one is not sent");
    asked(&mut w);
    w.state_mut().secret = "wrong".to_string();
    press(&mut w, "unlock");
    let why = Trouble::Said("Your keys do not exist yet.".to_string());
    refuse(&mut w, Ask::Unlock(String::new()), why);
    assert_eq!(w.state().screen, Screen::Locked);
    assert!(says(&w, "Your keys do not exist yet."));
    asked(&mut w);
    press(&mut w, "open my mail in the browser");
    assert_eq!(names(&asked(&mut w)), [r#"Page("/mail")"#]);
}

#[test]
fn a_cancelled_sign_in_stays_cancelled() {
    for late in [Ok(Answer::Locked), Err(Trouble::Said("stopped".into()))] {
        let mut w = window();
        answer(&mut w, Ask::Start, Answer::SignedOut);
        press(&mut w, "sign in");
        press(&mut w, "cancel");
        assert_eq!(w.state().screen, Screen::SignedOut);
        asked(&mut w);
        let came_in = late.is_ok();
        w.state_mut().take(Reply {
            ask: Ask::SignIn,
            answer: late,
        });
        settle(&mut w);
        assert_eq!(w.state().screen, Screen::SignedOut);
        assert!(w.state().note.is_none(), "they know that they stopped it");
        // One that finished anyway is ended at the server too.
        assert_eq!(asked(&mut w).len(), usize::from(came_in));
    }
}

#[test]
fn an_ended_session_goes_to_sign_in_and_keeps_only_the_letter_being_written() {
    let mut w = home();
    press(&mut w, "compose");
    type_in(&mut w, "subject", "Half a thought");
    refuse(&mut w, inbox(), Trouble::SignedOut);
    assert_eq!(w.state().screen, Screen::SignedOut);
    assert!(says(&w, "Your sign-in has ended. Sign in again."));
    assert!(w.state().mail.letters.is_none() && w.state().files.drive.is_none());
    // Answers that were still on their way do not bring anything back.
    answer(&mut w, inbox(), Answer::Letters(letters()));
    assert!(w.state().mail.letters.is_none());

    answer(&mut w, Ask::SignIn, Answer::Locked);
    assert!(!says(&w, "Half a thought"));
    answer(&mut w, Ask::Unlock(String::new()), Answer::Unlocked(7));
    let kept = w.state().mail.writing.as_ref();
    assert_eq!(kept.map(|l| l.subject.as_str()), Some("Half a thought"));

    // Somebody else at the same computer does not see it.
    refuse(&mut w, inbox(), Trouble::SignedOut);
    answer(&mut w, Ask::Unlock(String::new()), Answer::Unlocked(8));
    assert!(w.state().mail.writing.is_none());
}

#[test]
fn lock_and_sign_out_are_in_the_account_menu() {
    for name in ["lock", "sign out"] {
        let mut w = home();
        press(&mut w, "account");
        press(&mut w, name);
        assert_eq!(
            names(&asked(&mut w)),
            [if name == "lock" { "Lock" } else { "SignOut" }]
        );
    }
}

// ── mail ────────────────────────────────────────────────────

#[test]
fn a_letter_opens_and_is_read() {
    let mut w = home();
    assert!(w.query_by_label("mail (1)").is_some());
    // The whole line is said at once.
    w.get_by_label_contains("Unread. Rosa. Dinner on Friday?. ")
        .click();
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), ["Letter(1)"]);
    let opened = Opened {
        from: "Rosa <rosa@example.net>".to_string(),
        subject: "Dinner on Friday?".to_string(),
        date: String::new(),
        body: "Noodles? https://noodles.example/menu".to_string(),
    };
    answer(&mut w, Ask::Letter(1), Answer::Letter(1, opened, vec![]));
    assert_eq!(names(&asked(&mut w)), ["Mark([1], Read)"]);
    assert!(w.query_by_label("mail").is_some(), "nothing is unread");
    press(&mut w, "https://noodles.example/menu");
    let link = r#"Link("https://noodles.example/menu")"#;
    assert_eq!(names(&asked(&mut w)), [link]);

    // The reply goes to the address, with the words above the message that it answers.
    press(&mut w, "reply");
    w.event(egui::Event::Text("Yes!".to_string()));
    settle(&mut w);
    asked(&mut w);
    let to = "rosa@example.net".to_string();
    answer(
        &mut w,
        Ask::CanEncrypt(to.clone()),
        Answer::CanEncrypt(to, false),
    );
    assert!(says(&w, "Not encrypted"));
    press(&mut w, "send");
    let sent = asked(&mut w);
    let [
        Ask::Send {
            to, subject, body, ..
        },
    ] = sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    assert_eq!(
        (to.as_str(), subject.as_str()),
        ("rosa@example.net", "Re: Dinner on Friday?")
    );
    assert!(body.starts_with("Yes!\n"), "{body}");
    assert!(body.contains("> Noodles?"), "{body}");
    // A second press while it's on its way sends no second letter.
    w.state_mut().send();
    assert!(asked(&mut w).is_empty());
    let why = Trouble::Said("the mail relay refused this message".to_string());
    refuse(&mut w, sent[0].clone(), why);
    assert!(w.state().mail.writing.is_some(), "a refused letter is kept");
    press(&mut w, "send");
    let again = asked(&mut w).remove(0);
    answer(&mut w, again, Answer::Sent { encrypted: false });
    assert!(w.state().mail.writing.is_none());
}

#[test]
fn a_letter_in_markdown_can_be_seen_before_it_goes() {
    let mut w = home();
    press(&mut w, "compose");
    // A server without the settings does not know Markdown either, so nothing promises it.
    assert!(w.query_by_label("format with markdown").is_none());
    answer(&mut w, Ask::Settings, Answer::Settings(settings("dark")));
    type_in(&mut w, "to", "rosa@example.net");
    type_in(&mut w, "message", "**Yes**, at seven");
    press(&mut w, "preview");
    assert!(says(&w, "Yes, at seven") && !says(&w, "**Yes**"));
    let goes = |w: &mut Window| {
        press(w, "send");
        let sent = asked(w);
        let said = sent.iter().find_map(|a| match a {
            Ask::Send { markdown, body, .. } => Some((*markdown, body.clone())),
            _ => None,
        });
        w.state_mut().sending = false;
        said.expect("a letter")
    };
    assert_eq!(goes(&mut w), (true, "**Yes**, at seven".to_string()));
    // Without Markdown there is nothing to see first.
    press(&mut w, "format with markdown");
    assert!(w.query_by_label("preview").is_none());
    assert_eq!(goes(&mut w), (false, "**Yes**, at seven".to_string()));
}

#[test]
fn a_letter_to_nobody_is_not_sent() {
    let mut w = home();
    press(&mut w, "compose");
    type_in(&mut w, "message", "Hello");
    for to in ["", "rosa", "rosa@example.net, sam@example.net"] {
        w.state_mut().mail.writing.as_mut().unwrap().to = to.to_string();
        press(&mut w, "send");
        assert!(says(&w, "Enter one address"), "{to:?}");
        assert!(asked(&mut w).iter().all(|a| !matches!(a, Ask::Send { .. })));
    }
}

#[test]
fn trash_is_one_press_and_so_is_undo() {
    let mut w = home();
    w.state_mut().open_letter(1);
    let opened = Answer::Letter(1, Opened::default(), vec![]);
    answer(&mut w, Ask::Letter(1), opened);
    asked(&mut w);
    press(&mut w, "move to trash");
    let trash = asked(&mut w).remove(0);
    assert!(!says(&w, "Dinner on Friday?"), "it is gone at once");
    answer(&mut w, trash, Answer::Marked(vec![1], MailAct::Trash));
    press(&mut w, "undo");
    assert_eq!(names(&asked(&mut w)), ["Mark([1], Restore)"]);

    // When the server refuses, the list is read again rather than left wrong.
    refuse(
        &mut w,
        Ask::Mark(vec![1], MailAct::Trash),
        Trouble::Said("no".into()),
    );
    assert_eq!(names(&asked(&mut w)), ["Letters(Inbox, None)"]);
}

#[test]
fn reading_while_writing_loses_nothing() {
    let mut w = home();
    press(&mut w, "compose");
    type_in(&mut w, "subject", "Plans");
    w.state_mut().open_letter(2);
    settle(&mut w);
    press(&mut w, "continue your message");
    assert_eq!(w.state().mail.writing.as_ref().unwrap().subject, "Plans");
    press(&mut w, "discard");
    assert!(w.state().mail.writing.is_none());
    press(&mut w, "undo");
    assert_eq!(w.state().mail.writing.as_ref().unwrap().subject, "Plans");
}

#[test]
fn letters_are_found_by_sender_and_subject() {
    let mut w = home();
    let found = |w: &Window| {
        w.state()
            .found_letters()
            .iter()
            .map(|l| l.id)
            .collect::<Vec<_>>()
    };
    for (find, unread, ids) in [
        ("", false, vec![1, 2]),
        ("LIBRARY", false, vec![2]),
        ("dinner", false, vec![1]),
        ("zebra", false, vec![]),
        ("", true, vec![1]),
    ] {
        w.state_mut().mail.find = find.to_string();
        w.state_mut().mail.only_unread = unread;
        settle(&mut w);
        assert_eq!(found(&w), ids, "{find:?} {unread}");
    }
    assert!(!says(&w, "No letter matches"));
    w.state_mut().mail.find = "zebra".to_string();
    settle(&mut w);
    assert!(says(&w, "Nothing matches that."));
}

#[test]
fn a_letter_shows_as_markdown_when_they_ask() {
    let mut w = home();
    w.state_mut().open_letter(2);
    asked(&mut w);
    let letter = Opened {
        body: "**Bold** and [a place](https://x.example/a)".to_string(),
        ..Opened::default()
    };
    answer(&mut w, Ask::Letter(2), Answer::Letter(2, letter, vec![]));
    assert!(says(&w, "**Bold** and [a place]"));
    press(&mut w, "render markdown");
    assert!(says(&w, "Bold and a place (https://x.example/a)"));
    assert!(!says(&w, "**Bold**"));
    press(&mut w, "show plain text");
    assert!(says(&w, "**Bold**"));
    // The next letter begins as plain text.
    press(&mut w, "render markdown");
    w.state_mut().open_letter(1);
    assert!(!w.state().mail.markdown);
}

#[test]
fn many_letters_at_a_time() {
    let mut w = home();
    let pick = |w: &mut Window, subject: &str| {
        let name = format!("select {subject}");
        w.get_by_label_contains(&name).click();
        settle(w);
    };
    // The buttons are there, and wait for a mark.
    press(&mut w, "mark read, 0 selected");
    assert!(asked(&mut w).is_empty() && w.query_by_label("select none").is_none());
    pick(&mut w, "Dinner");
    assert!(says(&w, "1 selected"));
    press(&mut w, "select all");
    assert!(says(&w, "2 selected") && w.query_by_label("select all").is_none());
    // What a search hides stays as it is.
    w.state_mut().mail.find = "library".to_string();
    settle(&mut w);
    assert!(says(&w, "1 selected"));
    press(&mut w, "mark unread, 1 selected");
    assert_eq!(names(&asked(&mut w)), ["Mark([2], Unread)"]);
    w.state_mut().mail.find.clear();
    settle(&mut w);
    assert!(says(&w, "1 selected"), "the hidden one keeps its mark");
    press(&mut w, "select all");
    press(&mut w, "mark read, 2 selected");
    assert_eq!(names(&asked(&mut w)), ["Mark([1, 2], Read)"]);
    assert!(w.query_by_label("mail").is_some() && says(&w, "0 selected"));

    pick(&mut w, "Dinner");
    press(&mut w, "select all");
    press(&mut w, "move to trash, 2 selected");
    let ask = asked(&mut w).remove(0);
    assert_eq!(names(std::slice::from_ref(&ask)), ["Mark([1, 2], Trash)"]);
    answer(&mut w, ask, Answer::Marked(vec![1, 2], MailAct::Trash));
    assert!(says(&w, "2 messages are in the trash.") && says(&w, "Your inbox is empty."));
    press(&mut w, "undo");
    assert_eq!(names(&asked(&mut w)), ["Mark([1, 2], Restore)"]);
}

#[test]
fn the_oldest_letter_can_be_first() {
    let mut w = home();
    let page = |ids: std::ops::Range<i64>| -> Vec<Letter> {
        ids.map(|i| letter(i, "a@b.example", "s", true)).collect()
    };
    let first = |w: &Window| w.state().found_letters()[0].id;
    answer(&mut w, inbox(), Answer::Letters(page(0..200)));
    assert_eq!(first(&w), 0);
    asked(&mut w);
    // It is at the end of the list, so all of the list comes, a page after a page.
    press(&mut w, "sort: newest first");
    assert!(says(&w, "It has 200."));
    let next = asked(&mut w);
    assert_eq!(names(&next), ["Letters(Inbox, Some(199))"]);
    // A look at the newest in between does not ask a second time.
    answer(&mut w, inbox(), Answer::Letters(page(0..200)));
    assert!(asked(&mut w).is_empty());
    answer(&mut w, next[0].clone(), Answer::Letters(page(200..400)));
    let next = asked(&mut w);
    assert_eq!(names(&next), ["Letters(Inbox, Some(399))"]);
    // The connection stops: a button is the way on.
    refuse(
        &mut w,
        next[0].clone(),
        Trouble::Said("No connection.".into()),
    );
    press(&mut w, "look at older messages");
    let next = asked(&mut w);
    answer(&mut w, next[0].clone(), Answer::Letters(page(400..450)));
    assert!(asked(&mut w).is_empty());
    assert_eq!(first(&w), 449);
    press(&mut w, "sort: oldest first");
    assert_eq!(first(&w), 0);
}

#[test]
fn a_mark_for_other_letters_leaves_the_open_one_open() {
    let mut w = home();
    w.state_mut().mail.chosen = Some(1);
    w.state_mut().mark(vec![2], MailAct::Trash);
    assert_eq!(w.state().mail.chosen, Some(1));
    w.state_mut().mark(vec![1], MailAct::Unread);
    assert_eq!(w.state().mail.chosen, None);
}

#[test]
fn older_letters_come_a_page_at_a_time() {
    let mut w = home();
    // Newest first: a letter's number is also how old it is here.
    let page = |ids: std::ops::Range<i64>| -> Vec<Letter> {
        ids.map(|i| letter(i, "a@b.example", "s", true)).collect()
    };
    let ids = |w: &Window| -> Vec<i64> {
        let all = w.state().mail.letters.iter().flatten();
        all.map(|l| l.id).collect()
    };
    answer(&mut w, inbox(), Answer::Letters(page(10..210)));
    assert!(w.state().mail.more);
    w.state_mut().mail.find = "zebra".to_string();
    settle(&mut w);
    assert!(says(&w, "the 200 newest messages"));
    asked(&mut w);
    press(&mut w, "look at older messages");
    let older = asked(&mut w).remove(0);
    assert_eq!(
        names(std::slice::from_ref(&older)),
        ["Letters(Inbox, Some(209))"]
    );
    answer(&mut w, older, Answer::Letters(page(210..250)));
    assert!(!w.state().mail.more, "that was the last page");
    assert_eq!(ids(&w), (10..250).collect::<Vec<_>>());

    // The next look at the newest keeps the older ones, and drops what is gone from among them.
    let mut newest = page(9..210);
    newest.remove(5);
    answer(&mut w, inbox(), Answer::Letters(newest));
    assert_eq!(ids(&w), (9..250).filter(|i| *i != 14).collect::<Vec<_>>());
    assert!(!w.state().mail.more);

    // An older server gives its first page whatever it is asked.
    answer(&mut w, inbox(), Answer::Letters(page(10..210)));
    w.state_mut().mail.letters.as_mut().unwrap().truncate(200);
    let again = Ask::Letters(MailFolder::Inbox, Some(209));
    answer(&mut w, again, Answer::Letters(page(10..210)));
    assert_eq!(ids(&w).len(), 200);
    assert!(
        !w.state().mail.more,
        "so there is no button that does nothing"
    );
}

#[test]
fn a_letter_comes_back_from_the_trash() {
    let mut w = home();
    press(&mut w, "trash");
    let trash = asked(&mut w).remove(0);
    assert_eq!(
        names(std::slice::from_ref(&trash)),
        ["Letters(Trash, None)"]
    );
    // An answer about the inbox that was on its way is not shown as the trash.
    answer(&mut w, inbox(), Answer::Letters(letters()));
    assert!(w.state().mail.letters.is_none());
    answer(&mut w, trash, Answer::Letters(letters()));
    w.state_mut().open_letter(1);
    let opened = Answer::Letter(1, Opened::default(), vec![]);
    answer(&mut w, Ask::Letter(1), opened);
    asked(&mut w);
    press(&mut w, "restore");
    assert_eq!(names(&asked(&mut w)), ["Mark([1], Restore)"]);
    assert!(!says(&w, "Dinner on Friday?"));
}

#[test]
fn ten_thousand_letters_are_no_trouble() {
    let mut w = home();
    let many = (0..10_000).map(|i| letter(i, "a@b.example", "s", true));
    answer(&mut w, inbox(), Answer::Letters(many.collect()));
    let drawn = w.query_all_by_label_contains("a@b.example. s.").count();
    assert!((5..40).contains(&drawn), "only what fits is drawn: {drawn}");
}

// ── files ───────────────────────────────────────────────────

#[test]
fn folders_open_and_the_way_back_is_there() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    let (folders, files) = w.state().listed();
    let shown: Vec<_> = folders.iter().map(|f| f.name.clone().unwrap()).collect();
    assert_eq!(
        shown,
        ["Archive", "photos"],
        "folders by name, whatever the case"
    );
    assert_eq!(files.iter().map(|f| f.id).collect::<Vec<_>>(), [12, 10]);
    assert!(says(&w, "(the name does not open)"));
    press(&mut w, "Folder. photos");
    press(&mut w, "Folder. Boat");
    assert!(says(&w, "Nothing here yet."));
    press(&mut w, "photos");
    assert!(says(&w, "cat.jpg"));
    // In the list at the side, and in the way back.
    let mine = w.query_all_by_label("my drive").collect::<Vec<_>>();
    assert_eq!(mine.len(), 2);
    mine[1].click();
    drop(mine);
    settle(&mut w);
    assert_eq!(w.state().files.folder, None);

    // A search looks in every folder.
    w.state_mut().files.find = "CAT".to_string();
    settle(&mut w);
    assert!(says(&w, "cat.jpg"));
}

fn folder_named(name: &str) -> i64 {
    let all = drive().folders;
    let this = all.iter().find(|f| f.name.as_deref() == Some(name));
    this.unwrap().id
}

/// Drive with the shared folder "The choir", number 7, open.
fn choir() -> Window {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "shared files");
    assert_eq!(names(&asked(&mut w)), ["Shares"]);
    let choir = Share {
        id: 7,
        name: Some("The choir".to_string()),
        owner: false,
    };
    answer(&mut w, Ask::Shares, Answer::Shares(vec![choir]));
    press(&mut w, "Folder. The choir. shared with you");
    assert_eq!(names(&asked(&mut w)), names(&[Ask::Drive.within(Some(7))]));
    answer(&mut w, Ask::Drive.within(Some(7)), Answer::Drive(drive()));
    w
}

#[test]
fn shared_folders_open_and_their_files_come_down() {
    let mut w = choir();
    // Her own files have a folder with the same number: they stay as they are.
    press(&mut w, "Folder. photos");
    assert_eq!(w.state().files.folder, None);
    assert!(says(&w, "cat.jpg") && says(&w, "The choir"));
    let cat = w.state().listed().1.remove(0);
    w.state_mut().download(&cat);
    let down = asked(&mut w).remove(0);
    let (Some(7), Ask::Download(file, _)) = down.place() else {
        panic!("{down:?}");
    };
    assert_eq!(file.name.as_deref(), Some("cat.jpg"));
    answer(&mut w, down, Answer::Saved(PathBuf::from("/d/cat.jpg")));
    assert!(w.state().files.transfers.is_empty());

    // The list at the side and the way back both go to the list.
    let ways = w.query_all_by_label("shared files").collect::<Vec<_>>();
    assert_eq!(ways.len(), 2);
    ways[1].click();
    drop(ways);
    settle(&mut w);
    asked(&mut w);
    // No folder is open, so nothing can go up or be made.
    drop_in(&mut w, "/x/a.bin");
    w.key_press_modifiers(Modifiers::COMMAND, Key::N);
    settle(&mut w);
    assert!(asked(&mut w).is_empty() && w.state().files.naming.is_none());
    // An answer for a folder that is not open now changes nothing.
    let own = w.state().files.drive.clone();
    answer(
        &mut w,
        Ask::Drive.within(Some(7)),
        Answer::Drive(Drive::default()),
    );
    assert_eq!(w.state().files.drive, own);
    assert!(says(&w, "The choir") && !says(&w, "photos"));
    press(&mut w, "my drive");
    assert!(w.state().files.shared.is_none() && says(&w, "photos"));

    // Out of the folder: back to the list, and it says why.
    let mut w = choir();
    let why = Trouble::Said("This folder is not shared with you now.".to_string());
    refuse(&mut w, Ask::Drive.within(Some(7)), why);
    assert_eq!(names(&asked(&mut w)), ["Shares"]);
    assert!(says(&w, "not shared with you now"));
}

#[test]
fn what_changes_in_a_shared_folder_changes_there_and_nowhere_else() {
    let here = |ask: Ask| ask.within(Some(7));
    let mut w = choir();
    let photos = folder_named("photos");
    press(&mut w, "Folder. photos");

    // A file goes up into the folder on screen, and the list comes again for that folder only.
    drop_in(&mut w, "/x/a.bin");
    let up = asked(&mut w).remove(0);
    assert!(matches!(up.place(), (Some(7), Ask::Upload(_, Some(f), _)) if *f == photos));
    answer(&mut w, up, Answer::Uploaded);
    assert_eq!(names(&asked(&mut w)), names(&[here(Ask::Drive)]));
    assert!(says(&w, "a.bin is in the shared folder."));
    // The files of the system's window go where it was opened, whatever is on screen when it closes.
    press(&mut w, "my drive");
    let chosen = Answer::Chosen(vec![PathBuf::from("/x/b.bin")]);
    answer(&mut w, here(Ask::ChooseFiles(Some(photos))), chosen);
    let up = asked(&mut w).remove(0);
    assert!(matches!(up.place(), (Some(7), Ask::Upload(..))));
    answer(&mut w, up, Answer::Uploaded);
    assert!(asked(&mut w).is_empty());

    let mut w = choir();
    w.key_press_modifiers(Modifiers::COMMAND, Key::N);
    settle(&mut w);
    w.state_mut().files.naming.as_mut().unwrap().name = "Autumn".to_string();
    press(&mut w, "make it");
    let make = here(Ask::NewFolder("Autumn".to_string(), None));
    assert_eq!(names(&asked(&mut w)), names(std::slice::from_ref(&make)));
    answer(&mut w, make, Answer::DriveChanged);
    assert_eq!(names(&asked(&mut w)), names(&[here(Ask::Drive)]));

    // Its own folders are the places to move to, and the top has its name.
    let item = Item::Folder(photos);
    let places = w.state().places(Item::File(-1));
    assert_eq!(places[0], (None, "The choir".to_string()));
    press(&mut w, "actions for photos");
    press(&mut w, "move to trash");
    assert_eq!(names(&asked(&mut w)), names(&[here(Ask::Trash(item))]));
    answer(&mut w, here(Ask::Trash(item)), Answer::DriveChanged);
    asked(&mut w);
    // Undo works there too, also after a look at something else.
    press(&mut w, "my drive");
    press(&mut w, "undo");
    assert_eq!(names(&asked(&mut w)), names(&[here(Ask::Restore(item))]));
}

fn person(id: i64, handle: &str, owner: bool) -> Person {
    Person {
        id,
        handle: handle.to_string(),
        owner,
        fingerprint: Some("0123456789ABCDEF".to_string()),
        key: String::new(),
    }
}

#[test]
fn something_is_shared_only_after_a_look_at_the_keys() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "actions for photos");
    press(&mut w, "share");
    assert!(says(&w, "Share photos") && says(&w, "Only you and these people"));
    press(&mut w, "find them");
    assert!(asked(&mut w).is_empty() && says(&w, "Enter the name of a member"));
    type_in(
        &mut w,
        "names of members, with commas between them",
        "@rosa, tom,rosa ",
    );
    press(&mut w, "find them");
    let names_asked = ["rosa".to_string(), "tom".to_string()].to_vec();
    let find = Ask::FindPeople(names_asked);
    assert_eq!(names(&asked(&mut w)), names(std::slice::from_ref(&find)));
    // A name that is not there: the window stays, with what was typed.
    refuse(
        &mut w,
        find.clone(),
        Trouble::Said("cannot find tom".to_string()),
    );
    assert!(says(&w, "cannot find tom"));
    assert_eq!(
        w.state().files.people.as_ref().unwrap().typed,
        "@rosa, tom,rosa "
    );

    let found = vec![person(3, "rosa", false), person(4, "tom", false)];
    answer(&mut w, find, Answer::People(found.clone()));
    assert!(asked(&mut w).is_empty(), "nobody has a key yet");
    assert!(says(&w, "rosa") && says(&w, "key ") && says(&w, "in a call"));
    press(&mut w, "share");
    let go = asked(&mut w).remove(0);
    let Ask::ShareItem(Item::Folder(1), people, _) = &go else {
        panic!("{go:?}");
    };
    assert_eq!(*people, found);
    assert!(w.state().files.people.is_none());
    assert_eq!(w.state().files.transfers.len(), 1);
    let done = SharedNow {
        id: 9,
        trashed: true,
    };
    answer(&mut w, go, Answer::Shared(done));
    assert!(w.state().files.transfers.is_empty());
    assert!(says(&w, "photos is in your shared files"));
    assert_eq!(names(&asked(&mut w)), ["Drive"]);
}

#[test]
fn people_come_in_and_go_out() {
    let here = |ask: Ask| ask.within(Some(7));
    let mut w = choir();
    // She is not the owner: she can look, and no more.
    press(&mut w, "people");
    assert_eq!(names(&asked(&mut w)), names(&[here(Ask::People)]));
    let now = vec![person(1, "nova", true), person(3, "rosa", false)];
    answer(&mut w, here(Ask::People), Answer::People(now.clone()));
    assert!(says(&w, "nova (owner)") && says(&w, "rosa"));
    assert!(w.query_by_label("remove rosa").is_none() && w.query_by_label("find them").is_none());
    press(&mut w, "close");
    assert!(w.state().files.people.is_none());

    let mine = Share {
        id: 7,
        name: Some("The choir".to_string()),
        owner: true,
    };
    w.state_mut().open_people(Of::Share(mine));
    settle(&mut w);
    asked(&mut w);
    // A list for a different folder is not for this window.
    answer(&mut w, Ask::People.within(Some(8)), Answer::People(vec![]));
    assert!(says(&w, "on its way"));
    answer(&mut w, here(Ask::People), Answer::People(now.clone()));
    assert!(w.query_by_label("remove nova").is_none(), "the owner stays");
    press(&mut w, "remove rosa");
    assert!(asked(&mut w).is_empty() && says(&w, "cannot read what comes next"));
    press(&mut w, "keep them");
    assert!(says(&w, "nova (owner)"), "back to the list");
    press(&mut w, "remove rosa");
    press(&mut w, "take them out");
    // The new key goes only to those who were on screen.
    let out = here(Ask::RemovePerson(now[1].clone(), now.clone()));
    assert_eq!(names(&asked(&mut w)), names(std::slice::from_ref(&out)));
    answer(&mut w, out, Answer::PeopleChanged);
    assert!(says(&w, "rosa is out"));
    assert_eq!(names(&asked(&mut w)), names(&[here(Ask::People)]));
    answer(&mut w, here(Ask::People), Answer::People(now[..1].to_vec()));

    type_in(&mut w, "names of members, with commas between them", "tom");
    press(&mut w, "find them");
    let find = asked(&mut w).remove(0);
    let tom = vec![person(4, "tom", false)];
    answer(&mut w, find, Answer::People(tom.clone()));
    press(&mut w, "let them in");
    let into = here(Ask::AddPeople(tom));
    assert_eq!(names(&asked(&mut w)), names(std::slice::from_ref(&into)));
    answer(&mut w, into, Answer::PeopleChanged);
    assert!(says(&w, "tom can open this folder now."));
}

#[test]
fn a_shared_folder_gets_a_name_or_an_end() {
    let mut w = choir();
    let both = |owner| Share {
        id: 7,
        name: Some("The choir".to_string()),
        owner,
    };
    for (owner, part, ask) in [
        (true, "delete for everyone", Ask::DeleteShare),
        (false, "leave", Ask::LeaveShare),
    ] {
        w.state_mut().open_shared(None);
        settle(&mut w);
        asked(&mut w);
        answer(&mut w, Ask::Shares, Answer::Shares(vec![both(owner)]));
        press(&mut w, "actions for The choir");
        assert_eq!(w.query_by_label("rename").is_some(), owner);
        press(&mut w, part);
        assert!(asked(&mut w).is_empty(), "it asks first");
        press(&mut w, "keep it");
        assert!(asked(&mut w).is_empty());
        press(&mut w, "actions for The choir");
        press(&mut w, part);
        press(&mut w, part);
        let ask = ask.within(Some(7));
        assert_eq!(names(&asked(&mut w)), names(std::slice::from_ref(&ask)));
        answer(&mut w, ask, Answer::SharesChanged);
        assert_eq!(names(&asked(&mut w)), ["Shares"]);
    }
    answer(&mut w, Ask::Shares, Answer::Shares(vec![both(true)]));
    press(&mut w, "actions for The choir");
    press(&mut w, "rename");
    w.state_mut().files.naming.as_mut().unwrap().name = "Choir 2027".to_string();
    press(&mut w, "rename");
    let call = Ask::NameShare("Choir 2027".to_string()).within(Some(7));
    assert_eq!(names(&asked(&mut w)), names(&[call]));
}

#[test]
fn a_shared_folder_has_a_trash_of_its_own() {
    let mut w = choir();
    let photos = Item::Folder(folder_named("photos"));
    let mut gone = drive();
    gone.files.retain(|f| !f.trashed);
    for f in &mut gone.folders {
        f.trashed = Item::Folder(f.id) == photos;
    }
    answer(&mut w, Ask::Drive.within(Some(7)), Answer::Drive(gone));
    press(&mut w, "trash of this shared folder");
    assert!(says(&w, "photos") && says(&w, "30 days"));
    // As on the website, it goes one by one: some of it may be of somebody else.
    assert!(w.query_by_label("empty the trash").is_none());
    press(&mut w, "restore");
    assert_eq!(
        names(&asked(&mut w)),
        names(&[Ask::Restore(photos).within(Some(7))])
    );
    press(&mut w, "delete forever");
    let sure = w.query_all_by_label("delete forever").last().unwrap();
    sure.click();
    settle(&mut w);
    assert_eq!(
        names(&asked(&mut w)),
        names(&[Ask::Purge(Some(photos)).within(Some(7))])
    );
    press(&mut w, "The choir");
    assert!(!w.state().files.in_trash && w.state().files.shared.is_some());
}

#[test]
fn a_folder_made_renamed_and_moved() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "+ new");
    press(&mut w, "new folder");
    w.event(egui::Event::Text("a/b".to_string()));
    w.run_steps(1);
    w.key_press(Key::Enter);
    settle(&mut w);
    assert!(says(&w, "A name cannot be empty"));
    assert!(asked(&mut w).is_empty());
    type_in(&mut w, "name", "Taxes");
    press(&mut w, "make it");
    assert_eq!(names(&asked(&mut w)), [r#"NewFolder("Taxes", None)"#]);

    press(&mut w, "actions for photos");
    press(&mut w, "rename");
    type_in(&mut w, "name", "Pictures");
    w.get_all_by_label("rename").last().unwrap().click();
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), [r#"Rename(Folder(1), "Pictures")"#]);

    // Not into itself, what is in it, where it is already, or the trash.
    let places = w.state().places(Item::Folder(1));
    assert_eq!(places, [(Some(3), "Archive".to_string())]);
    let places = w.state().places(Item::File(11));
    let there: Vec<_> = places.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(there, ["my drive", "Archive", "photos / Boat"]);
    press(&mut w, "actions for notes.txt");
    press(&mut w, "move");
    press(&mut w, "photos / Boat");
    assert_eq!(names(&asked(&mut w)), ["Move(File(10), Some(2))"]);
}

#[test]
fn a_file_in_parts_is_a_file_in_the_window() {
    let mut w = home();
    let mut drive = drive();
    // Its number is a folder's, so a file can have the same one.
    drive.files.push(File {
        id: 10,
        folder: Some(1),
        name: Some("film.mkv".to_string()),
        size: 3_000_000_000,
        uploaded_at: at(DAY, 9),
        trashed: false,
        version: String::new(),
        parts: Some(Default::default()),
    });
    answer(&mut w, Ask::Drive, Answer::Drive(drive));
    tab(&mut w, Tab::Files);
    press(&mut w, "Folder. photos");
    assert!(says(&w, "File. film.mkv. not finished. 2.8 GB"));
    press(&mut w, "File. film.mkv. not finished. 2.8 GB");
    assert!(
        matches!(&asked(&mut w)[..], [Ask::Download(f, _)] if f.item() == Item::Folder(10)),
        "a press downloads it and does not open a folder"
    );
    let places = w.state().places(Item::Folder(10));
    assert!(places.iter().all(|(id, _)| *id != Some(1)), "{places:?}");
    press(&mut w, "actions for film.mkv");
    press(&mut w, "move to trash");
    assert_eq!(names(&asked(&mut w)), ["Trash(Folder(10))"]);
}

#[test]
fn a_synced_folder_says_how_it_is_and_asks_before_many_deletions() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "Folder. photos");
    press(&mut w, "+ new");
    press(&mut w, "sync this folder");
    let ask = asked(&mut w).remove(0);
    assert!(matches!(ask, Ask::ChooseSync(Some(1))));
    let root = PathBuf::from("/x/my photos");
    answer(&mut w, ask, Answer::Chosen(vec![root.clone()]));
    let ask = asked(&mut w).remove(0);
    assert!(matches!(&ask, Ask::StartSync(at, Some(1)) if *at == root));
    answer(&mut w, ask, Answer::SyncFolder(Some(root)));
    assert!(!says(&w, "sync this folder"), "one folder at a time");

    // A pass starts by itself, and the next one waits for its turn.
    w.state_mut().catch_up();
    let pass = asked(&mut w).remove(0);
    let Ask::Sync(_, Gone::Ask, progress) = &pass else {
        panic!("{pass:?}")
    };
    settle(&mut w);
    assert!(says(&w, "looking for changes") && !w.state().busy());
    w.state_mut().catch_up();
    assert!(asked(&mut w).is_empty());
    let left = vec![("a:b".to_string(), "Windows cannot.".to_string())];
    let done = Synced {
        left,
        ..Synced::default()
    };
    answer(&mut w, pass.clone(), Answer::Synced(done));
    assert!(says(
        &w,
        "my photos is the same here and in your files, but not all of it."
    ));
    press(&mut w, "files that did not sync: 1");
    assert!(says(&w, "a:b: Windows cannot."));
    w.key_press(Key::Escape);
    settle(&mut w);
    w.state_mut().catch_up();
    assert!(asked(&mut w).is_empty());

    // Something changed: look at the Drive, and once more at both sides.
    w.state_mut().sync(Gone::Ask);
    let pass = asked(&mut w).remove(0);
    let done = Synced {
        sent: 1,
        gone: Some(30),
        ..Synced::default()
    };
    answer(&mut w, pass, Answer::Synced(done));
    assert_eq!(names(&asked(&mut w)), ["Drive"]);
    assert!(says(
        &w,
        "30 files are gone or different on one side of my photos"
    ));
    press(&mut w, "make it the same");
    let removing = asked(&mut w).remove(0);
    assert!(matches!(removing, Ask::Sync(_, Gone::Agree(30), _)));

    // An error is said, and the next pass still comes. The end of it stops what runs.
    refuse(&mut w, removing, Trouble::Said("No space.".into()));
    assert!(says(&w, "did not work. No space."));
    assert!(!progress.stopped());
    w.state_mut().sync(Gone::Ask);
    let running = w.state().files.sync.as_ref().unwrap().running.clone();
    settle(&mut w);
    press(&mut w, "stop the sync");
    assert!(running.unwrap().stopped());
    assert!(matches!(asked(&mut w).last(), Some(Ask::StopSync)));
}

#[test]
fn the_trash_shows_a_folder_and_not_what_went_with_it() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "trash");
    assert!(says(&w, "gone.txt") && says(&w, "Folder. old"));
    assert!(!says(&w, "in old.txt") && !says(&w, "notes.txt"));
    w.get_all_by_label("restore").next().unwrap().click();
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), ["Restore(Folder(4))"]);
}

#[test]
fn a_folder_goes_up_a_few_files_at_a_time() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "+ new");
    press(&mut w, "upload folder");
    let ask = asked(&mut w).remove(0);
    assert_eq!(names(std::slice::from_ref(&ask)), ["ChooseFolder(None)"]);
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    answer(&mut w, ask, Answer::Chosen(vec![here.clone()]));
    let make = asked(&mut w).remove(0);
    assert!(matches!(&make, Ask::UploadFolder(p, None) if *p == here));
    let files = (0..100).map(|n| (here.join(format!("{n}.txt")), Some(7)));
    let going = Going {
        files: files.collect(),
        left: 2,
    };
    answer(&mut w, make, Answer::FolderMade(going));
    assert!(says(&w, "2 things in the folder cannot go up"));
    assert!(says(&w, "100 files are on their way."));
    let up = asked(&mut w);
    assert_eq!(names(&up[8..]), ["Drive"]);
    let into_seven = |a: &Ask| matches!(a, Ask::Upload(_, Some(7), _));
    assert!(up[..8].iter().all(into_seven));

    // One ends, one fails, one is stopped: each makes room for one more.
    answer(&mut w, up[0].clone(), Answer::Uploaded);
    let next = asked(&mut w);
    assert!(matches!(&next[..], [Ask::Upload(p, ..)] if p.ends_with("8.txt")));
    refuse(&mut w, up[1].clone(), Trouble::Said("No space.".into()));
    let next = asked(&mut w);
    assert_eq!(next.iter().filter(|a| into_seven(a)).count(), 1);
    let id = w.state().files.transfers[1].id;
    w.state_mut().stop_transfer(id);
    refuse(
        &mut w,
        up[2].clone(),
        Trouble::Said("You stopped it.".into()),
    );
    assert!(asked(&mut w).iter().any(into_seven));

    // One that did not start yet goes away at once. The rest too.
    let last = w.state().files.transfers.last().unwrap().id;
    w.state_mut().stop_transfer(last);
    assert!(w.state().files.transfers.iter().all(|t| t.id != last));
    press(&mut w, "stop all uploads");
    assert!(w.state().files.waits.is_empty());
    assert_eq!(w.state().files.transfers.len(), 8, "those on their way");
    assert!(
        w.state()
            .files
            .transfers
            .iter()
            .all(|t| t.progress.stopped())
    );
    assert!(asked(&mut w).is_empty());
}

#[test]
fn nothing_goes_forever_without_a_question() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "trash");
    let forever = |w: &mut Window| {
        // The last of them: in the question, when that is open.
        w.get_all_by_label("delete forever").last().unwrap().click();
        settle(w);
    };
    forever(&mut w);
    assert!(says(&w, "This deletes gone.txt forever."));
    press(&mut w, "keep it");
    assert!(asked(&mut w).is_empty() && !says(&w, "You cannot undo it."));
    forever(&mut w);
    forever(&mut w);
    let purge = asked(&mut w).remove(0);
    assert_eq!(
        names(std::slice::from_ref(&purge)),
        ["Purge(Some(File(14)))"]
    );
    answer(&mut w, purge, Answer::DriveChanged);
    assert!(says(&w, "It is gone forever."));
    asked(&mut w);

    press(&mut w, "empty trash");
    w.get_all_by_label("empty trash").last().unwrap().click();
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), ["Purge(None)"]);
}

#[test]
fn a_transfer_shows_how_far_it_is_and_stops() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    w.state_mut().files.folder = Some(1);
    let paths = vec![PathBuf::from("/x/a.bin"), PathBuf::from("/x/b.bin")];
    // Chosen for the folder that was on screen then, not for the one that is now.
    answer(&mut w, Ask::ChooseFiles(Some(3)), Answer::Chosen(paths));
    let up = asked(&mut w);
    assert!(
        matches!(&up[..], [Ask::Upload(a, Some(3), _), Ask::Upload(..)] if a.ends_with("a.bin"))
    );
    assert!(says(&w, "a.bin waits") && says(&w, "b.bin waits"));
    tab(&mut w, Tab::Mail);
    w.get_all_by_label("stop").next().unwrap().click();
    settle(&mut w);
    let Ask::Upload(_, _, progress) = &up[0] else {
        unreachable!()
    };
    assert!(progress.stopped() && says(&w, "a.bin stops"));
    refuse(
        &mut w,
        up[0].clone(),
        Trouble::Said("You stopped it.".into()),
    );
    assert!(!says(&w, "a.bin"), "what they stopped is not a failure");
    // The parts that are there show.
    assert_eq!(names(&asked(&mut w)), ["Drive"]);
    refuse(
        &mut w,
        up[1].clone(),
        Trouble::Said("The app cannot reach x.".into()),
    );
    assert!(says(&w, "Upload of b.bin failed. The app cannot reach x."));
    w.get_by_label("close").click();
    settle(&mut w);
    assert!(w.state().files.transfers.is_empty());
}

#[derive(Debug)]
struct Dropped(PathBuf);
impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

fn drop_in(w: &mut Window, path: &str) {
    let file = Arc::new(Dropped(PathBuf::from(path)));
    w.input_mut().dropped_files.push(file);
    settle(w);
}

#[test]
fn files_go_with_a_message() {
    let mut w = home();
    press(&mut w, "compose");
    asked(&mut w);
    press(&mut w, "attach files");
    assert_eq!(names(&asked(&mut w)), ["ChooseAttachments"]);
    let chosen = ["/x/lease.pdf", "/x/plan.png"].map(PathBuf::from).to_vec();
    answer(
        &mut w,
        Ask::ChooseAttachments,
        Answer::Chosen(chosen.clone()),
    );
    // The same one again is still one, and a file can be dropped on the window.
    answer(&mut w, Ask::ChooseAttachments, Answer::Chosen(chosen));
    drop_in(&mut w, "/x/notes.txt");
    press(&mut w, "take plan.png out of the message");
    assert!(w.state().mail.writing.as_ref().unwrap().has_words());

    type_in(&mut w, "to", "rosa@example.net");
    type_in(&mut w, "message", "Here they are.");
    asked(&mut w);
    press(&mut w, "send");
    let sent = asked(&mut w);
    let Some(Ask::Send { files, .. }) = sent.iter().find(|a| matches!(a, Ask::Send { .. })) else {
        panic!("{sent:?}");
    };
    assert_eq!(files, &["/x/lease.pdf", "/x/notes.txt"].map(PathBuf::from));
    assert!(!sent.iter().any(|a| matches!(a, Ask::Upload(..))));
}

#[test]
fn dropped_files_go_to_the_folder_on_screen() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    w.state_mut().files.folder = Some(2);
    drop_in(&mut w, "/x/a.bin");
    assert!(matches!(&asked(&mut w)[..], [Ask::Upload(_, Some(2), _)]));
}

// ── calendar ────────────────────────────────────────────────

#[test]
fn a_month_shows_its_days_and_what_happens_on_them() {
    let mut w = home();
    tab(&mut w, Tab::Calendar);
    let grid = w.state().grid();
    assert_eq!((grid[0], grid.len()), (date(2026, 11, 29), 35));
    assert!(says(&w, "December 30, 2 events"));
    assert!(says(&w, "2:00 PM to 3:00 PM"));
    assert!(says(&w, "2 private events are not encrypted yet."));
    // Somebody else's event is answered, not changed.
    assert_eq!(w.query_all_by_label("change").count(), 1);
    press(&mut w, "maybe");
    assert_eq!(names(&asked(&mut w)), [r#"AnswerEvent(6, "maybe")"#]);

    press(&mut w, "next month");
    let next = asked(&mut w);
    let [Ask::Calendar(from, to)] = next[..] else {
        panic!("{next:?}")
    };
    assert_eq!(from, at(date(2026, 12, 27), 0));
    assert_eq!(to, at(date(2027, 2, 7), 0) - 1);
    press(&mut w, "previous month");
    // The answer for the month they went past is not shown on this one.
    answer(
        &mut w,
        next[0].clone(),
        Answer::Calendar(from, Calendar::default()),
    );
    assert!(w.state().days.seen.is_none());
}

#[test]
fn an_event_is_made_with_the_keyboard() {
    let mut w = home();
    tab(&mut w, Tab::Calendar);
    w.key_press_modifiers(Modifiers::COMMAND, Key::N);
    settle(&mut w);
    press(&mut w, "save");
    assert!(says(&w, "The event needs a title."));
    type_in(&mut w, "title", "Party");
    type_in(&mut w, "starts", "25");
    press(&mut w, "save");
    assert!(says(&w, "Enter a time such as"));
    type_in(&mut w, "starts", "10 pm");
    type_in(&mut w, "ends (optional)", "1am");
    w.key_press(Key::Enter);
    settle(&mut w);
    let saved = asked(&mut w);
    let [Ask::Calendars, Ask::SaveEvent(None, e, Onto::Sealed)] = &saved[..] else {
        panic!("{saved:?}")
    };
    let tomorrow = DAY.tomorrow().unwrap();
    // An end before the start is on the next day.
    assert_eq!(
        (e.starts_at, e.ends_at),
        (at(DAY, 22), Some(at(tomorrow, 1)))
    );

    let why = Trouble::Said("The app cannot reach x.".to_string());
    // Without the list of calendars, the event is still for the member alone.
    refuse(&mut w, saved[0].clone(), why.clone());
    assert!(!says(&w, "The app cannot reach x."));
    refuse(&mut w, saved[1].clone(), why);
    assert!(
        says(&w, "The app cannot reach x."),
        "and the form is still there"
    );
    answer(&mut w, saved[1].clone(), Answer::CalendarChanged);
    assert!(w.state().days.editing.is_none());
}

#[test]
fn a_new_event_can_go_on_a_calendar_that_others_see() {
    let mut w = home();
    // The control for the calendar, with what it says.
    let choice = |w: &Window| -> Option<String> {
        let all = w.query_all_by_label("calendar");
        let combo = |n: &egui_kittest::Node<'_>| {
            n.accesskit_node().role() == egui::accesskit::Role::ComboBox
        };
        all.filter(combo)
            .map(|n| n.accesskit_node().value().unwrap_or_default())
            .next()
    };
    tab(&mut w, Tab::Calendar);
    press(&mut w, "new event");
    assert_eq!(choice(&w), None, "nothing to choose");
    // They come while somebody types, who then goes on.
    type_in(&mut w, "title", "Par");
    let others = vec![("crew".to_string(), "The crew".to_string())];
    answer(&mut w, Ask::Calendars, Answer::Calendars(others));
    w.event(egui::Event::Text("ty".to_string()));
    settle(&mut w);
    assert_eq!(
        w.state().days.editing.as_ref().unwrap().event.title,
        "Party"
    );
    assert_eq!(choice(&w).as_deref(), Some("just me"));
    assert!(!says(&w, "Everybody with this calendar"));
    asked(&mut w);
    w.state_mut().days.editing.as_mut().unwrap().onto = Some("crew".to_string());
    settle(&mut w);
    assert_eq!(choice(&w).as_deref(), Some("The crew"));
    assert!(says(&w, "Everybody with this calendar sees the event."));
    press(&mut w, "save");
    let saved = asked(&mut w);
    assert!(
        matches!(&saved[..], [Ask::SaveEvent(None, _, Onto::Shared(id))] if id == "crew"),
        "{saved:?}"
    );
    // An event that is there stays on its calendar.
    w.state_mut().days.editing = None;
    let trip = event("Trip", at(DAY, 9), None);
    w.state_mut().edit_event(Kept::Open(3), &trip);
    settle(&mut w);
    assert_eq!(choice(&w), None);
}

#[test]
fn a_long_event_keeps_its_length_when_only_its_title_changes() {
    let mut w = home();
    let trip = event("Trip", at(DAY, 9), Some(at(date(2027, 1, 2), 17)));
    w.state_mut().edit_event(Kept::Open(3), &trip);
    w.state_mut().days.editing.as_mut().unwrap().event.title = "Long trip".to_string();
    w.state_mut().save_event();
    let saved = asked(&mut w);
    let [Ask::SaveEvent(Some(Kept::Open(3)), e, _)] = &saved[..] else {
        panic!("{saved:?}")
    };
    assert_eq!((e.starts_at, e.ends_at), (trip.starts_at, trip.ends_at));
}

#[test]
fn deleting_an_event_asks_first() {
    let mut w = home();
    tab(&mut w, Tab::Calendar);
    press(&mut w, "delete");
    assert!(says(&w, "This deletes Dentist. You cannot undo it."));
    press(&mut w, "keep it");
    assert!(asked(&mut w).is_empty());
    press(&mut w, "delete");
    w.get_all_by_label("delete").last().unwrap().click();
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), ["DeleteEvent(Sealed(5))"]);
}

#[test]
fn an_event_over_midnight_is_on_both_days() {
    let mut w = home();
    let next = DAY.tomorrow().unwrap();
    let mut seen = Calendar::default();
    let party = event("Party", at(DAY, 22), Some(at(next, 1)));
    let until = event("Until midnight", at(DAY, 20), Some(at(next, 0)));
    seen.happenings = vec![
        happening(Kept::Open(1), party),
        happening(Kept::Open(2), until),
    ];
    w.state_mut().days.seen = Some(seen);
    assert_eq!(w.state().on(DAY).len(), 2);
    assert_eq!(w.state().on(next).len(), 1);
}

#[test]
fn times_are_read_however_they_are_typed() {
    for (typed, h, m) in [
        ("7pm", 19, 0),
        ("7:30 PM", 19, 30),
        ("12 am", 0, 0),
        ("12:05 p.m.", 12, 5),
        ("19:30", 19, 30),
        ("1930", 19, 30),
        ("730", 7, 30),
        ("9", 9, 0),
    ] {
        assert_eq!(time_of(typed), Some(time(h, m, 0, 0)), "{typed}");
    }
    for typed in [
        "", "pm", "13pm", "0am", "25", "7:5", "7:60", "noon", "-7", "٧",
    ] {
        assert_eq!(time_of(typed), None, "{typed}");
    }
}

// ── the window ──────────────────────────────────────────────

#[test]
fn every_tab_fits_the_smallest_window_in_both_themes() {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let mut w = home();
        w.ctx.set_theme(theme);
        w.set_size(egui::vec2(720.0, 480.0));
        for (key, name) in [
            (Key::Num2, "new event"),
            (Key::Num3, "+ new"),
            (Key::Num1, "compose"),
        ] {
            w.key_press_modifiers(Modifiers::COMMAND, key);
            settle(&mut w);
            let node = w.get_by_label(name);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 480.0));
            assert!(screen.contains_rect(node.rect()), "{name} in {theme:?}");
            if key == Key::Num3 {
                let search = w.get_by_label("search your files").rect();
                let buttons = w.get_by_label("trash").rect();
                assert!(screen.contains_rect(search) && !search.intersects(buttons));
            }
        }
    }
}

#[test]
fn a_note_is_said_by_a_screen_reader() {
    let mut w = home();
    w.state_mut().say("It is done.");
    settle(&mut w);
    let node = w.get_by_label("It is done.");
    let live = node.accesskit_node().live();
    assert_eq!(live, egui::accesskit::Live::Polite);
}

fn settings(theme: &str) -> Settings {
    Settings {
        week_start: 1,
        clock_24h: true,
        date_format: "dmy".to_string(),
        time_zone: "Europe/Paris".to_string(),
        theme: theme.to_string(),
        text_size: "l".to_string(),
    }
}

#[test]
fn the_display_settings_of_the_website_are_the_apps_too() {
    let mut w = home();
    assert_eq!(w.state().clock(at(DAY, 9)), "9:00 AM");
    assert_eq!(w.state().grid()[0].weekday(), Weekday::Sunday);
    answer(&mut w, Ask::Settings, Answer::Settings(settings("light")));
    // 9 in the morning in New York is 15:00 in Paris.
    assert_eq!(w.state().clock(at(DAY, 9)), "15:00");
    assert_eq!(w.state().day_text(at(DAY, 20)), "31/12/2026");
    assert_eq!(w.state().grid()[0], date(2026, 11, 30));
    assert!(!w.ctx.global_style().visuals.dark_mode);
    assert!((w.ctx.zoom_factor() - 1.15).abs() < 0.01);
    let days = asked(&mut w);
    assert!(
        matches!(&days[..], [Ask::Calendar(from, _)] if *from == paris(date(2026, 11, 30))),
        "{days:?}"
    );

    // The same again changes nothing: a size that a person set by hand stays.
    w.ctx.set_zoom_factor(1.5);
    answer(&mut w, Ask::Settings, Answer::Settings(settings("light")));
    assert!((w.ctx.zoom_factor() - 1.5).abs() < 0.01);
    assert!(asked(&mut w).is_empty());
}

fn paris(d: Date) -> i64 {
    let zone = TimeZone::get("Europe/Paris").unwrap();
    seconds(d.to_datetime(time(0, 0, 0, 0)), &zone).unwrap()
}

#[test]
fn each_look_of_the_website_is_drawn_with_its_own_colors() {
    let mut w = home();
    for (name, p) in [
        ("", n3xu5_core::look::DARK),
        ("dark", n3xu5_core::look::DARK),
        ("light", n3xu5_core::look::LIGHT),
        ("contrast", n3xu5_core::look::CONTRAST),
        ("winterfest", n3xu5_core::look::WINTERFEST),
        ("a look from later", n3xu5_core::look::DARK),
    ] {
        answer(&mut w, Ask::Settings, Answer::Settings(settings(name)));
        let [r, g, b, _] = w.ctx.global_style().visuals.panel_fill.to_array();
        assert_eq!(format!("#{r:02x}{g:02x}{b:02x}"), p.bg, "{name:?}");
    }
}

#[test]
fn a_zone_that_this_computer_does_not_know_is_its_own() {
    use crate::work::zone_of;
    assert_eq!(zone_of("Mars/Olympus"), TimeZone::system());
    assert_eq!(zone_of(""), TimeZone::system());
    assert_eq!(zone_of("America/New_York"), zone());
}

fn fresh(kind: crate::fresh::Kind) -> crate::fresh::Fresh {
    let file = n3xu5_release::File {
        name: kind.file_name(),
        size: 200,
        sha256: String::new(),
        pieces: Vec::new(),
    };
    crate::fresh::Fresh {
        list: n3xu5_release::List {
            number: 1,
            until: 1,
            version: "2027.1.6".to_string(),
            keys: Default::default(),
            files: vec![file.clone()],
        },
        file,
        kind,
        state: crate::fresh::State::Offered,
    }
}

/// Before the sign-in too: an old app may not be able to sign in any more.
#[test]
fn a_new_version_shows_on_each_screen_and_the_person_chooses() {
    use crate::fresh::Kind;
    let mut w = window();
    assert!(names(&asked(&mut w)).contains(&"LookForNew".to_string()));
    // It is not something to wait for.
    answer(&mut w, Ask::Start, Answer::SignedOut);
    assert!(!w.state().busy());
    let new = fresh(Kind::Windows);
    answer(&mut w, Ask::LookForNew, Answer::New(Box::new(new.clone())));
    assert!(says(&w, "n3xu5 2027.1.6 is here."));
    press(&mut w, "not now");
    assert!(!says(&w, "2027.1.6"));

    answer(&mut w, Ask::LookForNew, Answer::New(Box::new(new)));
    asked(&mut w);
    press(&mut w, "get the new version");
    let get = asked(&mut w).remove(0);
    let Ask::GetNew(_, progress) = &get else {
        panic!("{get:?}");
    };
    progress.at(50, 200);
    settle(&mut w);
    assert!(says(&w, "on its way: 25%"));
    press(&mut w, "stop the new version");
    assert!(progress.stopped());
    // To stop it is not a fault, and it can start again.
    refuse(&mut w, get.clone(), Trouble::Said("You stopped it.".into()));
    assert!(!says(&w, "You stopped it."));
    press(&mut w, "get the new version");
    let get = asked(&mut w).remove(0);
    refuse(&mut w, get, Trouble::Said("A part was changed.".into()));
    assert!(says(&w, "A part was changed."));
    press(&mut w, "get the new version");
    let get = asked(&mut w).remove(0);
    let at = PathBuf::from("/d/n3xu5.exe");
    answer(&mut w, get, Answer::NewIsHere(at.clone()));
    press(&mut w, "open the new version");
    let open = asked(&mut w).remove(0);
    assert!(matches!(open, Ask::OpenNew(new, p) if new.kind == Kind::Windows && p == at));
}

#[test]
fn a_newer_offer_takes_the_place_of_an_old_one_that_nobody_wanted() {
    let mut w = window();
    let offer = |version: &str| {
        let mut new = fresh(crate::fresh::Kind::Windows);
        new.list.version = version.to_string();
        Answer::New(Box::new(new))
    };
    answer(&mut w, Ask::LookForNew, offer("2027.1.6"));
    answer(&mut w, Ask::LookForNew, offer("2027.1.13"));
    assert!(says(&w, "2027.1.13") && !says(&w, "2027.1.6 "));
    // Not while one is on its way.
    press(&mut w, "get the new version");
    answer(&mut w, Ask::LookForNew, offer("2027.1.20"));
    assert!(says(&w, "2027.1.13 is on its way"));
}

#[test]
fn a_new_appimage_only_asks_to_open_n3xu5_again() {
    let mut w = window();
    let new = fresh(crate::fresh::Kind::AppImage("/a/n3xu5".into()));
    answer(&mut w, Ask::LookForNew, Answer::New(Box::new(new)));
    press(&mut w, "get the new version");
    let get = asked(&mut w).pop().unwrap();
    answer(&mut w, get, Answer::NewIsHere("/a/n3xu5".into()));
    assert!(says(&w, "Close n3xu5 and open it again."));
    assert!(!says(&w, "open the new version"));
    press(&mut w, "put this away");
    assert!(!says(&w, "2027.1.6"));
}

#[test]
fn a_list_with_a_bad_signature_gives_a_warning() {
    let mut w = window();
    answer(&mut w, Ask::Start, Answer::SignedOut);
    let why = n3xu5_release::Trouble::Signature.to_string();
    refuse(&mut w, Ask::LookForNew, Trouble::Said(why));
    // Another screen does not take it away: a person must read it.
    answer(&mut w, Ask::SignIn, Answer::Locked);
    answer(&mut w, Ask::Unlock(String::new()), Answer::Unlocked(7));
    assert_eq!(w.state().screen, Screen::Home);
    assert!(says(&w, "no good signature"));
    press(&mut w, "close the warning");
    assert!(!says(&w, "no good signature"));
}
