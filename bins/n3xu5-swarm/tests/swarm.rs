//! Our server, the meeting point, nodes and a computer that wants a file, all on this one. Each home is another loopback
//! address, 127.0.0.x. The list is a real one, from `list.sh` and gpg. `scripts/swarm-homes.sh` does the same with the
//! programs themselves, between false homes with routers.
#![cfg(target_os = "linux")]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use n3xu5_meet::Meet;
use n3xu5_release::Trust;
use n3xu5_swarm::get::get;
use n3xu5_swarm::node::{Rules, node};
use n3xu5_swarm::order::{Order, Point, Start, Way, Word, Work};
use n3xu5_swarm_base::gate::Month;
use n3xu5_swarm_base::quic::{self, Identity};
use n3xu5_swarm_base::wire::{MEET, Nodes, PIECES, Request, Say};
use n3xu5_swarm_base::{pass, unhex};
use quinn::{Connection, Endpoint};

const SECRET: &[u8] = b"a secret of 32 bytes, for a test";
const BIG: &str = "n3xu5-macos.dmg";
const SMALL: &str = "n3xu5-windows-setup.exe";
const MIB: usize = 1024 * 1024;

fn now() -> i64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    d.unwrap().as_secs() as i64
}

/// Our server and the meeting point.
struct World {
    dir: PathBuf,
    files: String,
    meet: Arc<Meet>,
    door: Endpoint,
    id: String,
    /// The pieces that our server gave, by the last number of the address.
    given: Arc<[AtomicUsize; 256]>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Keys, two files, and the first list. `sign` makes a new list from what is in the folder.
const MAKE: &str = r#"
    mkdir -p "$1"/{gpg,keys,site/app/2027.1.6}; cd "$1"; chmod 700 gpg
    export GNUPGHOME="$1/gpg"
    gpg="gpg --batch --quiet --passphrase= "
    if ! [ -e keys/1.asc ]; then
      for n in 1 2; do $gpg --quick-gen-key "$n" ed25519 cert,sign never; $gpg --armor --export "$n" >"keys/$n.asc"; done
      head -c 5242885 /dev/urandom >site/app/2027.1.6/n3xu5-macos.dmg
      head -c 1048576 /dev/urandom >site/app/2027.1.6/n3xu5-windows-setup.exe
    fi
    "$2" site/app/2027.1.6 keys 9000 | sed "s/\"number\":[0-9]*/\"number\":$3/" >text
    $gpg --yes --local-user 1 -o list.new --clearsign text
    mv list.new site/app/list.asc
    gpgconf --kill all
"#;

fn publish(dir: &Path, number: u64) {
    let list = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/repo/list.sh");
    let made = std::process::Command::new("bash")
        .args(["-euc", MAKE, "make"])
        .arg(dir)
        .args([list, &number.to_string()])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
}

/// A node that runs, its folder, and its last words.
struct Home {
    dir: PathBuf,
    said: Arc<Mutex<Option<Word>>>,
    run: tokio::task::JoinHandle<()>,
}

impl Home {
    fn start(start: Start) -> Home {
        let dir = start.order.folder.clone();
        let said = Arc::new(Mutex::new(None));
        let hears = said.clone();
        let run = tokio::spawn(async move {
            let tell = move |word: &Word| {
                *hears.lock().unwrap() = Some(word.clone());
                true
            };
            node(&start, quick(), &tell).await.unwrap();
        });
        Home { dir, said, run }
    }

    fn people(&self) -> u32 {
        match *self.said.lock().unwrap() {
            Some(Word::Now { people, .. }) => people,
            _ => 0,
        }
    }

    /// (it can give something, kbit/s, bytes that it keeps, bytes that moved)
    fn now(&self) -> (bool, u32, u64, u64) {
        match *self.said.lock().unwrap() {
            Some(Word::Now {
                ready,
                speed,
                kept,
                moved,
                ..
            }) => (ready, speed, kept, moved),
            _ => (false, 0, 0, 0),
        }
    }
}

impl World {
    fn new(name: &str) -> World {
        let dir = std::env::temp_dir().join(format!("n3sw-{}-{name}", std::process::id()));
        publish(&dir, 1);
        let given = Arc::new([const { AtomicUsize::new(0) }; 256]);
        let files = serve(dir.join("site"), given.clone());
        let me = Identity::new().unwrap();
        let meet = Meet::new(SECRET.to_vec(), |ip| ip.is_loopback());
        let door = meet.open("127.0.0.1:0".parse().unwrap(), &me).unwrap();
        World {
            dir,
            files,
            meet,
            door,
            id: me.id(),
            given,
        }
    }

    fn there(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.dir.join("site/app/2027.1.6").join(name)).unwrap()
    }

    fn given(&self, home: u8) -> usize {
        self.given[usize::from(home)].load(Ordering::Relaxed)
    }

    /// The folder of one home, with the keys of this test, and an order for it.
    fn start(&self, home: u8, work: Work) -> Start {
        let folder = self.dir.join(format!("home-{home}"));
        std::fs::create_dir_all(&folder).unwrap();
        let key = |n| std::fs::read_to_string(self.dir.join(format!("keys/{n}.asc"))).unwrap();
        let trust = Trust {
            keys: [key(1), key(2)],
            ..Trust::default()
        };
        let trust = serde_json::to_vec(&trust).unwrap();
        std::fs::write(folder.join("trust.json"), trust).unwrap();
        let SocketAddr::V4(at) = self.door.local_addr().unwrap() else {
            panic!();
        };
        let order = Order {
            folder,
            files: self.files.clone(),
            way: Way {
                ip: Ipv4Addr::new(127, 0, 0, home),
                interface: "lo".into(),
                index: 1,
            },
            pass: pass::make(SECRET, now()),
            meet: Point {
                at,
                id: self.id.clone(),
            },
            work,
        };
        Start {
            order,
            used: Month::default(),
            server: vec![Ipv4Addr::LOCALHOST.into()],
        }
    }

    async fn node(&self, home: u8, speed: u32) -> Home {
        let work = Work::Node {
            speed,
            month: 1 << 40,
            disk: 1 << 40,
        };
        let start = self.start(home, work);
        let before = self.meet.count();
        let home = Home::start(start);
        until("the node is at the meeting point", || {
            self.meet.count() == before + 1
        })
        .await;
        home
    }

    /// Get a file as the app does. It must be the right one, whatever happens.
    async fn get(&self, home: u8, name: &str) -> Duration {
        let order = self.start(home, Work::Get { name: name.into() });
        let start = Instant::now();
        let path = get(&order, name, |ip| ip.is_loopback()).await.unwrap();
        let took = start.elapsed();
        assert!(std::fs::read(path).unwrap() == self.there(name), "{name}");
        took
    }

    async fn ask(&self, home: u8, list: u64) -> (Endpoint, Nodes) {
        let end = Endpoint::client((Ipv4Addr::new(127, 0, 0, home), 0).into()).unwrap();
        let config = quic::client(&self.id, MEET).unwrap();
        let there = self.door.local_addr().unwrap();
        let c = end.connect_with(config, there, "n3xu5").unwrap();
        let c = c.await.unwrap();
        let (mut to, mut from) = c.open_bi().await.unwrap();
        let pass = pass::make(SECRET, now());
        quic::say(&mut to, &Say::Ask { pass, list }).await.unwrap();
        let nodes = quic::line(&mut from, &mut Vec::new()).await.unwrap();
        (end, nodes)
    }
}

fn quick() -> Rules {
    Rules {
        list: Duration::from_millis(300),
        stale: Duration::from_millis(1500),
        again: Duration::from_millis(100),
        can_meet: |ip| ip.is_loopback(),
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not in 10 seconds: {what}");
}

/// Our server: the files, with `Range`.
fn serve(site: PathBuf, given: Arc<[AtomicUsize; 256]>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, site, given) = (stream.unwrap(), site.clone(), given.clone());
            std::thread::spawn(move || {
                let SocketAddr::V4(from) = stream.peer_addr().unwrap() else {
                    panic!();
                };
                let (mut asked, mut buf) = (String::new(), [0; 1024]);
                while !asked.contains("\r\n\r\n") {
                    let n = stream.read(&mut buf).unwrap();
                    asked.push_str(std::str::from_utf8(&buf[..n]).unwrap());
                }
                let path = asked.split(' ').nth(1).unwrap().trim_start_matches('/');
                let all = std::fs::read(site.join(path));
                let range = asked.split("bytes=").nth(1).map(|r| {
                    let r = r.split('\r').next().unwrap().split_once('-').unwrap();
                    (r.0.parse::<usize>().unwrap(), r.1.parse::<usize>().unwrap())
                });
                let (status, body) = match (all, range) {
                    (Err(_), _) => ("404 Not Found", Vec::new()),
                    (Ok(all), None) => ("200 OK", all),
                    (Ok(all), Some((a, b))) => {
                        given[usize::from(from.ip().octets()[3])].fetch_add(1, Ordering::Relaxed);
                        ("206 Partial Content", all[a..=b].to_vec())
                    }
                };
                let length = body.len();
                let head = "Connection: close\r\n\r\n";
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\n{head}"
                );
                let _ = stream.write_all(&body);
            });
        }
    });
    at
}

// ── good nodes ──────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread")]
async fn a_file_comes_from_nodes_and_our_server_gives_nothing() {
    let w = World::new("good");
    let a = w.node(2, 400_000).await;
    let _b = w.node(3, 400_000).await;
    w.get(9, BIG).await;
    assert_eq!(w.given(9), 0, "all 6 pieces are from the nodes");
    // The owner sees it, and it counts for the month: the files that came, and the pieces that went.
    until("the owner sees it", || {
        let (ready, _, kept, moved) = a.now();
        ready && kept == 6 * MIB as u64 + 5 && moved > kept
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_nodes_and_without_the_meeting_point_it_comes_from_our_server() {
    let w = World::new("alone");
    assert!(w.get(9, BIG).await < Duration::from_secs(2));
    assert_eq!(w.given(9), 6);
    w.door.close(0_u8.into(), b"");
    assert!(w.get(8, BIG).await < Duration::from_secs(7));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_node_gives_a_part_and_our_server_the_rest() {
    let w = World::new("slow");
    // One piece takes 2.2 seconds.
    let _a = w.node(2, 4000).await;
    let took = w.get(9, BIG).await;
    assert!(took < Duration::from_secs(8), "{took:?}");
    let given = w.given(9);
    assert!((3..=5).contains(&given), "{given}");
}

// ── bad nodes ───────────────────────────────────────────────

/// What a bad node does with a request for a piece.
#[derive(Clone, Copy, Debug)]
enum Bad {
    False,
    OneByteAtATime,
    Silent,
    Endless,
    Empty,
}

async fn bad_node(w: &World, home: u8, bad: Bad, asked: Arc<AtomicU32>) -> (Endpoint, Connection) {
    let me = Identity::new().unwrap();
    let at = (Ipv4Addr::new(127, 0, 0, home), 0).into();
    let end = Endpoint::server(quic::server(&me, PIECES).unwrap(), at).unwrap();
    let config = quic::client(&w.id, MEET).unwrap();
    let c = end.connect_with(config, w.door.local_addr().unwrap(), "n3xu5");
    let c = c.unwrap().await.unwrap();
    let (mut to, _from) = c.open_bi().await.unwrap();
    let here = Say::Here {
        pass: pass::make(SECRET, now()),
        id: me.id(),
        list: 1,
    };
    quic::say(&mut to, &here).await.unwrap();
    let door = end.clone();
    tokio::spawn(async move {
        // It must live as long as the node.
        let _to = to;
        while let Some(incoming) = door.accept().await {
            let asked = asked.clone();
            tokio::spawn(async move {
                let c = incoming.await.unwrap();
                while let Ok((mut to, _asks)) = c.accept_bi().await {
                    asked.fetch_add(1, Ordering::Relaxed);
                    match bad {
                        Bad::False => {
                            let _ = to.write_all(&vec![7; MIB]).await;
                            let _ = to.finish();
                        }
                        Bad::OneByteAtATime => {
                            while to.write_all(&[7]).await.is_ok() {
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        }
                        Bad::Silent => tokio::time::sleep(Duration::from_secs(60)).await,
                        Bad::Endless => while to.write_all(&[7; 4096]).await.is_ok() {},
                        Bad::Empty => {
                            let _ = to.finish();
                        }
                    }
                }
            });
        }
    });
    (end, c)
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_nodes_cost_five_seconds_at_most_and_never_the_file() {
    let bad = [
        Bad::False,
        Bad::OneByteAtATime,
        Bad::Silent,
        Bad::Endless,
        Bad::Empty,
    ];
    let each = bad.map(|bad| {
        tokio::spawn(async move {
            let w = World::new(&format!("{bad:?}"));
            let asked = Arc::new(AtomicU32::new(0));
            let mut nodes = Vec::new();
            for home in 2..5 {
                nodes.push(bad_node(&w, home, bad, asked.clone()).await);
            }
            until("three are here", || w.meet.count() == 3).await;
            let took = w.get(9, BIG).await;
            assert!(took < Duration::from_secs(7), "{bad:?} {took:?}");
            assert_eq!(w.given(9), 6, "{bad:?}");
            // Each one got one chance.
            assert_eq!(asked.load(Ordering::Relaxed), 3, "{bad:?}");
        })
    });
    for one in each {
        one.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_node_helps_beside_bad_ones() {
    let w = World::new("mixed");
    let asked = Arc::new(AtomicU32::new(0));
    let _x = bad_node(&w, 3, Bad::False, asked.clone()).await;
    let _y = bad_node(&w, 4, Bad::Empty, asked).await;
    until("the bad ones are here", || w.meet.count() == 2).await;
    let _a = w.node(2, 400_000).await;
    w.get(9, BIG).await;
    assert_eq!(w.given(9), 0);
}

// ── moderation ──────────────────────────────────────────────

/// "Always able to moderate the main federated swarm" (Nova, 2026-12-30): a file that we take off the list is gone from
/// each node after one look at the list, one hour in the real node.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_goes_from_the_list_goes_from_the_nodes() {
    let w = World::new("taken");
    let hash = {
        let bytes = w.there(SMALL);
        n3xu5_swarm_base::hash(&bytes)
    };
    let a = w.node(2, 400_000).await;
    let on_disk = a.dir.join("files").join(&hash);
    assert!(on_disk.exists());
    let (end, nodes) = w.ask(9, 1).await;
    let c = connect(&end, &nodes.nodes[0]).await.unwrap();
    let ask = Request {
        token: unhex(&nodes.nodes[0].token).unwrap(),
        file: unhex(&hash).unwrap(),
        piece: 0,
    };
    assert_eq!(piece(&c, ask).await.unwrap().len(), MIB);

    std::fs::remove_file(w.dir.join("site/app/2027.1.6").join(SMALL)).unwrap();
    publish(&w.dir, 2);
    let start = Instant::now();
    until("it is gone from the disk", || !on_disk.exists()).await;
    assert!(start.elapsed() < Duration::from_secs(2));
    // Also for a guest who is there already.
    assert!(piece(&c, ask).await.is_none());
    // The meeting point brings nobody with the old list, and the other file is still there for those with the new one.
    until("the node is back with the new list", || w.meet.count() == 1).await;
    assert!(w.ask(8, 1).await.1.nodes.is_empty());
    w.get(7, BIG).await;
    assert_eq!(w.given(7), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_cannot_read_the_list_any_more_gives_nothing() {
    let w = World::new("stale");
    let a = w.node(2, 400_000).await;
    until("it says that it is ready", || a.now().0).await;
    std::fs::remove_file(w.dir.join("site/app/list.asc")).unwrap();
    // One failure is not the end.
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(w.meet.count(), 1);
    until("it left the meeting point", || w.meet.count() == 0).await;
    until("the owner sees it", || !a.now().0).await;
    // A thief of the server, with no key, does not bring it back.
    std::fs::write(w.dir.join("site/app/list.asc"), "x").unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(w.meet.count(), 0);
    publish(&w.dir, 3);
    until("it is back", || w.meet.count() == 1).await;
}

// ── strangers, and the limits of the owner ──────────────────

async fn connect(end: &Endpoint, node: &n3xu5_swarm_base::wire::Node) -> Option<Connection> {
    let config = quic::client(&node.id, PIECES).unwrap();
    let c = end.connect_with(config, node.at.into(), "n3xu5").unwrap();
    tokio::time::timeout(Duration::from_secs(2), c)
        .await
        .ok()?
        .ok()
}

async fn piece(c: &Connection, request: Request) -> Option<Vec<u8>> {
    let (mut to, mut from) = c.open_bi().await.ok()?;
    to.write_all(&request.bytes()).await.ok()?;
    to.finish().ok()?;
    let all = from.read_to_end(2 * MIB);
    tokio::time::timeout(Duration::from_secs(20), all)
        .await
        .ok()?
        .ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_guest_with_its_token_gets_something_and_only_our_files() {
    let w = World::new("guests");
    let a = w.node(2, 400_000).await;
    let (end, nodes) = w.ask(9, 1).await;
    let node = nodes.nodes[0].clone();
    // Somebody who knows all of it, but comes from another home: not even an answer.
    let other = Endpoint::client((Ipv4Addr::new(127, 0, 0, 8), 0).into()).unwrap();
    assert!(connect(&other, &node).await.is_none());

    let good = Request {
        token: unhex(&node.token).unwrap(),
        file: unhex(&n3xu5_swarm_base::hash(&w.there(BIG))).unwrap(),
        piece: 5,
    };
    // A false token ends the connection.
    let c = connect(&end, &node).await.unwrap();
    assert!(
        piece(
            &c,
            Request {
                token: [0; 16],
                ..good
            }
        )
        .await
        .is_none()
    );
    c.closed().await;
    // The good one.
    let c = connect(&end, &node).await.unwrap();
    assert!(piece(&c, good).await.unwrap() == w.there(BIG)[5 * MIB..]);
    assert!(piece(&c, good).await.is_some(), "it is still there");
    // Something that makes no sense ends the visit, so nobody can sit here for nothing.
    let bad = Request {
        file: [0; 32],
        ..good
    };
    assert!(piece(&c, bad).await.is_none());
    c.closed().await;
    // The token was for one connection. After it, this guest is a stranger too.
    assert!(connect(&end, &node).await.is_none());
    // One chair for each home.
    let (end, nodes) = w.ask(9, 1).await;
    let first = connect(&end, &nodes.nodes[0]).await.unwrap();
    let (end2, nodes) = w.ask(9, 1).await;
    assert!(connect(&end2, &nodes.nodes[0]).await.is_none());
    first.close(0_u8.into(), b"");
    until("the chair is free", || a.people() == 0).await;
    for piece_ in [6, u32::MAX] {
        let (end, nodes) = w.ask(9, 1).await;
        let c = connect(&end, &nodes.nodes[0]).await.unwrap();
        let bad = Request {
            token: unhex(&nodes.nodes[0].token).unwrap(),
            piece: piece_,
            ..good
        };
        assert!(piece(&c, bad).await.is_none());
        c.closed().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_speed_and_the_month_of_the_owner_hold() {
    let w = World::new("limits");
    let a = w.node(2, 4000).await;
    let (end, nodes) = w.ask(9, 1).await;
    let node = nodes.nodes[0].clone();
    let c = connect(&end, &node).await.unwrap();
    let ask = Request {
        token: unhex(&node.token).unwrap(),
        file: unhex(&n3xu5_swarm_base::hash(&w.there(BIG))).unwrap(),
        piece: 0,
    };
    let start = Instant::now();
    piece(&c, ask).await.unwrap();
    let took = start.elapsed().as_secs_f64();
    assert!(
        (1.6..3.5).contains(&took),
        "4 Mbit/s: 2.2 seconds, not {took}"
    );
    let speed = a.now().1;
    assert!((800..6000).contains(&speed), "the owner sees {speed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_month_counts_what_goes_and_nothing_goes_after_its_end() {
    let w = World::new("month");
    let kept = 6 * MIB as u64 + 5;
    let work = Work::Node {
        speed: 8000,
        // Its own files, and approximately two pieces.
        month: 1000 + kept + 2 * MIB as u64,
        disk: 1 << 40,
    };
    let mut start = w.start(2, work);
    let month = jiff::ZonedDateTime::now().strftime("%Y-%m").to_string();
    start.used = Month::default().with(&month, 1000);
    let a = Home::start(start);
    until("the node is ready", || w.meet.count() == 1).await;
    let hash = unhex(&n3xu5_swarm_base::hash(&w.there(BIG))).unwrap();
    // Somebody who leaves after the first bytes costs these bytes, and not a full piece.
    let (end, nodes) = w.ask(9, 1).await;
    let c = connect(&end, &nodes.nodes[0]).await.unwrap();
    let ask = Request {
        token: unhex(&nodes.nodes[0].token).unwrap(),
        file: hash,
        piece: 0,
    };
    let (mut to, mut from) = c.open_bi().await.unwrap();
    to.write_all(&ask.bytes()).await.unwrap();
    from.read_exact(&mut [0; 1]).await.unwrap();
    c.close(0_u8.into(), b"");
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let moved = a.now().3 - kept;
    assert!((1..MIB as u64 * 9 / 10).contains(&moved), "{moved}");

    let (end, nodes) = w.ask(8, 1).await;
    let c = connect(&end, &nodes.nodes[0]).await.unwrap();
    let ask = Request {
        token: unhex(&nodes.nodes[0].token).unwrap(),
        ..ask
    };
    piece(&c, ask).await.unwrap();
    assert!(piece(&c, ask).await.is_none());
    c.closed().await;
    until("the count is at the end", || {
        a.now().3 > kept + MIB as u64 * 19 / 10
    })
    .await;
    assert!(a.now().3 <= kept + 2 * MIB as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_keeps_only_what_the_owner_gives_room_for() {
    let w = World::new("disk");
    let work = Work::Node {
        speed: 1000,
        month: 1 << 40,
        disk: 2 * MIB as u64,
    };
    let start = w.start(2, work);
    // The owner had more room before.
    let files = start.order.folder.join("files");
    std::fs::create_dir(&files).unwrap();
    let big = files.join(n3xu5_swarm_base::hash(&w.there(BIG)));
    std::fs::write(&big, w.there(BIG)).unwrap();
    let a = Home::start(start);
    until("the node is ready", || w.meet.count() == 1).await;
    until("the state", || a.now().2 == MIB as u64).await;
    assert_eq!(std::fs::read_dir(files).unwrap().count(), 1);
    assert_eq!(w.given(2), 1);
}

/// Our server names the meeting point. If somebody breaks into it, no packet goes to the home network.
#[tokio::test(flavor = "multi_thread")]
async fn a_meeting_point_in_the_home_network_gets_no_packet() {
    let w = World::new("inside");
    let trap = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    trap.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let SocketAddr::V4(at) = trap.local_addr().unwrap() else {
        panic!();
    };
    let work = Work::Node {
        speed: 1000,
        month: 1 << 40,
        disk: 1 << 40,
    };
    let mut helps = w.start(2, work);
    let mut gets = w.start(9, Work::Get { name: SMALL.into() });
    helps.order.meet.at = at;
    gets.order.meet.at = at;
    let real = n3xu5_swarm_base::wire::is_public;
    tokio::spawn(async move {
        let rules = Rules {
            can_meet: real,
            ..quick()
        };
        node(&helps, rules, &|_| true).await.unwrap();
    });
    get(&gets, SMALL, real).await.unwrap();
    let heard = tokio::task::spawn_blocking(move || trap.recv(&mut [0; 2000])).await;
    assert!(heard.unwrap().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn when_the_add_on_goes_away_the_node_ends_and_makes_nothing_new() {
    let w = World::new("away");
    let a = w.node(2, 1000).await;
    std::fs::remove_dir_all(&a.dir).unwrap();
    tokio::time::timeout(Duration::from_secs(5), a.run)
        .await
        .expect("the node ends")
        .unwrap();
    until("the meeting point knows it", || w.meet.count() == 0).await;
    assert!(!a.dir.exists());
}
