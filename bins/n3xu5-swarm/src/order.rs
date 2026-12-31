//! What the keeper tells the worker, one line of JSON at its start, and the few words that come back.

use std::net::{IpAddr, Ipv4Addr, SocketAddrV4, UdpSocket};
use std::num::NonZeroU32;
use std::path::PathBuf;

use n3xu5_swarm_base::gate::{Month, Now, Settings, Wait};
use serde::{Deserialize, Serialize};

/// The connection that the worker uses. It never uses another one: when this one goes, for example a VPN, no packet of
/// the worker goes out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    pub ip: Ipv4Addr,
    pub interface: String,
    pub index: u32,
}

/// The pass of a member, and where our meeting point is. An app gives it each day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub pass: String,
    pub meet: Option<Point>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub at: SocketAddrV4,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Work {
    Node { speed: u32, month: u64, disk: u64 },
    Get { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    /// The folder of the worker.
    pub folder: PathBuf,
    /// The address of our server for files.
    pub files: String,
    pub way: Way,
    pub pass: String,
    pub meet: Point,
    pub work: Work,
}

/// The one line that a worker reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub order: Order,
    /// What went in and out before.
    pub used: Month,
    /// The addresses of our server. The worker asks nobody for them: such a question can go out on another connection.
    pub server: Vec<IpAddr>,
}

/// What a worker says. The keeper believes none of it more than it must: a broken worker can say all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Word {
    /// The state of a node, each second.
    Now {
        ready: bool,
        speed: u32,
        people: u32,
        kept: u64,
        /// All bytes since it started, in and out.
        moved: u64,
    },
    /// The file is there, as [`got`].
    Got,
}

/// `false` if nobody hears it any more.
pub type Tell = dyn Fn(&Word) -> bool + Send + Sync;

/// The name of a file that a worker got, in its folder.
pub fn got(name: &str) -> String {
    format!("got-{name}")
}

impl Ticket {
    /// Today's, or yesterday's.
    pub fn is_fresh(&self, now: i64) -> bool {
        let day = self.pass.split('.').next().and_then(|d| d.parse().ok());
        day.is_some_and(|day: i64| (0..=1).contains(&(now.div_euclid(86_400) - day)))
    }
}

/// What a computer is told to do now, or why it does nothing.
pub struct Ask<'a> {
    pub settings: &'a Settings,
    pub now: &'a Now,
    pub way: Option<&'a Way>,
    pub ticket: Option<&'a Ticket>,
    pub seconds: i64,
    pub folder: PathBuf,
    pub files: &'a str,
}

impl Ask<'_> {
    /// To be a node, if `used` bytes went in and out this month.
    pub fn node(self, used: u64) -> Result<Order, Wait> {
        self.settings.may_help(self.now, used)?;
        let s = self.settings;
        let work = Work::Node {
            speed: s.speed,
            month: s.month_bytes(),
            disk: s.disk_bytes(),
        };
        self.order(work)
    }

    /// To get a file from nodes too.
    pub fn get(self, name: &str) -> Result<Order, Wait> {
        self.settings.may_get(self.now)?;
        let name = name.to_string();
        self.order(Work::Get { name })
    }

    fn order(self, work: Work) -> Result<Order, Wait> {
        let fresh = self.ticket.filter(|t| t.is_fresh(self.seconds));
        let ticket = fresh.ok_or(Wait::Pass)?;
        Ok(Order {
            folder: self.folder,
            files: self.files.to_string(),
            way: self.way.ok_or(Wait::NoConnection)?.clone(),
            pass: ticket.pass.clone(),
            meet: ticket.meet.clone().ok_or(Wait::Server)?,
            work,
        })
    }
}

impl Way {
    /// A socket that stays on this connection.
    pub fn socket(&self) -> std::io::Result<UdpSocket> {
        use socket2::{Domain, Protocol, Socket, Type};
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        // On Windows, the address alone does this.
        #[cfg(target_os = "linux")]
        socket.bind_device(Some(self.interface.as_bytes()))?;
        #[cfg(target_os = "macos")]
        socket.bind_device_by_index_v4(NonZeroU32::new(self.index))?;
        let _ = NonZeroU32::new(self.index);
        socket.bind(&SocketAddrV4::new(self.ip, 0).into())?;
        socket.set_nonblocking(true)?;
        Ok(socket.into())
    }
}

#[cfg(test)]
mod tests {
    use n3xu5_swarm_base::gate::Network;
    use n3xu5_swarm_base::pass;

    use super::*;

    #[test]
    fn a_worker_starts_only_when_all_is_there() {
        let network = Network {
            id: "home".into(),
            name: "Wi-Fi".into(),
        };
        let settings = Settings {
            help: true,
            networks: vec![network.clone()],
            ..Settings::default()
        };
        let now = Now {
            minute: 0,
            month: "2027-01".into(),
            on_battery: Some(false),
            metered: None,
            network: Some(network),
        };
        let way = Way {
            ip: [192, 0, 2, 1].into(),
            interface: "wlan0".into(),
            index: 3,
        };
        let seconds = 20_000 * 86_400 + 60;
        let mut ticket = Ticket {
            pass: pass::make(b"secret", seconds),
            meet: Some(Point {
                at: "192.0.2.9:4443".parse().unwrap(),
                id: "x".into(),
            }),
        };
        let ask = |ticket: Option<&Ticket>, way: Option<&Way>, seconds| {
            let ask = Ask {
                settings: &settings,
                now: &now,
                way,
                ticket,
                seconds,
                folder: "/f".into(),
                files: "https://files.example",
            };
            ask.node(0).map(|o| o.work)
        };
        let work = Work::Node {
            speed: 1000,
            month: 10_000_000_000,
            disk: 1_000_000_000,
        };
        assert_eq!(ask(Some(&ticket), Some(&way), seconds), Ok(work.clone()));
        assert_eq!(ask(Some(&ticket), Some(&way), seconds + 86_400), Ok(work));
        let day = 86_400;
        for seconds in [seconds + 2 * day, seconds - day] {
            assert_eq!(ask(Some(&ticket), Some(&way), seconds), Err(Wait::Pass));
        }
        assert_eq!(ask(None, Some(&way), seconds), Err(Wait::Pass));
        assert_eq!(ask(Some(&ticket), None, seconds), Err(Wait::NoConnection));
        // The operator turned swarm off.
        ticket.meet = None;
        assert_eq!(ask(Some(&ticket), Some(&way), seconds), Err(Wait::Server));
    }
}
