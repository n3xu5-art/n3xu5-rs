//! The node: it keeps n3xu5's own files, and gives pieces of them to the computers that our meeting point sends.
//!
//! It answers only packets from an address that the meeting point named in the last two minutes, and it understands one
//! request ([`Request`]). A file that goes from the signed list goes from the node too, in [`Rules::list`] at most.
//!
//! It runs in the worker, so all that it writes is in the folder of the worker, also what it believes of the list
//! ([`Trust`]). A broken worker can damage that: then this node gives bad files, and each app throws them away.

use std::collections::HashMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use n3xu5_release::{File, List, Site, Trust};
use n3xu5_swarm_base::gate::{Bucket, Month};
use n3xu5_swarm_base::quic::{self, Failure, Identity, SILENT};
use n3xu5_swarm_base::unhex;
use n3xu5_swarm_base::wire::{MEET, Meeting, PIECES, Request, Say, Token};
use quinn::{Connection, Endpoint, Incoming, RecvStream, SendStream};
use tokio::sync::watch;

use crate::order::{Order, Start, Tell, Word, Work, got};

const TRUST: &str = "trust.json";
const FILES: &str = "files";
/// People at one time.
const PEOPLE: usize = 4;
/// How long a computer that the meeting point named may come.
const COMES: Duration = Duration::from_secs(120);
/// Waiting for a request, and for the full answer.
const ASKS: Duration = Duration::from_secs(10);
/// A guest waits 20 seconds for a piece, and then goes to our server.
const PIECE_TIME: Duration = Duration::from_secs(30);
/// For one guest, so that nobody sits here for ever.
const VISIT: Duration = Duration::from_secs(600);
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
            // With the time to read it, one hour at most.
            list: Duration::from_secs(55 * 60),
            stale: Duration::from_secs(24 * 60 * 60),
            again: Duration::from_secs(60),
            can_meet,
        }
    }
}

/// Time that also goes on while the computer sleeps, and that a clock which goes back does not stop.
struct Since(Instant, SystemTime);

impl Since {
    fn now() -> Since {
        Since(Instant::now(), SystemTime::now())
    }

    fn is(&self, time: Duration) -> bool {
        self.0.elapsed() >= time || self.1.elapsed().is_ok_and(|e| e >= time)
    }
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

pub(crate) fn month() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m").to_string()
}

/// The files that it has now, by their hash. All of them are examined.
#[derive(Default)]
struct Shelf {
    list: u64,
    files: HashMap<[u8; 32], (PathBuf, Arc<File>)>,
}

struct Shared {
    folder: PathBuf,
    site: Site,
    speed: u32,
    most: u64,
    disk: u64,
    rules: Rules,
    /// The newest good list.
    list: watch::Sender<Option<Arc<List>>>,
    /// The number of the list whose files are on the shelf, for the meeting point. 0 is "no visitors".
    ready: watch::Sender<u64>,
    shelf: Mutex<Shelf>,
    /// Who may come: the address, the token, and until when.
    guests: Mutex<Vec<(Ipv4Addr, Token, Instant)>>,
    /// Who is here. One for each address.
    here: Mutex<Vec<IpAddr>>,
    bucket: Mutex<Bucket>,
    month: Mutex<Month>,
    /// Sent to guests, and all that moved.
    sent: AtomicU64,
    moved: AtomicU64,
}

impl Shared {
    /// Count bytes of this month before they move. `false` at the limit of the owner.
    fn count(&self, bytes: u64) -> bool {
        let mut used = held(&self.month);
        let now = month();
        if used.used(&now).saturating_add(bytes) > self.most {
            return false;
        }
        *used = used.with(&now, bytes);
        self.moved.fetch_add(bytes, Ordering::Relaxed);
        true
    }

    /// Say it only when it changes, because each change is a new connection to the meeting point.
    fn is_ready(&self, list: u64) {
        self.ready
            .send_if_modified(|before| std::mem::replace(before, list) != list);
    }

    fn is_newest(&self, list: &List) -> bool {
        let newest = self.list.borrow();
        newest.as_ref().is_some_and(|n| n.number == list.number)
    }
}

/// Be a node until something ends this.
pub async fn node(start: &Start, rules: Rules, tell: &Tell) -> Result<(), Failure> {
    let order = &start.order;
    let Work::Node { speed, month, disk } = order.work else {
        return Err("this is not an order for a node".into());
    };
    let me = Identity::new()?;
    let end = Endpoint::new(
        quinn::EndpointConfig::default(),
        Some(quic::server(&me, PIECES)?),
        order.way.socket()?,
        Arc::new(quinn::TokioRuntime),
    )?;
    let (o, s) = (order.clone(), start.server.clone());
    let shared = Arc::new(Shared {
        folder: order.folder.clone(),
        site: tokio::task::spawn_blocking(move || site(&o, &s)).await??,
        speed,
        most: month,
        disk,
        rules,
        list: watch::Sender::new(None),
        ready: watch::Sender::new(0),
        shelf: Mutex::default(),
        guests: Mutex::default(),
        here: Mutex::default(),
        bucket: Mutex::new(Bucket::new(Instant::now())),
        month: Mutex::new(start.used.clone()),
        sent: AtomicU64::new(0),
        moved: AtomicU64::new(0),
    });
    let id = me.id();
    tokio::select! {
        () = keep_the_list(&shared) => {}
        () = keep_the_files(&shared) => {}
        () = meet(&shared, order, &id, &end) => {}
        () = open(&shared, &end) => {}
        () = say_how_it_goes(&shared, tell) => {}
    }
    end.close(0_u8.into(), b"");
    Ok(())
}

async fn say_how_it_goes(shared: &Arc<Shared>, tell: &Tell) {
    let mut before = 0;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    // Over some seconds, because the pieces go in steps.
    let mut speed = 0.0;
    loop {
        tick.tick().await;
        let sent = shared.sent.load(Ordering::Relaxed);
        speed = speed * 0.7 + (sent - before) as f64 * 8.0 / 1000.0 * 0.3;
        before = sent;
        let kept: u64 = {
            let shelf = held(&shared.shelf);
            shelf.files.values().map(|(_, f)| f.size).sum()
        };
        let word = Word::Now {
            ready: kept > 0,
            speed: speed as u32,
            people: held(&shared.here).len() as u32,
            kept,
            moved: shared.moved.load(Ordering::Relaxed),
        };
        // Without its folder, the add-on is gone.
        if !tell(&word) || !shared.folder.is_dir() {
            return;
        }
    }
}

// ── the files ───────────────────────────────────────────────

/// Read the list at its time, whatever the files do, and first of all take away what is not in it any more.
async fn keep_the_list(shared: &Arc<Shared>) {
    let mut good = Since::now();
    loop {
        let read = Since::now();
        let s = shared.clone();
        let done = tokio::task::spawn_blocking(move || {
            let list = Arc::new(read_list(&s.folder, &s.site)?);
            s.list.send_replace(Some(list.clone()));
            take_away(&s, &list)
        });
        if matches!(done.await, Ok(Ok(()))) {
            good = Since::now();
        }
        while !read.is(shared.rules.list) {
            if good.is(shared.rules.stale) {
                *held(&shared.shelf) = Shelf::default();
                shared.is_ready(0);
            }
            tokio::time::sleep(shared.rules.list.min(Duration::from_secs(20))).await;
        }
    }
}

fn take_away(shared: &Shared, list: &List) -> Result<(), Failure> {
    {
        let mut shelf = held(&shared.shelf);
        let in_list = |hash: &[u8; 32]| list.files.iter().any(|f| unhex(&f.sha256) == Some(*hash));
        shelf.files.retain(|hash, _| in_list(hash));
        // This ends the connection to the meeting point, which brings only computers with the same list.
        if shelf.list != list.number {
            shelf.list = 0;
            shared.is_ready(0);
        }
    }
    let all = shared.folder.join(FILES);
    match std::fs::create_dir(&all) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    for entry in std::fs::read_dir(&all)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // A download can go on now.
        let name = name.strip_suffix(".part").unwrap_or(&name);
        if !list.files.iter().any(|f| f.sha256 == name) {
            std::fs::remove_file(entry.path())?;
        }
    }
    // What an app got from others one day before, and did not need any more.
    for file in &list.files {
        let old = shared.folder.join(got(&file.name));
        let age = std::fs::metadata(&old).and_then(|m| m.modified()).ok();
        if age.is_some_and(|at| at.elapsed().is_ok_and(|e| e.as_secs() > 86_400)) {
            std::fs::remove_file(old)?;
        }
    }
    Ok(())
}

async fn keep_the_files(shared: &Arc<Shared>) {
    let mut lists = shared.list.subscribe();
    while lists.changed().await.is_ok() {
        let list = lists.borrow_and_update().clone();
        let s = shared.clone();
        if let Some(list) = list {
            let _ = tokio::task::spawn_blocking(move || fill(&s, &list)).await;
        }
    }
}

/// Put the files of this list on the shelf, as many as the owner has room for.
fn fill(shared: &Shared, list: &List) {
    let mut kept = 0;
    for file in &list.files {
        let Some(hash) = unhex(&file.sha256) else {
            continue;
        };
        let at = shared.folder.join(FILES).join(&file.sha256);
        if kept + file.size > shared.disk {
            held(&shared.shelf).files.remove(&hash);
            let _ = std::fs::remove_file(&at);
            continue;
        }
        let known = held(&shared.shelf).files.contains_key(&hash);
        if !(known && at.exists()) && !file.is_at(&at) {
            // Its own download counts for the month of the owner too.
            let counted = AtomicU64::new(0);
            let stop = |done: u64| {
                let next = (done + n3xu5_release::PIECE).min(file.size);
                let before = counted.fetch_max(next, Ordering::Relaxed);
                next > before && !shared.count(next - before) || !shared.is_newest(list)
            };
            if shared.site.save(list, file, &at, stop).is_err() {
                continue;
            }
        }
        kept += file.size;
        let mut shelf = held(&shared.shelf);
        // A newer list can be there since the download began, without this file.
        if !shared.is_newest(list) {
            return;
        }
        shelf.files.insert(hash, (at, Arc::new(file.clone())));
    }
    let mut shelf = held(&shared.shelf);
    if !shelf.files.is_empty() && shared.is_newest(list) {
        shelf.list = list.number;
        shared.is_ready(list.number);
    }
}

/// Our server, over the connection of the order.
pub(crate) fn site(order: &Order, server: &[IpAddr]) -> Result<Site, Failure> {
    let (host, port) = host(&order.files).ok_or("this is not the address of a server")?;
    let there: Vec<SocketAddr> = server.iter().map(|ip| (*ip, port).into()).collect();
    let way = order.way.clone();
    Ok(Site::new(&order.files, move |http| {
        let http = http
            .no_proxy()
            .resolve_to_addrs(host, &there)
            .local_address(IpAddr::V4(way.ip));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let http = http.interface(&way.interface);
        http
    })?)
}

/// The name and the port in the address of our server.
pub(crate) fn host(files: &str) -> Option<(&str, u16)> {
    let (scheme, rest) = files.split_once("://")?;
    let host = rest.split('/').next()?;
    match host.rsplit_once(':') {
        Some((host, port)) => Some((host, port.parse().ok()?)),
        None => Some((host, if scheme == "http" { 80 } else { 443 })),
    }
}

pub(crate) fn read_list(folder: &Path, site: &Site) -> Result<List, Failure> {
    let at = folder.join(TRUST);
    let before = Trust::kept(std::fs::read(&at).ok().as_deref());
    let (list, trust) = before.read(&site.list()?, seconds())?;
    if trust != before {
        // In one step, and with a name of its own: a node and a `get` can do this at the same time.
        let part = folder.join(format!("{TRUST}.{}", std::process::id()));
        std::fs::write(&part, serde_json::to_vec(&trust)?)?;
        std::fs::rename(part, at)?;
    }
    Ok(list)
}

// ── the meeting point ───────────────────────────────────────

async fn meet(shared: &Arc<Shared>, order: &Order, id: &str, end: &Endpoint) {
    let mut list = shared.ready.subscribe();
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
    if !(shared.rules.can_meet)(*order.meet.at.ip()) {
        return Err("the meeting point is not on the open internet".into());
    }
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
    while let Some(incoming) = end.accept().await {
        let from = incoming.remote_address().ip();
        let expected = |(ip, _, until): &(Ipv4Addr, Token, Instant)| {
            IpAddr::V4(*ip) == from && *until > Instant::now()
        };
        if !held(&shared.guests).iter().any(expected) {
            // A stranger gets no answer. Only a packet of another version of QUIC gets one, from the library: the versions.
            incoming.ignore();
            continue;
        }
        {
            let mut here = held(&shared.here);
            if here.len() >= PEOPLE || here.contains(&from) {
                incoming.refuse();
                continue;
            }
            here.push(from);
        }
        let shared = shared.clone();
        tokio::spawn(async move {
            let _ = tokio::time::timeout(VISIT, guest(&shared, incoming, from)).await;
            held(&shared.here).retain(|ip| *ip != from);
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
        // A guest has the same list, so it asks for nothing that is not here.
        let _ = to.reset(1_u8.into());
        return Err("this is not here".into());
    };
    for chunk in piece.chunks(CHUNK) {
        // The packets around the bytes are approximately 4%.
        let bytes = chunk.len() * 104 / 100;
        let wait = held(&shared.bucket).wait(bytes, shared.speed, Instant::now());
        tokio::time::sleep(wait).await;
        if !shared.count(bytes as u64) {
            return Err("the month is at its limit".into());
        }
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
