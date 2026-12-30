//! The member's calendar, sealed or not (`docs/design/OPERATOR-BLIND.md` §3), as events on days.
//!
//! A repeat keeps its clock time where the member is, summer and winter, as `/cal/sealed` does.
//! The feeds repeat in UTC, so there a weekly event moves by an hour when the clocks do.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use n3xu5_core::when;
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

/// The calendar that a new event goes on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Onto {
    #[default]
    Own,
    /// The member's own, sealed under their key.
    Sealed,
    /// One that others see too, by its id.
    Shared(String),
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

    fn starts(&self, from: i64, to: i64, zone: &TimeZone) -> Vec<i64> {
        when::starts(
            (self.starts_at, self.lasts()),
            &self.repeats,
            (from, to),
            zone,
        )
    }

    fn lasts(&self) -> i64 {
        self.ends_at.map_or(0, |e| (e - self.starts_at).max(0))
    }
}

const PAD: usize = 512;

impl Unlocked {
    /// What happens between two moments, soonest first.
    pub fn calendar(&self, from: i64, to: i64, zone: &TimeZone) -> Result<Calendar> {
        let mut path = format!("/api/cal/sealed?from={from}&to={to}");
        if let Some(name) = zone.iana_name() {
            path.push_str(&format!("&tz={name}"));
        }
        let own = self.member.get_json(&path)?;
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
    pub fn save_event(&self, was: Option<Kept>, event: &Event, onto: &Onto) -> Result<()> {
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
            None if *onto == Onto::Sealed => {
                let body = json!({ "body": self.seal_event(event)? });
                self.member.post_json("/api/cal/sealed/put", body).map(drop)
            }
            None => {
                open["project"] = json!(match onto {
                    Onto::Shared(id) => id.clone(),
                    _ => self.own_calendar(),
                });
                self.member.post_json("/api/cal/event", open).map(drop)
            }
        }
    }

    /// The calendars of others that the member can add to: id and name.
    pub fn calendars(&self) -> Result<Vec<(String, String)>> {
        let own = self.own_calendar();
        let all = self.member.get_json("/api/cal/projects")?;
        let text = |c: &Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
        Ok((all.as_array().into_iter().flatten())
            .map(|c| (text(c, "id"), text(c, "name")))
            .filter(|(id, _)| !id.is_empty() && *id != own)
            .collect())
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
