-- D-52 (tasks/00-RESTACK.md), queue row 39, docs/design/ABUSE-SLOWDOWN.md: reports about a
-- member from several different members slow that member's outbound mail until an admin
-- decides. One row per (report, member it names), written only when the reporter counts:
-- signed in, not the member, account old enough. Whether a member is slowed is computed from
-- these rows, never stored.
CREATE TABLE report_targets (
  id          INTEGER PRIMARY KEY,
  ticket_id   INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,   -- the member reported
  reporter_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  decision    TEXT CHECK (decision IN ('upheld', 'cleared')),           -- NULL while open
  decided_by  INTEGER REFERENCES users(id) ON DELETE SET NULL,
  decided_at  INTEGER,
  UNIQUE (ticket_id, user_id)
);
CREATE INDEX report_targets_live ON report_targets (user_id)
  WHERE decision IS NULL OR decision = 'upheld';
