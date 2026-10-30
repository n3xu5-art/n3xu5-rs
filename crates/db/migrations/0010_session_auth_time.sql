-- RS-24: when the member last proved who they are at the IdP (the ID token's auth_time), for
-- an app session. Sensitive account actions need a recent one; NULL (e.g. seeded sessions)
-- never counts as recent.
ALTER TABLE sessions ADD COLUMN auth_time INTEGER;
