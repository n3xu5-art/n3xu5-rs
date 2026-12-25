-- Support tickets and reports sealed to the admins (docs/design/OPERATOR-BLIND.md §3,
-- `ticket_seal.rs`). All NULL for a ticket from before, or from before a spare key was tried:
-- those stay as they were. When sealed, `token` holds the private link's hash, `contact` is empty,
-- `subject` is empty unless it is one a report writes, and every message's `body` is sealed.
ALTER TABLE tickets ADD COLUMN key_link TEXT;    -- the ticket's key, under its private link
ALTER TABLE tickets ADD COLUMN key_admins TEXT;  -- the same key, to the admins and the spare key
ALTER TABLE tickets ADD COLUMN head TEXT;        -- the subject and contact, under the ticket's key

-- The key kept offline that opens sealed tickets when no admin's does. Public halves only. The
-- newest one tried is the one in use; nothing is sealed until there is one.
CREATE TABLE ticket_spare_keys (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  pubkey     TEXT NOT NULL,
  challenge  TEXT,     -- hash of what the next try must answer
  tested_at  INTEGER,  -- when it last opened one
  created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
