-- How much a member who pays for storage stores (docs/design/STORAGE.md §7): the bytes of one look a
-- day, added up for the UTC month ('2026-12'). `bytes / days` is the month's average. No row for
-- anyone else, and none older than last month (`purge::keep_less`).
CREATE TABLE storage_usage (
  user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  month    TEXT NOT NULL,
  bytes    INTEGER NOT NULL,
  days     INTEGER NOT NULL DEFAULT 1,
  day      TEXT NOT NULL,              -- the last day counted, so no day counts twice
  PRIMARY KEY (user_id, month)
) WITHOUT ROWID;
