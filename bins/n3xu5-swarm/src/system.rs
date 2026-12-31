//! What the keeper sees of the computer: its connection, its power, its clock.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

use n3xu5_swarm_base::gate::{Network, Now};
use netdev::Interface;

use crate::order::Way;

/// Power and cost change rarely, and to ask for them takes more work.
const SLOW: Duration = Duration::from_secs(10);
/// A part of the system that does not answer.
const PATIENCE: Duration = Duration::from_secs(3);
const LATER: Duration = Duration::from_secs(300);

/// Do this, but do not wait longer than `time` for it.
pub fn within<T: Send + 'static>(
    time: Duration,
    what: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tell, hears) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(what()));
    hears.recv_timeout(time).ok()
}

#[derive(Default)]
pub struct System {
    /// Until when it is good, the battery, and the cost.
    slow: Option<(Instant, Option<bool>, Option<bool>)>,
    /// The connection has no router that we could know again, so it is probably a VPN.
    pub vpn: bool,
}

impl System {
    pub fn look(&mut self) -> (Now, Option<Way>) {
        let interface = in_use();
        let slow = self.slow.filter(|(until, ..)| Instant::now() < *until);
        let (until, on_battery, metered) = slow.unwrap_or_else(|| {
            let said = within(PATIENCE, || (on_battery(), metered()));
            let until = Instant::now() + if said.is_some() { SLOW } else { LATER };
            let (on_battery, metered) = said.unwrap_or_default();
            (until, on_battery, metered)
        });
        self.slow = Some((until, on_battery, metered));
        self.vpn = interface.as_ref().is_some_and(|(i, _)| !has_router(i));
        let mobile = interface.as_ref().is_some_and(|(i, _)| is_mobile(&i.name));
        let zone = jiff::ZonedDateTime::now();
        let now = Now {
            minute: zone.hour() as u16 * 60 + zone.minute() as u16,
            month: zone.strftime("%Y-%m").to_string(),
            on_battery,
            metered: if mobile { Some(true) } else { metered },
            network: interface.as_ref().and_then(|(i, ip)| network(i, *ip)),
        };
        let way = interface.map(|(i, ip)| Way {
            ip,
            interface: i.name,
            index: i.index,
        });
        (now, way)
    }
}

/// The interface that goes to the internet now, and our address on it. This sends no packet.
fn in_use() -> Option<(Interface, Ipv4Addr)> {
    let ask = UdpSocket::bind("0.0.0.0:0").ok()?;
    ask.connect("1.1.1.1:443").ok()?;
    let IpAddr::V4(ip) = ask.local_addr().ok()?.ip() else {
        return None;
    };
    let mut all = netdev::get_interfaces().into_iter();
    let interface = all.find(|i| i.ipv4.iter().any(|net| net.addr() == ip))?;
    Some((interface, ip))
}

fn has_router(i: &Interface) -> bool {
    let named = i.gateway.as_ref().is_some_and(|g| !g.ipv4.is_empty());
    named && !i.is_point_to_point()
}

/// The name that a network has each time: the router's own number for a normal network. A VPN has no such router, so its
/// name and our address in it count. Nothing of this leaves the computer.
fn network(i: &Interface, ip: Ipv4Addr) -> Option<Network> {
    let label = i.friendly_name.clone().unwrap_or_else(|| i.name.clone());
    let id = match &i.gateway {
        Some(router) if has_router(i) => {
            // The system does not know the router yet: look again in a moment.
            if router.mac_addr == netdev::MacAddr::zero() {
                return None;
            }
            format!("router {}", router.mac_addr)
        }
        _ => format!("no router {label} {ip}"),
    };
    Some(Network {
        id: n3xu5_swarm_base::hash(id.as_bytes())[..32].to_string(),
        name: label,
    })
}

/// Modems and shared phones on Linux, whatever the system says of them.
fn is_mobile(name: &str) -> bool {
    cfg!(target_os = "linux")
        && ["ww", "ppp", "bnep", "usb"]
            .iter()
            .any(|p| name.starts_with(p))
}

#[cfg(target_os = "linux")]
fn on_battery() -> Option<bool> {
    let supplies = match std::fs::read_dir("/sys/class/power_supply") {
        Ok(all) => all,
        // A computer with no such thing at all has no battery.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    let of = supplies.flatten().map(|s| {
        let read = |name| std::fs::read_to_string(s.path().join(name)).unwrap_or_default();
        [read("type"), read("scope"), read("status")]
    });
    Some(is_discharging(of))
}

/// From the type, the scope and the state of each supply. The battery of a mouse does not count.
#[cfg(target_os = "linux")]
fn is_discharging(supplies: impl IntoIterator<Item = [String; 3]>) -> bool {
    supplies.into_iter().any(|[kind, scope, state]| {
        kind.trim() == "Battery" && scope.trim() != "Device" && state.trim() == "Discharging"
    })
}

#[cfg(target_os = "macos")]
fn on_battery() -> Option<bool> {
    let said = std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output()
        .ok()?;
    let said = String::from_utf8_lossy(&said.stdout);
    match (
        said.contains("'AC Power'"),
        said.contains("'Battery Power'"),
    ) {
        (true, _) => Some(false),
        (_, true) => Some(true),
        _ => None,
    }
}

#[cfg(windows)]
fn on_battery() -> Option<bool> {
    use windows::System::Power::{PowerManager, PowerSupplyStatus};
    let supply = PowerManager::PowerSupplyStatus().ok()?;
    Some(supply == PowerSupplyStatus::NotPresent)
}

/// NetworkManager says it, where it is.
#[cfg(target_os = "linux")]
fn metered() -> Option<bool> {
    let name = "org.freedesktop.NetworkManager";
    let bus = zbus::blocking::Connection::system().ok()?;
    let manager = zbus::blocking::Proxy::new(&bus, name, "/org/freedesktop/NetworkManager", name);
    match manager.ok()?.get_property::<u32>("Metered").ok()? {
        1 | 3 => Some(true),
        2 | 4 => Some(false),
        _ => None,
    }
}

/// A Mac has no command that says it.
#[cfg(target_os = "macos")]
fn metered() -> Option<bool> {
    None
}

#[cfg(windows)]
fn metered() -> Option<bool> {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    let cost = profile.GetConnectionCost().ok()?.NetworkCostType().ok()?;
    Some(cost == NetworkCostType::Fixed || cost == NetworkCostType::Variable)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn only_a_battery_of_the_computer_that_empties_counts() {
        let of =
            |all: &[[&str; 3]]| is_discharging(all.iter().map(|s| s.map(|t| format!("{t}\n"))));
        assert!(!of(&[]));
        assert!(!of(&[["Mains", "", ""], ["Battery", "", "Charging"]]));
        assert!(!of(&[
            ["Battery", "", "Full"],
            ["Battery", "", "Not charging"]
        ]));
        assert!(of(&[
            ["Mains", "", ""],
            ["Battery", "System", "Discharging"]
        ]));
        assert!(!of(&[["Battery", "Device", "Discharging"]]));
    }

    #[test]
    fn a_modem_is_mobile_and_a_normal_card_is_not() {
        for name in ["wwan0", "wwp0s20", "ppp0", "bnep0", "usb0"] {
            assert!(is_mobile(name), "{name}");
        }
        for name in ["wlan0", "wlp2s0", "eth0", "enp3s0", "wg0", "tun0"] {
            assert!(!is_mobile(name), "{name}");
        }
    }
}
