-- Hand-given upgrades (Nova, 2026-11-06): more storage or project pages for a member, after a
-- donation she has checked herself, or as a gift. max_project_pages overrides [pages]; NULL means
-- the default. One row per grant, so there's a record of who gave what and why.
ALTER TABLE users ADD COLUMN max_project_pages INTEGER;
CREATE TABLE upgrades (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id       INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  granted_by    TEXT NOT NULL,                 -- the admin's handle
  kind          TEXT NOT NULL CHECK (kind IN ('donation', 'gift')),
  storage_bytes INTEGER,                       -- the new quota; NULL unchanged, 0 back to default
  project_pages INTEGER,                       -- the new limit; NULL unchanged, 0 back to default
  amount        TEXT NOT NULL DEFAULT '',      -- as written, e.g. "0.05 XMR"
  reference     TEXT NOT NULL DEFAULT '',      -- a transaction id, if there is one
  note          TEXT NOT NULL DEFAULT '',
  created_at    INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX idx_upgrades_user ON upgrades(user_id);
