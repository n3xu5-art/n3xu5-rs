-- RS-22a: sessions at the identity provider (sso.n3xu5.art), separate from the apps'
-- `sessions` table. The IdP's session cookie is host-only on the IdP origin; apps get their own
-- sessions through OIDC (RS-35). Only sha256(token) is stored.
CREATE TABLE idp_sessions (
  token_hash   TEXT PRIMARY KEY,
  user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  -- 'second_factor': password accepted, a factor still owed
  -- 'enroll':        password accepted, the global floor needs a factor this member hasn't set up
  -- 'full':          signed in
  stage        TEXT NOT NULL CHECK (stage IN ('second_factor', 'enroll', 'full')),
  -- second-factor methods completed in this session, comma-separated (n3xu5_core::security::Method)
  factors_used TEXT NOT NULL DEFAULT '',
  auth_time    INTEGER NOT NULL,                        -- when the password was last entered
  created_at   INTEGER NOT NULL DEFAULT (unixepoch()),
  expires_at   INTEGER NOT NULL
);
CREATE INDEX idx_idp_sessions_user ON idp_sessions(user_id);
