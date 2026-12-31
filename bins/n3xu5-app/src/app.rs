//! What the window knows, and what changes it: the member's clicks and the answers that come in.
//! Nothing here draws, waits or opens a key, so all of it is tested without a window or a server.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use n3xu5_member::{
    Attachment, Calendar, Drive, Event, File, Folder, Gone, Item, Kept, Letter, MAIL_PAGE, MailAct,
    MailFolder, Onto, Opened, Person, Progress, Settings, Share, Synced, address_of, civil,
    name_of, seconds,
};

use n3xu5_core::look::{TextSize, Theme};
use n3xu5_core::words;

use crate::fresh::{Fresh, State};
use crate::work::{Answer, Ask, Reply, Trouble, Work, zone_of};

/// Uploads that go at one time.
const AT_ONCE: usize = 8;
/// How often the inbox is looked at while the window is open.
const LOOK_AGAIN: Duration = Duration::from_secs(120);
/// How often it looks for a new version of itself.
const LOOK_FOR_NEW: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// Looking at what the last run kept.
    Starting,
    SignedOut,
    /// Waiting for the browser, with the address it was sent to once that's known.
    SigningIn(Option<String>),
    Locked,
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Mail,
    Calendar,
    Files,
}

/// The line at the bottom of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub text: String,
    pub bad: bool,
    pub then: Option<Then>,
}

/// What the note's button does.
#[derive(Debug, Clone, PartialEq)]
pub enum Then {
    Undo(Undo),
    ShowFolder(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    Letters(Vec<i64>),
    /// The shared folder that it is in, else the member's own files.
    Item(Option<i64>, Item),
    Writing(Writing),
}

#[derive(Default)]
pub struct Mail {
    pub folder: MailFolder,
    /// Older letters are at the server, not here yet.
    pub more: bool,
    /// A page of older ones is on its way.
    pub coming: bool,
    pub letters: Option<Vec<Letter>>,
    pub find: String,
    pub only_unread: bool,
    /// The oldest is at the top. The list needs all letters for that.
    pub oldest: bool,
    /// The letters with a mark in their box. Only those that the list shows count.
    pub picked: BTreeSet<i64>,
    pub chosen: Option<i64>,
    /// `None` while the chosen letter is on its way.
    pub opened: Option<(Opened, Vec<Attachment>)>,
    /// The open letter shows as Markdown.
    pub markdown: bool,
    pub writing: Option<Writing>,
    /// The letter being written waits while another is read.
    pub aside: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Writing {
    pub to: String,
    pub subject: String,
    pub body: String,
    /// The address last asked about, and whether a letter to it is encrypted.
    pub encrypts: Option<(String, bool)>,
    /// Files that go with it.
    pub files: Vec<PathBuf>,
    /// It goes as it is, not as Markdown.
    pub plain: bool,
    /// It shows as the recipient sees it.
    pub preview: bool,
}

impl Writing {
    /// Whether it holds something that somebody would miss.
    pub fn has_words(&self) -> bool {
        !self.body.trim().is_empty() || !self.subject.trim().is_empty() || !self.files.is_empty()
    }
}

/// The folder on this computer that holds the same as one in Drive.
pub struct SyncFolder {
    pub root: PathBuf,
    /// Of the pass that is running, if one is.
    pub running: Option<Arc<Progress>>,
    pub last: Option<Result<Synced, String>>,
    next: Instant,
}

/// The shared folders, and the one that is open.
#[derive(Default)]
pub struct Shared {
    pub list: Option<Vec<Share>>,
    pub open: Option<Share>,
    pub drive: Option<Drive>,
    pub folder: Option<i64>,
}

/// What the window about people is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Of {
    /// Something of the member's own that is shared next, with its name.
    Item(Item, String),
    Share(Share),
}

/// Who can open something.
pub struct People {
    pub of: Of,
    /// Those who can open it now, when that is known.
    pub now: Option<Vec<Person>>,
    pub typed: String,
    /// Who the names belong to: the member looks before they get a key.
    pub found: Option<Vec<Person>>,
    /// The question before somebody goes out.
    pub out: Option<Person>,
}

#[derive(Default)]
pub struct Files {
    pub people: Option<People>,
    /// The question before the member leaves a shared folder, or deletes it as its owner.
    pub parting: Option<Share>,
    /// On screen in place of the member's own files.
    pub shared: Option<Shared>,
    pub sync: Option<SyncFolder>,
    pub drive: Option<Drive>,
    pub folder: Option<i64>,
    pub in_trash: bool,
    pub find: String,
    pub naming: Option<Naming>,
    pub moving: Option<Item>,
    /// The question before something goes forever: one thing and its name, or all.
    pub purging: Option<Option<(Item, String)>>,
    pub transfers: Vec<Transfer>,
    /// Uploads that start when others end.
    pub waits: VecDeque<Ask>,
    next: u64,
}

/// A name being typed: a new folder's, or a new one for something.
#[derive(Debug, Clone, PartialEq)]
pub struct Naming {
    /// The name is of this shared folder, and not of something in it.
    pub share: Option<i64>,
    pub item: Option<Item>,
    pub name: String,
}

pub struct Transfer {
    pub id: u64,
    pub name: String,
    pub up: bool,
    pub progress: Arc<Progress>,
    pub failed: Option<String>,
}

pub struct Days {
    /// Any day of the month on screen.
    pub month: Date,
    pub day: Date,
    pub seen: Option<Calendar>,
    pub editing: Option<Editing>,
    /// Calendars of others that the member can add to: id and name.
    pub others: Vec<(String, String)>,
    /// The event to delete, its title, and whether it repeats, while the member is asked.
    pub deleting: Option<(Kept, String, bool)>,
}

/// The event form, as typed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Editing {
    pub was: Option<Kept>,
    /// The shared calendar a new one goes on, else the member's own.
    pub onto: Option<String>,
    /// The event as it was, for what the form doesn't show.
    pub event: Event,
    pub date: String,
    pub from: String,
    pub to: String,
    /// Days it lasts past the first, kept as they were.
    more_days: i64,
    pub wrong: Option<String>,
}

pub struct App {
    pub work: Work,
    pub zone: TimeZone,
    /// Whether the member's clock has 12 hours.
    pub twelve: bool,
    /// The day that a week begins on; 0 is Sunday.
    week_start: i8,
    /// How the member writes a day, as `/settings` names it.
    dates: String,
    /// The look they chose, until the window takes it.
    pub look: Option<(Theme, TextSize)>,
    /// What came last, so that a zoom by hand stays until they choose another size.
    chosen: Option<Settings>,
    pub screen: Screen,
    /// Whose things these are, or were before the window was locked.
    who: Option<i64>,
    pub tab: Tab,
    pub secret: String,
    /// Set when a screen opens with a field the keyboard should be in.
    pub focus: bool,
    pub note: Option<Note>,
    waiting: usize,
    /// A letter is on its way out: a second press sends no second one.
    pub sending: bool,
    pub mail: Mail,
    pub files: Files,
    pub days: Days,
    /// A new version of this app.
    pub fresh: Option<Fresh>,
    /// The list of new versions is not one to believe. It stays on each screen until the person reads it.
    pub warning: Option<String>,
    looked: Instant,
    looked_for_new: Instant,
}

impl App {
    pub fn new(work: Work, zone: TimeZone, twelve: bool, today: Date) -> App {
        let mut app = App {
            work,
            zone,
            twelve,
            week_start: 0,
            dates: String::new(),
            look: None,
            chosen: None,
            screen: Screen::Starting,
            who: None,
            tab: Tab::Mail,
            secret: String::new(),
            focus: false,
            note: None,
            waiting: 0,
            sending: false,
            mail: Mail::default(),
            files: Files::default(),
            days: Days {
                month: today,
                day: today,
                seen: None,
                editing: None,
                others: Vec::new(),
                deleting: None,
            },
            fresh: None,
            warning: None,
            looked: Instant::now(),
            looked_for_new: Instant::now(),
        };
        app.ask(Ask::Start);
        app.ask(Ask::LookForNew);
        app
    }

    pub fn ask(&mut self, ask: Ask) {
        self.waiting += usize::from(!ask.quiet());
        self.work.ask(ask);
    }

    /// Something is on its way.
    pub fn busy(&self) -> bool {
        self.waiting > 0
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.note = Some(Note {
            text: text.into(),
            bad: false,
            then: None,
        });
    }

    fn offer(&mut self, text: impl Into<String>, then: Then) {
        self.note = Some(Note {
            text: text.into(),
            bad: false,
            then: Some(then),
        });
    }

    fn complain(&mut self, text: impl Into<String>) {
        self.note = Some(Note {
            text: text.into(),
            bad: true,
            then: None,
        });
    }

    /// Take in what has come back, and look at the inbox again when it's time.
    pub fn catch_up(&mut self) {
        for reply in self.work.replies() {
            self.take(reply);
        }
        if self.screen == Screen::Home && self.looked.elapsed() > LOOK_AGAIN {
            self.looked = Instant::now();
            self.look_at_mail();
        }
        if self.looked_for_new.elapsed() > LOOK_FOR_NEW {
            self.looked_for_new = Instant::now();
            self.ask(Ask::LookForNew);
        }
        let due = |s: &SyncFolder| s.running.is_none() && s.next <= Instant::now();
        if self.files.sync.as_ref().is_some_and(due) {
            self.sync(Gone::Ask);
        }
    }

    /// Look at both sides of the synced folder now.
    pub fn sync(&mut self, many_gone: Gone) {
        if let Some(sync) = &mut self.files.sync
            && sync.running.is_none()
        {
            let progress = Arc::new(Progress::default());
            sync.running = Some(progress.clone());
            let ask = Ask::Sync(sync.root.clone(), many_gone, progress);
            self.ask(ask);
        }
    }

    pub fn stop_sync(&mut self) {
        if let Some(running) = self.files.sync.take().and_then(|s| s.running) {
            running.stop();
        }
        self.ask(Ask::StopSync);
    }

    fn synced(&mut self, done: Result<Synced, String>) {
        let files = self.files.drive.as_ref().map_or(0, |d| d.files.len());
        let Some(sync) = &mut self.files.sync else {
            return;
        };
        sync.running = None;
        let quiet = Synced {
            left: Vec::new(),
            gone: None,
            ..done.clone().unwrap_or_default()
        } == Synced::default();
        // What one pass did can leave work for the next. With nothing to do, a long list is
        // asked for less often.
        let wait = if quiet { 60 + files as u64 / 100 } else { 0 };
        sync.next = Instant::now() + Duration::from_secs(wait);
        sync.last = Some(done);
        if !quiet {
            self.ask(Ask::Drive);
        }
    }

    pub fn take(&mut self, reply: Reply) {
        // The one answer that comes before the end of its question.
        if let Ok(Answer::SignInPage(url)) = &reply.answer {
            if matches!(self.screen, Screen::SigningIn(_)) {
                self.screen = Screen::SigningIn(Some(url.clone()));
            }
            return;
        }
        if !reply.ask.quiet() {
            self.waiting = self.waiting.saturating_sub(1);
        }
        if matches!(reply.ask, Ask::Send { .. }) {
            self.sending = false;
        }
        let about_session = matches!(
            reply.ask,
            Ask::Start | Ask::SignIn | Ask::Unlock(_) | Ask::Lock | Ask::SignOut
        );
        // An answer that was on its way when the member locked or signed out is not for the screen
        // that is there now.
        if self.screen != Screen::Home && !about_session && !reply.ask.about_app() {
            return;
        }
        match reply.answer {
            Ok(answer) => self.arrived(&reply.ask, answer),
            Err(Trouble::SignedOut) => {
                self.leave(Screen::SignedOut);
                self.complain("Your sign-in has ended. Sign in again.");
            }
            Err(Trouble::Said(why)) => self.failed(&reply.ask, why),
        }
    }

    fn arrived(&mut self, ask: &Ask, answer: Answer) {
        let (share, ask) = ask.place();
        match answer {
            Answer::SignedOut => {
                self.leave(Screen::SignedOut);
                self.mail.writing = None;
            }
            // A sign-in that finished just after it was cancelled stays cancelled.
            Answer::Locked if matches!(ask, Ask::SignIn) && self.screen == Screen::SignedOut => {
                self.ask(Ask::SignOut);
            }
            Answer::Locked => {
                self.leave(Screen::Locked);
                self.focus = true;
            }
            Answer::Unlocked(id) => {
                // A letter not sent yet waits through a sign-in, but only for who wrote it.
                if self.who != Some(id) {
                    self.mail.writing = None;
                }
                self.who = Some(id);
                self.screen = Screen::Home;
                self.note = None;
                self.refresh_all();
                self.ask(Ask::FindSync);
            }
            Answer::Settings(settings) => self.settle(settings),
            Answer::SignInPage(_) | Answer::Nothing => {}
            Answer::Letters(letters) => {
                if let Ask::Letters(folder, before) = ask
                    && *folder == self.mail.folder
                {
                    self.letters_came(letters, before.is_some());
                }
            }
            Answer::Letter(id, letter, attachments) => {
                if self.mail.chosen == Some(id) {
                    self.mail.opened = Some((letter, attachments));
                    if self.mail.folder == MailFolder::Inbox
                        && self.letter(id).is_some_and(|l| !l.read)
                    {
                        self.mark_here(&[id], MailAct::Read);
                        self.ask(Ask::Mark(vec![id], MailAct::Read));
                    }
                }
            }
            Answer::Marked(ids, act) => match act {
                MailAct::Restore => {
                    self.say(match ids.len() {
                        1 => "The message is back in your inbox.".to_string(),
                        n => format!("{n} messages are back in your inbox."),
                    });
                    self.look_at_mail();
                }
                MailAct::Trash => {
                    let text = match ids.len() {
                        1 => "The message is in the trash.".to_string(),
                        n => format!("{n} messages are in the trash."),
                    };
                    self.offer(text, Then::Undo(Undo::Letters(ids)));
                }
                MailAct::Read | MailAct::Unread => {}
            },
            Answer::CanEncrypt(to, yes) => {
                if let Some(w) = &mut self.mail.writing {
                    w.encrypts = Some((to, yes));
                }
            }
            Answer::Sent { encrypted } => {
                self.mail.writing = None;
                self.say(if encrypted {
                    "The message is on its way. It is encrypted."
                } else {
                    "The message is on its way. It is not encrypted, because that address has no key."
                });
            }
            Answer::Shares(list) => {
                if let Some(s) = &mut self.files.shared {
                    s.list = Some(list);
                }
            }
            Answer::SharesChanged => {
                self.files.parting = None;
                self.open_shared(None);
            }
            Answer::PeopleChanged => {
                if let Ask::AddPeople(people) = ask {
                    let names: Vec<_> = people.iter().map(|p| p.handle.as_str()).collect();
                    self.say(format!("{} can open this folder now.", names.join(", ")));
                } else if let Ask::RemovePerson(who, _) = ask {
                    self.say(format!(
                        "{} is out, and the folder has a new key.",
                        who.handle
                    ));
                }
                if self.people_of(share).is_some() {
                    self.ask(Ask::People.within(share));
                }
            }
            Answer::People(list) => {
                let finds = matches!(ask, Ask::FindPeople(_));
                let place = if finds { None } else { share };
                if let Some(p) = self.people_of(place) {
                    p.out = None;
                    if finds {
                        p.found = Some(list);
                    } else {
                        p.found = None;
                        p.now = Some(list);
                    }
                }
            }
            Answer::Shared(done) => {
                let name = self.end_transfer(ask);
                self.say(if done.trashed {
                    format!("{name} is in your shared files. The original is in the trash for 30 days.")
                } else {
                    format!("{name} is in your shared files. The original is still in your own files, because it could not go to the trash.")
                });
                self.look_at_files(None);
                if self.files.shared.is_some() && self.share().is_none() {
                    self.ask(Ask::Shares);
                }
                self.start_waiting();
            }
            Answer::Drive(drive) if share.is_some() => {
                if self.share() == share
                    && let Some(s) = &mut self.files.shared
                {
                    let there = |f: i64| drive.folders.iter().any(|d| d.id == f && !d.trashed);
                    s.folder = s.folder.filter(|f| there(*f));
                    s.drive = Some(drive);
                }
            }
            Answer::Drive(drive) => {
                // The folder on screen may have been trashed somewhere else.
                if self
                    .files
                    .folder
                    .is_some_and(|id| !drive.folders.iter().any(|f| f.id == id && !f.trashed))
                {
                    self.files.folder = None;
                }
                self.files.drive = Some(drive);
            }
            Answer::SyncFolder(root) => {
                self.files.sync = root.map(|root| SyncFolder {
                    root,
                    running: None,
                    last: None,
                    next: Instant::now(),
                });
            }
            Answer::Synced(done) => self.synced(Ok(done)),
            Answer::Chosen(paths) => {
                if let (Ask::ChooseSync(folder), Some(root)) = (ask, paths.first()) {
                    self.ask(Ask::StartSync(root.clone(), *folder));
                }
                if let Ask::ChooseFiles(folder) | Ask::ChooseFolder(folder) = ask {
                    self.upload(share, paths, *folder);
                } else if matches!(ask, Ask::ChooseAttachments) {
                    self.attach(paths);
                }
            }
            Answer::DriveChanged => {
                match ask {
                    Ask::Trash(item) => {
                        self.offer(
                            "It is in the trash. The server deletes it after 30 days.",
                            Then::Undo(Undo::Item(share, *item)),
                        );
                    }
                    Ask::Restore(_) if share.is_some() => {
                        self.say("It is back in the shared folder.")
                    }
                    Ask::Restore(_) => self.say("It is back in your files."),
                    Ask::Purge(Some(_)) => self.say("It is gone forever."),
                    Ask::Purge(None) => self.say("The trash is empty."),
                    _ => {}
                }
                self.look_at_files(share);
            }
            Answer::Uploaded => {
                let name = self.end_transfer(ask);
                let whose = if share.is_some() {
                    "the shared folder"
                } else {
                    "your files"
                };
                self.say(format!("{name} is in {whose}."));
                self.start_waiting();
                // Many files: the list comes again when the last of them go up.
                if !self.files.waits.iter().any(|a| a.place().0 == share) {
                    self.look_at_files(share);
                }
            }
            Answer::FolderMade(going) => {
                if going.left > 0 {
                    self.say(format!(
                        "{} things in the folder cannot go up: links, or names that are no text.",
                        going.left
                    ));
                }
                for (path, folder) in going.files {
                    self.send_up(share, path, folder);
                }
                self.look_at_files(share);
            }
            Answer::Saved(path) => {
                self.end_transfer(ask);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.offer(
                    format!("{name} is in your Downloads folder."),
                    Then::ShowFolder(path.parent().unwrap_or(&path).to_path_buf()),
                );
            }
            Answer::Calendars(others) => self.days.others = others,
            Answer::Calendar(from, calendar) => {
                // Only the month still on screen: a quick click past it asked for another.
                if from == self.shown().0 {
                    self.days.seen = Some(calendar);
                }
            }
            Answer::CalendarChanged => {
                self.days.editing = None;
                self.days.deleting = None;
                self.look_at_days();
            }
            // What is on its way or here already stays, except when there is a newer one.
            Answer::New(new) => {
                let same = |f: &Fresh| f.list.version == new.list.version;
                let coming = |f: &Fresh| matches!(f.state, State::Coming(_));
                if !self.fresh.as_ref().is_some_and(|f| same(f) || coming(f)) {
                    self.fresh = Some(*new);
                }
            }
            Answer::NewIsHere(at) => {
                if let Some(new) = &mut self.fresh {
                    new.state = State::Here(at);
                }
            }
        }
    }

    fn failed(&mut self, ask: &Ask, why: String) {
        let (share, ask) = ask.place();
        match ask {
            Ask::Start => {
                // Kept, but it couldn't be tried: the password, or a second try, is the way on.
                self.leave(Screen::Locked);
                self.focus = true;
            }
            Ask::SignIn => {
                let cancelled = self.screen == Screen::SignedOut;
                self.leave(Screen::SignedOut);
                if cancelled {
                    return;
                }
            }
            Ask::Unlock(_) => {
                self.screen = Screen::Locked;
                self.focus = true;
            }
            Ask::Lock => self.leave(Screen::Locked),
            Ask::SignOut => self.leave(Screen::SignedOut),
            Ask::Letter(id) if self.mail.chosen == Some(*id) => self.close_letter(),
            Ask::Letters(_, Some(_)) => self.mail.coming = false,
            Ask::Drive if share.is_some() && self.share() == share => self.open_shared(None),
            Ask::People if self.people_of(share).is_some_and(|p| p.now.is_none()) => {
                self.files.people = None;
            }
            // A letter hidden or marked before the server agreed is put back as it is there.
            Ask::Mark(..) => self.look_at_mail(),
            Ask::Upload(_, _, progress)
            | Ask::Download(_, progress)
            | Ask::ShareItem(_, _, progress) => {
                let progress = progress.clone();
                // The parts that went up show as a file that isn't finished.
                if matches!(ask, Ask::Upload(..)) && self.files.drive.is_some() {
                    self.look_at_files(share);
                }
                let at = |t: &&mut Transfer| Arc::ptr_eq(&t.progress, &progress);
                if progress.stopped() {
                    self.end_transfer(ask);
                } else if let Some(t) = self.files.transfers.iter_mut().find(at) {
                    t.failed = Some(why);
                }
                self.start_waiting();
                return;
            }
            Ask::Sync(..) => {
                self.synced(Err(why));
                return;
            }
            Ask::LookForNew => {
                self.warning = Some(why);
                return;
            }
            Ask::GetNew(_, progress) => {
                if let Some(new) = &mut self.fresh {
                    new.state = State::Offered;
                }
                if progress.stopped() {
                    return;
                }
            }
            // Asked while typing an address, which may not be one yet. The form works without the others.
            Ask::CanEncrypt(_) | Ask::Calendars => return,
            Ask::SaveEvent(..) => {
                if let Some(e) = &mut self.days.editing {
                    e.wrong = Some(why);
                    return;
                }
            }
            _ => {}
        }
        self.complain(why);
    }

    /// Go to a screen outside the member's things, and forget everything that was opened.
    fn leave(&mut self, screen: Screen) {
        for t in &self.files.transfers {
            t.progress.stop();
        }
        if let Some(running) = self.files.sync.take().and_then(|s| s.running) {
            running.stop();
        }
        self.mail = Mail {
            writing: self.mail.writing.take(),
            ..Mail::default()
        };
        self.files = Files::default();
        self.days.seen = None;
        self.days.editing = None;
        self.days.deleting = None;
        self.secret.clear();
        self.note = None;
        self.screen = screen;
    }

    // ── getting in and out ──────────────────────────────────

    pub fn sign_in(&mut self) {
        self.note = None;
        self.screen = Screen::SigningIn(None);
        self.ask(Ask::SignIn);
    }

    pub fn cancel_sign_in(&mut self) {
        self.work.cancel_sign_in();
        self.screen = Screen::SignedOut;
    }

    pub fn unlock(&mut self) {
        if self.busy() {
            return;
        }
        if self.secret.is_empty() {
            self.complain("Enter your password or your recovery phrase.");
            self.focus = true;
            return;
        }
        self.note = None;
        let typed = std::mem::take(&mut self.secret);
        self.ask(Ask::Unlock(typed));
    }

    pub fn refresh_all(&mut self) {
        self.looked = Instant::now();
        self.ask(Ask::Settings);
        self.look_at_mail();
        self.ask(Ask::Drive);
        if self.share().is_some() {
            self.look_at_files(self.share());
        } else if self.files.shared.is_some() {
            self.ask(Ask::Shares);
        }
        self.look_at_days();
    }

    /// Show dates, times and colors as the member chose them on the website.
    fn settle(&mut self, s: Settings) {
        if self.chosen.as_ref() == Some(&s) {
            return;
        }
        self.zone = zone_of(&s.time_zone);
        self.twelve = !s.clock_24h;
        self.week_start = s.week_start;
        self.dates.clone_from(&s.date_format);
        self.look = Some((Theme::parse(&s.theme), TextSize::parse(&s.text_size)));
        self.chosen = Some(s);
        // The month begins and ends at other moments now.
        self.look_at_days();
    }

    /// A day as the member writes it, or `None` when they left it to us.
    pub fn day_as_chosen(&self, secs: i64) -> Option<String> {
        let form = match self.dates.as_str() {
            "iso" => "%Y-%m-%d",
            "dmy" => "%-d/%-m/%Y",
            "mdy" => "%-m/%-d/%Y",
            "long" => "%-d %B %Y",
            "unix" => return Some(secs.to_string()),
            _ => return None,
        };
        civil(secs, &self.zone).map(|t| t.strftime(form).to_string())
    }

    pub fn day_text(&self, secs: i64) -> String {
        let ours = || civil(secs, &self.zone).map(|t| t.strftime("%b %-d, %Y").to_string());
        self.day_as_chosen(secs).or_else(ours).unwrap_or_default()
    }

    // ── a new version of this app ───────────────────────────

    pub fn get_new(&mut self) {
        if let Some(new) = &mut self.fresh {
            let progress = Arc::new(Progress::default());
            let ask = Ask::GetNew(Box::new(new.clone()), progress.clone());
            new.state = State::Coming(progress);
            self.ask(ask);
        }
    }

    // ── mail ────────────────────────────────────────────────

    fn look_at_mail(&mut self) {
        self.ask(Ask::Letters(self.mail.folder, None));
    }

    pub fn open_mail_folder(&mut self, folder: MailFolder) {
        if folder != self.mail.folder {
            self.mail.folder = folder;
            self.mail.letters = None;
            (self.mail.more, self.mail.coming) = (false, false);
            self.mail.picked.clear();
            self.close_letter();
            self.look_at_mail();
        }
    }

    pub fn older_letters(&mut self) {
        let last = self.mail.letters.iter().flatten().last().map(|l| l.id);
        if last.is_some() && !std::mem::replace(&mut self.mail.coming, true) {
            self.ask(Ask::Letters(self.mail.folder, last));
        }
    }

    /// Put a page of letters in its place: at the end, or at the top with what was below it kept.
    fn letters_came(&mut self, page: Vec<Letter>, older: bool) {
        self.mail.coming &= !older;
        let whole = page.len() == MAIL_PAGE;
        let have = self.mail.letters.take().unwrap_or_default();
        let (mut all, rest) = if older { (have, page) } else { (page, have) };
        let end = all.last().map(|l| (l.received_at, l.id));
        let before = all.len();
        // An older server gives the newest page again, and then nothing here is new.
        all.extend(
            rest.into_iter()
                .filter(|l| end.is_none_or(|end| (l.received_at, l.id) < end) && (older || whole)),
        );
        let added = all.len() > before;
        self.mail.more = if older || !added {
            whole && (added || !older)
        } else {
            self.mail.more
        };
        if let Some(id) = self.mail.chosen
            && !all.iter().any(|l| l.id == id)
        {
            self.close_letter();
        }
        self.mail.letters = Some(all);
        self.rest_of_letters();
    }

    /// Oldest first begins at the end of the list, so the app gets the list to its end.
    fn rest_of_letters(&mut self) {
        if self.mail.oldest && self.mail.more {
            self.older_letters();
        }
    }

    pub fn turn_letters(&mut self) {
        self.mail.oldest = !self.mail.oldest;
        self.rest_of_letters();
    }

    fn letter(&self, id: i64) -> Option<&Letter> {
        self.mail.letters.as_ref()?.iter().find(|l| l.id == id)
    }

    /// The letters that match what's typed, in the order of the list.
    pub fn found_letters(&self) -> Vec<Letter> {
        let find = self.mail.find.trim().to_lowercase();
        let hit = |l: &&Letter| {
            (!self.mail.only_unread || !l.read || self.mail.chosen == Some(l.id))
                && (find.is_empty()
                    || l.from.to_lowercase().contains(&find)
                    || l.subject.to_lowercase().contains(&find))
        };
        let all = self.mail.letters.iter().flatten();
        let mut found: Vec<_> = all.filter(hit).cloned().collect();
        if self.mail.oldest {
            found.reverse();
        }
        found
    }

    pub fn unread(&self) -> usize {
        let all = self.mail.letters.iter().flatten();
        all.filter(|l| !l.read).count()
    }

    pub fn open_letter(&mut self, id: i64) {
        if self.mail.chosen == Some(id) && self.mail.opened.is_some() {
            self.mail.aside = true;
            return;
        }
        self.mail.aside = true;
        self.mail.chosen = Some(id);
        self.mail.opened = None;
        self.mail.markdown = false;
        self.ask(Ask::Letter(id));
    }

    pub fn close_letter(&mut self) {
        self.mail.chosen = None;
        self.mail.opened = None;
        self.mail.markdown = false;
    }

    fn mark_here(&mut self, ids: &[i64], act: MailAct) {
        let Some(letters) = &mut self.mail.letters else {
            return;
        };
        match act {
            MailAct::Trash | MailAct::Restore => letters.retain(|l| !ids.contains(&l.id)),
            MailAct::Read | MailAct::Unread => {
                for l in letters.iter_mut().filter(|l| ids.contains(&l.id)) {
                    l.read = act == MailAct::Read;
                }
            }
        }
    }

    /// Do something to letters: at once here, and on the server as soon as it answers.
    pub fn mark(&mut self, ids: Vec<i64>, act: MailAct) {
        self.mark_here(&ids, act);
        let open = self.mail.chosen.is_some_and(|id| ids.contains(&id));
        if open && act != MailAct::Read {
            self.close_letter();
        }
        self.mail.picked.retain(|id| !ids.contains(id));
        self.ask(Ask::Mark(ids, act));
    }

    pub fn write(&mut self) {
        self.tab = Tab::Mail;
        if self.mail.writing.is_none() {
            self.mail.writing = Some(Writing::default());
        }
        self.mail.aside = false;
        self.focus = true;
    }

    pub fn reply(&mut self) {
        let Some((letter, _)) = &self.mail.opened else {
            return;
        };
        let quoted: String = letter
            .body
            .lines()
            .map(|l| format!("> {l}\n"))
            .collect::<String>();
        let re = letter.subject.to_lowercase().starts_with("re:");
        let subject = if re {
            letter.subject.clone()
        } else {
            format!("Re: {}", letter.subject)
        };
        let to = address_of(&letter.from).to_string();
        self.mail.aside = false;
        let before = self.mail.writing.replace(Writing {
            subject,
            body: format!("\n\n{} wrote:\n{quoted}", name_of(&letter.from)),
            encrypts: None,
            to: to.clone(),
            ..Writing::default()
        });
        self.focus = true;
        self.ask(Ask::CanEncrypt(to));
        if let Some(before) = before.filter(Writing::has_words) {
            self.offer(
                "This reply took the place of the message that you wrote.",
                Then::Undo(Undo::Writing(before)),
            );
        }
    }

    pub fn discard(&mut self) {
        if let Some(w) = self.mail.writing.take().filter(Writing::has_words) {
            self.offer("The message is gone.", Then::Undo(Undo::Writing(w)));
        }
    }

    pub fn then(&mut self, then: Then) {
        self.note = None;
        match then {
            Then::ShowFolder(path) => self.ask(Ask::ShowFolder(path)),
            Then::Undo(Undo::Letters(ids)) => self.ask(Ask::Mark(ids, MailAct::Restore)),
            Then::Undo(Undo::Item(share, item)) => self.ask(Ask::Restore(item).within(share)),
            Then::Undo(Undo::Writing(w)) => {
                self.mail.writing = Some(w);
                self.mail.aside = false;
                self.tab = Tab::Mail;
            }
        }
    }

    /// Ask whether the address typed gets its letters encrypted, once it could be an address.
    pub fn check_address(&mut self) {
        let Some(w) = &self.mail.writing else { return };
        let to = w.to.trim().to_string();
        let known = w.encrypts.as_ref().is_some_and(|(a, _)| *a == to);
        if to.contains('@') && !known {
            self.ask(Ask::CanEncrypt(to));
        }
    }

    /// Files that go with the letter being written, each one time.
    pub fn attach(&mut self, paths: Vec<PathBuf>) {
        let Some(w) = &mut self.mail.writing else {
            return;
        };
        let folder = paths.iter().any(|p| p.is_dir());
        for path in paths {
            if !path.is_dir() && !w.files.contains(&path) {
                w.files.push(path);
            }
        }
        if folder {
            self.complain("A folder cannot go with a message. Choose the files in it.");
        }
    }

    /// The server makes a styled page of Markdown: one that knows the settings is new enough.
    pub fn formats(&self) -> bool {
        self.chosen.is_some()
    }

    pub fn send(&mut self) {
        let Some(w) = self.mail.writing.clone() else {
            return;
        };
        let to = w.to.trim().to_string();
        if !to.contains('@') || to.contains(char::is_whitespace) || to.contains(',') {
            self.complain("Enter one address, such as rosa@example.net.");
        } else if w.body.trim().is_empty() {
            self.complain("The message is empty.");
        } else if !self.sending {
            self.note = None;
            self.sending = true;
            self.ask(Ask::Send {
                to,
                subject: w.subject.trim().to_string(),
                body: w.body,
                markdown: self.formats() && !w.plain,
                files: w.files,
            });
        }
    }

    // ── files ───────────────────────────────────────────────

    /// What the folder on screen holds, or the trash, or what a search finds anywhere: folders
    /// first, by name.
    pub fn listed(&self) -> (Vec<Folder>, Vec<File>) {
        let (Some(drive), folder) = self.tree() else {
            return Default::default();
        };
        let find = self.files.find.trim().to_lowercase();
        let named = |n: &Option<String>| n.as_deref().unwrap_or("").to_lowercase();
        let here = |parent: Option<i64>, trashed: bool, name: &Option<String>| {
            if !find.is_empty() {
                return trashed == self.files.in_trash && named(name).contains(&find);
            }
            if !self.files.in_trash {
                return !trashed && parent == folder;
            }
            // In the trash, what went with its folder is inside it, not beside it.
            let inside = drive
                .folders
                .iter()
                .any(|f| Some(f.id) == parent && f.trashed);
            trashed && !inside
        };
        let mut folders: Vec<Folder> = drive.folders.clone();
        folders.retain(|f| here(f.parent, f.trashed, &f.name));
        folders.sort_by_cached_key(|f| named(&f.name));
        let mut files: Vec<File> = drive.files.clone();
        files.retain(|f| here(f.folder, f.trashed, &f.name));
        files.sort_by_cached_key(|f| named(&f.name));
        (folders, files)
    }

    /// The way from the top to the folder on screen.
    pub fn path(&self) -> Vec<(i64, String)> {
        let mut out = Vec::new();
        let (drive, mut at) = self.tree();
        let folders = drive.map_or(&[][..], |d| &d.folders);
        while let Some(f) = at.and_then(|id| folders.iter().find(|f| f.id == id)) {
            out.push((f.id, shown_name(&f.name)));
            at = f.parent;
            if out.len() > folders.len() {
                break; // Folders in a ring: the server doesn't allow it, and this doesn't hang.
            }
        }
        out.reverse();
        out
    }

    /// Folders something can move into: not where it is, and not inside itself.
    pub fn places(&self, item: Item) -> Vec<(Option<i64>, String)> {
        let (Some(drive), _) = self.tree() else {
            return Vec::new();
        };
        let mut files = drive.files.iter();
        let now = match (files.find(|f| f.item() == item), item) {
            (Some(f), _) => Some(f.folder),
            (None, Item::Folder(id)) => drive.folders.iter().find(|f| f.id == id).map(|f| f.parent),
            (None, Item::File(_)) => None,
        };
        let mut out = Vec::new();
        let mut stack: Vec<(Option<i64>, String)> = vec![(None, String::new())];
        let mut seen = BTreeSet::new();
        while let Some((parent, prefix)) = stack.pop() {
            for f in drive.folders.iter().filter(|f| f.parent == parent) {
                if f.trashed || item == Item::Folder(f.id) || !seen.insert(f.id) {
                    continue;
                }
                let name = format!("{prefix}{}", shown_name(&f.name));
                stack.push((Some(f.id), format!("{name} / ")));
                out.push((Some(f.id), name));
            }
        }
        out.sort_by_cached_key(|(_, n): &(_, String)| n.to_lowercase());
        out.insert(0, (None, self.top()));
        out.retain(|(id, _)| Some(*id) != now);
        out
    }

    /// Into a folder of a shared folder, or of the member's own files.
    pub fn upload(&mut self, share: Option<i64>, paths: Vec<PathBuf>, folder: Option<i64>) {
        for path in paths {
            if path.is_dir() {
                self.ask(Ask::UploadFolder(path, folder).within(share));
            } else {
                self.send_up(share, path, folder);
            }
        }
    }

    fn send_up(&mut self, share: Option<i64>, path: PathBuf, folder: Option<i64>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let progress = self.transfer(name.into_owned(), true);
        self.files
            .waits
            .push_back(Ask::Upload(path, folder, progress).within(share));
        self.start_waiting();
    }

    /// Start uploads, but not more than a few at a time: a folder can hold thousands of files.
    fn start_waiting(&mut self) {
        let going = |t: &&Transfer| t.up && t.failed.is_none();
        let all = self.files.transfers.iter().filter(going).count();
        while all < AT_ONCE + self.files.waits.len()
            && let Some(next) = self.files.waits.pop_front()
        {
            self.ask(next);
        }
    }

    /// Stop one, or put a failed one away.
    pub fn stop_transfer(&mut self, id: u64) {
        let Some(i) = self.files.transfers.iter().position(|t| t.id == id) else {
            return;
        };
        let t = &self.files.transfers[i];
        let this =
            |a: &Ask| matches!(a.place().1, Ask::Upload(_, _, p) if Arc::ptr_eq(p, &t.progress));
        let waits = self.files.waits.iter().position(this);
        if let Some(w) = waits {
            self.files.waits.remove(w);
        }
        t.progress.stop();
        if waits.is_some() || t.failed.is_some() {
            self.files.transfers.remove(i);
        }
    }

    pub fn stop_uploads(&mut self) {
        let up = self.files.transfers.iter().filter(|t| t.up).map(|t| t.id);
        for id in up.collect::<Vec<_>>() {
            self.stop_transfer(id);
        }
    }

    pub fn download(&mut self, file: &File) {
        let name = shown_name(&file.name);
        let progress = self.transfer(name, false);
        self.ask_here(Ask::Download(file.clone(), progress));
    }

    /// The number of the shared folder on screen.
    pub fn share(&self) -> Option<i64> {
        let shared = self.files.shared.as_ref()?;
        shared.open.as_ref().map(|s| s.id)
    }

    /// Ask for the files on screen: of the member, or of the shared folder that is open.
    pub fn ask_here(&mut self, ask: Ask) {
        self.ask(ask.within(self.share()));
    }

    /// What they are now, but a shared folder only while it is open.
    fn look_at_files(&mut self, share: Option<i64>) {
        if share.is_none() || share == self.share() {
            self.ask(Ask::Drive.within(share));
        }
    }

    /// The name of the place where the folders on screen begin.
    pub fn top(&self) -> String {
        let shared = self.files.shared.as_ref().map(|s| s.open.as_ref());
        match shared {
            None => words::MY_DRIVE.to_string(),
            Some(None) => words::SHARED_FILES.to_string(),
            Some(Some(share)) => shown_name(&share.name),
        }
    }

    /// The list of the shared folders, or one of them.
    pub fn open_shared(&mut self, share: Option<Share>) {
        self.files.find.clear();
        self.files.in_trash = false;
        let list = self.files.shared.take().and_then(|s| s.list);
        self.ask(match &share {
            Some(s) => Ask::Drive.within(Some(s.id)),
            None => Ask::Shares,
        });
        self.files.shared = Some(Shared {
            list,
            open: share,
            ..Shared::default()
        });
    }

    /// The window about people, if it is about this shared folder. With none, whatever it is about.
    fn people_of(&mut self, share: Option<i64>) -> Option<&mut People> {
        self.files.people.as_mut().filter(|p| match (&p.of, share) {
            (Of::Share(s), Some(id)) => s.id == id,
            (_, id) => id.is_none(),
        })
    }

    pub fn open_people(&mut self, of: Of) {
        if let Of::Share(s) = &of {
            self.ask(Ask::People.within(Some(s.id)));
        }
        self.focus = matches!(of, Of::Item(..));
        self.files.people = Some(People {
            of,
            now: None,
            typed: String::new(),
            found: None,
            out: None,
        });
    }

    /// Find those who are typed.
    pub fn find_people(&mut self) {
        let Some(p) = &self.files.people else { return };
        let split = |c: char| c == ',' || c.is_whitespace();
        let mut names: Vec<String> = Vec::new();
        for name in p.typed.split(split).map(|n| n.trim_start_matches('@')) {
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
        if names.is_empty() {
            self.complain("Enter the name of a member, such as rosa.");
        } else {
            self.ask(Ask::FindPeople(names));
        }
    }

    /// Those who were found get a key.
    pub fn let_in(&mut self) {
        let Some(p) = &mut self.files.people else {
            return;
        };
        let Some(found) = p.found.take() else { return };
        match p.of.clone() {
            Of::Share(s) => {
                p.typed.clear();
                self.ask(Ask::AddPeople(found).within(Some(s.id)));
            }
            Of::Item(item, name) => {
                self.files.people = None;
                let progress = self.transfer(name, true);
                self.ask(Ask::ShareItem(item, found, progress));
            }
        }
    }

    /// The others get a new key, but only those who are on screen.
    pub fn take_out(&mut self, who: Person) {
        let Some(p) = &self.files.people else { return };
        if let (Of::Share(s), Some(now)) = (&p.of, &p.now) {
            let ask = Ask::RemovePerson(who, now.clone()).within(Some(s.id));
            self.ask(ask);
        }
    }

    /// The files on screen and the folder that is open: of the member, or of a shared folder.
    pub fn tree(&self) -> (Option<&Drive>, Option<i64>) {
        match &self.files.shared {
            Some(s) => (s.drive.as_ref(), s.folder),
            None => (self.files.drive.as_ref(), self.files.folder),
        }
    }

    pub fn open_folder(&mut self, folder: Option<i64>) {
        match &mut self.files.shared {
            Some(s) => s.folder = folder,
            None => self.files.folder = folder,
        }
        self.files.in_trash = false;
        self.files.find.clear();
    }

    fn transfer(&mut self, name: String, up: bool) -> Arc<Progress> {
        let progress = Arc::new(Progress::default());
        self.files.next += 1;
        self.files.transfers.push(Transfer {
            id: self.files.next,
            name,
            up,
            progress: progress.clone(),
            failed: None,
        });
        progress
    }

    fn end_transfer(&mut self, ask: &Ask) -> String {
        let (Ask::Upload(_, _, progress)
        | Ask::Download(_, progress)
        | Ask::ShareItem(_, _, progress)) = ask
        else {
            return String::new();
        };
        let list = &mut self.files.transfers;
        match list.iter().position(|t| Arc::ptr_eq(&t.progress, progress)) {
            Some(i) => list.remove(i).name,
            None => String::new(),
        }
    }

    pub fn name_it(&mut self) {
        let Some(n) = self.files.naming.take() else {
            return;
        };
        let name = n.name.trim().to_string();
        if name.is_empty() || name.contains(['/', '\\']) {
            self.complain("A name cannot be empty, and it cannot have / or \\ in it.");
            self.files.naming = Some(n);
            return;
        }
        if n.share.is_some() {
            self.ask(Ask::NameShare(name).within(n.share));
            return;
        }
        self.ask_here(match n.item {
            Some(item) => Ask::Rename(item, name),
            None => Ask::NewFolder(name, self.tree().1),
        });
    }

    // ── calendar ────────────────────────────────────────────

    /// The days of the month on screen, from the week it begins in to the one it ends in.
    pub fn grid(&self) -> Vec<Date> {
        let first = self.days.month.first_of_month();
        let back = first.weekday().to_sunday_zero_offset() - self.week_start;
        let back = i64::from(back.rem_euclid(7));
        let start = first.checked_sub(jiff::Span::new().days(back));
        let start = start.unwrap_or(first);
        let shown = back + i64::from(first.days_in_month());
        let weeks = (shown + 6) / 7;
        (0..weeks * 7)
            .filter_map(|n| start.checked_add(jiff::Span::new().days(n)).ok())
            .collect()
    }

    /// The moments those days begin and end.
    fn shown(&self) -> (i64, i64) {
        let grid = self.grid();
        let (Some(&first), Some(&last)) = (grid.first(), grid.last()) else {
            return (0, 0);
        };
        let begins = |d: Date| seconds(d.to_datetime(Time::midnight()), &self.zone);
        let after = last.tomorrow().unwrap_or(last);
        (
            begins(first).unwrap_or(0),
            begins(after).unwrap_or(0).saturating_sub(1),
        )
    }

    pub fn look_at_days(&mut self) {
        let (from, to) = self.shown();
        self.ask(Ask::Calendar(from, to));
    }

    pub fn turn_month(&mut self, by: i64) {
        let there = self.days.month.first_of_month();
        if let Ok(month) = there.checked_add(jiff::Span::new().months(by)) {
            self.go_to(month);
        }
    }

    pub fn go_to(&mut self, day: Date) {
        let same = self.days.month.first_of_month() == day.first_of_month();
        self.days.day = day;
        self.days.month = day;
        if !same {
            self.days.seen = None;
            self.look_at_days();
        }
    }

    /// What happens on a day, the things that began before it and still go on too.
    pub fn on(&self, day: Date) -> Vec<&n3xu5_member::Happening> {
        let begins = |d: Date| seconds(d.to_datetime(Time::midnight()), &self.zone).unwrap_or(0);
        let (from, to) = (begins(day), begins(day.tomorrow().unwrap_or(day)));
        let all = self.days.seen.iter().flat_map(|c| &c.happenings);
        all.filter(|h| {
            let end = h.ends_at.unwrap_or(h.starts_at);
            h.starts_at < to && (end > from || h.starts_at >= from)
        })
        .collect()
    }

    pub fn clock(&self, secs: i64) -> String {
        civil(secs, &self.zone).map_or_else(String::new, |t| self.clock_of(t.time()))
    }

    fn clock_of(&self, t: Time) -> String {
        let form = if self.twelve { "%-I:%M %p" } else { "%H:%M" };
        t.strftime(form).to_string()
    }

    pub fn new_event(&mut self) {
        let hour = |h| self.clock_of(jiff::civil::time(h, 0, 0, 0));
        self.days.editing = Some(Editing {
            date: self.days.day.to_string(),
            from: hour(12),
            to: hour(13),
            ..Editing::default()
        });
        self.ask(Ask::Calendars);
        self.focus = true;
    }

    /// Open the form on an event. A repeat is changed as a whole, so it shows its first time.
    pub fn edit_event(&mut self, kept: Kept, event: &Event) {
        let Some(from) = civil(event.starts_at, &self.zone) else {
            return;
        };
        let to = event.ends_at.and_then(|e| civil(e, &self.zone));
        self.days.editing = Some(Editing {
            was: Some(kept),
            onto: None,
            date: from.date().to_string(),
            from: self.clock_of(from.time()),
            to: to.map_or_else(String::new, |t| self.clock_of(t.time())),
            more_days: to.map_or(0, |t| {
                let apart = from.date().until(t.date());
                apart.map_or(0, |s| i64::from(s.get_days()))
            }),
            event: event.clone(),
            wrong: None,
        });
        self.focus = true;
    }

    pub fn save_event(&mut self) {
        let Some(e) = &self.days.editing else { return };
        match self.typed(e) {
            Ok(event) => {
                let was = e.was;
                let sealed = self.days.seen.as_ref().is_some_and(|c| c.sealed);
                let onto = match &e.onto {
                    Some(id) => Onto::Shared(id.clone()),
                    None if sealed => Onto::Sealed,
                    None => Onto::Own,
                };
                self.ask(Ask::SaveEvent(was, event, onto));
            }
            Err(why) => {
                if let Some(e) = &mut self.days.editing {
                    e.wrong = Some(why.to_string());
                }
            }
        }
    }

    fn typed(&self, e: &Editing) -> Result<Event, &'static str> {
        let date: Date = e
            .date
            .trim()
            .parse()
            .map_err(|_| "Enter the date as year-month-day, such as 2027-01-31.")?;
        let clock = |s: &str| time_of(s).ok_or("Enter a time such as 7:30 PM or 19:30.");
        let at = |d: Date, t| seconds(d.to_datetime(t), &self.zone).ok_or("That time is too far.");
        let from = clock(&e.from)?;
        let mut event = e.event.clone();
        if event.title.trim().is_empty() {
            return Err("The event needs a title.");
        }
        event.starts_at = at(date, from)?;
        event.ends_at = None;
        if !e.to.trim().is_empty() {
            let to = clock(&e.to)?;
            // "10 PM to 1 AM" ends the next day.
            let days = if e.more_days == 0 && to < from {
                1
            } else {
                e.more_days
            };
            let last = date.checked_add(jiff::Span::new().days(days));
            event.ends_at = Some(at(last.map_err(|_| "That date is too far.")?, to)?);
        }
        Ok(event)
    }
}

pub fn shown_name(name: &Option<String>) -> String {
    match name.as_deref() {
        None => "(the name does not open)".to_string(),
        Some("") => "(no name)".to_string(),
        Some(n) => n.to_string(),
    }
}

/// A clock time however people type one: `7 pm`, `7:30PM`, `19:30`, `1930`, `7`.
pub fn time_of(typed: &str) -> Option<Time> {
    let t: String = typed
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .collect();
    let (digits, half) = if let Some(d) = t.strip_suffix("pm").or(t.strip_suffix('p')) {
        (d, Some(12))
    } else if let Some(d) = t.strip_suffix("am").or(t.strip_suffix('a')) {
        (d, Some(0))
    } else {
        (t.as_str(), None)
    };
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h, m),
        Some(_) => return None,
        None if digits.len() > 2 && digits.is_ascii() => digits.split_at(digits.len() - 2),
        None => (digits, "0"),
    };
    let (h, m): (i8, i8) = (h.parse().ok()?, m.parse().ok()?);
    let h = match half {
        Some(add) if (1..=12).contains(&h) => h % 12 + add,
        Some(_) => return None,
        None => h,
    };
    Time::new(h, m, 0, 0).ok()
}
