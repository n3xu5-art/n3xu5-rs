-- Drive (docs/design/DRIVE.md): a shared folder has a Trash too. A file's name can be sealed with a
-- different key version from its body (renaming after a key change, or saving after one).
ALTER TABLE group_files ADD COLUMN deleted_at INTEGER;
ALTER TABLE group_files ADD COLUMN name_version INTEGER;
