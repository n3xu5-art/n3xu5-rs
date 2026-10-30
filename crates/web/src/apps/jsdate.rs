//! JavaScript's `Date` arithmetic, for the calendar (RS-26), which must lay out months and parse
//! times exactly as the reference does. Everything is UTC, as on Cloudflare Workers (the parity
//! harness runs the reference with `TZ=UTC` so its local time is UTC too).
//!
//! - [`utc`] is `Date.UTC(y, m, d, h, mi, s)` in seconds, with JS's overflow (month 12 is next
//!   January, day 0 the previous month's last day), and [`parts`] takes a time apart again.
//! - [`parse`] is `Date.parse` for the ISO forms V8 accepts (what `datetime-local` inputs and
//!   API clients send), checked against node: `YYYY[-MM[-DD]]` with an optional `T` or space time
//!   `HH:mm[:ss[.fff…]]` and `Z` or `±HH[:]mm`. A date alone is UTC, a time without an offset is
//!   local (UTC). Like V8, a day up to 31 rolls into the next month. V8's legacy free-form
//!   parser (`Nov 1 2026`) isn't ported: those give `None`, which the calendar treats as an
//!   invalid time.
//! - [`parse_int`] is `parseInt(s)` for base 10: `None` where JS gives `NaN`.

/// Days since 1970-01-01 of a proleptic Gregorian date (month 1..=12).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date (year, month 1..=12, day) of a day number.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `Date.UTC(y, month0, day, h, mi, s) / 1000`: `month0` is 0-based and any field may overflow.
pub fn utc(y: i64, month0: i64, day: i64, h: i64, mi: i64, s: i64) -> i64 {
    let y = y + month0.div_euclid(12);
    let m = month0.rem_euclid(12) + 1;
    let days = days_from_civil(y, m, 1) + day - 1;
    days * 86_400 + h * 3600 + mi * 60 + s
}

/// A UTC time's parts, JS-style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    pub year: i64,
    /// 0-based, as `getUTCMonth()`.
    pub month0: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    /// 0 = Sunday, as `getUTCDay()`.
    pub weekday: i64,
}

pub fn parts(secs: i64) -> Parts {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, m, day) = civil_from_days(days);
    Parts {
        year,
        month0: m - 1,
        day,
        hour: rem / 3600,
        minute: rem % 3600 / 60,
        second: rem % 60,
        weekday: (days + 4).rem_euclid(7),
    }
}

/// `setUTCMonth(getUTCMonth() + n)` (keeps the day, which may overflow).
pub fn add_months(secs: i64, n: i64) -> i64 {
    let p = parts(secs);
    utc(p.year, p.month0 + n, p.day, p.hour, p.minute, p.second)
}

/// `setUTCFullYear(getUTCFullYear() + n)`.
pub fn add_years(secs: i64, n: i64) -> i64 {
    let p = parts(secs);
    utc(p.year + n, p.month0, p.day, p.hour, p.minute, p.second)
}

fn digits(s: &[u8], at: usize, min: usize, max: usize) -> Option<(i64, usize)> {
    let n = s[at.min(s.len())..]
        .iter()
        .take(max)
        .take_while(|b| b.is_ascii_digit())
        .count();
    if n < min {
        return None;
    }
    let v = std::str::from_utf8(&s[at..at + n]).ok()?.parse().ok()?;
    Some((v, at + n))
}

/// `Date.parse(s)` in milliseconds, for the forms listed in the module docs.
pub fn parse(s: &str) -> Option<i64> {
    let s = s.trim_start().as_bytes();
    let (year, mut i) = match s.first() {
        Some(b'+' | b'-') => {
            let (v, n) = digits(s, 1, 6, 6)?;
            (if s[0] == b'-' { -v } else { v }, n)
        }
        _ => digits(s, 0, 4, 5)?,
    };
    let (mut month, mut day) = (1, 1);
    if s.get(i) == Some(&b'-') {
        let (v, n) = digits(s, i + 1, 1, 2)?;
        month = v;
        i = n;
        if s.get(i) == Some(&b'-') {
            let (v, n) = digits(s, i + 1, 1, 2)?;
            day = v;
            i = n;
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let date = utc(year, month - 1, day, 0, 0, 0) * 1000;
    if i == s.len() {
        return Some(date);
    }
    if !matches!(s[i], b'T' | b't' | b' ') {
        return None;
    }
    let (h, n) = digits(s, i + 1, 2, 2)?;
    if s.get(n) != Some(&b':') {
        return None;
    }
    let (mi, mut i) = digits(s, n + 1, 2, 2)?;
    let (mut sec, mut ms) = (0, 0);
    if s.get(i) == Some(&b':') {
        let (v, n) = digits(s, i + 1, 2, 2)?;
        sec = v;
        i = n;
        if s.get(i) == Some(&b'.') {
            let n = i + 1 + s[i + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
            if n == i + 1 {
                return None;
            }
            let frac = std::str::from_utf8(&s[i + 1..n]).ok()?;
            ms = format!("{frac:0<3}")[..3].parse().ok()?;
            i = n;
        }
    }
    if h > 24 || mi > 59 || sec > 59 || (h == 24 && (mi, sec, ms) != (0, 0, 0)) {
        return None;
    }
    let mut offset = 0;
    match s.get(i) {
        None => {}
        Some(b'Z' | b'z') if i + 1 == s.len() => {}
        Some(&sign @ (b'+' | b'-')) => {
            let (oh, n) = digits(s, i + 1, 2, 2)?;
            let n = if s.get(n) == Some(&b':') { n + 1 } else { n };
            let (om, n) = digits(s, n, 2, 2)?;
            if n != s.len() {
                return None;
            }
            offset = (oh * 60 + om) * 60_000 * if sign == b'-' { -1 } else { 1 };
        }
        _ => return None,
    }
    Some(date + (h * 3600 + mi * 60 + sec) * 1000 + ms - offset)
}

/// `parseInt(s)` (base 10): leading whitespace, an optional sign, then digits.
pub fn parse_int(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let (neg, rest) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
    let v: i64 = rest[..n].parse().ok()?;
    Some(if neg { -v } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_parse_matches_node() {
        // (input, `TZ=UTC node -e 'Date.parse(input)'`)
        let cases: &[(&str, Option<i64>)] = &[
            ("2026-11-01T18:00", Some(1_793_556_000_000)),
            ("2026-11-01", Some(1_793_491_200_000)),
            ("2026-11", Some(1_793_491_200_000)),
            ("2026", Some(1_767_225_600_000)),
            ("2026-02-30", Some(1_772_409_600_000)),
            ("2026-02-30T10:00", Some(1_772_445_600_000)),
            ("2026-11-01T24:00", Some(1_793_577_600_000)),
            ("2026-11-01T18:00:05.123Z", Some(1_793_556_005_123)),
            ("2026-11-01T18:00+02:00", Some(1_793_548_800_000)),
            ("2026-11-01T18:00:00+0200", Some(1_793_548_800_000)),
            ("2026-11-01 18:00", Some(1_793_556_000_000)),
            ("2026-11-01t18:00", Some(1_793_556_000_000)),
            ("2026-11-01T18:00z", Some(1_793_556_000_000)),
            ("2026-11-01T18:00:00.5", Some(1_793_556_000_500)),
            ("2026-11-01T18:00:00.123456", Some(1_793_556_000_123)),
            ("2026-11-01T23:59:59.999Z", Some(1_793_577_599_999)),
            ("  2026-11-01", Some(1_793_491_200_000)),
            ("2026-11-1", Some(1_793_491_200_000)),
            ("+002026-11-01", Some(1_793_491_200_000)),
            ("-000001-01-01", Some(-62_198_755_200_000)),
            ("99999-01-01", Some(3_093_496_444_800_000)),
            ("1970-01-01T00:00:00.000-00:00", Some(0)),
            ("2026-13-01", None),
            ("2026-00-10", None),
            ("2026-11-00", None),
            ("2026-11-32", None),
            ("2026-11-01T18", None),
            ("2026-11-01T18:00:60", None),
            ("2026-11-01T24:01", None),
            ("2026-11-01T18:00 ", None),
            ("1793556000", None),
            ("", None),
            ("x", None),
        ];
        for (s, want) in cases {
            assert_eq!(parse(s), *want, "{s:?}");
        }
    }

    #[test]
    fn utc_overflows_like_date_utc() {
        assert_eq!(utc(2026, 0, 31, 10, 0, 0), 1_769_853_600);
        // Jan 31 + 1 month = Mar 3 (2026-03-03T10:00Z).
        assert_eq!(
            add_months(utc(2026, 0, 31, 10, 0, 0), 1),
            utc(2026, 2, 3, 10, 0, 0)
        );
        assert_eq!(utc(2026, 12, 1, 0, 0, 0), utc(2027, 0, 1, 0, 0, 0));
        assert_eq!(utc(2026, 11, 0, 23, 59, 59), utc(2026, 10, 30, 23, 59, 59));
        assert_eq!(
            add_years(utc(2028, 1, 29, 0, 0, 0), 1),
            utc(2029, 2, 1, 0, 0, 0)
        );
        let p = parts(utc(2026, 10, 1, 18, 5, 9));
        assert_eq!(
            (
                p.year, p.month0, p.day, p.hour, p.minute, p.second, p.weekday
            ),
            (2026, 10, 1, 18, 5, 9, 0)
        );
        assert_eq!(parts(-1).year, 1969);
    }

    #[test]
    fn parse_int_like_js() {
        assert_eq!(parse_int("12abc"), Some(12));
        assert_eq!(parse_int(" 7"), Some(7));
        assert_eq!(parse_int("-3"), Some(-3));
        assert_eq!(parse_int("1e3"), Some(1));
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int("abc"), None);
    }
}
