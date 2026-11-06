-- RS-91: how a member sees dates. The server keeps printing UTC Gregorian; these are read by the
-- browser (datefmt.mjs), which restyles every time it finds. An empty time_zone means the browser's.
ALTER TABLE users ADD COLUMN date_format TEXT NOT NULL DEFAULT 'auto';
ALTER TABLE users ADD COLUMN time_zone TEXT NOT NULL DEFAULT '';
ALTER TABLE users ADD COLUMN calendar_system TEXT NOT NULL DEFAULT 'gregory';
ALTER TABLE users ADD COLUMN numerals TEXT NOT NULL DEFAULT 'latn';

-- Any weekday can start the week. The old column's CHECK allows only 0 and 1, and SQLite can't
-- alter a CHECK, so the values move to a new column that takes its name.
ALTER TABLE users ADD COLUMN week_first INTEGER NOT NULL DEFAULT 0 CHECK (week_first BETWEEN 0 AND 6);
UPDATE users SET week_first = week_start;
ALTER TABLE users DROP COLUMN week_start;
ALTER TABLE users RENAME COLUMN week_first TO week_start;
