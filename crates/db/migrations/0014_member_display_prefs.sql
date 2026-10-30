-- Member display settings (PARITY.md, RS-83). The defaults are the reference's fixed
-- behaviour, so nothing changes for a member who never sets them: weeks start on Sunday (0;
-- 1 = Monday) and times show on a 24-hour clock.
ALTER TABLE users ADD COLUMN week_start INTEGER NOT NULL DEFAULT 0 CHECK (week_start IN (0, 1));
ALTER TABLE users ADD COLUMN clock_24h INTEGER NOT NULL DEFAULT 1 CHECK (clock_24h IN (0, 1));
