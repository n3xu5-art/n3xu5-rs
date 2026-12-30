//! The member's calendar, sealed or not (`docs/design/OPERATOR-BLIND.md` §3), as events on days.
//!
//! A repeat keeps its clock time where the member is, summer and winter, as `/cal/sealed` does.
//! `/cal` and the feeds repeat in UTC, so there a weekly event moves by an hour when the clocks do.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use serde_json::{Map, Value, json};

use crate::{Result, Unlocked, b64_decode, fail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// How often an event can repeat, as the server names them.
pub const REPEATS: [&str; 4] = ["daily", "weekly", "monthly", "yearly"];

/// Which stored event a line on the calendar comes from, so it can be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// Stored as typed.
    Open(i64),
    /// Sealed under the member's key.
    Sealed(i64),
    /// Somebody else's, to look at only.
    Theirs(i64),
}

/// One time an event happens. Times are seconds since 1970, UTC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Happening {
    pub kept: Kept,
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    /// The event itself, whose own times are its first.
    pub event: Event,
    /// Whose calendar, when it isn't the member's own.
    pub calendar: String,
    /// The member's answer: `going`, `maybe` or `no`.
    pub answer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Event {
    pub title: String,
    pub place: String,
    pub notes: String,
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    /// One of [`REPEATS`] (or a moon phase, made on the web), else empty.
    pub repeats: String,
    /// What a sealed event holds that this app doesn't show, kept as it was.
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Calendar {
    /// Whether the member keeps their own calendar sealed.
    pub sealed: bool,
    pub happenings: Vec<Happening>,
    /// Private events still stored as typed on a sealed calendar. The browser's page seals them.
    pub not_sealed_yet: usize,
    /// Sealed events that don't open with this key.
    pub unreadable: usize,
}

impl Event {
    fn read(v: &Value) -> Option<Event> {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let mut rest = v.as_object()?.clone();
        for k in [
            "title",
            "location",
            "descr",
            "starts_at",
            "ends_at",
            "recurrence",
        ] {
            rest.remove(k);
        }
        Some(Event {
            title: text("title"),
            place: text("location"),
            notes: text("descr"),
            starts_at: v["starts_at"].as_i64()?,
            ends_at: v["ends_at"].as_i64().filter(|&e| e != 0),
            repeats: text("recurrence"),
            rest,
        })
    }

    /// As `/sealed-cal.mjs` writes one: only the fields that say something.
    fn sealed_json(&self) -> String {
        let mut o = self.rest.clone();
        for (k, v) in [
            ("title", &self.title),
            ("location", &self.place),
            ("descr", &self.notes),
            ("recurrence", &self.repeats),
        ] {
            if !v.is_empty() {
                o.insert(k.to_string(), json!(v));
            }
        }
        o.insert("starts_at".to_string(), json!(self.starts_at));
        if let Some(e) = self.ends_at {
            o.insert("ends_at".to_string(), json!(e));
        }
        Value::Object(o).to_string()
    }

    /// Every start of this event that overlaps `[from, to]`, each repeat following from the one
    /// before, as `/sealed-cal.mjs` counts them.
    fn starts(&self, from: i64, to: i64, zone: &TimeZone) -> Vec<i64> {
        let lasts = self.lasts();
        let step = match self.repeats.as_str() {
            "daily" => (0, 0, 1),
            "weekly" => (0, 0, 7),
            "monthly" | "full-moon" | "new-moon" => (0, 1, 0),
            "yearly" => (1, 0, 0),
            _ => {
                let here = self.starts_at <= to && self.starts_at + lasts >= from;
                return if here { vec![self.starts_at] } else { vec![] };
            }
        };
        let Some(first) = civil(self.starts_at, zone) else {
            return vec![];
        };
        let mut day = first.date();
        let mut at = self.starts_at;
        let mut out = Vec::new();
        while at <= to {
            if at + lasts >= from {
                out.push(at);
            }
            // The 31st of a month without one is a day of the next, as in the browser.
            let next = day
                .first_of_month()
                .checked_add(Span::new().years(step.0).months(step.1))
                .and_then(|d| d.checked_add(Span::new().days(i64::from(day.day()) - 1 + step.2)));
            let Ok(next) = next else { break };
            day = next;
            let Some(then) = seconds(day.to_datetime(first.time()), zone) else {
                break;
            };
            at = then;
        }
        out
    }

    fn lasts(&self) -> i64 {
        self.ends_at.map_or(0, |e| (e - self.starts_at).max(0))
    }
}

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

const PAD: usize = 512;

impl Unlocked {
    /// What happens between two moments, soonest first.
    pub fn calendar(&self, from: i64, to: i64, zone: &TimeZone) -> Result<Calendar> {
        let own = self
            .member
            .get_json(&format!("/api/cal/sealed?from={from}&to={to}"))?;
        let rows = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
        let sealed = own["on"].as_bool().unwrap_or(false);
        let mut out = Calendar {
            sealed,
            ..Calendar::default()
        };
        let mut put = |kept: Kept, event: &Event, calendar: &str, answer: Option<&str>| {
            for at in event.starts(from, to, zone) {
                out.happenings.push(Happening {
                    kept,
                    starts_at: at,
                    ends_at: event.ends_at.map(|_| at + event.lasts()),
                    event: event.clone(),
                    calendar: calendar.to_string(),
                    answer: answer.map(str::to_string),
                });
            }
        };
        let mut mine = std::collections::BTreeSet::new();
        for row in rows(&own, "open") {
            let row = &row["event"];
            let id = row["id"].as_i64().unwrap_or_default();
            mine.insert(id);
            if let Some(event) = Event::read(row) {
                put(Kept::Open(id), &event, "", None);
            }
        }
        let mut unreadable = 0;
        for row in rows(&own, "sealed") {
            let id = row["id"].as_i64().unwrap_or_default();
            match self.open_event(&row["body"]) {
                Some(event) => put(Kept::Sealed(id), &event, "", None),
                None => unreadable += 1,
            }
        }
        // Everything else, each time it happens already.
        let mut others = rows(&own, "others");
        if !sealed && others.is_empty() {
            // An older server lists them elsewhere, and only those from yesterday on.
            let all = self.member.get_json("/api/cal/events")?;
            others = all.as_array().cloned().unwrap_or_default();
        }
        for row in others {
            let id = row["id"].as_i64().unwrap_or_default();
            if mine.contains(&id) {
                continue;
            }
            let Some(event) = Event::read(&row) else {
                continue;
            };
            let calendar = ["calendar", "project"]
                .iter()
                .find_map(|k| row[*k].as_str())
                .filter(|c| !c.starts_with("me:"))
                .unwrap_or_default();
            // The member's own, stored as typed because others see it. A repeat is here one time
            // at a time, without its first, so it can't be changed from here.
            let own = calendar.is_empty()
                && (row["mine"] == true || row["project"].as_str() == Some(&self.own_calendar()))
                && row["repeats"].as_str().unwrap_or_default().is_empty();
            let kept = if own {
                Kept::Open(id)
            } else {
                Kept::Theirs(id)
            };
            put(kept, &event, calendar, row["my_rsvp"].as_str());
        }
        out.unreadable = unreadable;
        out.not_sealed_yet = if sealed { mine.len() } else { 0 };
        out.happenings
            .sort_by(|a, b| (a.starts_at, &a.event.title).cmp(&(b.starts_at, &b.event.title)));
        Ok(out)
    }

    fn own_calendar(&self) -> String {
        format!("me:{}", self.member.id)
    }

    fn open_event(&self, body: &Value) -> Option<Event> {
        let plain = n3xu5_client::open_blob(&self.udk, &b64_decode(body.as_str()?)?).ok()?;
        Event::read(&serde_json::from_slice(&plain).ok()?)
    }

    fn seal_event(&self, event: &Event) -> Result<String> {
        let mut plain = event.sealed_json().into_bytes();
        // Padded with spaces, so the size says little about the words.
        plain.resize(plain.len().next_multiple_of(PAD), b' ');
        Ok(URL_SAFE_NO_PAD.encode(n3xu5_client::seal_blob(&self.udk, &plain)?))
    }

    /// Add an event to the member's own calendar, sealed if the calendar is, or change one.
    pub fn save_event(&self, was: Option<Kept>, event: &Event, sealed: bool) -> Result<()> {
        if event.title.trim().is_empty() {
            return Err(fail("An event needs a title."));
        }
        if event.ends_at.is_some_and(|e| e < event.starts_at) {
            return Err(fail("The event ends before it starts."));
        }
        let when = |secs: i64| Timestamp::from_second(secs).map(|t| t.to_string()).ok();
        let mut open = json!({
            "title": event.title, "location": event.place, "descr": event.notes,
            "starts_at": when(event.starts_at), "ends_at": event.ends_at.and_then(when),
            "recurrence": event.repeats,
        });
        match was {
            Some(Kept::Theirs(_)) => Err(fail("This event is on a different person's calendar.")),
            Some(Kept::Open(id)) => {
                open["id"] = json!(id);
                self.member.put_json("/api/cal/event", open).map(drop)
            }
            Some(Kept::Sealed(id)) => {
                let body = json!({ "id": id, "body": self.seal_event(event)? });
                self.member.post_json("/api/cal/sealed/put", body).map(drop)
            }
            None if sealed => {
                let body = json!({ "body": self.seal_event(event)? });
                self.member.post_json("/api/cal/sealed/put", body).map(drop)
            }
            None => {
                open["project"] = json!(self.own_calendar());
                self.member.post_json("/api/cal/event", open).map(drop)
            }
        }
    }

    /// Delete an event and all its repeats.
    pub fn delete_event(&self, kept: Kept) -> Result<()> {
        match kept {
            Kept::Open(id) => self
                .member
                .delete_json("/api/cal/event", json!({ "id": id }))
                .map(drop),
            Kept::Sealed(id) => self
                .member
                .post_json("/api/cal/sealed/out", json!({ "id": id }))
                .map(drop),
            Kept::Theirs(_) => Err(fail("This event is on a different person's calendar.")),
        }
    }

    /// Answer an event: `going`, `maybe` or `no`.
    pub fn answer_event(&self, id: i64, answer: &str) -> Result<()> {
        let body = json!({ "action": "rsvp", "event_id": id, "rsvp": answer });
        self.member.post_json("/api/cal/action", body).map(drop)
    }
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

    fn starts(first: &str, repeats: &str, from: &str, to: &str) -> Vec<String> {
        let event = Event {
            starts_at: at(first),
            ends_at: Some(at(first) + 3600),
            repeats: repeats.to_string(),
            ..Event::default()
        };
        event
            .starts(at(from), at(to), &zone())
            .into_iter()
            .map(|s| {
                civil(s, &zone())
                    .unwrap()
                    .strftime("%m-%d %H:%M")
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn a_repeat_that_began_long_ago_still_happens() {
        let got = starts(
            "2026-01-05T19:00",
            "weekly",
            "2026-12-01T00:00",
            "2026-12-15T00:00",
        );
        assert_eq!(got, ["12-07 19:00", "12-14 19:00"]);
    }

    #[test]
    fn a_repeat_keeps_its_clock_time_when_the_clocks_change() {
        // New York went back an hour on November 1st, 2026.
        let got = starts(
            "2026-10-30T19:00",
            "daily",
            "2026-10-30T00:00",
            "2026-11-03T00:00",
        );
        assert_eq!(
            got,
            ["10-30 19:00", "10-31 19:00", "11-01 19:00", "11-02 19:00"]
        );
    }

    #[test]
    fn months_without_the_day_go_on_as_in_the_browser() {
        // `new Date(Date.UTC(2027, 1, 31))` is March 3rd, and the repeats go on from there.
        let got = starts(
            "2027-01-31T09:00",
            "monthly",
            "2027-01-01T00:00",
            "2027-05-01T00:00",
        );
        assert_eq!(got, ["01-31 09:00", "03-03 09:00", "04-03 09:00"]);
        let got = starts(
            "2028-02-29T09:00",
            "yearly",
            "2028-01-01T00:00",
            "2030-12-01T00:00",
        );
        assert_eq!(got, ["02-29 09:00", "03-01 09:00", "03-01 09:00"]);
    }

    #[test]
    fn one_that_is_still_on_counts_and_one_that_is_over_does_not() {
        assert_eq!(
            starts(
                "2026-12-01T23:30",
                "",
                "2026-12-02T00:00",
                "2026-12-03T00:00"
            )
            .len(),
            1
        );
        assert_eq!(
            starts(
                "2026-12-01T22:30",
                "",
                "2026-12-02T00:00",
                "2026-12-03T00:00"
            )
            .len(),
            0
        );
        assert_eq!(
            starts(
                "2026-12-04T00:30",
                "",
                "2026-12-02T00:00",
                "2026-12-03T00:00"
            )
            .len(),
            0
        );
    }

    #[test]
    fn a_sealed_event_keeps_what_the_app_does_not_show() {
        let v = json!({"title":"Band","starts_at":100,"chat_url":"https://x","type":"ritual","descr":""});
        let mut event = Event::read(&v).expect("an event");
        event.title = "Band practice".to_string();
        let back: Value = serde_json::from_str(&event.sealed_json()).unwrap();
        assert_eq!(
            back,
            json!({"title":"Band practice","starts_at":100,"chat_url":"https://x","type":"ritual"})
        );
        assert!(Event::read(&json!({"title":"no start"})).is_none());
    }
}
