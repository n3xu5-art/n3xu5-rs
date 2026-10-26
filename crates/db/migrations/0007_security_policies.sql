-- RS-22f: per-project security policies (D-22). Keyed by the project's grant scope
-- (e.g. 'crew:git'); a project may only tighten the instance floor, which lives in config.
CREATE TABLE security_policies (
  scope              TEXT PRIMARY KEY,
  second_factor      TEXT NOT NULL CHECK (second_factor IN ('optional', 'required', 'phishing_resistant')),
  allowed            TEXT NOT NULL,          -- comma-separated methods; always includes 'passkey'
  max_session_secs   INTEGER NOT NULL CHECK (max_session_secs > 0),
  reauth_within_secs INTEGER CHECK (reauth_within_secs IS NULL OR reauth_within_secs > 0),
  updated_by         INTEGER REFERENCES users(id) ON DELETE SET NULL,
  updated_at         INTEGER NOT NULL DEFAULT (unixepoch())
);
-- A step-up in progress: the methods that would satisfy what's being asked, and who asks.
ALTER TABLE idp_sessions ADD COLUMN required_methods TEXT;
ALTER TABLE idp_sessions ADD COLUMN step_up_for TEXT;
