//! Calendar: events, RSVPs/stances, sharing, and the projects an event can belong to.

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;
use crate::rows::{CalendarShare, Event, EventAction, Project};
use crate::wire::{Ack, lenient};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EventId {
    #[serde(default, deserialize_with = "lenient::int")]
    pub id: Option<i64>,
}

/// `GET /api/cal/event?id=` → the event row plus its actions, child events and shares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDetail {
    #[serde(flatten)]
    pub event: Event,
    pub actions: Vec<EventAction>,
    pub children: Vec<Event>,
    pub shares: Vec<CalendarShare>,
}

/// One event in `GET /api/cal/events`: the row, plus the caller's own RSVP (`going`, `maybe`,
/// `no`, or `None` when they haven't answered). n3xu5d only; the reference sends the row alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedEvent {
    #[serde(flatten)]
    pub event: Event,
    #[serde(default)]
    pub my_rsvp: Option<String>,
}

/// Fields shared by create and update. `starts_at`/`ends_at` are **date strings** run through
/// JavaScript `Date.parse` and stored as unix seconds. A port must accept the same formats.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EventFields {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub descr: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub starts_at: Option<String>,
    #[serde(default, deserialize_with = "lenient::string")]
    pub ends_at: Option<String>,
    /// `public`; anything else is stored as `crew`.
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub chat_url: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "lenient::int")]
    pub parent_id: Option<i64>,
    #[serde(default, deserialize_with = "lenient::int")]
    pub duration_minutes: Option<i64>,
    #[serde(default)]
    pub recurrence: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EventCreate {
    /// Required, with `title` and `starts_at`. The caller must be crew of this project.
    #[serde(default)]
    pub project: Option<String>,
    #[serde(flatten)]
    pub fields: EventFields,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EventUpdate {
    #[serde(default, deserialize_with = "lenient::int")]
    pub id: Option<i64>,
    /// Only the fields present are changed; none at all → 400 `nothing to update`.
    #[serde(flatten)]
    pub fields: EventFields,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSaved {
    pub ok: bool,
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ActionRequest {
    #[serde(default, deserialize_with = "lenient::int")]
    pub event_id: Option<i64>,
    #[serde(default)]
    pub stance: Option<String>,
    #[serde(default)]
    pub rsvp: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsUpdated {
    pub ok: bool,
    pub actions: Vec<EventAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ShareRequest {
    #[serde(default, deserialize_with = "lenient::int")]
    pub event_id: Option<i64>,
    #[serde(default)]
    pub handle: Option<String>,
}

/// `{ok, shared_with}` on a new share, or `{ok, note: "already shared"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_with: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

endpoint!(
    /// Events the caller owns, was shared, or can see via a project (or public), sorted by start.
    ListEvents: Get "/api/cal/events", () => Vec<ListedEvent>
);
endpoint!(GetEvent: Get "/api/cal/event", EventId => EventDetail);
endpoint!(CreateEvent: Post "/api/cal/event", EventCreate => EventSaved);
endpoint!(UpdateEvent: Put "/api/cal/event", EventUpdate => EventSaved);
endpoint!(DeleteEvent: Delete "/api/cal/event", EventId => Ack);
endpoint!(SetAction: Post "/api/cal/action", ActionRequest => ActionsUpdated);
endpoint!(ListProjects: Get "/api/cal/projects", () => Vec<Project>);
endpoint!(
    /// Only the event's owner can share.
    Share: Post "/api/cal/share", ShareRequest => Shared
);
endpoint!(Unshare: Post "/api/cal/unshare", ShareRequest => Ack);
