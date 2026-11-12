-- Content policy CP-11 (Vault standards/content-policy.md 0.2.0): a report or hash match of
-- suspected CSAM holds the item at once, alerts the operator and logs the event, with no person
-- viewing the content and no content in the log.

-- The log: what happened, when, and to which items. Never content, never the reporter's words.
CREATE TABLE safety_events (
  id          INTEGER PRIMARY KEY,
  category    TEXT NOT NULL CHECK (category IN ('csam-report', 'csam-hash', 'hold-lifted')),
  ticket_id   INTEGER REFERENCES tickets(id) ON DELETE SET NULL,
  items       TEXT NOT NULL DEFAULT '',     -- "page:<user_id>:<slug>" entries, space-separated; '' if unresolved
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);

-- A hold: the item stops being served and is kept unchanged. `slug` '*' holds a member's whole
-- site. Lifting a hold sets `lifted_at`; final removal is a separate, M-of-N step (CP-06).
CREATE TABLE content_holds (
  id          INTEGER PRIMARY KEY,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  slug        TEXT NOT NULL,
  event_id    INTEGER NOT NULL REFERENCES safety_events(id),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  lifted_at   INTEGER,
  lifted_by   INTEGER REFERENCES users(id)
);
CREATE INDEX content_holds_active ON content_holds (user_id, slug) WHERE lifted_at IS NULL;
