-- Drive (docs/design/DRIVE.md): folders, in a member's own tree or a shared group's. A folder's
-- name is ciphertext, like a file's. The server sees the tree's shape, never a name.
CREATE TABLE drive_folders (
  id          INTEGER PRIMARY KEY,
  user_id     INTEGER REFERENCES users(id) ON DELETE CASCADE,   -- My Drive, or:
  group_id    INTEGER REFERENCES groups(id) ON DELETE CASCADE,  -- a shared folder's tree
  parent_id   INTEGER REFERENCES drive_folders(id) ON DELETE CASCADE,  -- NULL: the root
  key_version INTEGER,                                          -- group trees only
  name_ct     TEXT NOT NULL,
  deleted_at  INTEGER,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  CHECK ((user_id IS NULL) != (group_id IS NULL))
);
CREATE INDEX idx_drive_folders_user ON drive_folders(user_id, parent_id);
CREATE INDEX idx_drive_folders_group ON drive_folders(group_id, parent_id);
ALTER TABLE user_files  ADD COLUMN folder_id INTEGER REFERENCES drive_folders(id) ON DELETE SET NULL;
ALTER TABLE group_files ADD COLUMN folder_id INTEGER REFERENCES drive_folders(id) ON DELETE SET NULL;
