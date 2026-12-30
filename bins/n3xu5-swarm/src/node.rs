//! The node: it keeps n3xu5's own files, and gives pieces of them to the computers that our meeting point sends.
//!
//! It answers only packets from an address that the meeting point named in the last two minutes, and it understands one
//! request ([`Request`]). A file that goes from the signed list goes from the node too, in [`Rules::list`] at most.

use std::collections::HashMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use n3xu5_release::{File, List, Site, Trust};
use n3xu5_swarm_base::folder::{Folder, Status};
use n3xu5_swarm_base::gate::{Bucket, Wait};
use n3xu5_swarm_base::quic::{self, Failure, Identity, SILENT};
use n3xu5_swarm_base::unhex;
use n3xu5_swarm_base::wire::{MEET, Meeting, PIECES, Request, Say, Token};
use quinn::{Connection, Endpoint, Incoming, RecvStream, SendStream};
use tokio::sync::{Semaphore, watch};

use crate::order::{Order, Work};

const TRUST: &str = "trust.json";
const FILES: &str = "files";
/// People at one time.
const PEOPLE: usize = 4;
/// How long a computer that the meeting point named may come.
const COMES: Duration = Duration::from_secs(120);
/// Waiting for a request, and for the full answer.
const ASKS: Duration = Duration::from_secs(10);
const PIECE_TIME: Duration = Duration::from_secs(300);
const CHUNK: usize = 8 * 1024;

/// The times of the node. A test has shorter ones.
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// How often it reads the signed list. So a file that we took away is gone after this time.
    pub list: Duration,
    /// Without a good list for this long, it gives nothing any more.
    pub stale: Duration,
    /// Before it asks the meeting point again.
    pub again: Duration,
    pub can_meet: fn(Ipv4Addr) -> bool,
}

impl Rules {
    pub fn new(can_meet: fn(Ipv4Addr) -> bool) -> Rules {
        Rules {
            list: Duration::from_secs(60 * 60),
            stale: Duration::from_secs(24 * 60 * 60),
            again: Duration::from_secs(60),
            can_meet,
        }
    }
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn month() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m").to_string()
}

/// The files that it has now, by their hash. All of them are examined.
#[derive(Default)]
struct Shelf {
    list: u64,
    files: HashMap<[u8; 32], (PathBuf, Arc<File>)>,
}

struct Shared {
    folder: Folder,
    speed: u32,
    most: u64,
    rules: Rules,
    shelf: Mutex<Shelf>,
    /// Who may come: the address, the token, and until when.
    guests: Mutex<Vec<(Ipv4Addr, Token, Instant)>>,
    bucket: Mutex<Bucket>,
    month: Mutex<()>,
    people: AtomicU32,
    sent: AtomicU64,
}

impl Shared {
    /// Count bytes of this month before they move. `false` at the limit of the owner, or when the folder is gone.
    fn count(&self, bytes: u64) -> bool {
        let _one = held(&self.month);
        let month = month();
        self.folder.month().used(&month) + bytes <= self.most
            && self.folder.count(&month, bytes).is_ok()
    }
}

/// Be a node until something ends this. It says nothing: the window reads its state from the folder.
pub async fn node(order: &Order, rules: Rules) -> Result<(), Failure> {
    let Work::Node { speed, month, disk } = order.work else {
        return Err("this is not an order for a node".into());
    };
    let me = Identity::new()?;
    let socket = order.way.socket()?;
    let end = Endpoint::new(
        quinn::EndpointConfig::default(),
        Some(quic::server(&me, PIECES)?),
        socket,
        Arc::new(quinn::TokioRuntime),
    )?;
    let shared = Arc::new(Shared {
        folder: Folder::at(&order.folder),
        speed,
        most: month,
        rules,
        shelf: Mutex::default(),
        guests: Mutex::default(),
        bucket: Mutex::new(Bucket::new(Instant::now())),
        month: Mutex::default(),
        people: AtomicU32::new(0),
        sent: AtomicU64::new(0),
    });
    let (tell, list) = watch::channel(0);
    let id = me.id();
    let work = async {
        tokio::select! {
            () = keep_files(&shared, order, disk, &tell) => {}
            () = meet(&shared, order, &id, &end, list) => {}
            () = open(&shared, &end) => {}
            () = say_how_it_goes(&shared) => {}
        }
    };
    work.await;
    end.close(0_u8.into(), b"");
    Ok(())
}

async fn say_how_it_goes(shared: &Arc<Shared>) {
    let mut before = 0;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    // Over some seconds, because the pieces go in steps.
    let mut speed = 0.0;
    loop {
        tick.tick().await;
        let sent = shared.sent.load(Ordering::Relaxed);
        speed = speed * 0.7 + (sent - before) as f64 * 8.0 / 1000.0 * 0.3;
        before = sent;
        let (kept, ready) = {
            let shelf = held(&shared.shelf);
            let sizes = shelf.files.values().map(|(_, f)| f.size);
            (sizes.sum(), !shelf.files.is_empty())
        };
        let status = Status {
            at: seconds(),
            waits: (!ready).then_some(Wait::Server),
            speed: speed as u32,
            people: shared.people.load(Ordering::Relaxed),
            kept,
        };
        if shared.folder.set_status(&status).is_err() {
            // The folder is gone, so the add-on is too.
            return;
        }
    }
}

// ── the files ───────────────────────────────────────────────

async fn keep_files(shared: &Arc<Shared>, order: &Order, disk: u64, tell: &watch::Sender<u64>) {
    let mut good = Instant::now();
    loop {
        let (s, o, t) = (shared.clone(), order.clone(), tell.clone());
        let done = tokio::task::spawn_blocking(move || refresh(&s, &o, disk, &t)).await;
        if matches!(done, Ok(Ok(()))) {
            good = Instant::now();
        } else if good.elapsed() >= shared.rules.stale {
            *held(&shared.shelf) = Shelf::default();
            tell.send_replace(0);
        }
        tokio::time::sleep(shared.rules.list).await;
    }
}

/// Read the list, throw away what is not in it, and get what is new.
fn refresh(
    shared: &Shared,
    order: &Order,
    disk: u64,
    tell: &watch::Sender<u64>,
) -> Result<(), Failure> {
    let folder = &shared.folder;
    let site = site(order)?;
    let list = read_list(folder, &site)?;
    let all = folder.join(FILES);
    // First throw away. `tell` ends the connection to the meeting point, which brings only computers with the same list.
    {
        let mut shelf = held(&shared.shelf);
        let in_list = |hash: &[u8; 32]| list.files.iter().any(|f| unhex(&f.sha256) == Some(*hash));
        shelf.files.retain(|hash, _| in_list(hash));
        if shelf.list != list.number {
            shelf.list = 0;
            tell.send_replace(0);
        }
    }
    make_dir(folder, &all)?;
    for entry in std::fs::read_dir(&all)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !list.files.iter().any(|f| f.sha256 == name) {
            std::fs::remove_file(entry.path())?;
        }
    }
    let mut kept = 0;
    let mut missing = None;
    for file in &list.files {
        if kept + file.size > disk {
            continue;
        }
        let Some(hash) = unhex(&file.sha256) else {
            continue;
        };
        let at = all.join(&file.sha256);
        let known = held(&shared.shelf).files.contains_key(&hash);
        if !(known && at.exists()) && !file.is_at(&at) {
            // Its own download counts for the month of the owner too.
            let counted = AtomicU64::new(0);
            let stop = |done: u64| {
                let next = (done + n3xu5_release::PIECE).min(file.size);
                let before = counted.fetch_max(next, Ordering::Relaxed);
                next > before && !shared.count(next - before) || !folder.exists()
            };
            if let Err(e) = site.save(&list, file, &at, stop) {
                missing = Some(e);
                continue;
            }
        }
        kept += file.size;
        let mut shelf = held(&shared.shelf);
        shelf.files.insert(hash, (at, Arc::new(file.clone())));
    }
    let ready = !held(&shared.shelf).files.is_empty();
    if ready {
        held(&shared.shelf).list = list.number;
        tell.send_replace(list.number);
    }
    missing.map_or(Ok(()), |e| Err(e.into()))
}

/// Never the folder of the node itself: when that is gone, the add-on is gone.
fn make_dir(folder: &Folder, dir: &Path) -> std::io::Result<()> {
    if !folder.exists() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    match std::fs::create_dir(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

/// Our server, over the connection of the order.
pub(crate) fn site(order: &Order) -> Result<Site, Failure> {
    let way = order.way.clone();
    Ok(Site::new(&order.files, move |http| {
        let http = http.local_address(IpAddr::V4(way.ip));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let http = http.interface(&way.interface);
        http
    })?)
}

pub(crate) fn read_list(folder: &Folder, site: &Site) -> Result<List, Failure> {
    let before = Trust::kept(std::fs::read(folder.join(TRUST)).ok().as_deref());
    let (list, trust) = before.read(&site.list()?, seconds())?;
    if trust != before {
        folder.write(TRUST, &trust)?;
    }
    Ok(list)
}

// ── the meeting point ───────────────────────────────────────

async fn meet(
    shared: &Arc<Shared>,
    order: &Order,
    id: &str,
    end: &Endpoint,
    mut list: watch::Receiver<u64>,
) {
    loop {
        let number = *list.borrow_and_update();
        if number == 0 {
            if list.changed().await.is_err() {
                return;
            }
            continue;
        }
        tokio::select! {
            _ = at_the_meeting_point(shared, order, id, end, number) => {
                // All nodes come back after a break of the server, so not all at the same moment.
                let wait = shared.rules.again.mul_f64(rand::random::<f64>() + 0.5);
                tokio::time::sleep(wait).await;
            }
            _ = list.changed() => {}
        }
    }
}

async fn at_the_meeting_point(
    shared: &Arc<Shared>,
    order: &Order,
    id: &str,
    end: &Endpoint,
    list: u64,
) -> Result<(), Failure> {
    let config = quic::client(&order.meet.id, MEET)?;
    let there = end.connect_with(config, order.meet.at.into(), "n3xu5")?;
    let there = tokio::time::timeout(ASKS, there).await??;
    let _leave = Leave(there.clone());
    let (mut to, mut from) = there.open_bi().await?;
    let here = Say::Here {
        pass: order.pass.clone(),
        id: id.to_string(),
        list,
    };
    quic::say(&mut to, &here).await?;
    let mut rest = Vec::new();
    while let Some(meeting) = quic::line::<Meeting>(&mut from, &mut rest).await {
        let ip = *meeting.from.ip();
        let (true, Some(token)) = ((shared.rules.can_meet)(ip), unhex(&meeting.token)) else {
            continue;
        };
        {
            let mut guests = held(&shared.guests);
            guests.retain(|(.., until)| *until > Instant::now());
            // The meeting point sends 30 in a minute at most.
            if guests.len() >= 100 {
                continue;
            }
            guests.push((ip, token, Instant::now() + COMES));
        }
        // One packet to the guest opens our router for the answer. It is the start of a connection that nobody finishes.
        let nobody = quic::client("", PIECES)?;
        if let Ok(knock) = end.connect_with(nobody, meeting.from.into(), "n3xu5") {
            tokio::spawn(tokio::time::timeout(Duration::from_millis(400), knock));
        }
    }
    Ok(())
}

struct Leave(Connection);

impl Drop for Leave {
    fn drop(&mut self) {
        self.0.close(0_u8.into(), b"");
    }
}

// ── the guests ──────────────────────────────────────────────

async fn open(shared: &Arc<Shared>, end: &Endpoint) {
    let chairs = Arc::new(Semaphore::new(PEOPLE));
    while let Some(incoming) = end.accept().await {
        let from = incoming.remote_address().ip();
        let expected = |(ip, _, until): &(Ipv4Addr, Token, Instant)| {
            IpAddr::V4(*ip) == from && *until > Instant::now()
        };
        if !held(&shared.guests).iter().any(expected) {
            // A stranger does not learn that something is here.
            incoming.ignore();
            continue;
        }
        let Ok(chair) = chairs.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let shared = shared.clone();
        tokio::spawn(async move {
            shared.people.fetch_add(1, Ordering::Relaxed);
            let _ = guest(&shared, incoming, from).await;
            shared.people.fetch_sub(1, Ordering::Relaxed);
            drop(chair);
        });
    }
}

async fn guest(shared: &Arc<Shared>, incoming: Incoming, from: IpAddr) -> Result<(), Failure> {
    let connection = tokio::time::timeout(ASKS, incoming).await??;
    let _leave = Leave(connection.clone());
    let mut mine: Option<Token> = None;
    loop {
        let (to, asks) = tokio::time::timeout(SILENT, connection.accept_bi()).await??;
        let request = tokio::time::timeout(ASKS, read_request(asks)).await??;
        // The token is for one connection.
        let mut token = mine.filter(|t| *t == request.token);
        if mine.is_none() {
            let mut guests = held(&shared.guests);
            let now = Instant::now();
            let found = guests.iter().position(|(ip, token, until)| {
                IpAddr::V4(*ip) == from && *token == request.token && *until > now
            });
            token = found.map(|i| guests.swap_remove(i).1);
        }
        if token.is_none() {
            return Ok(());
        }
        mine = token;
        tokio::time::timeout(PIECE_TIME, give(shared, to, request)).await??;
    }
}

async fn read_request(mut asks: RecvStream) -> Result<Request, Failure> {
    let mut bytes = [0; Request::LEN];
    asks.read_exact(&mut bytes).await?;
    Ok(Request::read(&bytes))
}

async fn give(shared: &Arc<Shared>, mut to: SendStream, asked: Request) -> Result<(), Failure> {
    let there = held(&shared.shelf).files.get(&asked.file).cloned();
    let i = asked.piece as usize;
    let piece = match there {
        Some((path, file)) => {
            tokio::task::spawn_blocking(move || read_piece(&path, &file, i)).await?
        }
        None => None,
    };
    let Some(piece) = piece else {
        // Not here. The guest can ask for another one.
        let _ = to.reset(1_u8.into());
        return Ok(());
    };
    // The packets around the bytes are approximately 4%.
    if !shared.count(piece.len() as u64 * 104 / 100) {
        return Err("the month is at its limit".into());
    }
    for chunk in piece.chunks(CHUNK) {
        let wait = held(&shared.bucket).wait(chunk.len() * 104 / 100, shared.speed, Instant::now());
        tokio::time::sleep(wait).await;
        to.write_all(chunk).await?;
        shared.sent.fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    to.finish()?;
    // Until the guest has it: the next piece must not push it away.
    let _ = to.stopped().await;
    Ok(())
}

fn read_piece(path: &Path, file: &File, i: usize) -> Option<Vec<u8>> {
    let (start, len) = file.span(i)?;
    let mut disk = std::fs::File::open(path).ok()?;
    disk.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = vec![0; len];
    disk.read_exact(&mut bytes).ok()?;
    // The disk of a home computer can have faults, and the folder is open to its owner.
    file.is_piece(i, &bytes).then_some(bytes)
}
