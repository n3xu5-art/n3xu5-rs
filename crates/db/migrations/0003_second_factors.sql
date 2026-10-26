-- RS-22b: second factors at the identity provider.
CREATE TABLE user_factors (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id        INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  method         TEXT NOT NULL CHECK (method IN ('passkey', 'totp', 'email_code', 'pgp_challenge')),
  label          TEXT NOT NULL DEFAULT '',
  -- totp: the seed, sealed with the instance key and bound to 'totp:<user_id>:<id>'
  -- (n3xu5_auth::sealed); never stored in the clear
  secret_sealed  BLOB,
  confirmed      INTEGER NOT NULL DEFAULT 0,   -- 0 until the member has proven a code
  last_used_step INTEGER,                      -- totp: last accepted 30 s step (replay guard)
  created_at     INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX idx_user_factors_user ON user_factors(user_id);

-- Recovery codes: only sha256 of the normalised code is kept (n3xu5_auth::recovery).
CREATE TABLE recovery_codes (
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  code_hash  TEXT NOT NULL,
  used_at    INTEGER,
  created_at INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (user_id, code_hash)
);

-- Wrong second-factor codes in this half-finished session; at the limit the session is
-- destroyed and the password must be entered again (brute-force guard beyond the IP limit).
ALTER TABLE idp_sessions ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0;
