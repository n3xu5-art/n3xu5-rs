//! Days, clocks and repeats, the same on the website and in the app (`docs/design/WEB-AND-APP.md`).
//! Moments are seconds since 1970, UTC. `/sealed-cal.mjs` counts repeats the same way in the browser.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};

/// The clock and the date, there, at a moment.
pub fn civil(secs: i64, zone: &TimeZone) -> Option<DateTime> {
    Timestamp::from_second(secs)
        .ok()
        .map(|t| zone.to_datetime(t))
}

/// The moment a clock there shows a date and time. One the clocks jump over is an hour later.
pub fn seconds(at: DateTime, zone: &TimeZone) -> Option<i64> {
    zone.to_timestamp(at).ok().map(Timestamp::as_second)
}

/// Steps that one look at a repeat takes at most.
const STEPS: usize = 400;
const DAY: i64 = 86_400;

/// Every start that overlaps `[from, to]` of what starts first at `first` and lasts `lasts`
/// seconds. A repeat keeps its clock time in `zone`, summer and winter, and each follows from the
/// one before. A rule that nobody knows is no repeat.
pub fn starts(
    (first, lasts): (i64, i64),
    rule: &str,
    (from, to): (i64, i64),
    zone: &TimeZone,
) -> Vec<i64> {
    let (years, months, days) = match rule {
        "daily" => (0, 0, 1),
        "weekly" => (0, 0, 7),
        "monthly" | "full-moon" | "new-moon" => (0, 1, 0),
        "yearly" => (1, 0, 0),
        _ => {
            let here = first <= to && first.saturating_add(lasts) >= from;
            return if here { vec![first] } else { vec![] };
        }
    };
    let mut out = Vec::new();
    let Some(begin) = civil(first, zone) else {
        return out;
    };
    let mut day = begin.date();
    // Days are all alike, so a repeat that began long ago starts close to `from`.
    if days > 0 {
        let gone = (from.saturating_sub(first).saturating_sub(lasts) / DAY - 1).max(0);
        let skip = Span::new().try_days(gone / days * days);
        let Some(near) = skip.ok().and_then(|s| day.checked_add(s).ok()) else {
            return out;
        };
        day = near;
    }
    for _ in 0..STEPS {
        let Some(at) = seconds(day.to_datetime(begin.time()), zone).filter(|&at| at <= to) else {
            break;
        };
        if at.saturating_add(lasts) >= from {
            out.push(at);
        }
        // The 31st of a month without one is a day of the next, as in the browser.
        let next = day
            .first_of_month()
            .checked_add(Span::new().years(years).months(months))
            .and_then(|d| d.checked_add(Span::new().days(i64::from(day.day()) - 1 + days)));
        let Ok(next) = next else { break };
        day = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> TimeZone {
        TimeZone::get("America/New_York").expect("a zone every system has")
    }

    fn at(when: &str) -> i64 {
        seconds(when.parse().expect("a date and time"), &zone()).expect("a moment")
    }

    fn got(first: &str, rule: &str, from: &str, to: &str) -> Vec<String> {
        starts((at(first), 3600), rule, (at(from), at(to)), &zone())
            .into_iter()
            .map(|s| {
                let there = civil(s, &zone()).unwrap();
                there.strftime("%m-%d %H:%M").to_string()
            })
            .collect()
    }

    #[test]
    fn a_repeat_that_began_long_ago_still_happens() {
        let on = ["12-07 19:00", "12-14 19:00"];
        for first in ["2026-01-05T19:00", "1996-01-01T19:00"] {
            let weekly = got(first, "weekly", "2026-12-01T00:00", "2026-12-15T00:00");
            assert_eq!(weekly, on, "{first}");
        }
    }

    #[test]
    fn a_repeat_keeps_its_clock_time_when_the_clocks_change() {
        // New York went back an hour on November 1st, 2026.
        let daily = got(
            "2026-10-30T19:00",
            "daily",
            "2026-10-30T00:00",
            "2026-11-03T00:00",
        );
        assert_eq!(
            daily,
            ["10-30 19:00", "10-31 19:00", "11-01 19:00", "11-02 19:00"]
        );
        // Far from its first, on the other side of a change.
        let later = got(
            "2026-07-01T00:30",
            "daily",
            "2027-01-05T00:00",
            "2027-01-06T12:00",
        );
        assert_eq!(later, ["01-05 00:30", "01-06 00:30"]);
    }

    #[test]
    fn months_without_the_day_go_on_as_in_the_browser() {
        // `new Date(Date.UTC(2027, 1, 31))` is March 3rd, and the repeats go on from there.
        let monthly = got(
            "2027-01-31T09:00",
            "monthly",
            "2027-01-01T00:00",
            "2027-05-01T00:00",
        );
        assert_eq!(monthly, ["01-31 09:00", "03-03 09:00", "04-03 09:00"]);
        let yearly = got(
            "2028-02-29T09:00",
            "yearly",
            "2028-01-01T00:00",
            "2030-12-01T00:00",
        );
        assert_eq!(yearly, ["02-29 09:00", "03-01 09:00", "03-01 09:00"]);
    }

    #[test]
    fn one_that_is_still_on_counts_and_one_that_is_over_does_not() {
        for (first, n) in [
            ("2026-12-01T23:30", 1),
            ("2026-12-01T22:30", 0),
            ("2026-12-04T00:30", 0),
        ] {
            for rule in ["", "a rule from later"] {
                let on = got(first, rule, "2026-12-02T00:00", "2026-12-03T00:00");
                assert_eq!(on.len(), n, "{first}");
            }
        }
        // The one of the day before runs into the first moment looked at.
        let daily = got(
            "2026-11-01T23:30",
            "daily",
            "2026-12-02T00:00",
            "2026-12-02T12:00",
        );
        assert_eq!(daily, ["12-01 23:30"]);
    }

    #[test]
    fn numbers_from_an_address_bar_stop_soon() {
        for rule in ["daily", "weekly", "monthly", "yearly"] {
            for (from, to) in [(i64::MIN, i64::MAX), (0, i64::MAX), (i64::MAX, i64::MAX)] {
                for first in [0, i64::MAX, -62_000_000_000] {
                    assert!(starts((first, 0), rule, (from, to), &zone()).len() <= STEPS);
                }
            }
        }
    }
}
