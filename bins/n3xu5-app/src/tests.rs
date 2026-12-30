//! The window, driven as a member drives it: by the names a screen reader says, with the answers
//! of the server put in by hand. Every look also checks that each control has a name.

use std::path::PathBuf;
use std::sync::Arc;

use egui::accesskit::Role;
use egui::{Key, Modifiers, OutputCommand, ViewportCommand};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use jiff::civil::{Date, date, time};
use jiff::tz::TimeZone;
use n3xu5_member::{
    Calendar, Drive, Event, File, Folder, Gone, Happening, Item, Kept, Letter, MailAct, MailFolder,
    Opened, Synced, seconds,
};

use crate::app::{App, Screen, Tab, time_of};
use crate::look;
use crate::view;
use crate::work::{Answer, Ask, Reply, Trouble, Work};

const SECRET: &str = "Password or recovery phrase";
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
        "Letter" => egui::accesskit::Role::MultilineTextInput,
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
    assert!(w.query_by_label("Copy the address").is_some());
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
    assert!(!w.state().busy() || asked(&mut w).len() == 4);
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
    w.get_by_label("Paste").click();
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
    assert!(w.query_by_label("Paste").is_some());
    assert!(w.query_by_label("Copy").is_none() && w.query_by_label("Cut").is_none());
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
    press(&mut w, "Write a letter");
    asked(&mut w);
    for (field, role, many) in [
        ("To", Role::TextInput, false),
        ("Subject", Role::TextInput, false),
        ("Letter", Role::MultilineTextInput, true),
    ] {
        let now = |w: &Window| {
            let l = w.state().mail.writing.as_ref().unwrap();
            match field {
                "To" => l.to.clone(),
                "Subject" => l.subject.clone(),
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
        w.get_by_label("Copy").click();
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
    press(&mut w, "Unlock");
    assert!(says(&w, "Enter your password"), "an empty one is not sent");
    asked(&mut w);
    w.state_mut().secret = "wrong".to_string();
    press(&mut w, "Unlock");
    let why = Trouble::Said("Your keys do not exist yet.".to_string());
    refuse(&mut w, Ask::Unlock(String::new()), why);
    assert_eq!(w.state().screen, Screen::Locked);
    assert!(says(&w, "Your keys do not exist yet."));
    asked(&mut w);
    press(&mut w, "Open my mail in the browser");
    assert_eq!(names(&asked(&mut w)), [r#"Page("/mail")"#]);
}

#[test]
fn a_cancelled_sign_in_stays_cancelled() {
    for late in [Ok(Answer::Locked), Err(Trouble::Said("stopped".into()))] {
        let mut w = window();
        answer(&mut w, Ask::Start, Answer::SignedOut);
        press(&mut w, "Sign in");
        press(&mut w, "Cancel");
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
    press(&mut w, "Write a letter");
    type_in(&mut w, "Subject", "Half a thought");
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
    for name in ["Lock", "Sign out"] {
        let mut w = home();
        press(&mut w, "Account");
        press(&mut w, name);
        assert_eq!(names(&asked(&mut w)), [name.replace("Sign out", "SignOut")]);
    }
}

// ── mail ────────────────────────────────────────────────────

#[test]
fn a_letter_opens_and_is_read() {
    let mut w = home();
    assert!(w.query_by_label("Mail (1)").is_some());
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
    assert!(w.query_by_label("Mail").is_some(), "nothing is unread");
    press(&mut w, "https://noodles.example/menu");
    let link = r#"Link("https://noodles.example/menu")"#;
    assert_eq!(names(&asked(&mut w)), [link]);

    // The reply goes to the address, with the words above the letter that it answers.
    press(&mut w, "Reply");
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
    press(&mut w, "Send");
    let sent = asked(&mut w);
    let [Ask::Send { to, subject, body }] = sent.as_slice() else {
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
    press(&mut w, "Send");
    let again = asked(&mut w).remove(0);
    answer(&mut w, again, Answer::Sent { encrypted: false });
    assert!(w.state().mail.writing.is_none());
}

#[test]
fn a_letter_to_nobody_is_not_sent() {
    let mut w = home();
    press(&mut w, "Write a letter");
    type_in(&mut w, "Letter", "Hello");
    for to in ["", "rosa", "rosa@example.net, sam@example.net"] {
        w.state_mut().mail.writing.as_mut().unwrap().to = to.to_string();
        press(&mut w, "Send");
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
    press(&mut w, "Move to trash");
    let trash = asked(&mut w).remove(0);
    assert!(!says(&w, "Dinner on Friday?"), "it is gone at once");
    answer(&mut w, trash, Answer::Marked(vec![1], MailAct::Trash));
    press(&mut w, "Undo");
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
    press(&mut w, "Write a letter");
    type_in(&mut w, "Subject", "Plans");
    w.state_mut().open_letter(2);
    settle(&mut w);
    press(&mut w, "Continue your letter");
    assert_eq!(w.state().mail.writing.as_ref().unwrap().subject, "Plans");
    press(&mut w, "Discard");
    assert!(w.state().mail.writing.is_none());
    press(&mut w, "Undo");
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
    assert!(says(&w, "No letter matches."));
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
    assert!(says(&w, "the 200 newest letters"));
    asked(&mut w);
    press(&mut w, "Look at older letters");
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
    press(&mut w, "Trash");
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
    press(&mut w, "Move to inbox");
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
    assert!(says(&w, "This folder is empty."));
    press(&mut w, "photos");
    assert!(says(&w, "cat.jpg"));
    press(&mut w, "My files");
    assert_eq!(w.state().files.folder, None);

    // A search looks in every folder.
    w.state_mut().files.find = "CAT".to_string();
    settle(&mut w);
    assert!(says(&w, "cat.jpg"));
}

#[test]
fn a_folder_made_renamed_and_moved() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "New folder");
    w.event(egui::Event::Text("a/b".to_string()));
    w.run_steps(1);
    w.key_press(Key::Enter);
    settle(&mut w);
    assert!(says(&w, "A name cannot be empty"));
    assert!(asked(&mut w).is_empty());
    type_in(&mut w, "Name", "Taxes");
    press(&mut w, "Make it");
    assert_eq!(names(&asked(&mut w)), [r#"NewFolder("Taxes", None)"#]);

    press(&mut w, "More for photos");
    press(&mut w, "Rename");
    type_in(&mut w, "Name", "Pictures");
    w.get_all_by_label("Rename").last().unwrap().click();
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), [r#"Rename(Folder(1), "Pictures")"#]);

    // Not into itself, what is in it, where it is already, or the trash.
    let places = w.state().places(Item::Folder(1));
    assert_eq!(places, [(Some(3), "Archive".to_string())]);
    let places = w.state().places(Item::File(11));
    let there: Vec<_> = places.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(there, ["My files", "Archive", "photos / Boat"]);
    press(&mut w, "More for notes.txt");
    press(&mut w, "Move");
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
    assert!(says(&w, "File. film.mkv. 3.0 GB. Not finished"));
    press(&mut w, "File. film.mkv. 3.0 GB. Not finished");
    assert!(
        matches!(&asked(&mut w)[..], [Ask::Download(f, _)] if f.item() == Item::Folder(10)),
        "a press downloads it and does not open a folder"
    );
    let places = w.state().places(Item::Folder(10));
    assert!(places.iter().all(|(id, _)| *id != Some(1)), "{places:?}");
    press(&mut w, "More for film.mkv");
    press(&mut w, "Move to trash");
    assert_eq!(names(&asked(&mut w)), ["Trash(Folder(10))"]);
}

#[test]
fn a_synced_folder_says_how_it_is_and_asks_before_many_deletions() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "Folder. photos");
    press(&mut w, "Sync this folder");
    let ask = asked(&mut w).remove(0);
    assert!(matches!(ask, Ask::ChooseSync(Some(1))));
    let root = PathBuf::from("/x/my photos");
    answer(&mut w, ask, Answer::Chosen(vec![root.clone()]));
    let ask = asked(&mut w).remove(0);
    assert!(matches!(&ask, Ask::StartSync(at, Some(1)) if *at == root));
    answer(&mut w, ask, Answer::SyncFolder(Some(root)));
    assert!(!says(&w, "Sync this folder"), "one folder at a time");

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
    press(&mut w, "Files that did not sync: 1");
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
    press(&mut w, "Make it the same");
    let removing = asked(&mut w).remove(0);
    assert!(matches!(removing, Ask::Sync(_, Gone::Agree(30), _)));

    // An error is said, and the next pass still comes. The end of it stops what runs.
    refuse(&mut w, removing, Trouble::Said("No space.".into()));
    assert!(says(&w, "did not work. No space."));
    assert!(!progress.stopped());
    w.state_mut().sync(Gone::Ask);
    let running = w.state().files.sync.as_ref().unwrap().running.clone();
    settle(&mut w);
    press(&mut w, "Stop the sync");
    assert!(running.unwrap().stopped());
    assert!(matches!(asked(&mut w).last(), Some(Ask::StopSync)));
}

#[test]
fn the_trash_shows_a_folder_and_not_what_went_with_it() {
    let mut w = home();
    tab(&mut w, Tab::Files);
    press(&mut w, "Trash");
    assert!(says(&w, "gone.txt") && says(&w, "Folder. old"));
    assert!(!says(&w, "in old.txt") && !says(&w, "notes.txt"));
    w.get_all_by_label("Restore").next().unwrap().click();
    settle(&mut w);
    assert_eq!(names(&asked(&mut w)), ["Restore(Folder(4))"]);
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
    w.get_all_by_label("Stop").next().unwrap().click();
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
    w.get_by_label("Close").click();
    settle(&mut w);
    assert!(w.state().files.transfers.is_empty());
}

#[test]
fn dropped_files_go_to_the_folder_on_screen() {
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
    let mut w = home();
    tab(&mut w, Tab::Files);
    w.state_mut().files.folder = Some(2);
    let file = Arc::new(Dropped(PathBuf::from("/x/a.bin")));
    w.input_mut().dropped_files.push(file);
    settle(&mut w);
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
    assert_eq!(w.query_all_by_label("Change").count(), 1);
    press(&mut w, "Maybe");
    assert_eq!(names(&asked(&mut w)), [r#"AnswerEvent(6, "maybe")"#]);

    press(&mut w, "Next month");
    let next = asked(&mut w);
    let [Ask::Calendar(from, to)] = next[..] else {
        panic!("{next:?}")
    };
    assert_eq!(from, at(date(2026, 12, 27), 0));
    assert_eq!(to, at(date(2027, 2, 7), 0) - 1);
    press(&mut w, "Previous month");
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
    press(&mut w, "Save");
    assert!(says(&w, "The event needs a title."));
    type_in(&mut w, "Title", "Party");
    type_in(&mut w, "Starts", "25");
    press(&mut w, "Save");
    assert!(says(&w, "Enter a time such as"));
    type_in(&mut w, "Starts", "10 pm");
    type_in(&mut w, "Ends (optional)", "1am");
    w.key_press(Key::Enter);
    settle(&mut w);
    let saved = asked(&mut w);
    let [Ask::SaveEvent(None, e, true)] = &saved[..] else {
        panic!("{saved:?}")
    };
    let tomorrow = DAY.tomorrow().unwrap();
    // An end before the start is on the next day.
    assert_eq!(
        (e.starts_at, e.ends_at),
        (at(DAY, 22), Some(at(tomorrow, 1)))
    );

    let why = Trouble::Said("The app cannot reach x.".to_string());
    refuse(&mut w, saved[0].clone(), why);
    assert!(
        says(&w, "The app cannot reach x."),
        "and the form is still there"
    );
    answer(&mut w, saved[0].clone(), Answer::CalendarChanged);
    assert!(w.state().days.editing.is_none());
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
    press(&mut w, "Delete");
    assert!(says(&w, "This deletes Dentist. You cannot undo it."));
    press(&mut w, "Keep it");
    assert!(asked(&mut w).is_empty());
    press(&mut w, "Delete");
    w.get_all_by_label("Delete").last().unwrap().click();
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
            (Key::Num2, "New event"),
            (Key::Num3, "Upload files"),
            (Key::Num1, "Write a letter"),
        ] {
            w.key_press_modifiers(Modifiers::COMMAND, key);
            settle(&mut w);
            let node = w.get_by_label(name);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 480.0));
            assert!(screen.contains_rect(node.rect()), "{name} in {theme:?}");
            if key == Key::Num3 {
                let search = w.get_by_label("Search all names").rect();
                let buttons = w.get_by_label("Trash").rect();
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
