-- The admin member directory (review round 2026-10-30): when each member last signed in with
-- their password at the IdP. Metadata only, like everything the directory shows.
ALTER TABLE users ADD COLUMN last_sign_in INTEGER;
