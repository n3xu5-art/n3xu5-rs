-- Member sites (D-53, docs/design/MEMBER-SITES.md §7): sites published from WebCraft, with
-- versions, private drafts, review notes and more than one person per site. RS-119.
--
-- Every table hangs off `sites` with ON DELETE CASCADE, so deleting a site (or its host's
-- account, which `safety::any_held` guards) leaves no rows behind. A stored object's key goes
-- into `site_gone` when its row goes, however it went (a cascade included), and the hourly
-- sweep (`purge::sweep_sites`) deletes those objects.

-- A site belongs to one member, its host, whose quota its storage counts against (D-47).
-- `live_version` is the one version the live host serves; pointing it at another row is the
-- whole of going live or putting an old version back (§7), and only the approval handler
-- writes it (§9). The composite key keeps it to a version of this same site.
CREATE TABLE sites (
  id            INTEGER PRIMARY KEY,
  host_user     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 32),
  live_version  INTEGER,
  golive_mfa    INTEGER NOT NULL DEFAULT 0 CHECK (golive_mfa IN (0, 1)),  -- §9.5
  created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
  UNIQUE (host_user, name),
  FOREIGN KEY (live_version, id) REFERENCES site_versions (id, site_id)
);

-- People on a site (§3). The host is always an owner. `accepted_at` is null while invited.
CREATE TABLE site_people (
  site_id      INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  role         TEXT NOT NULL CHECK (role IN ('owner', 'editor')),
  invited_by   INTEGER REFERENCES users(id) ON DELETE SET NULL,
  invited_at   INTEGER NOT NULL DEFAULT (unixepoch()),
  accepted_at  INTEGER,
  PRIMARY KEY (site_id, user_id)
);
CREATE INDEX site_people_user ON site_people (user_id);

-- Every version: open (uploading), draft (finished) or closed (its link dead). Which one is
-- live is `sites.live_version`; `live_from` and `live_until` are its latest time live, for the
-- versions list (§5.1). `secret_hash` is the SHA-256 (hex) of the draft link's secret, null
-- unless the link works; the secret itself is never stored.
CREATE TABLE site_versions (
  id           INTEGER PRIMARY KEY,
  site_id      INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  label        TEXT NOT NULL DEFAULT '' CHECK (length(label) <= 200),
  state        TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'draft', 'closed')),
  secret_hash  TEXT UNIQUE CHECK (secret_hash IS NULL OR length(secret_hash) = 64),
  expires_at   INTEGER,
  made_by      INTEGER REFERENCES users(id) ON DELETE SET NULL,
  made_at      INTEGER NOT NULL DEFAULT (unixepoch()),
  files        INTEGER NOT NULL DEFAULT 0 CHECK (files >= 0),
  bytes        INTEGER NOT NULL DEFAULT 0 CHECK (bytes >= 0),
  live_from    INTEGER,
  live_until   INTEGER,
  UNIQUE (id, site_id)
);
CREATE INDEX site_versions_site ON site_versions (site_id, id);

-- A version's files (§6). `layer` 'live' is what goes live; 'review' is WebCraft's review
-- build, served only on the draft host, looked in first (§6, amended 11-30).
CREATE TABLE site_files (
  version_id  INTEGER NOT NULL REFERENCES site_versions(id) ON DELETE CASCADE,
  layer       TEXT NOT NULL CHECK (layer IN ('live', 'review')),
  path        TEXT NOT NULL CHECK (length(CAST(path AS BLOB)) BETWEEN 1 AND 255),
  sha256      TEXT NOT NULL CHECK (length(sha256) = 64),
  size        INTEGER NOT NULL CHECK (size >= 0),
  PRIMARY KEY (version_id, layer, path)
) WITHOUT ROWID;
-- The blob sweep asks "does any version still name this blob?".
CREATE INDEX site_files_blob ON site_files (sha256);

-- The bytes a site holds, once each however many versions name them: what the quota counts.
-- `store_key` (`keys::site_blob`, `<site_id>/<sha256>-<random>`) is new for every row, so a
-- blob swept and then uploaded again never shares an object with the one being deleted.
CREATE TABLE site_blobs (
  site_id     INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  sha256      TEXT NOT NULL CHECK (length(sha256) = 64),
  size        INTEGER NOT NULL CHECK (size >= 0),
  store_key   TEXT NOT NULL UNIQUE,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (site_id, sha256)
) WITHOUT ROWID;

-- A request to make a version live (§5.1 `golive`, §9). Only a person's approval moves
-- `sites.live_version`; the row records who, when, and the sign-in they approved with. At most
-- one request per site is pending: a newer one supersedes it.
CREATE TABLE site_golive (
  id          INTEGER PRIMARY KEY,
  site_id     INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  version_id  INTEGER NOT NULL,
  asked_by    INTEGER REFERENCES users(id) ON DELETE SET NULL,
  asked_at    INTEGER NOT NULL DEFAULT (unixepoch()),
  state       TEXT NOT NULL DEFAULT 'pending'
                CHECK (state IN ('pending', 'approved', 'declined', 'superseded', 'expired')),
  decided_by  INTEGER REFERENCES users(id) ON DELETE SET NULL,
  decided_at  INTEGER,
  auth_time   INTEGER,
  amr         TEXT,
  FOREIGN KEY (version_id, site_id) REFERENCES site_versions (id, site_id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX site_golive_pending ON site_golive (site_id) WHERE state = 'pending';
CREATE INDEX site_golive_site ON site_golive (site_id, id);

-- Review-note snapshots from a draft's readers (§8), kept as received.
CREATE TABLE site_notes (
  id           INTEGER PRIMARY KEY,
  site_id      INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  version_id   INTEGER NOT NULL,
  received_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  body         TEXT NOT NULL CHECK (length(CAST(body AS BLOB)) <= 262144),
  done_at      INTEGER,
  FOREIGN KEY (version_id, site_id) REFERENCES site_versions (id, site_id) ON DELETE CASCADE
);
CREATE INDEX site_notes_site ON site_notes (site_id, id);

-- Files a reader sent with their notes (§5.2), fetched by `key` (§5.1, amended 11-30) and
-- never served publicly. `note_id` is null until a snapshot names the key. `store_key` is
-- `keys::site_upload`'s; counts against the host's quota.
CREATE TABLE site_uploads (
  id           INTEGER PRIMARY KEY,
  site_id      INTEGER NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  version_id   INTEGER NOT NULL,
  note_id      INTEGER REFERENCES site_notes(id) ON DELETE SET NULL,
  key          TEXT NOT NULL UNIQUE,
  name         TEXT NOT NULL CHECK (length(CAST(name AS BLOB)) BETWEEN 1 AND 255),
  size         INTEGER NOT NULL CHECK (size >= 0),
  store_key    TEXT NOT NULL,
  received_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  FOREIGN KEY (version_id, site_id) REFERENCES site_versions (id, site_id) ON DELETE CASCADE
);
CREATE INDEX site_uploads_site ON site_uploads (site_id, version_id);

-- Objects whose rows are gone, waiting for the sweep to delete them from the store.
CREATE TABLE site_gone (
  store_key  TEXT PRIMARY KEY,
  gone_at    INTEGER NOT NULL DEFAULT (unixepoch())
) WITHOUT ROWID;
CREATE TRIGGER site_blobs_gone AFTER DELETE ON site_blobs BEGIN
  INSERT OR IGNORE INTO site_gone (store_key) VALUES (OLD.store_key);
END;
CREATE TRIGGER site_uploads_gone AFTER DELETE ON site_uploads BEGIN
  INSERT OR IGNORE INTO site_gone (store_key) VALUES (OLD.store_key);
END;
