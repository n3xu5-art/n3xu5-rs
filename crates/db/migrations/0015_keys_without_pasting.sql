-- Keys without pasting (D-27, docs/design/KEYS.md). The browser makes the user data key and
-- wraps it under the passphrase (udk_pass_*, already there) and under a recovery phrase or file
-- (udk_recovery_*). udk_verifier is a value only someone who has unwrapped the data key can
-- compute (base64 of SHA-256 over a fixed label and the key); later changes to the wrappers must
-- present it, so a stolen session can't overwrite them. sessions.client_key is the server half of
-- "unlock once per session": the browser keeps the data key encrypted under it, and the key dies
-- with the session row.
ALTER TABLE users ADD COLUMN udk_recovery_kdf TEXT;
ALTER TABLE users ADD COLUMN udk_recovery_wrapped TEXT;
ALTER TABLE users ADD COLUMN udk_verifier TEXT;
ALTER TABLE sessions ADD COLUMN client_key TEXT;
