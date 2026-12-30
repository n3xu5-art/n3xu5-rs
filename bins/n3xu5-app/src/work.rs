//! Everything that waits: the network, the keys, the disk. Each question goes to a thread of its
//! own and its answer comes back to the window, which never blocks and never holds a key.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use jiff::tz::TimeZone;
use n3xu5_member::{
    Attachment, Calendar, Canceller, Drive, Endpoints, Event, File, Gone, Item, Keep, Kept, Letter,
    MailAct, MailFolder, Member, MemberError, Opened, Progress, Settings, SignIn, Synced, Unlocked,
    WHOLE, open_in_browser, safe_file_name, write_new_file,
};

/// What the window asks for.
#[derive(Debug, Clone)]
pub enum Ask {
    /// Pick up where the last run stopped.
    Start,
    SignIn,
    Unlock(String),
    Lock,
    SignOut,
    /// A page of the site, by its path.
    Page(&'static str),
    Forum,
    /// How the member wants dates, times and colors.
    Settings,
    /// A web address from a letter.
    Link(String),
    ShowFolder(PathBuf),
    /// Letters, and after which one when it's not the newest.
    Letters(MailFolder, Option<i64>),
    Letter(i64),
    Mark(Vec<i64>, MailAct),
    SaveAttachment(Attachment),
    /// Whether a letter to this address would be encrypted.
    CanEncrypt(String),
    Send {
        to: String,
        subject: String,
        body: String,
        files: Vec<PathBuf>,
    },
    /// The system's window to choose files for a letter.
    ChooseAttachments,
    Drive,
    NewFolder(String, Option<i64>),
    Rename(Item, String),
    Move(Item, Option<i64>),
    Trash(Item),
    Restore(Item),
    /// Delete one thing in the trash forever, or all of them.
    Purge(Option<Item>),
    /// The system's window to choose files in, for a folder.
    ChooseFiles(Option<i64>),
    Upload(PathBuf, Option<i64>, Arc<Progress>),
    Download(File, Arc<Progress>),
    /// A folder on this computer to hold what this one in Drive holds.
    ChooseSync(Option<i64>),
    StartSync(PathBuf, Option<i64>),
    /// The folder that was chosen in an earlier run.
    FindSync,
    StopSync,
    Sync(PathBuf, Gone, Arc<Progress>),
    Calendar(i64, i64),
    SaveEvent(Option<Kept>, Event, bool),
    DeleteEvent(Kept),
    AnswerEvent(i64, &'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    SignedOut,
    Locked,
    /// The keys are open, and the member's number.
    Unlocked(i64),
    /// The address the browser was sent to, to show in case none opened.
    SignInPage(String),
    Settings(Settings),
    Letters(Vec<Letter>),
    Letter(i64, Opened, Vec<Attachment>),
    Marked(Vec<i64>, MailAct),
    CanEncrypt(String, bool),
    Sent {
        encrypted: bool,
    },
    Drive(Drive),
    /// Something in the Drive changed: look again.
    DriveChanged,
    Chosen(Vec<PathBuf>),
    Uploaded,
    Saved(PathBuf),
    SyncFolder(Option<PathBuf>),
    Synced(Synced),
    Calendar(i64, Calendar),
    CalendarChanged,
    Nothing,
}

/// Why something didn't happen.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// The session is over, so the window goes back to sign-in.
    SignedOut,
    Said(String),
}

impl From<MemberError> for Trouble {
    fn from(e: MemberError) -> Trouble {
        match e {
            MemberError::SignedOut => Trouble::SignedOut,
            other => Trouble::Said(other.to_string()),
        }
    }
}

pub struct Reply {
    pub ask: Ask,
    pub answer: Result<Answer, Trouble>,
}

/// Signed in with the keys shut, or with them open.
#[derive(Clone)]
enum Session {
    Locked(Member),
    Open(Arc<Unlocked>),
}

struct Shared {
    eps: Endpoints,
    keep: Keep,
    zone: Mutex<TimeZone>,
    session: Mutex<Option<Session>>,
    signing_in: Mutex<Option<Canceller>>,
    /// One small and one large file at a time are read into memory, so a large one that takes a
    /// day keeps no small one waiting: the parts take turns with it.
    uploads: [Mutex<()>; 2],
    downloads: Mutex<()>,
    syncs: Mutex<()>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where questions go. In tests they are only written down.
pub enum Work {
    Real {
        shared: Arc<Inside>,
        send: Sender<Reply>,
        receive: Receiver<Reply>,
        wake: Arc<dyn Fn() + Send + Sync>,
    },
    #[cfg(test)]
    Asked(Vec<Ask>),
}

/// Kept out of the public face: only this file reads it.
pub struct Inside(Shared);

impl Work {
    pub fn new(
        eps: Endpoints,
        keep: Keep,
        zone: TimeZone,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Work {
        let (send, receive) = channel();
        Work::Real {
            shared: Arc::new(Inside(Shared {
                eps,
                keep,
                zone: Mutex::new(zone),
                session: Mutex::new(None),
                signing_in: Mutex::new(None),
                uploads: Default::default(),
                downloads: Default::default(),
                syncs: Default::default(),
            })),
            send,
            receive,
            wake: Arc::new(wake),
        }
    }

    pub fn ask(&mut self, ask: Ask) {
        match self {
            Work::Real {
                shared, send, wake, ..
            } => {
                let (shared, send, wake) = (shared.clone(), send.clone(), wake.clone());
                // macOS makes this window only on the main thread, and it may be waited for on any.
                let files =
                    matches!(ask, Ask::ChooseFiles(_) | Ask::ChooseAttachments).then(|| {
                        rfd::AsyncFileDialog::new()
                            .set_title("Choose files")
                            .pick_files()
                    });
                let folder = matches!(ask, Ask::ChooseSync(_)).then(|| {
                    rfd::AsyncFileDialog::new()
                        .set_title("Choose the folder on this computer that holds the same files")
                        .pick_folder()
                });
                std::thread::spawn(move || {
                    let tell = |answer| {
                        let _ = send.send(Reply {
                            ask: ask.clone(),
                            answer,
                        });
                        wake();
                    };
                    let files = files.map(|c| pollster::block_on(c).unwrap_or_default());
                    let folder = folder.map(|c| pollster::block_on(c).into_iter().collect());
                    let chosen: Option<Vec<rfd::FileHandle>> = files.or(folder);
                    tell(match chosen {
                        Some(files) => Ok(Answer::Chosen(
                            files.iter().map(|f| f.path().to_path_buf()).collect(),
                        )),
                        None => shared.0.answer(&ask, &|early| tell(Ok(early))),
                    });
                });
            }
            #[cfg(test)]
            Work::Asked(asked) => asked.push(ask),
        }
    }

    /// The answers that have come in since the last look.
    pub fn replies(&self) -> Vec<Reply> {
        match self {
            Work::Real { receive, .. } => receive.try_iter().collect(),
            #[cfg(test)]
            Work::Asked(_) => Vec::new(),
        }
    }

    /// Stop waiting for the browser.
    pub fn cancel_sign_in(&self) {
        match self {
            Work::Real { shared, .. } => {
                if let Some(canceller) = held(&shared.0.signing_in).take() {
                    std::thread::spawn(move || canceller.cancel());
                }
            }
            #[cfg(test)]
            Work::Asked(_) => {}
        }
    }
}

impl Shared {
    fn open(&self) -> Result<Arc<Unlocked>, Trouble> {
        match held(&self.session).as_ref() {
            Some(Session::Open(open)) => Ok(open.clone()),
            _ => Err(Trouble::Said("Unlock n3xu5 first.".to_string())),
        }
    }

    fn member(&self) -> Option<Member> {
        match held(&self.session).as_ref()? {
            Session::Locked(member) => Some(member.clone()),
            Session::Open(open) => Some(open.member().clone()),
        }
    }

    fn set(&self, session: Option<Session>) {
        *held(&self.session) = session;
    }

    fn answer(&self, ask: &Ask, early: &dyn Fn(Answer)) -> Result<Answer, Trouble> {
        let done = self.try_answer(ask, early);
        if matches!(done, Err(Trouble::SignedOut)) {
            self.set(None);
        }
        done
    }

    fn try_answer(&self, ask: &Ask, early: &dyn Fn(Answer)) -> Result<Answer, Trouble> {
        Ok(match ask {
            Ask::Start => {
                let Some(member) = Member::load(&self.eps, self.keep.clone())? else {
                    return Ok(Answer::SignedOut);
                };
                // Locked first, so that with no connection the password is still a way on.
                self.set(Some(Session::Locked(member.clone())));
                match member.remembered()? {
                    Some(open) => self.unlocked(open),
                    None => Answer::Locked,
                }
            }
            Ask::SignIn => {
                let sign_in = SignIn::start(&self.eps, self.keep.clone())?;
                *held(&self.signing_in) = Some(sign_in.canceller());
                let url = sign_in.url().to_string();
                // With no browser to open, the address in the window is the way.
                let _ = open_in_browser(&url);
                early(Answer::SignInPage(url));
                let member = sign_in.finish();
                *held(&self.signing_in) = None;
                self.set(Some(Session::Locked(member?)));
                Answer::Locked
            }
            Ask::Unlock(typed) => {
                let member = self.member().ok_or(Trouble::SignedOut)?;
                self.unlocked(member.unlock(typed)?)
            }
            Ask::Lock => {
                let member = self.member().ok_or(Trouble::SignedOut)?;
                self.set(Some(Session::Locked(member.clone())));
                member.lock()?;
                Answer::Locked
            }
            Ask::SignOut => {
                if let Some(member) = self.member() {
                    self.set(None);
                    member.sign_out()?;
                }
                Answer::SignedOut
            }
            Ask::Page(path) => {
                open_in_browser(&format!("{}{path}", self.eps.site))?;
                Answer::Nothing
            }
            Ask::Forum => {
                open_in_browser(&forum(&self.eps.site))?;
                Answer::Nothing
            }
            Ask::Settings => match self.member().ok_or(Trouble::SignedOut)?.settings()? {
                Some(s) => {
                    *held(&self.zone) = zone_of(&s.time_zone);
                    Answer::Settings(s)
                }
                None => Answer::Nothing,
            },
            Ask::Link(url) => {
                open_in_browser(url)?;
                Answer::Nothing
            }
            Ask::ShowFolder(path) => {
                show_folder(path)?;
                Answer::Nothing
            }
            Ask::Letters(folder, before) => {
                Answer::Letters(self.open()?.letters(*folder, *before)?)
            }
            Ask::Letter(id) => {
                let open = self.open()?;
                let letter = open.letter(*id)?;
                // A letter is still worth reading when its attachments can't be listed.
                let attachments = open.attachments(*id).unwrap_or_default();
                Answer::Letter(*id, letter, attachments)
            }
            Ask::Mark(ids, act) => {
                self.open()?.mark(ids, *act)?;
                Answer::Marked(ids.clone(), *act)
            }
            Ask::SaveAttachment(a) => {
                let bytes = self.open()?.attachment(a.id)?;
                Answer::Saved(save(&a.name, &bytes)?)
            }
            Ask::CanEncrypt(to) => {
                Answer::CanEncrypt(to.clone(), self.open()?.member().can_encrypt(to)?)
            }
            Ask::Send {
                to,
                subject,
                body,
                files,
            } => {
                let sent = self.open()?.member().send_mail(to, subject, body, files)?;
                Answer::Sent {
                    encrypted: sent.encrypted,
                }
            }
            Ask::Drive => Answer::Drive(self.open()?.drive()?),
            Ask::NewFolder(name, parent) => {
                self.open()?.new_folder(name, *parent)?;
                Answer::DriveChanged
            }
            Ask::Rename(item, name) => {
                self.open()?.rename(*item, name)?;
                Answer::DriveChanged
            }
            Ask::Move(item, folder) => {
                self.open()?.move_to(*item, *folder)?;
                Answer::DriveChanged
            }
            Ask::Trash(item) => {
                self.open()?.trash(*item)?;
                Answer::DriveChanged
            }
            Ask::Restore(item) => {
                self.open()?.restore(*item)?;
                Answer::DriveChanged
            }
            Ask::Purge(item) => {
                let open = self.open()?;
                match item {
                    Some(item) => open.purge(*item)?,
                    None => open.empty_trash()?,
                }
                Answer::DriveChanged
            }
            Ask::ChooseFiles(_) | Ask::ChooseAttachments | Ask::ChooseSync(_) => Answer::Nothing,
            Ask::Upload(path, folder, progress) => {
                let _turn = held(&self.uploads[usize::from(size_of(path)? > WHOLE)]);
                if progress.stopped() {
                    return Err(Trouble::Said("You stopped it.".to_string()));
                }
                self.open()?.send_path(path, *folder, progress)?;
                Answer::Uploaded
            }
            Ask::Download(file, progress) => {
                let _turn = file.parts.as_ref().map(|_| held(&self.downloads));
                Answer::Saved(self.open()?.save_into(file, &downloads()?, progress)?)
            }
            Ask::StartSync(root, folder) => {
                if home().is_some_and(|h| h == *root) {
                    return Err(Trouble::Said(
                        "Choose a folder for this, not your full home folder.".to_string(),
                    ));
                }
                let kept = root.to_str().ok_or_else(|| {
                    Trouble::Said("The app cannot use the name of this folder.".to_string())
                })?;
                // Not while a pass that was told to stop can still write.
                let _turn = held(&self.syncs);
                self.open()?.start_sync(root, *folder)?;
                self.keep.put(SYNCED, kept.as_bytes())?;
                Answer::SyncFolder(Some(root.clone()))
            }
            Ask::FindSync => {
                let kept = self
                    .keep
                    .get(SYNCED)?
                    .and_then(|b| String::from_utf8(b).ok());
                Answer::SyncFolder(kept.map(PathBuf::from))
            }
            Ask::StopSync => {
                self.keep.delete(SYNCED)?;
                Answer::SyncFolder(None)
            }
            Ask::Sync(root, gone, progress) => {
                let _turn = held(&self.syncs);
                let today = jiff::Timestamp::now()
                    .to_zoned_datetime(held(&self.zone).clone())
                    .date();
                Answer::Synced(self.open()?.sync(root, today, *gone, progress)?)
            }
            Ask::Calendar(from, to) => {
                let zone = held(&self.zone).clone();
                Answer::Calendar(*from, self.open()?.calendar(*from, *to, &zone)?)
            }
            Ask::SaveEvent(was, event, sealed) => {
                self.open()?.save_event(*was, event, *sealed)?;
                Answer::CalendarChanged
            }
            Ask::DeleteEvent(kept) => {
                self.open()?.delete_event(*kept)?;
                Answer::CalendarChanged
            }
            Ask::AnswerEvent(id, answer) => {
                self.open()?.answer_event(*id, answer)?;
                Answer::CalendarChanged
            }
        })
    }

    fn unlocked(&self, open: Unlocked) -> Answer {
        let id = open.member().id();
        self.set(Some(Session::Open(Arc::new(open))));
        Answer::Unlocked(id)
    }
}

/// The forum is one label under the site (`docs/design/CLIENT-AND-TOOLS.md` §4).
/// The member's zone by its name; the computer's own when they chose none, or one that is not known here.
pub fn zone_of(name: &str) -> TimeZone {
    if name.is_empty() {
        return TimeZone::system();
    }
    TimeZone::get(name).unwrap_or_else(|_| TimeZone::system())
}

fn forum(site: &str) -> String {
    match site.split_once("://") {
        Some((scheme, host)) => format!("{scheme}://forum.{host}"),
        None => format!("https://forum.{site}"),
    }
}

fn size_of(path: &Path) -> Result<u64, Trouble> {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    let meta = std::fs::metadata(path)
        .map_err(|e| Trouble::Said(format!("The app cannot read {name}: {e}")))?;
    if meta.is_dir() {
        return Err(Trouble::Said(format!(
            "{name} is a folder. Choose the files in it."
        )));
    }
    Ok(meta.len())
}

/// Where the path of the synced folder is kept.
const SYNCED: &str = "synced-folder";

fn home() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// The member's Downloads folder.
fn downloads() -> Result<PathBuf, Trouble> {
    let dir = home().unwrap_or_default().join("Downloads");
    std::fs::create_dir_all(&dir)
        .map_err(|e| Trouble::Said(format!("The app cannot use {}: {e}", dir.display())))?;
    Ok(dir)
}

/// Into Downloads, beside whatever is there already.
fn save(name: &str, bytes: &[u8]) -> Result<PathBuf, Trouble> {
    Ok(write_new_file(&downloads()?, &safe_file_name(name), bytes)?)
}

fn show_folder(path: &Path) -> Result<(), Trouble> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map_err(|e| Trouble::Said(format!("The folder did not open ({program}: {e}).")))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forum_is_beside_the_site() {
        assert_eq!(forum("https://n3xu5.art"), "https://forum.n3xu5.art");
        assert_eq!(forum("coop.example"), "https://forum.coop.example");
    }

    #[test]
    fn a_file_that_cannot_go_says_why() {
        let dir = std::env::temp_dir().join(format!("n3xu5-work-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let said = |path: &Path| match size_of(path) {
            Err(Trouble::Said(why)) => why,
            _ => panic!("{} was read", path.display()),
        };
        assert!(said(&dir).contains("is a folder"));
        assert!(said(&dir.join("gone")).contains("cannot read gone"));
        let big = dir.join("big.bin");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(3).unwrap();
        assert!(matches!(size_of(&big), Ok(3)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
