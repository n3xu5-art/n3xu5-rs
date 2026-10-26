-- RS-22g: a first-party site's sign-in in flight, from `/<app>/login` to `/auth/callback`.
-- Keyed by sha256(state); the raw state also sits in a host-only cookie, so the callback only
-- completes in the browser that started it (no login CSRF). The PKCE verifier and nonce never
-- leave the server. Rows live 10 minutes.
CREATE TABLE rp_logins (
  state_hash TEXT PRIMARY KEY,
  tenant     TEXT NOT NULL,
  verifier   TEXT NOT NULL,
  nonce      TEXT NOT NULL,
  return_to  TEXT NOT NULL,
  expires_at INTEGER NOT NULL
);
