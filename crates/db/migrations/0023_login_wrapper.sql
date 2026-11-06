-- One password (D-32, 2026-11-06): the data key can also be wrapped under the sign-in password, in
-- the browser, so a new device needs only that. udk_login_for is a hash of the pass_hash it was
-- made against: when the password changes they stop matching, and the browser asks again.
ALTER TABLE users ADD COLUMN udk_login_kdf TEXT;
ALTER TABLE users ADD COLUMN udk_login_wrapped TEXT;
ALTER TABLE users ADD COLUMN udk_login_for TEXT;
