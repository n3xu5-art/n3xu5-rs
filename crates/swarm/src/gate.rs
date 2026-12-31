//! What the owner permits, and whether the node may run now. No IO and no clock of its own, so each limit is tested.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const GB: u64 = 1_000_000_000;

/// The choices of the owner. The start values are those of the design, §4: all off, and low.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// This computer helps n3xu5.
    pub help: bool,
    /// Also get n3xu5's files from other members.
    pub get: bool,
    /// The networks where it may do that.
    pub networks: Vec<Network>,
    /// Upload, in kbit/s.
    pub speed: u32,
    /// Data each month, in GB: in and out.
    pub month: u32,
    /// Files that it keeps, in GB.
    pub disk: u32,
    /// Only between these two times of the day, in minutes. The second can be on the next day.
    pub hours: Option<(u16, u16)>,
    /// Also when the computer uses its battery.
    pub battery: bool,
    /// Also on a connection that the system marks as mobile or metered.
    pub metered: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            help: false,
            get: false,
            networks: Vec::new(),
            speed: 1000,
            month: 10,
            disk: 1,
            hours: None,
            battery: false,
            metered: false,
        }
    }
}

/// A connection, as the owner knows it. `id` is the same each time that the computer is on this network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    pub id: String,
    pub name: String,
}

/// How the computer is at this moment. `None` is "the system did not say".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Now {
    /// Minutes since midnight, and the month as `2027-01`, both on the owner's own clock.
    pub minute: u16,
    pub month: String,
    pub on_battery: Option<bool>,
    pub metered: Option<bool>,
    pub network: Option<Network>,
}

/// Why the node does nothing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wait {
    Off,
    Hours,
    Battery,
    Metered,
    Network,
    NoConnection,
    Month,
    /// No n3xu5 app gave the pass in the last days.
    Pass,
    /// Our server does not answer, or says that swarm is off.
    Server,
    /// The system did not put the node in its closed box.
    Box,
}

impl Settings {
    /// Whether the node may give files now, if `used` bytes went in and out this month.
    pub fn may_help(&self, now: &Now, used: u64) -> Result<(), Wait> {
        if !self.help {
            return Err(Wait::Off);
        }
        self.on_network(now)?;
        if let Some((from, to)) = self.hours {
            let inside = if from <= to {
                (from..to).contains(&now.minute)
            } else {
                now.minute >= from || now.minute < to
            };
            if !inside {
                return Err(Wait::Hours);
            }
        }
        // If the system does not say it, the node does not guess.
        if !self.battery && now.on_battery != Some(false) {
            return Err(Wait::Battery);
        }
        if used >= self.month_bytes() {
            return Err(Wait::Month);
        }
        Ok(())
    }

    /// Whether this computer may get files from others now. This shows its address to them, as helping does.
    pub fn may_get(&self, now: &Now) -> Result<(), Wait> {
        if !self.get {
            return Err(Wait::Off);
        }
        self.on_network(now)
    }

    fn on_network(&self, now: &Now) -> Result<(), Wait> {
        let network = now.network.as_ref().ok_or(Wait::NoConnection)?;
        if !self.networks.iter().any(|n| n.id == network.id) {
            return Err(Wait::Network);
        }
        // Many systems do not say this of a normal connection, so only a clear yes counts.
        if !self.metered && now.metered == Some(true) {
            return Err(Wait::Metered);
        }
        Ok(())
    }

    pub fn month_bytes(&self) -> u64 {
        u64::from(self.month) * GB
    }

    pub fn disk_bytes(&self) -> u64 {
        u64::from(self.disk) * GB
    }
}

/// What went in and out this month.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Month {
    pub month: String,
    pub bytes: u64,
}

impl Month {
    /// The bytes of `month`. A clock that goes back does not give a second month.
    pub fn used(&self, month: &str) -> u64 {
        if month > self.month.as_str() {
            0
        } else {
            self.bytes
        }
    }

    #[must_use]
    pub fn with(&self, month: &str, bytes: u64) -> Month {
        // After a clock that was years ahead one time, the next month must start at zero again.
        let number = |m: &str| -> Option<u32> {
            let (year, month) = m.split_once('-')?;
            Some(year.parse::<u32>().ok()? * 12 + month.parse::<u32>().ok()?)
        };
        let false_clock = number(&self.month) > number(month).map(|n| n + 1);
        let last = if false_clock { "" } else { self.month.as_str() };
        Month {
            month: last.max(month).to_string(),
            bytes: self.used(month).saturating_add(bytes),
        }
    }
}

/// Keeps the upload under a speed. It never saves up more than half a second.
#[derive(Debug)]
pub struct Bucket {
    /// When the bytes that it let through are gone.
    free: Instant,
}

impl Bucket {
    pub fn new(now: Instant) -> Bucket {
        Bucket { free: now }
    }

    /// How long to wait before `bytes` more may go, at `kbit` kbit/s.
    pub fn wait(&mut self, bytes: usize, kbit: u32, now: Instant) -> Duration {
        let start = self.free.max(now - Duration::from_millis(500));
        let takes = bytes as f64 * 8.0 / (f64::from(kbit.max(1)) * 1000.0);
        self.free = start + Duration::from_secs_f64(takes);
        self.free.saturating_duration_since(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> Network {
        Network {
            id: "home".into(),
            name: "Wi-Fi".into(),
        }
    }

    fn now() -> Now {
        Now {
            minute: 12 * 60,
            month: "2027-01".into(),
            on_battery: Some(false),
            metered: Some(false),
            network: Some(home()),
        }
    }

    fn on() -> Settings {
        Settings {
            help: true,
            get: true,
            networks: vec![home()],
            ..Settings::default()
        }
    }

    #[test]
    fn at_the_start_all_is_off_and_low() {
        let s = Settings::default();
        assert_eq!(s.may_help(&now(), 0), Err(Wait::Off));
        assert_eq!(s.may_get(&now()), Err(Wait::Off));
        assert_eq!((s.speed, s.month, s.disk), (1000, 10, 1));
        // An empty file, or one of an older version, turns nothing on.
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), s);
        // The two switches do not turn each other on.
        let help = Settings { get: false, ..on() };
        assert_eq!(help.may_help(&now(), 0), Ok(()));
        assert_eq!(help.may_get(&now()), Err(Wait::Off));
        let get = Settings {
            help: false,
            ..on()
        };
        assert_eq!(get.may_help(&now(), 0), Err(Wait::Off));
        assert_eq!(get.may_get(&now()), Ok(()));
    }

    #[test]
    fn only_on_a_network_that_the_owner_chose() {
        let mut n = now();
        assert_eq!(on().may_help(&n, 0), Ok(()));
        // At work, with the same name.
        n.network.as_mut().unwrap().id = "work".into();
        assert_eq!(on().may_help(&n, 0), Err(Wait::Network));
        assert_eq!(on().may_get(&n), Err(Wait::Network));
        n.network = None;
        assert_eq!(on().may_help(&n, 0), Err(Wait::NoConnection));
        assert_eq!(on().may_get(&n), Err(Wait::NoConnection));
    }

    #[test]
    fn a_metered_connection_and_the_battery_stop_it() {
        let mut n = now();
        n.metered = Some(true);
        assert_eq!(on().may_help(&n, 0), Err(Wait::Metered));
        assert_eq!(on().may_get(&n), Err(Wait::Metered));
        let s = Settings {
            metered: true,
            ..on()
        };
        assert_eq!(s.may_help(&n, 0), Ok(()));
        n.metered = None;
        assert_eq!(on().may_help(&n, 0), Ok(()));
        // The battery: when the system does not say, the node waits.
        for power in [Some(true), None] {
            n.on_battery = power;
            assert_eq!(on().may_help(&n, 0), Err(Wait::Battery));
            let s = Settings {
                battery: true,
                ..on()
            };
            assert_eq!(s.may_help(&n, 0), Ok(()));
        }
    }

    #[test]
    fn the_hours_can_go_over_midnight() {
        let at = |hours, h: u16, m: u16| {
            let s = Settings {
                hours: Some(hours),
                ..on()
            };
            let n = Now {
                minute: h * 60 + m,
                ..now()
            };
            s.may_help(&n, 0).is_ok()
        };
        let day = (9 * 60, 17 * 60);
        assert!(at(day, 9, 0) && at(day, 16, 59));
        assert!(!at(day, 8, 59) && !at(day, 17, 0));
        let night = (22 * 60, 6 * 60);
        assert!(at(night, 22, 0) && at(night, 0, 0) && at(night, 5, 59));
        assert!(!at(night, 6, 0) && !at(night, 21, 59));
        assert!(!at((60, 60), 1, 0));
    }

    #[test]
    fn a_month_ends_at_its_limit_and_a_clock_that_goes_back_starts_no_new_one() {
        let full = on().month_bytes();
        assert_eq!(on().may_help(&now(), full - 1), Ok(()));
        assert_eq!(on().may_help(&now(), full), Err(Wait::Month));
        let zero = Settings { month: 0, ..on() };
        assert_eq!(zero.may_help(&now(), 0), Err(Wait::Month));

        let m = Month::default().with("2027-01", 5).with("2027-01", 6);
        assert_eq!(m.used("2027-01"), 11);
        assert_eq!(m.used("2027-02"), 0);
        assert_eq!(m.with("2027-02", 1).bytes, 1);
        assert_eq!(m.used("2026-12"), 11);
        let back = m.with("2026-12", 1);
        assert_eq!((back.month.as_str(), back.bytes), ("2027-01", 12));
        assert_eq!(m.with("2027-01", u64::MAX).bytes, u64::MAX);
        // A clock that was in 2099 one time: this month keeps the count, and the next one starts at zero.
        let was = m.with("2099-01", 7).with("2027-01", 1);
        assert_eq!((was.month.as_str(), was.bytes), ("2027-01", 8));
        assert_eq!(was.used("2027-02"), 0);
    }

    #[test]
    fn the_speed_holds_over_time_and_a_pause_saves_almost_nothing() {
        let start = Instant::now();
        let mut bucket = Bucket::new(start);
        let mut at = start;
        // 1 Mbit/s for 1,000,000 bytes is 8 seconds.
        for _ in 0..100 {
            at += bucket.wait(10_000, 1000, at);
        }
        let took = (at - start).as_secs_f64();
        assert!((7.4..8.1).contains(&took), "{took}");
        // After an hour of nothing, the next 100,000 bytes still take most of their 0.8 seconds.
        at += Duration::from_secs(3600);
        let wait = bucket.wait(100_000, 1000, at).as_secs_f64();
        assert!((0.29..0.31).contains(&wait), "{wait}");
        assert!(bucket.wait(1, 0, at) > Duration::ZERO);
    }
}
