-- Files trash (PARITY.md, RS-82): deleting a file moves it to the trash instead of removing
-- it. Trashed files still count toward the quota and are purged 30 days after deleted_at.
ALTER TABLE user_files ADD COLUMN deleted_at INTEGER;
