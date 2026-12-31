//! Two devices behind home routers cannot find each other. Both can reach this program. It sees the public address of
//! each, and tells the two of each other at the same moment.
//!
//! **What it knows:** the address of each node that is connected now, a name that the node made at its start, and the
//! number of its list. All of it is in memory, goes when the connection ends, and is never written or said. It gives only
//! addresses that it saw itself, so nobody can point nodes at a victim.
//!
//! **What it cannot stop:** a member who asks many times, and collects the addresses of nodes. The limits make this slow.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use n3xu5_swarm_base::quic::{self, Failure, Identity};
use n3xu5_swarm_base::wire::{MEET, Meeting, NODES, Node, Nodes, Say};
use n3xu5_swarm_base::{hex, pass, unhex};
use quinn::{Connection, Endpoint, Incoming};
use rand::Rng as _;
use rand::seq::IteratorRandom as _;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

/// Nodes behind one address, for example in a shared house.
const PER_ADDRESS: usize = 4;
const NODES_MAX: usize = 5000;
/// Connections that did not show a pass yet.
const STRANGERS: usize = 2000;
/// Connections from one address in a minute.
const PER_MINUTE: u32 = 20;
/// Meetings that one node gets in a minute, so that nobody can fill a home connection with strangers.
const MEETINGS: u32 = 30;
const MINUTE: Duration = Duration::from_secs(60);
/// A device says what it wants in this time.
const SAYS: Duration = Duration::from_secs(5);

/// Who gets nothing: the operator can always moderate the swarm (Nova, 2026-12-30).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refused {
    all: bool,
    parts: Vec<(u32, u32)>,
    nodes: Vec<String>,
}

impl Refused {
    pub fn all() -> Refused {
        Refused {
            all: true,
            ..Refused::default()
        }
    }

    /// One on each line. `#` starts a note. `None` if a line makes no sense: then nothing of it counts.
    pub fn read(text: &str) -> Option<Refused> {
        let mut refused = Refused::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line == "*" {
                refused.all = true;
            } else if unhex::<32>(line).is_some() {
                refused.nodes.push(line.to_string());
            } else {
                let (ip, bits) = line.split_once('/').unwrap_or((line, "32"));
                let ip: Ipv4Addr = ip.parse().ok()?;
                let bits: u32 = bits.parse().ok().filter(|b| *b <= 32)?;
                let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
                refused.parts.push((u32::from(ip) & mask, mask));
            }
        }
        Some(refused)
    }

    fn has(&self, ip: Ipv4Addr, id: &str) -> bool {
        self.all
            || self.nodes.iter().any(|n| n == id)
            || self
                .parts
                .iter()
                .any(|(part, mask)| u32::from(ip) & mask == *part)
    }
}

/// So many in a minute.
struct Rate {
    since: Instant,
    count: u32,
}

impl Rate {
    fn new() -> Rate {
        Rate {
            since: Instant::now(),
            count: 0,
        }
    }

    fn one_more(&mut self, most: u32) -> bool {
        if self.since.elapsed() >= MINUTE {
            *self = Rate::new();
        }
        self.count += 1;
        self.count <= most
    }
}

struct Present {
    at: SocketAddrV4,
    list: u64,
    tell: mpsc::Sender<Meeting>,
    rate: Rate,
    connection: Connection,
}

#[derive(Default)]
struct Room {
    nodes: HashMap<String, Present>,
    callers: HashMap<Ipv4Addr, Rate>,
    refused: Refused,
}

pub struct Meet {
    secret: Vec<u8>,
    /// Which addresses can meet: those of the open internet. A test on one computer has others.
    can_meet: fn(Ipv4Addr) -> bool,
    room: Mutex<Room>,
    strangers: Arc<Semaphore>,
}

fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

impl Meet {
    pub fn new(secret: Vec<u8>, can_meet: fn(Ipv4Addr) -> bool) -> Arc<Meet> {
        Arc::new(Meet {
            secret,
            can_meet,
            room: Mutex::default(),
            strangers: Arc::new(Semaphore::new(STRANGERS)),
        })
    }

    fn room(&self) -> MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many nodes are here.
    pub fn count(&self) -> usize {
        self.room().nodes.len()
    }

    /// From now on these get nothing, and those of them that are here must go.
    pub fn refuse(&self, refused: Refused) {
        let mut room = self.room();
        room.nodes.retain(|id, node| {
            let stays = !refused.has(*node.at.ip(), id);
            if !stays {
                node.connection.close(0_u8.into(), b"");
            }
            stays
        });
        room.refused = refused;
    }

    /// Forget who called more than a minute ago.
    pub fn forget(&self) {
        let mut room = self.room();
        room.callers.retain(|_, rate| rate.since.elapsed() < MINUTE);
    }

    /// Start to listen. It goes on in the background until the endpoint closes.
    pub fn open(self: &Arc<Meet>, at: SocketAddr, me: &Identity) -> Result<Endpoint, Failure> {
        let end = Endpoint::server(quic::server(me, MEET)?, at)?;
        let (meet, door) = (self.clone(), end.clone());
        tokio::spawn(async move {
            while let Some(incoming) = door.accept().await {
                meet.clone().greet(incoming);
            }
        });
        Ok(end)
    }

    fn greet(self: Arc<Meet>, incoming: Incoming) {
        // First show that this is your address. So nobody can use another person's.
        if !incoming.remote_address_validated() {
            let _ = incoming.retry();
            return;
        }
        let Some(at) = v4(incoming.remote_address()) else {
            return incoming.refuse();
        };
        let ip = *at.ip();
        {
            let mut room = self.room();
            let good = (self.can_meet)(ip) && !room.refused.has(ip, "");
            let rate = room.callers.entry(ip).or_insert_with(Rate::new);
            if !good || !rate.one_more(PER_MINUTE) {
                return incoming.refuse();
            }
        }
        let Ok(stranger) = self.strangers.clone().try_acquire_owned() else {
            return incoming.refuse();
        };
        tokio::spawn(async move {
            // Whatever goes wrong, the other side learns nothing and this program says nothing.
            let _ = self.serve(incoming, at, stranger).await;
        });
    }

    async fn serve(
        &self,
        incoming: Incoming,
        at: SocketAddrV4,
        stranger: OwnedSemaphorePermit,
    ) -> Result<(), Failure> {
        let (connection, (mut to, mut from), said) = tokio::time::timeout(SAYS, async {
            let connection = incoming.await?;
            let (to, mut from) = connection.accept_bi().await?;
            let said = quic::line::<Say>(&mut from, &mut Vec::new()).await;
            Ok::<_, Failure>((connection, (to, from), said))
        })
        .await??;
        let _ = from.stop(0_u8.into());
        drop(stranger);
        match said {
            Some(Say::Here { pass, id, list }) if pass::is_good(&self.secret, &pass, now()) => {
                let (tell, mut hears) = mpsc::channel(NODES);
                if !self.arrives(id.clone(), at, list, tell, connection.clone()) {
                    connection.close(1_u8.into(), b"");
                    return Ok(());
                }
                loop {
                    let meeting = tokio::select! {
                        m = hears.recv() => m,
                        _ = connection.closed() => None,
                    };
                    let Some(meeting) = meeting else { break };
                    if quic::say(&mut to, &meeting).await.is_err() {
                        break;
                    }
                }
                self.leaves(&id, &connection);
            }
            Some(Say::Ask { pass, list }) if pass::is_good(&self.secret, &pass, now()) => {
                let nodes = self.introduce(at, list);
                quic::say(&mut to, &nodes).await?;
                to.finish()?;
                let _ = tokio::time::timeout(SAYS, to.stopped()).await;
            }
            _ => {}
        }
        connection.close(0_u8.into(), b"");
        Ok(())
    }

    fn arrives(
        &self,
        id: String,
        at: SocketAddrV4,
        list: u64,
        tell: mpsc::Sender<Meeting>,
        connection: Connection,
    ) -> bool {
        let mut room = self.room();
        let beside = room.nodes.values().filter(|n| n.at.ip() == at.ip());
        let full = beside.count() >= PER_ADDRESS || room.nodes.len() >= NODES_MAX;
        // A name that is here already belongs to the one who has it.
        if full
            || unhex::<32>(&id).is_none()
            || room.nodes.contains_key(&id)
            || room.refused.has(*at.ip(), &id)
        {
            return false;
        }
        let node = Present {
            at,
            list,
            tell,
            rate: Rate::new(),
            connection,
        };
        room.nodes.insert(id, node);
        true
    }

    fn leaves(&self, id: &str, connection: &Connection) {
        let mut room = self.room();
        let same = |n: &Present| n.connection.stable_id() == connection.stable_id();
        if room.nodes.get(id).is_some_and(same) {
            room.nodes.remove(id);
        }
    }

    /// Up to three nodes by chance, with the same list and not in the same home. Each hears who comes.
    fn introduce(&self, from: SocketAddrV4, list: u64) -> Nodes {
        let mut rng = rand::thread_rng();
        let mut room = self.room();
        let fits = |n: &&mut Present| n.list == list && n.at.ip() != from.ip();
        let some = {
            let all = room.nodes.iter_mut().filter(|(_, n)| fits(n));
            all.choose_multiple(&mut rng, NODES)
        };
        let nodes = some.into_iter().filter_map(|(id, node)| {
            let token = hex(&rng.r#gen::<[u8; 16]>());
            let meeting = Meeting {
                from,
                token: token.clone(),
            };
            let hears = node.rate.one_more(MEETINGS) && node.tell.try_send(meeting).is_ok();
            hears.then(|| Node {
                at: node.at,
                id: id.clone(),
                token,
            })
        });
        Nodes {
            nodes: nodes.collect(),
        }
    }
}

/// The IPv4 address, also when a socket for both kinds shows it inside an IPv6 one.
fn v4(at: SocketAddr) -> Option<SocketAddrV4> {
    let ip = match at.ip() {
        IpAddr::V4(ip) => ip,
        IpAddr::V6(ip) => ip.to_ipv4_mapped()?,
    };
    Some(SocketAddrV4::new(ip, at.port()))
}
