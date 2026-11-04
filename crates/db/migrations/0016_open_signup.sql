-- Open sign-up (Nova, 2026-11-04): accounts made at /join without an invite are marked, so the
-- instance-wide hourly cap counts only those (not seeded, invited or operator-made accounts).
ALTER TABLE users ADD COLUMN joined_open INTEGER NOT NULL DEFAULT 0;
