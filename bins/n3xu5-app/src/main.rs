//! The n3xu5 desktop app (`docs/design/CLIENT-AND-TOOLS.md` step 4). All Rust, and it needs no GPU.
//!
//! Sign in through the system browser, unlock the user data key once, then read files and mail
//! decrypted on this machine. The app is a thin iced shell around [`n3xu5_member`]: every blocking
//! call runs on its own thread, and `update` only changes state, so the screens can be tested
//! without a server or a window.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use iced::futures::channel::oneshot;
use iced::widget::{Space, button, column, row, scrollable, text, text_editor, text_input};
use iced::{Alignment, Element, Length, Task, Theme};

use n3xu5_member::{
    Attachment, Canceller, Endpoints, EventEntry, FileEntry, Keep, MailEntry, Member, MemberError,
    SignIn, Unlocked, open_in_browser, safe_file_name, write_new_file,
};

/// The server's default upload limit (`limits.files.max_upload_bytes`), checked here first to
/// save a wasted upload. An operator may set another; the server's answer is the final word.
const MAX_UPLOAD: u64 = 100 * 1024 * 1024;

/// A blocking call's answer, already worded for a person.
type Routed<T> = std::result::Result<T, String>;

// ── the session, shared with the worker threads ───────────

/// Either signed in with the keys shut, or with them open.
enum Session {
    Locked(Member),
    Open(Box<Unlocked>),
}

/// The one session, held here so a worker thread can borrow it without `update` touching it.
type Slot = Arc<Mutex<Option<Session>>>;

fn slot_lock(slot: &Slot) -> MutexGuard<'_, Option<Session>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A sign-in that has been started but not finished, kept between the two worker threads.
type Pending = Arc<Mutex<Option<SignIn>>>;

fn pending_lock(pending: &Pending) -> MutexGuard<'_, Option<SignIn>> {
    pending
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ── messages and screens ──────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    SignedOut,
    Locked,
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Files,
    Mail,
    Calendar,
    Forum,
}

#[derive(Clone)]
struct HomeData {
    files: Arc<Vec<FileEntry>>,
    mail: Arc<Vec<MailEntry>>,
}

/// One calendar row, with its times already written in this computer's zone.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EventRow {
    id: i64,
    title: String,
    when: String,
    project: String,
    rsvp: Option<String>,
}

/// A message's decrypted body and the attachments that came with it.
#[derive(Clone)]
struct MailView {
    body: String,
    attachments: Arc<Vec<Attachment>>,
}

#[derive(Clone)]
enum Message {
    StartSignIn,
    SignInUrl(Routed<String>),
    CancelSignIn,
    SignedIn(Routed<()>),
    Booted(Routed<Start>),
    Noop,
    SecretChanged(String),
    Unlock,
    Unlocked(Routed<Start>),
    OpenMailPage,
    HomeLoaded(Routed<HomeData>),
    Refresh,
    SelectTab(Tab),
    OpenForum,
    CalendarLoaded(Routed<Vec<EventRow>>),
    Rsvp(i64, String),
    Rsvped(Routed<(i64, String)>),
    SelectFile(i64),
    SavePathChanged(String),
    Save,
    Saved(Routed<String>),
    UploadPathChanged(String),
    Upload,
    Uploaded(Routed<()>),
    SelectMail(i64),
    MailBody(Routed<MailView>),
    SaveAttachment(i64),
    AttachmentSaved(Routed<String>),
    Write,
    ComposeToChanged(String),
    ComposeSubjectChanged(String),
    ComposeEdit(text_editor::Action),
    Send,
    Sent(Routed<bool>),
    Lock,
    Locked(Routed<()>),
    SignOut,
    SignedOut(Routed<()>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    SignedOut,
    SigningIn,
    Locked,
    Unlocking,
    Home,
}

// ── the app ───────────────────────────────────────────────

struct App {
    eps: Endpoints,
    keep: Keep,
    session: Slot,
    pending: Pending,
    canceller: Option<Canceller>,
    cancelling: bool,
    screen: Screen,
    tab: Tab,
    secret: String,
    sign_in_url: String,
    files: Arc<Vec<FileEntry>>,
    mail: Arc<Vec<MailEntry>>,
    events: Arc<Vec<EventRow>>,
    calendar_loaded: bool,
    selected_file: Option<i64>,
    save_path: String,
    upload_path: String,
    selected_mail: Option<i64>,
    mail_body: Option<String>,
    attachments: Arc<Vec<Attachment>>,
    compose_open: bool,
    compose_to: String,
    compose_subject: String,
    compose: text_editor::Content,
    error: Option<String>,
    notice: Option<String>,
    busy: bool,
}

impl App {
    fn new(eps: Endpoints, keep: Keep) -> (App, Task<Message>) {
        let app = App {
            eps: eps.clone(),
            keep: keep.clone(),
            session: Arc::new(Mutex::new(None)),
            pending: Arc::new(Mutex::new(None)),
            canceller: None,
            cancelling: false,
            screen: Screen::SignedOut,
            tab: Tab::Files,
            secret: String::new(),
            sign_in_url: String::new(),
            files: Arc::new(Vec::new()),
            mail: Arc::new(Vec::new()),
            events: Arc::new(Vec::new()),
            calendar_loaded: false,
            selected_file: None,
            save_path: String::new(),
            upload_path: String::new(),
            selected_mail: None,
            mail_body: None,
            attachments: Arc::new(Vec::new()),
            compose_open: false,
            compose_to: String::new(),
            compose_subject: String::new(),
            compose: text_editor::Content::new(),
            error: None,
            notice: None,
            busy: false,
        };
        let task = boot_task(app.session.clone(), eps, keep);
        (app, task)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Noop => Task::none(),
            Message::StartSignIn => {
                // Not while a cancelled sign-in is still winding down.
                if self.busy || self.cancelling {
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                self.sign_in_url.clear();
                self.screen = Screen::SigningIn;
                let (eps, keep, pending) =
                    (self.eps.clone(), self.keep.clone(), self.pending.clone());
                Task::perform(
                    on_thread(move || start_sign_in(&eps, &keep, &pending)),
                    Message::SignInUrl,
                )
            }
            Message::SignInUrl(result) => match result {
                Ok(url) => {
                    let canceller = pending_lock(&self.pending).as_ref().map(SignIn::canceller);
                    let (pending, slot) = (self.pending.clone(), self.session.clone());
                    let finish = Task::perform(
                        on_thread(move || finish_sign_in(&pending, &slot)),
                        Message::SignedIn,
                    );
                    if self.cancelling {
                        // Cancelled before the sign-in had started: end it as soon as it has.
                        let Some(canceller) = canceller else {
                            return finish;
                        };
                        return Task::batch([
                            finish,
                            Task::perform(
                                on_thread(move || canceller.cancel().map_err(|e| e.to_string())),
                                |_| Message::Noop,
                            ),
                        ]);
                    }
                    self.sign_in_url = url;
                    self.canceller = canceller;
                    finish
                }
                Err(error) => {
                    self.busy = false;
                    self.screen = Screen::SignedOut;
                    if !std::mem::take(&mut self.cancelling) {
                        self.error = Some(error);
                    }
                    Task::none()
                }
            },
            Message::CancelSignIn => {
                if self.screen != Screen::SigningIn {
                    return Task::none();
                }
                self.cancelling = true;
                self.busy = false;
                self.error = None;
                self.notice = None;
                self.screen = Screen::SignedOut;
                self.sign_in_url.clear();
                let Some(canceller) = self.canceller.take() else {
                    return Task::none();
                };
                Task::perform(
                    on_thread(move || canceller.cancel().map_err(|e| e.to_string())),
                    |_| Message::Noop,
                )
            }
            Message::SignedIn(result) => {
                self.busy = false;
                self.canceller = None;
                if self.cancelling {
                    self.cancelling = false;
                    self.screen = Screen::SignedOut;
                    self.sign_in_url.clear();
                    self.error = None;
                    return Task::none();
                }
                match result {
                    Ok(()) => {
                        self.screen = Screen::Locked;
                        self.secret.clear();
                        self.error = None;
                        Task::none()
                    }
                    Err(error) => {
                        self.screen = Screen::SignedOut;
                        self.error = Some(error);
                        Task::none()
                    }
                }
            }
            Message::Booted(result) => match result {
                Ok(Start::SignedOut) => {
                    self.screen = Screen::SignedOut;
                    Task::none()
                }
                Ok(Start::Locked) => {
                    self.screen = Screen::Locked;
                    Task::none()
                }
                Ok(Start::Home) => {
                    self.screen = Screen::Home;
                    self.busy = true;
                    home_task(self.session.clone())
                }
                Err(error) => {
                    self.screen = Screen::SignedOut;
                    self.error = Some(error);
                    Task::none()
                }
            },
            Message::SecretChanged(typed) => {
                self.secret = typed;
                Task::none()
            }
            Message::Unlock => {
                if self.busy {
                    return Task::none();
                }
                if self.secret.is_empty() {
                    self.error = Some("type your password or recovery phrase".to_string());
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                self.screen = Screen::Unlocking;
                let typed = std::mem::take(&mut self.secret);
                let slot = self.session.clone();
                Task::perform(
                    on_thread(move || unlock_now(&slot, &typed)),
                    Message::Unlocked,
                )
            }
            Message::OpenMailPage => {
                let url = format!("{}/mail", self.eps.site);
                Task::perform(
                    on_thread(move || open_in_browser(&url).map_err(|e| e.to_string())),
                    |_| Message::Noop,
                )
            }
            Message::Unlocked(result) => {
                self.busy = false;
                match result {
                    Ok(Start::SignedOut) => {
                        self.screen = Screen::SignedOut;
                        self.error = Some(MemberError::SignedOut.to_string());
                        Task::none()
                    }
                    Ok(_) => {
                        self.screen = Screen::Home;
                        self.busy = true;
                        self.error = None;
                        home_task(self.session.clone())
                    }
                    Err(error) => {
                        self.screen = Screen::Locked;
                        self.secret.clear();
                        self.error = Some(error);
                        Task::none()
                    }
                }
            }
            Message::HomeLoaded(result) => {
                self.busy = false;
                match result {
                    Ok(data) => {
                        self.files = data.files;
                        self.mail = data.mail;
                        self.screen = Screen::Home;
                        self.error = None;
                    }
                    Err(error) => {
                        self.error = Some(error);
                    }
                }
                Task::none()
            }
            Message::Refresh => {
                if self.busy || self.tab == Tab::Forum {
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                match self.tab {
                    Tab::Calendar => calendar_task(self.session.clone()),
                    Tab::Files | Tab::Mail => home_task(self.session.clone()),
                    Tab::Forum => Task::none(),
                }
            }
            Message::SelectTab(tab) => {
                self.tab = tab;
                if tab == Tab::Calendar && !self.calendar_loaded && !self.busy {
                    self.busy = true;
                    self.error = None;
                    self.notice = None;
                    return calendar_task(self.session.clone());
                }
                Task::none()
            }
            Message::OpenForum => {
                let eps = self.eps.clone();
                Task::perform(on_thread(move || open_forum(&eps)), |_| Message::Noop)
            }
            Message::CalendarLoaded(result) => {
                self.busy = false;
                match result {
                    Ok(events) => {
                        let previous = &self.events;
                        self.events = Arc::new(
                            events
                                .into_iter()
                                .map(|mut event| {
                                    if event.rsvp.is_none()
                                        && let Some(old) =
                                            previous.iter().find(|old| old.id == event.id)
                                    {
                                        event.rsvp = old.rsvp.clone();
                                    }
                                    event
                                })
                                .collect(),
                        );
                        self.calendar_loaded = true;
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error),
                }
                Task::none()
            }
            Message::Rsvp(id, stance) => {
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(
                    on_thread(move || rsvp_now(&slot, id, &stance)),
                    Message::Rsvped,
                )
            }
            Message::Rsvped(result) => {
                self.busy = false;
                match result {
                    Ok((id, stance)) => {
                        if let Some(event) = Arc::make_mut(&mut self.events)
                            .iter_mut()
                            .find(|e| e.id == id)
                        {
                            event.rsvp = Some(stance);
                        }
                        self.notice = Some("saved".to_string());
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error),
                }
                Task::none()
            }
            Message::SelectFile(id) => {
                self.selected_file = Some(id);
                self.notice = None;
                Task::none()
            }
            Message::SavePathChanged(path) => {
                self.save_path = path;
                Task::none()
            }
            Message::Save => {
                if self.busy {
                    return Task::none();
                }
                let Some(id) = self.selected_file else {
                    self.error = Some("choose a file first".to_string());
                    return Task::none();
                };
                let path = self.save_path.trim().to_string();
                if path.is_empty() {
                    self.error = Some("type where to save it".to_string());
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(
                    on_thread(move || save_now(&slot, id, &path)),
                    Message::Saved,
                )
            }
            Message::Saved(result) => {
                self.busy = false;
                match result {
                    Ok(path) => {
                        self.notice = Some(format!("saved to {path}"));
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error),
                }
                Task::none()
            }
            Message::UploadPathChanged(path) => {
                self.upload_path = path;
                Task::none()
            }
            Message::Upload => {
                if self.busy {
                    return Task::none();
                }
                let path = self.upload_path.trim().to_string();
                if path.is_empty() {
                    self.error = Some("type the file to upload".to_string());
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(
                    on_thread(move || upload_now(&slot, &path)),
                    Message::Uploaded,
                )
            }
            Message::Uploaded(result) => match result {
                Ok(()) => {
                    self.notice = Some("uploaded".to_string());
                    self.error = None;
                    self.busy = true;
                    home_task(self.session.clone())
                }
                Err(error) => {
                    self.busy = false;
                    self.error = Some(error);
                    Task::none()
                }
            },
            Message::SelectMail(id) => {
                if self.busy {
                    return Task::none();
                }
                self.selected_mail = Some(id);
                self.mail_body = None;
                self.attachments = Arc::new(Vec::new());
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(on_thread(move || read_mail(&slot, id)), Message::MailBody)
            }
            Message::MailBody(result) => {
                self.busy = false;
                match result {
                    Ok(view) => {
                        self.mail_body = Some(view.body);
                        self.attachments = view.attachments;
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error),
                }
                Task::none()
            }
            Message::SaveAttachment(id) => {
                if self.busy {
                    return Task::none();
                }
                let Some(att) = self.attachments.iter().find(|a| a.id == id).cloned() else {
                    self.error = Some("choose an attachment first".to_string());
                    return Task::none();
                };
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(
                    on_thread(move || save_attachment_now(&slot, &att)),
                    Message::AttachmentSaved,
                )
            }
            Message::AttachmentSaved(result) => {
                self.busy = false;
                match result {
                    Ok(path) => {
                        self.notice = Some(format!("saved to {path}"));
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error),
                }
                Task::none()
            }
            Message::Write => {
                self.compose_open = !self.compose_open;
                self.error = None;
                self.notice = None;
                Task::none()
            }
            Message::ComposeToChanged(to) => {
                self.compose_to = to;
                Task::none()
            }
            Message::ComposeSubjectChanged(subject) => {
                self.compose_subject = subject;
                Task::none()
            }
            Message::ComposeEdit(action) => {
                self.compose.perform(action);
                Task::none()
            }
            Message::Send => {
                if self.busy {
                    return Task::none();
                }
                let to = self.compose_to.trim().to_string();
                if to.is_empty() {
                    self.error = Some("type who to send it to".to_string());
                    return Task::none();
                }
                let body = self.compose.text();
                if body.trim().is_empty() {
                    self.error = Some("type a message".to_string());
                    return Task::none();
                }
                let subject = self.compose_subject.trim().to_string();
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(
                    on_thread(move || send_now(&slot, &to, &subject, &body)),
                    Message::Sent,
                )
            }
            Message::Sent(result) => {
                self.busy = false;
                match result {
                    Ok(encrypted) => {
                        self.notice = Some(if encrypted {
                            "sent, encrypted".to_string()
                        } else {
                            "sent, not encrypted".to_string()
                        });
                        self.error = None;
                        self.compose = text_editor::Content::new();
                        self.compose_to.clear();
                        self.compose_subject.clear();
                        self.compose_open = false;
                    }
                    Err(error) => self.error = Some(error),
                }
                Task::none()
            }
            Message::Lock => {
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(on_thread(move || lock_now(&slot)), Message::Locked)
            }
            Message::Locked(result) => {
                self.busy = false;
                self.screen = Screen::Locked;
                self.secret.clear();
                self.forget_lists();
                if let Err(error) = result {
                    self.error = Some(error);
                }
                Task::none()
            }
            Message::SignOut => {
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(on_thread(move || sign_out_now(&slot)), Message::SignedOut)
            }
            Message::SignedOut(result) => {
                self.busy = false;
                self.screen = Screen::SignedOut;
                self.secret.clear();
                self.sign_in_url.clear();
                self.forget_lists();
                if let Err(error) = result {
                    self.error = Some(error);
                }
                Task::none()
            }
        }
    }

    fn forget_lists(&mut self) {
        self.files = Arc::new(Vec::new());
        self.mail = Arc::new(Vec::new());
        self.events = Arc::new(Vec::new());
        self.calendar_loaded = false;
        self.selected_file = None;
        self.selected_mail = None;
        self.mail_body = None;
        self.attachments = Arc::new(Vec::new());
    }

    // ── view ─────────────────────────────────────────────

    fn view(&self) -> Element<'_, Message> {
        let mut layout = column![text("n3xu5").size(28)]
            .spacing(12)
            .padding(24)
            .width(Length::Fill)
            .height(Length::Fill);

        if let Some(error) = &self.error {
            layout =
                layout.push(text(error.as_str()).color(iced::Color::from_rgb(1.0, 0.55, 0.55)));
        }
        if let Some(notice) = &self.notice {
            layout = layout.push(text(notice.as_str()));
        }

        let screen: Element<'_, Message> = match self.screen {
            Screen::SignedOut => self.view_signed_out(),
            Screen::SigningIn => self.view_signing_in(),
            Screen::Locked | Screen::Unlocking => self.view_locked(),
            Screen::Home => self.view_home(),
        };
        layout.push(screen).into()
    }

    fn view_signed_out(&self) -> Element<'_, Message> {
        column![
            text("Sign in to read your files and mail on this machine."),
            button("Sign in").on_press(Message::StartSignIn),
        ]
        .spacing(12)
        .into()
    }

    fn view_signing_in(&self) -> Element<'_, Message> {
        if self.sign_in_url.is_empty() {
            return column![
                text("Opening your browser…"),
                text("If nothing opens, wait a moment."),
                button("Cancel").on_press(Message::CancelSignIn),
            ]
            .spacing(12)
            .into();
        }
        column![
            text("A browser window should open. If it didn't, open this address:"),
            text_input("sign-in address", &self.sign_in_url)
                .on_input(|_| Message::Noop)
                .width(Length::Fill),
            text("Waiting for the browser to come back…"),
            button("Cancel").on_press(Message::CancelSignIn),
        ]
        .spacing(12)
        .into()
    }

    fn view_locked(&self) -> Element<'_, Message> {
        if self.screen == Screen::Unlocking {
            return column![text("Locked"), text("unlocking…")]
                .spacing(8)
                .into();
        }
        column![
            text("Locked"),
            text("Enter your password or recovery phrase to unlock your files and mail."),
            text("Password or recovery phrase"),
            text_input("password or recovery phrase", &self.secret)
                .secure(true)
                .on_input(Message::SecretChanged)
                .on_submit(Message::Unlock),
            button("Unlock").on_press(Message::Unlock),
            Space::new().height(Length::Fixed(16.0)),
            row![
                button("Open my mail in the browser").on_press(Message::OpenMailPage),
                button("Sign out").on_press(Message::SignOut),
            ]
            .spacing(8),
        ]
        .spacing(8)
        .into()
    }

    fn view_home(&self) -> Element<'_, Message> {
        let header = row![
            text("n3xu5").size(22),
            Space::new().width(Length::Fill),
            button("Lock").on_press(Message::Lock),
            button("Sign out").on_press(Message::SignOut),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let tabs = row![
            self.tab_button("Files", Tab::Files),
            self.tab_button("Mail", Tab::Mail),
            self.tab_button("Calendar", Tab::Calendar),
            self.tab_button("Forum", Tab::Forum),
            button("Refresh").on_press(Message::Refresh),
        ]
        .spacing(8);

        let content = match self.tab {
            Tab::Files => self.view_files(),
            Tab::Mail => self.view_mail(),
            Tab::Calendar => self.view_calendar(),
            Tab::Forum => self.view_forum(),
        };

        column![header, tabs, content]
            .spacing(12)
            .height(Length::Fill)
            .into()
    }

    fn tab_button(&self, label: &str, tab: Tab) -> Element<'_, Message> {
        let shown = if self.tab == tab {
            format!("• {label}")
        } else {
            label.to_string()
        };
        button(text(shown)).on_press(Message::SelectTab(tab)).into()
    }

    fn view_files(&self) -> Element<'_, Message> {
        let mut list = column![].spacing(4);
        if self.files.is_empty() {
            list = list.push(text("No files yet."));
        } else {
            for file in self.files.iter() {
                let name = file
                    .name
                    .clone()
                    .unwrap_or_else(|| "(unreadable)".to_string());
                let marker = if self.selected_file == Some(file.id) {
                    "* "
                } else {
                    "  "
                };
                let label = format!("{marker}{name} — {} bytes", file.size);
                list = list.push(
                    button(text(label))
                        .on_press(Message::SelectFile(file.id))
                        .width(Length::Fill),
                );
            }
        }

        let save = row![
            text("Save to:"),
            text_input("a path on this computer", &self.save_path)
                .on_input(Message::SavePathChanged)
                .width(Length::Fill),
            button("Save").on_press(Message::Save),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let upload = row![
            text("Upload:"),
            text_input("a file on this computer", &self.upload_path)
                .on_input(Message::UploadPathChanged)
                .width(Length::Fill),
            button("Upload").on_press(Message::Upload),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        column![
            text("Files"),
            scrollable(list).height(Length::Fill),
            save,
            upload,
        ]
        .spacing(12)
        .height(Length::Fill)
        .into()
    }

    fn view_mail(&self) -> Element<'_, Message> {
        let mut list = column![].spacing(4);
        if self.mail.is_empty() {
            list = list.push(text("No mail yet."));
        } else {
            for entry in self.mail.iter() {
                let marker = if self.selected_mail == Some(entry.id) {
                    "* "
                } else {
                    "  "
                };
                let label = format!("{marker}message {} — {} bytes", entry.id, entry.size);
                list = list.push(
                    button(text(label))
                        .on_press(Message::SelectMail(entry.id))
                        .width(Length::Fill),
                );
            }
        }

        let body: Element<'_, Message> = match &self.mail_body {
            Some(decrypted) => scrollable(text(decrypted.as_str()).width(Length::Fill))
                .height(Length::Fill)
                .into(),
            None => text("Select a message to read it.").into(),
        };

        let mut layout = column![
            row![
                text("Mail"),
                Space::new().width(Length::Fill),
                button("Write").on_press(Message::Write),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            scrollable(list).height(Length::Fixed(160.0)),
            body,
        ]
        .spacing(12)
        .height(Length::Fill);

        if !self.attachments.is_empty() {
            let mut saves = row![text("Attachments:")]
                .spacing(8)
                .align_y(Alignment::Center);
            for att in self.attachments.iter() {
                let kb = (att.size + 1023) / 1024;
                let label = format!("save {} ({} KB)", att.name, kb);
                saves = saves.push(button(text(label)).on_press(Message::SaveAttachment(att.id)));
            }
            layout = layout.push(saves);
        }

        if self.compose_open {
            layout = layout.push(
                column![
                    row![
                        text("To:"),
                        text_input("someone@example.net", &self.compose_to)
                            .on_input(Message::ComposeToChanged)
                            .width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    row![
                        text("Subject:"),
                        text_input("subject", &self.compose_subject)
                            .on_input(Message::ComposeSubjectChanged)
                            .width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text_editor(&self.compose)
                        .placeholder("your message")
                        .on_action(Message::ComposeEdit)
                        .height(Length::Fixed(140.0)),
                    button("Send").on_press(Message::Send),
                ]
                .spacing(8),
            );
        }

        layout.into()
    }

    fn view_calendar(&self) -> Element<'_, Message> {
        let mut list = column![].spacing(6);
        if self.events.is_empty() {
            list = list.push(text(if self.calendar_loaded {
                "No events coming up."
            } else {
                "Loading events…"
            }));
        } else {
            for event in self.events.iter() {
                let answered = match event.rsvp.as_deref() {
                    Some("going") => "your answer: going",
                    Some("maybe") => "your answer: maybe",
                    Some("no") => "your answer: no",
                    _ => "no answer yet",
                };
                let mut actions = row![].spacing(4).align_y(Alignment::Center);
                for stance in ["going", "maybe", "no"] {
                    actions = actions.push(
                        button(text(stance)).on_press(Message::Rsvp(event.id, stance.to_string())),
                    );
                }
                list = list.push(
                    row![
                        text(event.when.as_str()).width(Length::Fixed(170.0)),
                        text(event.title.as_str()).width(Length::Fill),
                        text(event.project.as_str()).width(Length::Fixed(120.0)),
                        text(answered).width(Length::Fixed(140.0)),
                        actions,
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
        }

        column![text("Calendar"), scrollable(list).height(Length::Fill)]
            .spacing(12)
            .height(Length::Fill)
            .into()
    }

    fn view_forum(&self) -> Element<'_, Message> {
        column![
            text("Forum"),
            text("The forum opens in your browser."),
            button("Open the forum").on_press(Message::OpenForum),
        ]
        .spacing(12)
        .into()
    }
}

// ── blocking work, always on its own thread ───────────────

/// Run `work` on a fresh thread and hand back its answer. The thread is started when the task is
/// polled, never while `update` runs, which is what keeps `update` free of IO.
async fn on_thread<T, F>(work: F) -> Routed<T>
where
    T: Send + 'static,
    F: FnOnce() -> Routed<T> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    match receiver.await {
        Ok(result) => result,
        Err(_) => Err("the background task stopped".to_string()),
    }
}

fn boot_task(slot: Slot, eps: Endpoints, keep: Keep) -> Task<Message> {
    Task::perform(
        on_thread(move || {
            let Some(member) = Member::load(&eps, keep).map_err(|e| e.to_string())? else {
                return Ok(Start::SignedOut);
            };
            match member.remembered() {
                Ok(Some(open)) => {
                    *slot_lock(&slot) = Some(Session::Open(Box::new(open)));
                    Ok(Start::Home)
                }
                Err(MemberError::SignedOut) => Ok(Start::SignedOut),
                // With no connection, or an unlock that no longer opens: the password is the way on.
                Ok(None) | Err(_) => {
                    *slot_lock(&slot) = Some(Session::Locked(member));
                    Ok(Start::Locked)
                }
            }
        }),
        Message::Booted,
    )
}

fn start_sign_in(eps: &Endpoints, keep: &Keep, pending: &Pending) -> Routed<String> {
    let sign_in = SignIn::start(eps, keep.clone()).map_err(|e| e.to_string())?;
    let url = sign_in.url().to_string();
    // Best-effort: there may be no browser, and the URL is shown in the window anyway.
    let _ = open_in_browser(&url);
    *pending_lock(pending) = Some(sign_in);
    Ok(url)
}

fn finish_sign_in(pending: &Pending, slot: &Slot) -> Routed<()> {
    let sign_in = pending_lock(pending)
        .take()
        .ok_or_else(|| "the sign-in was lost".to_string())?;
    let member = sign_in.finish().map_err(|e| e.to_string())?;
    *slot_lock(slot) = Some(Session::Locked(member));
    Ok(())
}

/// The forum lives one label under the co-op site (`docs/design/CLIENT-AND-TOOLS.md` §4).
fn forum_url(eps: &Endpoints) -> String {
    let host = eps
        .site
        .strip_prefix("https://")
        .or_else(|| eps.site.strip_prefix("http://"))
        .unwrap_or(&eps.site);
    format!("https://forum.{host}")
}

fn open_forum(eps: &Endpoints) -> Routed<()> {
    let url = forum_url(eps);
    // Best-effort, exactly like the sign-in page: there may be no browser.
    let _ = open_in_browser(&url);
    Ok(())
}

/// Open the keys, or learn that the session is over and only a sign-in helps.
fn unlock_now(slot: &Slot, typed: &str) -> Routed<Start> {
    let mut guard = slot_lock(slot);
    let Some(Session::Locked(member)) = guard.as_ref() else {
        return Err("not signed in".to_string());
    };
    match member.unlock(typed) {
        Ok(open) => {
            *guard = Some(Session::Open(Box::new(open)));
            Ok(Start::Home)
        }
        Err(MemberError::SignedOut) => {
            *guard = None;
            Ok(Start::SignedOut)
        }
        Err(error) => Err(error.to_string()),
    }
}

fn home_task(slot: Slot) -> Task<Message> {
    Task::perform(
        on_thread(move || {
            let guard = slot_lock(&slot);
            let Some(Session::Open(open)) = guard.as_ref() else {
                return Err("the keys aren't open".to_string());
            };
            let files = open.files().map_err(|e| e.to_string())?;
            let mail = open.mail().map_err(|e| e.to_string())?;
            Ok(HomeData {
                files: Arc::new(files),
                mail: Arc::new(mail),
            })
        }),
        Message::HomeLoaded,
    )
}

fn calendar_task(slot: Slot) -> Task<Message> {
    Task::perform(
        on_thread(move || calendar_now(&slot)),
        Message::CalendarLoaded,
    )
}

fn calendar_now(slot: &Slot) -> Routed<Vec<EventRow>> {
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    let events = open.events().map_err(|e| e.to_string())?;
    Ok(events.into_iter().map(event_row).collect())
}

fn rsvp_now(slot: &Slot, id: i64, stance: &str) -> Routed<(i64, String)> {
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    open.rsvp(id, stance).map_err(|e| e.to_string())?;
    Ok((id, stance.to_string()))
}

/// Write an event as one row, with its times in this computer's zone.
fn event_row(event: EventEntry) -> EventRow {
    let when = match event.ends_at {
        Some(end) if end > event.starts_at => {
            format!("{} – {}", local_when(event.starts_at), local_when(end))
        }
        _ => local_when(event.starts_at),
    };
    EventRow {
        id: event.id,
        title: event.title,
        when,
        project: event.project,
        rsvp: event.my_rsvp,
    }
}

/// Epoch seconds in the computer's own zone. Falls back to the raw seconds if `date` can't help.
fn local_when(secs: i64) -> String {
    match std::process::Command::new("date")
        .arg("-d")
        .arg(format!("@{secs}"))
        .arg("+%Y-%m-%d %H:%M")
        .output()
    {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => format!("{secs}"),
    }
}

fn save_now(slot: &Slot, id: i64, path: &str) -> Routed<String> {
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    let bytes = open.file(id).map_err(|e| e.to_string())?;
    write_new(Path::new(path), &bytes)
        .map_err(|e| format!("refusing to overwrite {path}, or can't write it: {e}"))?;
    Ok(path.to_string())
}

fn read_mail(slot: &Slot, id: i64) -> Routed<MailView> {
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    let body = open.message(id).map_err(|e| e.to_string())?;
    // A message is still worth reading when its attachment list can't be fetched.
    let attachments = open.attachments(id).unwrap_or_default();
    Ok(MailView {
        body,
        attachments: Arc::new(attachments),
    })
}

fn save_attachment_now(slot: &Slot, att: &Attachment) -> Routed<String> {
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    let bytes = open.attachment(att.id).map_err(|e| e.to_string())?;
    let dir = downloads_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    let path =
        write_new_file(&dir, &safe_file_name(&att.name), &bytes).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

fn downloads_dir() -> PathBuf {
    match std::env::var_os("HOME") {
        Some(home) if !home.is_empty() => PathBuf::from(home).join("Downloads"),
        _ => PathBuf::from("Downloads"),
    }
}

fn upload_now(slot: &Slot, path: &str) -> Routed<()> {
    let path = Path::new(path);
    let meta =
        std::fs::metadata(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} isn't a file", path.display()));
    }
    if meta.len() > MAX_UPLOAD {
        return Err(format!("{} is over 100 MB", path.display()));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{} has no file name", path.display()))?;
    let bytes = std::fs::read(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    open.upload(name, &bytes).map_err(|e| e.to_string())?;
    Ok(())
}

fn send_now(slot: &Slot, to: &str, subject: &str, body: &str) -> Routed<bool> {
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    let report = open
        .member()
        .send_mail(to, subject, body)
        .map_err(|e| e.to_string())?;
    Ok(report.encrypted)
}

fn lock_now(slot: &Slot) -> Routed<()> {
    let mut guard = slot_lock(slot);
    let Some(session) = guard.take() else {
        return Err("not signed in".to_string());
    };
    match session {
        Session::Open(open) => {
            let result = open.member().lock();
            *guard = Some(Session::Locked(open.member().clone()));
            result.map_err(|e| e.to_string())
        }
        Session::Locked(member) => {
            *guard = Some(Session::Locked(member));
            Ok(())
        }
    }
}

fn sign_out_now(slot: &Slot) -> Routed<()> {
    let session = slot_lock(slot).take();
    let Some(session) = session else {
        return Ok(());
    };
    match session {
        Session::Open(open) => open.member().sign_out(),
        Session::Locked(member) => member.sign_out(),
    }
    .map_err(|e| e.to_string())
}

/// A new file only this user can read. Never replaces one, even in a race.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)
}

fn main() -> iced::Result {
    let site = std::env::var("N3XU5_SITE").unwrap_or_else(|_| "n3xu5.art".to_string());
    let idp = std::env::var("N3XU5_IDP").unwrap_or_else(|_| "sso.n3xu5.art".to_string());
    let eps = Endpoints::new(&site, &idp);
    let keep = Keep::for_site(&eps.site);

    iced::application(
        move || App::new(eps.clone(), keep.clone()),
        App::update,
        App::view,
    )
    .title("n3xu5")
    .theme(Theme::Dark)
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        App::new(
            Endpoints::new("example.test", "idp.test"),
            Keep::for_site("example.test"),
        )
        .0
    }

    fn files() -> Arc<Vec<FileEntry>> {
        Arc::new(vec![FileEntry {
            id: 7,
            size: 12,
            name: Some("notes.txt".to_string()),
        }])
    }

    #[test]
    fn it_starts_signed_out() {
        let app = test_app();
        assert_eq!(app.screen, Screen::SignedOut);
        assert!(!app.busy);
    }

    #[test]
    fn signing_in_shows_the_signing_in_screen() {
        let mut app = test_app();
        let _ = app.update(Message::StartSignIn);
        assert_eq!(app.screen, Screen::SigningIn);
        assert!(app.busy);
    }

    #[test]
    fn a_failed_sign_in_returns_to_signed_out() {
        let mut app = test_app();
        let _ = app.update(Message::StartSignIn);
        let _ = app.update(Message::SignInUrl(Err("no browser".to_string())));
        assert_eq!(app.screen, Screen::SignedOut);
        assert!(!app.busy);
        assert_eq!(app.error.as_deref(), Some("no browser"));
    }

    #[test]
    fn a_finished_sign_in_asks_to_unlock() {
        let mut app = test_app();
        let _ = app.update(Message::SignedIn(Err("nope".to_string())));
        assert_eq!(app.screen, Screen::SignedOut);

        let _ = app.update(Message::StartSignIn);
        let _ = app.update(Message::SignInUrl(Err("nope".to_string())));
        let _ = app.update(Message::SignedIn(Ok(())));
        assert_eq!(app.screen, Screen::Locked);
        assert!(!app.busy);
        assert!(app.error.is_none());
    }

    #[test]
    fn booting_a_locked_session_shows_the_lock_screen() {
        let mut app = test_app();
        let _ = app.update(Message::Booted(Ok(Start::Locked)));
        assert_eq!(app.screen, Screen::Locked);
    }

    #[test]
    fn booting_an_open_session_goes_home_and_loads() {
        let mut app = test_app();
        let _ = app.update(Message::Booted(Ok(Start::Home)));
        assert_eq!(app.screen, Screen::Home);
        assert!(app.busy);
    }

    #[test]
    fn a_failed_boot_returns_to_signed_out() {
        let mut app = test_app();
        let _ = app.update(Message::Booted(Err("trouble".to_string())));
        assert_eq!(app.screen, Screen::SignedOut);
        assert_eq!(app.error.as_deref(), Some("trouble"));
    }

    #[test]
    fn unlocking_needs_a_secret() {
        let mut app = test_app();
        let _ = app.update(Message::Booted(Ok(Start::Locked)));
        let _ = app.update(Message::Unlock);
        assert_eq!(app.screen, Screen::Locked);
        assert_eq!(
            app.error.as_deref(),
            Some("type your password or recovery phrase")
        );
        assert!(!app.busy);
    }

    #[test]
    fn unlock_clears_the_secret_as_soon_as_it_is_used() {
        let mut app = test_app();
        let _ = app.update(Message::Booted(Ok(Start::Locked)));
        let _ = app.update(Message::SecretChanged("correct horse".to_string()));
        let _ = app.update(Message::Unlock);
        assert_eq!(app.screen, Screen::Unlocking);
        assert!(app.secret.is_empty());
        assert!(app.busy);
    }

    #[test]
    fn a_failed_unlock_stays_locked_and_shows_the_error() {
        let mut app = test_app();
        let _ = app.update(Message::Booted(Ok(Start::Locked)));
        let _ = app.update(Message::SecretChanged("wrong".to_string()));
        let _ = app.update(Message::Unlock);
        let _ = app.update(Message::Unlocked(Err("that didn't open it".to_string())));
        assert_eq!(app.screen, Screen::Locked);
        assert_eq!(app.error.as_deref(), Some("that didn't open it"));
        assert!(app.secret.is_empty());
        assert!(!app.busy);
    }

    #[test]
    fn unlocking_after_the_session_ended_goes_back_to_sign_in() {
        let mut app = test_app();
        app.screen = Screen::Unlocking;
        let _ = app.update(Message::Unlocked(Ok(Start::SignedOut)));
        assert_eq!(app.screen, Screen::SignedOut);
        assert!(app.error.as_deref().unwrap().contains("Sign in again"));
        assert!(!app.busy);
    }

    #[test]
    fn a_good_unlock_goes_home() {
        let mut app = test_app();
        let _ = app.update(Message::Unlocked(Ok(Start::Home)));
        assert_eq!(app.screen, Screen::Home);
        assert!(app.busy);
    }

    #[test]
    fn home_loaded_fills_the_lists() {
        let mut app = test_app();
        let data = HomeData {
            files: files(),
            mail: Arc::new(vec![MailEntry { id: 3, size: 40 }]),
        };
        let _ = app.update(Message::HomeLoaded(Ok(data)));
        assert_eq!(app.screen, Screen::Home);
        assert!(!app.busy);
        assert_eq!(app.files.len(), 1);
        assert_eq!(app.mail.len(), 1);
    }

    #[test]
    fn a_failed_load_shows_the_error() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::HomeLoaded(Err("can't reach it".to_string())));
        assert_eq!(app.error.as_deref(), Some("can't reach it"));
        assert!(!app.busy);
    }

    #[test]
    fn selecting_a_file_marks_it() {
        let mut app = test_app();
        let _ = app.update(Message::SelectFile(7));
        assert_eq!(app.selected_file, Some(7));
    }

    #[test]
    fn save_needs_a_file_and_a_path() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Save);
        assert_eq!(app.error.as_deref(), Some("choose a file first"));

        let _ = app.update(Message::SelectFile(7));
        let _ = app.update(Message::Save);
        assert_eq!(app.error.as_deref(), Some("type where to save it"));
        assert!(!app.busy);
    }

    #[test]
    fn a_save_is_reported() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Saved(Ok("/tmp/notes.txt".to_string())));
        assert_eq!(app.notice.as_deref(), Some("saved to /tmp/notes.txt"));
        assert!(!app.busy);
        assert!(app.error.is_none());
    }

    #[test]
    fn tabs_switch() {
        let mut app = test_app();
        assert_eq!(app.tab, Tab::Files);
        let _ = app.update(Message::SelectTab(Tab::Mail));
        assert_eq!(app.tab, Tab::Mail);
    }

    #[test]
    fn the_forum_tab_is_a_plain_page() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::SelectTab(Tab::Forum));
        assert_eq!(app.tab, Tab::Forum);
        assert!(!app.busy);
        assert!(app.error.is_none());
    }

    #[test]
    fn the_forum_sits_under_the_site() {
        let bare = Endpoints::new("n3xu5.art", "sso.n3xu5.art");
        assert_eq!(forum_url(&bare), "https://forum.n3xu5.art");
        let full = Endpoints::new("https://n3xu5.art", "sso.n3xu5.art");
        assert_eq!(forum_url(&full), "https://forum.n3xu5.art");
    }

    #[test]
    fn selecting_mail_asks_for_the_body() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::SelectMail(3));
        assert_eq!(app.selected_mail, Some(3));
        assert!(app.busy);
        let _ = app.update(Message::MailBody(Ok(MailView {
            body: "hello mail".to_string(),
            attachments: Arc::new(Vec::new()),
        })));
        assert_eq!(app.mail_body.as_deref(), Some("hello mail"));
        assert!(app.attachments.is_empty());
        assert!(!app.busy);
    }

    #[test]
    fn a_failed_body_shows_the_error() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::SelectMail(3));
        let _ = app.update(Message::MailBody(Err("it won't decrypt".to_string())));
        assert_eq!(app.error.as_deref(), Some("it won't decrypt"));
        assert!(app.mail_body.is_none());
    }

    #[test]
    fn a_message_with_attachments_lists_them() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::MailBody(Ok(MailView {
            body: "see attached".to_string(),
            attachments: Arc::new(vec![Attachment {
                id: 9,
                name: "notes.txt".to_string(),
                kind: "text/plain".to_string(),
                size: 2048,
            }]),
        })));
        assert_eq!(app.attachments.len(), 1);
        assert_eq!(app.attachments[0].name, "notes.txt");
    }

    #[test]
    fn saving_an_attachment_needs_one_to_be_listed() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::SaveAttachment(9));
        assert_eq!(app.error.as_deref(), Some("choose an attachment first"));
        assert!(!app.busy);
    }

    #[test]
    fn saving_an_attachment_starts_a_background_task() {
        let mut app = test_app();
        app.screen = Screen::Home;
        app.attachments = Arc::new(vec![Attachment {
            id: 9,
            name: "notes.txt".to_string(),
            kind: String::new(),
            size: 10,
        }]);
        let _ = app.update(Message::SaveAttachment(9));
        assert!(app.busy);
    }

    #[test]
    fn a_saved_attachment_is_reported() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::AttachmentSaved(Ok(
            "/home/me/Downloads/notes.txt".to_string()
        )));
        assert_eq!(
            app.notice.as_deref(),
            Some("saved to /home/me/Downloads/notes.txt")
        );
        assert!(app.error.is_none());
        assert!(!app.busy);
    }

    #[test]
    fn a_failed_attachment_save_shows_the_error() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::AttachmentSaved(Err(
            "that attachment doesn't decrypt".to_string(),
        )));
        assert_eq!(
            app.error.as_deref(),
            Some("that attachment doesn't decrypt")
        );
        assert!(!app.busy);
    }

    #[test]
    fn locking_goes_back_to_the_lock_screen_and_forgets_the_lists() {
        let mut app = test_app();
        app.screen = Screen::Home;
        app.files = files();
        app.selected_file = Some(7);
        let _ = app.update(Message::Locked(Ok(())));
        assert_eq!(app.screen, Screen::Locked);
        assert!(app.files.is_empty());
        assert!(app.selected_file.is_none());
        assert!(!app.busy);
    }

    #[test]
    fn signing_out_goes_to_signed_out() {
        let mut app = test_app();
        app.screen = Screen::Home;
        app.mail = Arc::new(vec![MailEntry { id: 3, size: 40 }]);
        let _ = app.update(Message::SignedOut(Ok(())));
        assert_eq!(app.screen, Screen::SignedOut);
        assert!(app.mail.is_empty());
        assert!(!app.busy);
    }

    #[test]
    fn noop_changes_nothing() {
        let mut app = test_app();
        let _ = app.update(Message::Noop);
        assert_eq!(app.screen, Screen::SignedOut);
        assert!(!app.busy);
    }

    #[test]
    fn cancel_returns_to_signed_out_without_an_error() {
        let mut app = test_app();
        let _ = app.update(Message::StartSignIn);
        let _ = app.update(Message::SignInUrl(Ok(
            "http://idp.test/authorize".to_string()
        )));
        let _ = app.update(Message::CancelSignIn);
        assert_eq!(app.screen, Screen::SignedOut);
        assert!(!app.busy);
        assert!(app.error.is_none());
        // The worker thread reports a cancelled sign-in; it stays signed out, quietly.
        let _ = app.update(Message::SignedIn(Err("sign-in cancelled".to_string())));
        assert_eq!(app.screen, Screen::SignedOut);
        assert!(app.error.is_none());
    }

    #[test]
    fn upload_needs_a_path() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Upload);
        assert_eq!(app.error.as_deref(), Some("type the file to upload"));
        assert!(!app.busy);

        let _ = app.update(Message::UploadPathChanged("/tmp/notes.txt".to_string()));
        let _ = app.update(Message::Upload);
        assert!(app.busy);
    }

    #[test]
    fn an_upload_reloads_the_lists() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Uploaded(Ok(())));
        assert_eq!(app.notice.as_deref(), Some("uploaded"));
        assert!(app.busy);
    }

    #[test]
    fn a_failed_upload_shows_the_error() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Uploaded(Err("over 100 MB".to_string())));
        assert_eq!(app.error.as_deref(), Some("over 100 MB"));
        assert!(!app.busy);
    }

    #[test]
    fn write_opens_the_compose_form() {
        let mut app = test_app();
        assert!(!app.compose_open);
        let _ = app.update(Message::Write);
        assert!(app.compose_open);
        let _ = app.update(Message::Write);
        assert!(!app.compose_open);
    }

    #[test]
    fn send_needs_a_recipient_and_a_body() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Send);
        assert_eq!(app.error.as_deref(), Some("type who to send it to"));

        let _ = app.update(Message::ComposeToChanged("friend@example.net".to_string()));
        let _ = app.update(Message::Send);
        assert_eq!(app.error.as_deref(), Some("type a message"));
        assert!(!app.busy);
    }

    #[test]
    fn a_sent_message_is_reported() {
        let mut app = test_app();
        app.screen = Screen::Home;
        app.compose_open = true;
        app.compose_to = "friend@example.net".to_string();
        app.compose_subject = "hi".to_string();
        app.compose = text_editor::Content::with_text("hello");
        let _ = app.update(Message::Send);
        assert!(app.busy);
        let _ = app.update(Message::Sent(Ok(true)));
        assert_eq!(app.notice.as_deref(), Some("sent, encrypted"));
        assert!(!app.busy);
        assert!(!app.compose_open);

        let _ = app.update(Message::Sent(Ok(false)));
        assert_eq!(app.notice.as_deref(), Some("sent, not encrypted"));
    }

    #[test]
    fn a_failed_send_shows_the_server_error() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Sent(Err("daily limit reached".to_string())));
        assert_eq!(app.error.as_deref(), Some("daily limit reached"));
        assert!(!app.busy);
    }

    fn calendar_rows() -> Vec<EventRow> {
        vec![EventRow {
            id: 7,
            title: "standup".to_string(),
            when: "2026-12-03 09:00".to_string(),
            project: "coop".to_string(),
            rsvp: None,
        }]
    }

    #[test]
    fn opening_the_calendar_loads_it_the_first_time() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::SelectTab(Tab::Calendar));
        assert_eq!(app.tab, Tab::Calendar);
        assert!(app.busy);

        let _ = app.update(Message::CalendarLoaded(Ok(calendar_rows())));
        assert!(app.calendar_loaded);
        assert_eq!(app.events.len(), 1);
        assert!(!app.busy);

        // A second visit uses what it already has.
        let _ = app.update(Message::SelectTab(Tab::Mail));
        let _ = app.update(Message::SelectTab(Tab::Calendar));
        assert!(!app.busy);
    }

    #[test]
    fn a_reload_keeps_the_answer_it_already_had() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let mut loaded = calendar_rows();
        loaded[0].rsvp = Some("going".to_string());
        app.events = Arc::new(loaded);
        app.calendar_loaded = true;

        let _ = app.update(Message::CalendarLoaded(Ok(calendar_rows())));
        assert_eq!(app.events[0].rsvp.as_deref(), Some("going"));
    }

    #[test]
    fn a_failed_calendar_load_shows_the_error() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::CalendarLoaded(Err("can't reach it".to_string())));
        assert_eq!(app.error.as_deref(), Some("can't reach it"));
        assert!(!app.calendar_loaded);
        assert!(!app.busy);
    }

    #[test]
    fn an_rsvp_is_recorded_on_the_event() {
        let mut app = test_app();
        app.screen = Screen::Home;
        app.events = Arc::new(calendar_rows());
        let _ = app.update(Message::Rsvp(7, "going".to_string()));
        assert!(app.busy);
        let _ = app.update(Message::Rsvped(Ok((7, "going".to_string()))));
        assert_eq!(app.notice.as_deref(), Some("saved"));
        assert_eq!(app.events[0].rsvp.as_deref(), Some("going"));
        assert!(!app.busy);
    }

    #[test]
    fn a_failed_rsvp_shows_the_error() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::Rsvped(Err("the event is gone".to_string())));
        assert_eq!(app.error.as_deref(), Some("the event is gone"));
        assert!(!app.busy);
    }

    #[test]
    fn locking_forgets_the_calendar_too() {
        let mut app = test_app();
        app.screen = Screen::Home;
        app.events = Arc::new(calendar_rows());
        app.calendar_loaded = true;
        let _ = app.update(Message::Locked(Ok(())));
        assert!(app.events.is_empty());
        assert!(!app.calendar_loaded);
    }
}
