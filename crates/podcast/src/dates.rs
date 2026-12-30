//! The date and the length of an episode, in the forms that feeds really use.

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Digits only, so that no sign or space gets in where a number belongs.
fn number(s: &str) -> Option<i64> {
    (!s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `hh:mm` or `hh:mm:ss`, with or without parts of a second. A leap second counts as the one before.
fn clock(s: &str) -> Option<i64> {
    let s = s.split_once('.').map_or(s, |(a, _)| a);
    let mut p = s.split(':').map(number);
    let (h, m, sec) = (p.next()??, p.next()??, p.next().unwrap_or(Some(0))?);
    (p.next().is_none() && h < 24 && m < 60 && sec <= 60).then(|| h * 3600 + m * 60 + sec.min(59))
}

/// Seconds east of Greenwich: `-0500`, `+05:30`, `+2`, `GMT+2`, or a name. A name we don't know
/// counts as Greenwich (RFC 5322 §4.3).
fn zone(z: &str) -> Option<i64> {
    let z = z.to_ascii_uppercase();
    let signed = z.trim_start_matches(|c: char| c.is_ascii_uppercase());
    if let Some(sign) = signed.chars().next() {
        let n = signed.strip_prefix(['+', '-'])?;
        let (h, m) = match n.split_once(':') {
            Some((h, m)) => (number(h)?, number(m)?),
            None if n.len() <= 2 => (number(n)?, 0),
            None => (number(n)? / 100, number(n)? % 100),
        };
        let secs = (h < 24 && m < 60).then_some(h * 3600 + m * 60)?;
        return Some(if sign == '-' { -secs } else { secs });
    }
    let hours = match z.as_str() {
        "EDT" => -4,
        "EST" | "CDT" => -5,
        "CST" | "MDT" => -6,
        "MST" | "PDT" => -7,
        "PST" => -8,
        "BST" | "CET" | "WEST" => 1,
        "CEST" | "EET" => 2,
        "EEST" => 3,
        "JST" => 9,
        "AEST" => 10,
        "AEDT" => 11,
        _ => 0,
    };
    Some(hours * 3600)
}

/// A time with its zone, together or as words: `12:00:00-0500`, `12:00 GMT`, `1:00 PM EST`.
fn time_and_zone(s: &str) -> Option<i64> {
    let at = s
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, ':' | '.'))
        .unwrap_or(s.len());
    let (time, rest) = (clock(&s[..at])?, s[at..].trim());
    let half = rest.get(..2).unwrap_or("").to_ascii_uppercase();
    let (time, rest) = match half.as_str() {
        "PM" if time < 12 * 3600 => (time + 12 * 3600, &rest[2..]),
        "PM" => (time, &rest[2..]),
        "AM" if time / 3600 == 12 => (time - 12 * 3600, &rest[2..]),
        "AM" => (time, &rest[2..]),
        _ => (time, rest),
    };
    let z = rest.split_whitespace().next().unwrap_or("GMT");
    Some(time - zone(z)?)
}

/// `pubDate`, in seconds since 1970: `Wed, 30 Dec 2026 12:00:00 -0500` and what comes near it (no
/// day of the week, no seconds, a year of two digits, a zone by name, a full month name), or
/// `2026-12-30T12:00:00-05:00`.
pub fn published(s: &str) -> Option<i64> {
    let s = s.trim();
    let (y, m, d, time);
    if s.as_bytes().get(4) == Some(&b'-') {
        let (date, rest) = s.split_once(['T', 't', ' ']).unwrap_or((s, "00:00"));
        let mut p = date.split('-').map(number);
        (y, m, d) = (p.next()??, p.next()??, p.next()??);
        time = time_and_zone(rest.trim())?;
    } else {
        let mut w = s
            .split([' ', ',', '\t', '\n', '\r'])
            .filter(|w| !w.is_empty());
        let mut first = w.next()?;
        if !first.starts_with(|c: char| c.is_ascii_digit()) {
            first = w.next()?;
        }
        d = number(first)?;
        let name = w.next()?.get(..3)?.to_ascii_lowercase();
        let names = "janfebmaraprmayjunjulaugsepoctnovdec";
        m = names.find(&name).filter(|i| i % 3 == 0)? as i64 / 3 + 1;
        let year = w.next()?;
        // RFC 5322 §4.3: 00 to 49 are 2000 to 2049, and 50 to 99 are 1950 to 1999.
        y = number(year)?
            + match year.len() {
                2 if year < "50" => 2000,
                2 => 1900,
                _ => 0,
            };
        let rest = w.collect::<Vec<_>>().join(" ");
        time = time_and_zone(if rest.is_empty() { "00:00" } else { &rest })?;
    }
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=month_days(y, m)).contains(&d)
    {
        return None;
    }
    Some(days(y, m, d) * 86_400 + time)
}

/// `itunes:duration` in seconds: `3725`, `62:05` or `1:02:05`, with or without parts of a second.
pub fn duration(s: &str) -> Option<u32> {
    let s = s.trim();
    let s = s.split_once('.').map_or(s, |(a, _)| a);
    let mut total: i64 = 0;
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    for p in parts {
        total = total.checked_mul(60)?.checked_add(number(p.trim())?)?;
    }
    // Longer than ten days is a mistake, and 0 is how many say "I don't know".
    u32::try_from(total)
        .ok()
        .filter(|t| (1..=864_000).contains(t))
}
