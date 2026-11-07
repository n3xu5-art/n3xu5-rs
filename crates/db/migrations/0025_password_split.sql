-- The password split (docs/design/PASSWORD-SPLIT.md). auth_v = 1: pass_hash is a hash of what the
-- device derives from the password, under auth_salt, not of the password.
ALTER TABLE users ADD COLUMN auth_salt TEXT;
ALTER TABLE users ADD COLUMN auth_v INTEGER NOT NULL DEFAULT 0;
