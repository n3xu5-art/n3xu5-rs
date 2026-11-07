//! The n3xu5 desktop app (`docs/design/CLIENT-AND-TOOLS.md` step 4). All Rust, and it needs no GPU.
//!
//! Sign in through the system browser, unlock the user data key once, then read files and mail
//! decrypted on this machine. The app is a thin iced shell around [`n3xu5_member`]: every blocking
//! call runs on its own thread, and `update` only changes state, so the screens can be tested
//! without a server or a window.

use std::io::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use iced::futures::channel::oneshot;
use iced::widget::{Space, button, column, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Task, Theme};

use n3xu5_member::{Endpoints, FileEntry, Keep, MailEntry, Member, SignIn, Unlocked};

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
}

#[derive(Clone)]
struct HomeData {
    files: Arc<Vec<FileEntry>>,
    mail: Arc<Vec<MailEntry>>,
}

#[derive(Clone)]
enum Message {
    StartSignIn,
    SignInUrl(Routed<String>),
    SignedIn(Routed<()>),
    Booted(Routed<Start>),
    Noop,
    SecretChanged(String),
    Unlock,
    Unlocked(Routed<()>),
    HomeLoaded(Routed<HomeData>),
    Refresh,
    SelectTab(Tab),
    SelectFile(i64),
    SavePathChanged(String),
    Save,
    Saved(Routed<String>),
    SelectMail(i64),
    MailBody(Routed<String>),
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
    screen: Screen,
    tab: Tab,
    secret: String,
    sign_in_url: String,
    files: Arc<Vec<FileEntry>>,
    mail: Arc<Vec<MailEntry>>,
    selected_file: Option<i64>,
    save_path: String,
    selected_mail: Option<i64>,
    mail_body: Option<String>,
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
            screen: Screen::SignedOut,
            tab: Tab::Files,
            secret: String::new(),
            sign_in_url: String::new(),
            files: Arc::new(Vec::new()),
            mail: Arc::new(Vec::new()),
            selected_file: None,
            save_path: String::new(),
            selected_mail: None,
            mail_body: None,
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
                if self.busy {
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
                    self.sign_in_url = url;
                    let (pending, slot) = (self.pending.clone(), self.session.clone());
                    Task::perform(
                        on_thread(move || finish_sign_in(&pending, &slot)),
                        Message::SignedIn,
                    )
                }
                Err(error) => {
                    self.busy = false;
                    self.screen = Screen::SignedOut;
                    self.error = Some(error);
                    Task::none()
                }
            },
            Message::SignedIn(result) => {
                self.busy = false;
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
                let (slot, eps, keep) = (self.session.clone(), self.eps.clone(), self.keep.clone());
                Task::perform(
                    on_thread(move || unlock_now(&slot, &eps, &keep, &typed)),
                    Message::Unlocked,
                )
            }
            Message::Unlocked(result) => {
                self.busy = false;
                match result {
                    Ok(()) => {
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
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                self.error = None;
                self.notice = None;
                home_task(self.session.clone())
            }
            Message::SelectTab(tab) => {
                self.tab = tab;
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
            Message::SelectMail(id) => {
                if self.busy {
                    return Task::none();
                }
                self.selected_mail = Some(id);
                self.mail_body = None;
                self.busy = true;
                self.error = None;
                self.notice = None;
                let slot = self.session.clone();
                Task::perform(on_thread(move || read_mail(&slot, id)), Message::MailBody)
            }
            Message::MailBody(result) => {
                self.busy = false;
                match result {
                    Ok(body) => {
                        self.mail_body = Some(body);
                        self.error = None;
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
        self.selected_file = None;
        self.selected_mail = None;
        self.mail_body = None;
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
            button("Refresh").on_press(Message::Refresh),
        ]
        .spacing(8);

        let content = match self.tab {
            Tab::Files => self.view_files(),
            Tab::Mail => self.view_mail(),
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

        column![text("Files"), scrollable(list).height(Length::Fill), save,]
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

        column![
            text("Mail"),
            scrollable(list).height(Length::Fixed(160.0)),
            body,
        ]
        .spacing(12)
        .height(Length::Fill)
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
                Ok(open) => {
                    *slot_lock(&slot) = Some(Session::Open(Box::new(open)));
                    Ok(Start::Home)
                }
                Err(member) => {
                    *slot_lock(&slot) = Some(Session::Locked(*member));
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
    let _ = std::process::Command::new("xdg-open").arg(&url).status();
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

fn unlock_now(slot: &Slot, eps: &Endpoints, keep: &Keep, typed: &str) -> Routed<()> {
    let mut guard = slot_lock(slot);
    let Some(Session::Locked(member)) = guard.take() else {
        return Err("not signed in".to_string());
    };
    match member.unlock(typed) {
        Ok(open) => {
            *guard = Some(Session::Open(Box::new(open)));
            Ok(())
        }
        Err(error) => {
            // `unlock` consumes the member, but the session token is kept, so load it back.
            if let Ok(Some(member)) = Member::load(eps, keep.clone()) {
                *guard = Some(Session::Locked(member));
            }
            Err(error.to_string())
        }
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

fn read_mail(slot: &Slot, id: i64) -> Routed<String> {
    let guard = slot_lock(slot);
    let Some(Session::Open(open)) = guard.as_ref() else {
        return Err("the keys aren't open".to_string());
    };
    open.message(id).map_err(|e| e.to_string())
}

fn lock_now(slot: &Slot) -> Routed<()> {
    let mut guard = slot_lock(slot);
    let Some(session) = guard.take() else {
        return Err("not signed in".to_string());
    };
    match session {
        Session::Open(open) => {
            let result = open.member().lock();
            *guard = Some(Session::Locked((*open).into_member()));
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
        Session::Open(open) => (*open).into_member().sign_out(),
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
    fn a_good_unlock_goes_home() {
        let mut app = test_app();
        let _ = app.update(Message::Unlocked(Ok(())));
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
    fn selecting_mail_asks_for_the_body() {
        let mut app = test_app();
        app.screen = Screen::Home;
        let _ = app.update(Message::SelectMail(3));
        assert_eq!(app.selected_mail, Some(3));
        assert!(app.busy);
        let _ = app.update(Message::MailBody(Ok("hello mail".to_string())));
        assert_eq!(app.mail_body.as_deref(), Some("hello mail"));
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
}
