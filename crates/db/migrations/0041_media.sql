-- Members' own Jellyfin servers at media.<handle>.<co-op> (docs/design/MEDIA-LINKS.md).
-- 0038 to 0040 belong to pull requests open when this was written; nothing here depends on them.

-- One Jellyfin per member. `upstream` is where the server reaches it (over the tailnet),
-- `http://<ip>:<port>`. `api_key_sealed` is a Jellyfin API key sealed with the instance key,
-- bound to this row; null until the owner has connected it.
CREATE TABLE media_links (
  id              INTEGER PRIMARY KEY,
  user_id         INTEGER NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
  upstream        TEXT NOT NULL CHECK (length(upstream) <= 200),
  api_key_sealed  BLOB,
  server_id       TEXT,
  server_name     TEXT NOT NULL DEFAULT '',
  -- 1: Jellyfin's own accounts may sign in through the link with their Jellyfin passwords.
  -- 0: only the people below, with their n3xu5 accounts.
  local_accounts  INTEGER NOT NULL DEFAULT 0 CHECK (local_accounts IN (0, 1)),
  -- The owner's switch, and the operator's.
  paused          INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1)),
  stopped         INTEGER NOT NULL DEFAULT 0 CHECK (stopped IN (0, 1)),
  created_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

-- Who may use a link, and which Jellyfin account is theirs there. The owner is a row too.
-- `made_here` is 1 when n3xu5 made that Jellyfin account, so removing the person deletes it.
CREATE TABLE media_people (
  link_id    INTEGER NOT NULL REFERENCES media_links(id) ON DELETE CASCADE,
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  jf_user    TEXT NOT NULL CHECK (length(jf_user) = 32),
  made_here  INTEGER NOT NULL DEFAULT 0 CHECK (made_here IN (0, 1)),
  added_at   INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (link_id, user_id),
  UNIQUE (link_id, jf_user)
);
CREATE INDEX media_people_user ON media_people (user_id);

-- An invitation: whoever opens it, signed in, gets a Jellyfin account on this link. Used once.
-- Only the SHA-256 of its secret is kept.
CREATE TABLE media_invites (
  token_hash  TEXT PRIMARY KEY CHECK (length(token_hash) = 64),
  link_id     INTEGER NOT NULL REFERENCES media_links(id) ON DELETE CASCADE,
  note        TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 80),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  expires_at  INTEGER NOT NULL
);
CREATE INDEX media_invites_link ON media_invites (link_id);

-- Bytes sent to viewers through this server, by link and UTC month ('2026-12'). No record of
-- who watched or what.
CREATE TABLE media_usage (
  link_id  INTEGER NOT NULL REFERENCES media_links(id) ON DELETE CASCADE,
  month    TEXT NOT NULL,
  bytes    INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (link_id, month)
) WITHOUT ROWID;
