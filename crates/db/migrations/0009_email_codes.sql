-- RS-22e: email sign-in codes. The member's outside address is opt-in PII, kept only for this
-- factor and sealed at rest (user_factors.secret_sealed, AAD "email:<user>:<factor>").
-- One outstanding code per factor: sha256("<factor_id>:<code>"), 10 minutes, single use,
-- 5 tries; sent_at drives the resend cooldown.
CREATE TABLE email_codes (
  factor_id  INTEGER PRIMARY KEY REFERENCES user_factors(id) ON DELETE CASCADE,
  code_hash  TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  attempts   INTEGER NOT NULL DEFAULT 0,
  sent_at    INTEGER NOT NULL
);
