-- Signing in through an upstream provider (D-49, docs/design/UPSTREAM-SIGNIN.md §4, RS-125).

-- A n3xu5 account's link to an upstream account. `subject_key` is a keyed hash of the provider's
-- issuer and subject (`upstream::subject_key`), so a copy of the database alone doesn't say which
-- upstream account is whose. `provider` is the config id, for the label on the security page.
CREATE TABLE upstream_links (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  provider     TEXT NOT NULL,
  subject_key  TEXT NOT NULL UNIQUE,
  created_at   INTEGER NOT NULL DEFAULT (unixepoch()),
  last_used_at INTEGER,
  UNIQUE (user_id, provider)
);

-- A sign-in, link or join in flight at a provider (§3, §5, §6). Used once; ten minutes, or fifteen
-- while a join holds `subject_key`.
CREATE TABLE upstream_logins (
  state_hash   TEXT PRIMARY KEY,               -- sha256 of the raw state in the browser's cookie
  provider     TEXT NOT NULL,
  verifier     TEXT NOT NULL,                  -- PKCE
  nonce        TEXT NOT NULL,
  return_to    TEXT,
  link_user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
  subject_key  TEXT,                           -- a join's held subject (RS-127)
  expires_at   INTEGER NOT NULL
);
CREATE INDEX idx_upstream_logins_exp ON upstream_logins(expires_at);

-- How the session's sign-in was first proven: a n3xu5 password, or an upstream provider. It
-- travels with the code into the ID token's `amr` (§4).
ALTER TABLE idp_sessions ADD COLUMN first_factor TEXT NOT NULL DEFAULT 'pwd'
  CHECK (first_factor IN ('pwd', 'fed'));
ALTER TABLE oidc_codes ADD COLUMN first_factor TEXT NOT NULL DEFAULT 'pwd';
