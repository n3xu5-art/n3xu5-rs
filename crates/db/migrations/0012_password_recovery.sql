-- Password recovery the member chooses (Nova, 2026-10-30). Methods: 'codes' (a second-factor
-- recovery code), 'pgp' (decrypt a challenge to the account's PGP key), 'email' (a code to the
-- outside address of a confirmed email sign-in factor), 'admin' (a one-time link an admin
-- issues). A row records a member's own choice; no row means the default (codes and pgp on,
-- email and admin off). See crates/web/src/recover.rs.
CREATE TABLE recovery_choices (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  method  TEXT NOT NULL CHECK (method IN ('codes', 'pgp', 'email', 'admin')),
  enabled INTEGER NOT NULL,
  PRIMARY KEY (user_id, method)
);

-- Outstanding proofs: a PGP challenge's nonce, an emailed code, or an admin's link. Only
-- hashes are kept.
CREATE TABLE recovery_tokens (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  method     TEXT NOT NULL CHECK (method IN ('pgp', 'email', 'admin')),
  token_hash TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  attempts   INTEGER NOT NULL DEFAULT 0,
  created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX idx_recovery_tokens_user ON recovery_tokens(user_id, method);

-- A project may limit which recovery methods its members keep (comma-separated); NULL allows
-- all. The strictest of a member's projects wins.
ALTER TABLE security_policies ADD COLUMN recovery_allowed TEXT;
