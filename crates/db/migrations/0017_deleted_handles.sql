-- Self-service account deletion (PLAN-2026-11 §1.1). A deleted member's handle is retired for
-- good, so nobody can sign up as them later and inherit their name, mail or reputation.
CREATE TABLE deleted_handles (
  handle     TEXT PRIMARY KEY COLLATE NOCASE,
  deleted_at INTEGER NOT NULL DEFAULT (unixepoch())
);
