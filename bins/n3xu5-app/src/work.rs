//! Everything that waits: the network, the keys, the disk. Each question goes to a thread of its
//! own and its answer comes back to the window, which never blocks and never holds a key.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use jiff::tz::TimeZone;
use n3xu5_member::{
    Attachment, Calendar, Canceller, Drive, Endpoints, Event, File, Going, Gone, Item, Keep, Kept,
    Letter, MailAct, MailFolder, Member, MemberError, Onto, Opened, Person, Progress, Settings,
    Share, SharedNow, SignIn, Synced, Unlocked, WHOLE, open_in_browser, safe_file_name,
    write_new_file,
};
use n3xu5_release::{Site, Trust};

use crate::fresh::{Fresh, Kind, State};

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
        markdown: bool,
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
    ChooseFolder(Option<i64>),
    /// Make a folder of this computer in Drive. Its files come back, to go up one by one.
    UploadFolder(PathBuf, Option<i64>),
    Upload(PathBuf, Option<i64>, Arc<Progress>),
    Download(File, Arc<Progress>),
    /// The folders that several members share.
    Shares,
    /// Members by their names, to give them a key.
    FindPeople(Vec<String>),
    /// Move something of the member's own into a new shared folder for these people.
    ShareItem(Item, Vec<Person>, Arc<Progress>),
    /// In a shared folder: who can open it, let these in, take this one out and nobody but these stay.
    People,
    AddPeople(Vec<Person>),
    RemovePerson(Person, Vec<Person>),
    /// The shared folder itself: a new name, leave it, or delete it for everybody.
    NameShare(String),
    LeaveShare,
    DeleteShare,
    /// One of the asks about files or people, for the shared folder with this number.
    InShare(i64, Box<Ask>),
    /// A folder on this computer to hold what this one in Drive holds.
    ChooseSync(Option<i64>),
    StartSync(PathBuf, Option<i64>),
    /// The folder that was chosen in an earlier run.
    FindSync,
    StopSync,
    Sync(PathBuf, Gone, Arc<Progress>),
    Calendar(i64, i64),
    SaveEvent(Option<Kept>, Event, Onto),
    /// The calendars of others that the member can add to.
    Calendars,
    DeleteEvent(Kept),
    AnswerEvent(i64, &'static str),
    /// Is there a new version of this app?
    LookForNew,
    GetNew(Box<Fresh>, Arc<Progress>),
    OpenNew(Box<Fresh>, PathBuf),
}

impl Ask {
    /// The same for a shared folder, if there is one.
    pub fn within(self, share: Option<i64>) -> Ask {
        match share {
            Some(id) => Ask::InShare(id, Box::new(self)),
            None => self,
        }
    }

    /// The shared folder that it is for, and what it asks there.
    pub fn place(&self) -> (Option<i64>, &Ask) {
        match self {
            Ask::InShare(id, ask) => (Some(*id), ask),
            ask => (None, ask),
        }
    }

    /// Nobody waits for the answer, so the window does not show that it is busy.
    pub fn quiet(&self) -> bool {
        use Ask::*;
        matches!(self, Sync(..) | LookForNew | GetNew(..) | Calendars)
    }

    /// About the app itself, so its answer is for each screen.
    pub fn about_app(&self) -> bool {
        matches!(
            self,
            Ask::Page(_) | Ask::LookForNew | Ask::GetNew(..) | Ask::OpenNew(..)
        )
    }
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
    Shares(Vec<Share>),
    People(Vec<Person>),
    PeopleChanged,
    Shared(SharedNow),
    /// The list of the shared folders is different now.
    SharesChanged,
    Drive(Drive),
    /// Something in the Drive changed: look again.
    DriveChanged,
    Chosen(Vec<PathBuf>),
    Uploaded,
    FolderMade(Going),
    Saved(PathBuf),
    SyncFolder(Option<PathBuf>),
    Synced(Synced),
    Calendar(i64, Calendar),
    CalendarChanged,
    Calendars(Vec<(String, String)>),
    New(Box<Fresh>),
    /// The new version is here, examined.
    NewIsHere(PathBuf),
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

impl From<n3xu5_release::Trouble> for Trouble {
    fn from(e: n3xu5_release::Trouble) -> Trouble {
        Trouble::Said(e.to_string())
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

/// Where new versions of this app come from, and how it was installed. `None` when the system brings them.
pub struct Source {
    pub address: String,
    pub kind: Option<Kind>,
    pub version: String,
}

struct Shared {
    eps: Endpoints,
    keep: Keep,
    source: Source,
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
        source: Source,
        zone: TimeZone,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Work {
        let (send, receive) = channel();
        Work::Real {
            shared: Arc::new(Inside(Shared {
                eps,
                keep,
                source,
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
                let files = matches!(ask.place().1, Ask::ChooseFiles(_) | Ask::ChooseAttachments)
                    .then(|| {
                        rfd::AsyncFileDialog::new()
                            .set_title("Choose files")
                            .pick_files()
                    });
                let title = match ask.place().1 {
                    Ask::ChooseSync(_) => {
                        Some("Choose the folder on this computer that holds the same files")
                    }
                    Ask::ChooseFolder(_) => Some("Choose a folder to upload"),
                    _ => None,
                };
                let folder = title.map(|t| rfd::AsyncFileDialog::new().set_title(t).pick_folder());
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

    fn in_share(&self, id: i64, ask: &Ask) -> Result<Answer, Trouble> {
        let open = self.open()?;
        // The keys come again each time: somebody may have left, and that somebody may be you.
        let share = || open.share(id);
        match ask {
            Ask::Drive => return Ok(Answer::Drive(share()?.drive()?)),
            Ask::People => return Ok(Answer::People(share()?.people()?)),
            Ask::AddPeople(people) => {
                let share = share()?;
                people.iter().try_for_each(|p| share.add(p))?;
                return Ok(Answer::PeopleChanged);
            }
            Ask::RemovePerson(who, seen) => {
                share()?.remove(who.id, seen)?;
                return Ok(Answer::PeopleChanged);
            }
            Ask::NameShare(name) => {
                share()?.call_it(name)?;
                return Ok(Answer::SharesChanged);
            }
            Ask::LeaveShare => {
                share()?.leave()?;
                return Ok(Answer::SharesChanged);
            }
            Ask::DeleteShare => {
                share()?.delete()?;
                return Ok(Answer::SharesChanged);
            }
            Ask::Download(file, progress) => {
                let saved = share()?.save_into(file, &downloads()?, progress)?;
                return Ok(Answer::Saved(saved));
            }
            Ask::UploadFolder(path, folder) => {
                return Ok(Answer::FolderMade(share()?.make_folders(path, *folder)?));
            }
            Ask::Upload(path, folder, progress) => {
                let _turn = self.turn(path, progress)?;
                share()?.send_path(path, *folder, progress)?;
                return Ok(Answer::Uploaded);
            }
            Ask::NewFolder(name, parent) => share()?.new_folder(name, *parent).map(drop),
            Ask::Rename(item, name) => share()?.rename(*item, name),
            Ask::Move(item, folder) => share()?.move_to(*item, *folder),
            Ask::Trash(item) => share()?.trash(*item),
            Ask::Restore(item) => share()?.restore(*item),
            Ask::Purge(Some(item)) => share()?.purge(*item),
            _ => {
                let no = "The app cannot do this in a shared folder.";
                return Err(Trouble::Said(no.to_string()));
            }
        }?;
        Ok(Answer::DriveChanged)
    }

    /// Small files go up beside a large one, but each kind one at a time.
    fn turn(&self, path: &Path, progress: &Progress) -> Result<MutexGuard<'_, ()>, Trouble> {
        let turn = held(&self.uploads[usize::from(size_of(path)? > WHOLE)]);
        if progress.stopped() {
            return Err(Trouble::Said("You stopped it.".to_string()));
        }
        Ok(turn)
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
                markdown,
                files,
            } => {
                let open = self.open()?;
                let member = open.member();
                let sent = member.send_mail(to, subject, body, *markdown, files)?;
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
            Ask::ChooseFiles(_)
            | Ask::ChooseFolder(_)
            | Ask::ChooseAttachments
            | Ask::ChooseSync(_) => Answer::Nothing,
            Ask::UploadFolder(path, folder) => {
                Answer::FolderMade(self.open()?.make_folders(path, *folder)?)
            }
            Ask::Upload(path, folder, progress) => {
                let _turn = self.turn(path, progress)?;
                self.open()?.send_path(path, *folder, progress)?;
                Answer::Uploaded
            }
            Ask::Download(file, progress) => {
                let _turn = file.parts.as_ref().map(|_| held(&self.downloads));
                Answer::Saved(self.open()?.save_into(file, &downloads()?, progress)?)
            }
            Ask::Shares => Answer::Shares(self.open()?.shares()?),
            Ask::InShare(id, ask) => self.in_share(*id, ask)?,
            Ask::FindPeople(names) => Answer::People(self.open()?.find_people(names)?),
            Ask::ShareItem(item, people, progress) => {
                Answer::Shared(self.open()?.share_item(*item, people, progress)?)
            }
            Ask::People
            | Ask::AddPeople(_)
            | Ask::RemovePerson(..)
            | Ask::NameShare(_)
            | Ask::LeaveShare
            | Ask::DeleteShare => Answer::Nothing,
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
            Ask::Calendars => Answer::Calendars(self.open()?.calendars()?),
            Ask::SaveEvent(was, event, onto) => {
                self.open()?.save_event(*was, event, onto)?;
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
            Ask::LookForNew => self.look_for_new()?,
            Ask::GetNew(new, progress) => {
                // It can wait on the screen for a long time.
                if new.list.is_late(now()) {
                    return Err(n3xu5_release::Trouble::Late.into());
                }
                let at = new.kind.place(&new.list.version, &downloads()?);
                if !new.file.is_at(&at) {
                    let gone = |bytes| {
                        progress.at(bytes, new.file.size);
                        progress.stopped()
                    };
                    self.site()?.save(&new.list, &new.file, &at, gone)?;
                }
                let at = new.kind.finish(at).map_err(|e| {
                    Trouble::Said(format!(
                        "The app cannot put the new version in its place: {e}"
                    ))
                })?;
                Answer::NewIsHere(at)
            }
            Ask::OpenNew(new, at) => {
                // It was good when it came, and that can be days ago.
                if !new.file.is_at(at) {
                    return Err(n3xu5_release::Trouble::Changed.into());
                }
                new.kind
                    .open(at)
                    .map_err(|e| Trouble::Said(format!("The new version did not open: {e}")))?;
                Answer::Nothing
            }
        })
    }

    fn site(&self) -> Result<Site, Trouble> {
        Ok(Site::new(&self.source.address, |http| http)?)
    }

    fn look_for_new(&self) -> Result<Answer, Trouble> {
        let Some(kind) = &self.source.kind else {
            return Ok(Answer::Nothing);
        };
        let before = Trust::kept(self.keep.get(TRUST)?.as_deref());
        let signed = match self.site()?.list() {
            Ok(signed) => signed,
            Err(_) if before.is_late(now()) => return Err(n3xu5_release::Trouble::Late.into()),
            // With no connection there is no news, and that is not news either.
            Err(_) => return Ok(Answer::Nothing),
        };
        let (list, trust) = before.read(&signed, now())?;
        if trust != before {
            let kept = serde_json::to_vec(&trust).unwrap_or_default();
            self.keep.put(TRUST, &kept)?;
        }
        let file = list.file(&kind.file_name()).cloned();
        Ok(match file {
            Some(file) if list.is_newer_than(&self.source.version) => {
                Answer::New(Box::new(Fresh {
                    list,
                    file,
                    kind: kind.clone(),
                    state: State::Offered,
                }))
            }
            _ => Answer::Nothing,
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

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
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
/// The keys that can sign the list of our files, and the number of the newest one that this computer saw.
const TRUST: &str = "files-trust";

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

    /// The real list maker, gpg and a server with parts: a new version is found, comes whole and takes its place. A list
    /// that a thief changed gets a warning, and an older one too.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_version_comes_from_our_server() {
        use axum::extract::Path as At;
        use axum::http::{HeaderMap, StatusCode};
        let dir = std::env::temp_dir().join(format!("n3xu5-new-{}", std::process::id()));
        let made = std::process::Command::new("bash")
            .args(["-euc", MAKE, "make"])
            .arg(&dir)
            .arg(format!("n3xu5-linux-{}.AppImage", std::env::consts::ARCH))
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../packaging/repo/list.sh"
            ))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&made.stderr);
        assert!(made.status.success(), "{said}");
        let files = dir.join("site");
        let give = async move |At(path): At<String>, asked: HeaderMap| {
            let all = std::fs::read(files.join(path)).map_err(|_| StatusCode::NOT_FOUND)?;
            let Some(range) = asked.get("range") else {
                return Ok((StatusCode::OK, all));
            };
            let range = range.to_str().unwrap().strip_prefix("bytes=").unwrap();
            let (from, to) = range.split_once('-').unwrap();
            let (from, to) = (from.parse::<usize>().unwrap(), to.parse::<usize>().unwrap());
            Ok::<_, StatusCode>((StatusCode::PARTIAL_CONTENT, all[from..=to].to_vec()))
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = axum::Router::new().route("/{*path}", axum::routing::get(give));
        tokio::spawn(async move { axum::serve(listener, router).await });

        let done = tokio::task::spawn_blocking(move || {
            let old = dir.join("n3xu5.AppImage");
            let kind = Kind::AppImage(old.clone());
            let keep = Keep::in_folder("test", dir.join("kept"));
            let shared = |address: &str, version: &str, kind: Option<Kind>| Shared {
                eps: Endpoints::new("a.example", "b.example"),
                keep: keep.clone(),
                source: Source {
                    address: address.to_string(),
                    kind,
                    version: version.to_string(),
                },
                zone: Mutex::new(TimeZone::UTC),
                session: Mutex::default(),
                signing_in: Mutex::default(),
                uploads: Default::default(),
                downloads: Mutex::default(),
                syncs: Mutex::default(),
            };
            let look = |s: &Shared| s.answer(&Ask::LookForNew, &|_| {});
            let said = |a| match a {
                Err(Trouble::Said(why)) => why,
                other => panic!("{other:?}"),
            };
            let app = shared(&address, "2026.12.30", Some(kind.clone()));
            // The real keys did not sign this list.
            assert!(said(look(&app)).contains("no good signature"));
            let key = |n| std::fs::read_to_string(dir.join(format!("keys/{n}.asc"))).unwrap();
            let trust = Trust {
                keys: [key(1), key(2)],
                ..Trust::default()
            };
            let trust = serde_json::to_vec(&trust).unwrap();
            keep.put(TRUST, &trust).unwrap();

            // No news: the same version, a package of the system, no connection.
            for app in [
                shared(&address, "2027.1.6", Some(kind.clone())),
                shared(&address, "2026.12.30", None),
                shared("http://127.0.0.1:1", "2026.12.30", Some(kind.clone())),
            ] {
                assert_eq!(look(&app), Ok(Answer::Nothing));
            }
            let Ok(Answer::New(new)) = look(&app) else {
                panic!("it found no new version");
            };
            let get = |new: &Fresh, progress: &Arc<Progress>| {
                app.answer(
                    &Ask::GetNew(Box::new(new.clone()), progress.clone()),
                    &|_| {},
                )
            };
            // A person stops it, and then the server gives another file: the old app stays.
            let progress = Arc::new(Progress::default());
            progress.stop();
            assert_eq!(said(get(&new, &progress)), "You stopped it.");
            let there = dir.join("site/app/2027.1.6").join(&new.file.name);
            let good = std::fs::read(&there).unwrap();
            std::fs::write(&there, vec![b'x'; good.len()]).unwrap();
            let progress = Arc::new(Progress::default());
            assert!(said(get(&new, &progress)).contains("changed on its way"));
            assert_eq!(std::fs::read_to_string(&old).unwrap(), "old");
            std::fs::write(&there, &good).unwrap();
            assert_eq!(get(&new, &progress), Ok(Answer::NewIsHere(old.clone())));
            assert_eq!(std::fs::read(&old).unwrap(), good);
            assert_eq!(progress.so_far(), (new.file.size, new.file.size));

            // The server gives the list of before: this computer remembers the number.
            std::fs::copy(dir.join("older.asc"), dir.join("site/app/list.asc")).unwrap();
            assert!(said(look(&app)).contains("older than the one"));
            // It gives nothing at all, and the last good list is too old now.
            std::fs::remove_file(dir.join("site/app/list.asc")).unwrap();
            assert_eq!(look(&app), Ok(Answer::Nothing));
            let kept = keep.get(TRUST).unwrap().unwrap();
            let mut late: serde_json::Value = serde_json::from_slice(&kept).unwrap();
            late["until"] = 5.into();
            keep.put(TRUST, late.to_string().as_bytes()).unwrap();
            assert!(said(look(&app)).contains("too old"));
            // An offer that waited for too long, and a file that changed after it came.
            let mut old = (*new).clone();
            old.list.until = 5;
            assert!(said(get(&old, &progress)).contains("too old"));
            let open = Ask::OpenNew(new.clone(), dir.join("text"));
            assert!(said(app.answer(&open, &|_| {})).contains("changed on its way"));
            std::fs::remove_dir_all(dir).unwrap();
        });
        done.await.unwrap();
    }

    /// A folder with a list as `publish.sh` makes it, and keys of its own.
    const MAKE: &str = r#"
        mkdir -p "$1"/{gpg,keys,site/app/2027.1.6}; cd "$1"; chmod 700 gpg
        export GNUPGHOME="$1/gpg"
        gpg="gpg --batch --quiet --passphrase= "
        for n in 1 2; do $gpg --quick-gen-key "$n" ed25519 cert,sign never; $gpg --armor --export "$n" >"keys/$n.asc"; done
        head -c 2500000 /dev/urandom >"site/app/2027.1.6/$2"
        "$3" site/app/2027.1.6 keys 9000 >text
        $gpg --local-user 1 -o site/app/list.asc --clearsign text
        sed 's/"number":[0-9]*/"number":5/' text >old
        $gpg --local-user 1 -o older.asc --clearsign old
        gpgconf --kill all
        printf old >n3xu5.AppImage
    "#;
}
