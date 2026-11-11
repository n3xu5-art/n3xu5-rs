-- Audit 2026-11-11: rows that expire are swept by `expires_at`, and six such tables had no index
-- on it, so every sweep read the whole table (`rp_logins` on each anonymous `/<app>/login`).
-- oidc_codes and oidc_tokens already have theirs (0001).
CREATE INDEX idx_sessions_exp        ON sessions(expires_at);
CREATE INDEX idx_idp_sessions_exp    ON idp_sessions(expires_at);
CREATE INDEX idx_pgp_challenges_exp  ON pgp_challenges(expires_at);
CREATE INDEX idx_rp_logins_exp       ON rp_logins(expires_at);
CREATE INDEX idx_email_codes_exp     ON email_codes(expires_at);
CREATE INDEX idx_recovery_tokens_exp ON recovery_tokens(expires_at);
