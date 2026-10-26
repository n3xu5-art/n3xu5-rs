-- RS-22c: the PGP challenge as a second factor.
-- The factor's own key (armored public key). Prefilled from users.pgp_pubkey but stored apart,
-- so changing the login key never silently changes the mail-encryption key.
ALTER TABLE user_factors ADD COLUMN public_key TEXT;
-- Challenges keep the reference's table and semantics (sha256 of the nonce, TTL, single use);
-- factor_id binds an enrolment challenge to the key being enrolled.
ALTER TABLE pgp_challenges ADD COLUMN factor_id INTEGER REFERENCES user_factors(id) ON DELETE CASCADE;
