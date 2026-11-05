-- Group keys (docs/design/GROUPS.md): shared documents and private boards. Names, file bodies
-- and posts are ciphertext under a key the server only ever holds wrapped to each member.
CREATE TABLE groups (
  id          INTEGER PRIMARY KEY,
  kind        TEXT NOT NULL CHECK (kind IN ('shared','board')),
  owner_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name_ct     TEXT NOT NULL,                              -- base64url of AES-GCM under the group key
  name_version INTEGER NOT NULL DEFAULT 1,                -- the key version that encrypted the name
  key_version INTEGER NOT NULL DEFAULT 1,                 -- the version new content must use
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE key_group_members (
  group_id  INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  role      TEXT NOT NULL DEFAULT 'member' CHECK (role IN ('owner','member')),
  joined_at INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (group_id, user_id)
);
CREATE INDEX idx_key_group_members_user ON key_group_members(user_id);
-- One row per member per key version: that version of the key, encrypted to the member.
CREATE TABLE group_keys (
  group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  version  INTEGER NOT NULL,
  user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  wrapped  TEXT NOT NULL,                                 -- armored OpenPGP message
  PRIMARY KEY (group_id, version, user_id)
);
CREATE TABLE group_files (
  id          INTEGER PRIMARY KEY,
  group_id    INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  key_version INTEGER NOT NULL,
  r2_key      TEXT NOT NULL,
  name_ct     TEXT NOT NULL,
  size        INTEGER NOT NULL,
  rev         INTEGER NOT NULL DEFAULT 1,                 -- a save names the rev it started from
  uploaded_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  updated_by  INTEGER REFERENCES users(id) ON DELETE SET NULL,
  uploaded_at INTEGER NOT NULL DEFAULT (unixepoch()),
  updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX idx_group_files_group ON group_files(group_id, id);
CREATE TABLE group_posts (
  id          INTEGER PRIMARY KEY,
  group_id    INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  parent_id   INTEGER REFERENCES group_posts(id) ON DELETE CASCADE, -- NULL: a topic
  key_version INTEGER NOT NULL,
  author_id   INTEGER REFERENCES users(id) ON DELETE SET NULL,
  body_ct     TEXT NOT NULL,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX idx_group_posts_group ON group_posts(group_id, parent_id, id);
