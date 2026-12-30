-- Shows that an admin blocked after a report (docs/design/PODCASTS.md §12). Search, the pages and the
-- server's own reads refuse them. The address counts, because a show can get a new number in the index.
CREATE TABLE podcast_blocks (
  feed       TEXT PRIMARY KEY,
  show_id    INTEGER NOT NULL,         -- its number in the index when it was blocked
  title      TEXT NOT NULL,
  note       TEXT NOT NULL,            -- why, for the other admins
  blocked_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
) WITHOUT ROWID;
