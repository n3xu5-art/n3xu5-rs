-- A member's own calendar, sealed by their choice (docs/design/OPERATOR-BLIND.md §3,
-- `apps::sealed_cal`). `body` is one event, times and repeats included, encrypted in the browser
-- under the member's data key as a file's name is, and padded. The server has how many there are,
-- roughly how long each is, and the order they were made in. When they are is inside.
CREATE TABLE sealed_calendars (
  user_id  INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE
);
CREATE TABLE sealed_events (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  body     TEXT NOT NULL
);
CREATE INDEX sealed_events_user ON sealed_events (user_id);
