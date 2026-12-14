-- Connectors (docs/CONNECTOR-CALENDAR.md): an OIDC client may be allowed scopes beyond the four
-- OIDC ones (`calendar` for the Claude calendar connector), and refresh tokens, so a connector
-- doesn't need a fresh sign-in every hour. Both are off for every existing client.

-- Extra scopes this client may ask for, space-separated (`calendar`). Empty for every client
-- registered before this migration.
ALTER TABLE sso_clients ADD COLUMN extra_scopes TEXT NOT NULL DEFAULT '';
-- 1: the token endpoint also issues a refresh token, and accepts grant_type=refresh_token.
ALTER TABLE sso_clients ADD COLUMN refresh INTEGER NOT NULL DEFAULT 0;

-- A refresh token, stored as sha256. Single use: redeeming it deletes the row and issues a new
-- one (rotation). `auth_time` and the factors are the original sign-in's, carried into each new
-- ID token.
CREATE TABLE oidc_refresh (
  token_hash   TEXT PRIMARY KEY,
  client_id    TEXT NOT NULL,
  user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  scope        TEXT NOT NULL DEFAULT '',
  auth_time    INTEGER NOT NULL,
  factors_used TEXT NOT NULL DEFAULT '',
  first_factor TEXT NOT NULL DEFAULT '',
  expires_at   INTEGER NOT NULL
);
CREATE INDEX idx_oidc_refresh_exp ON oidc_refresh(expires_at);
CREATE INDEX idx_oidc_refresh_user ON oidc_refresh(user_id);
