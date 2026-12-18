-- RS-145 step 1 (D-57, docs/design/SHARING.md §3 and §8): one `shares` table for who may see
-- what, its indexes, the delete triggers that keep it honest, and the backfill from the
-- columns it replaces. Drops nothing: the old columns stay until the readers have moved and
-- a later migration removes them (SHARING §8), so a rollback in between needs no data back.
--
-- object_id is the object's own key as text: a project id or 'me:<user id>' for a calendar,
-- the row id for an event, site, site version, Drive folder or file, the user id for a feed,
-- and '<user id>:<slug>' for a member page (its key is the pair; the homepage's slug is '').

CREATE TABLE shares (
  id           INTEGER PRIMARY KEY,
  object_kind  TEXT NOT NULL CHECK (object_kind IN
                 ('calendar','event','page','site','site_version','drive_folder','drive_file','feed')),
  object_id    TEXT NOT NULL,
  grantee      TEXT NOT NULL CHECK (grantee IN ('anyone','members','group','person','link')),
  grantee_id   INTEGER,
  role         TEXT NOT NULL DEFAULT 'read' CHECK (role IN ('read','comment','write','manage')),
  secret_hash  TEXT UNIQUE CHECK (secret_hash IS NULL OR length(secret_hash) = 64),
  link_key_wrapped TEXT,
  label        TEXT NOT NULL DEFAULT '' CHECK (length(label) <= 80),
  expires_at   INTEGER,
  created_by   INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at   INTEGER NOT NULL DEFAULT (unixepoch()),
  accepted_at  INTEGER,
  CHECK ((grantee IN ('group','person')) = (grantee_id IS NOT NULL)),
  CHECK ((grantee = 'link') = (secret_hash IS NOT NULL)),
  CHECK (grantee != 'link' OR expires_at IS NOT NULL),
  CHECK (grantee NOT IN ('anyone','members') OR role = 'read'),
  CHECK (grantee != 'link' OR role IN ('read','comment')),
  CHECK (link_key_wrapped IS NULL OR grantee = 'link')
);
-- One grant per object and grantee (links excepted: an object may have many). COALESCE because
-- SQLite treats NULLs in a unique index as distinct, which would allow two `anyone` rows.
CREATE UNIQUE INDEX shares_one_grant
  ON shares (object_kind, object_id, grantee, COALESCE(grantee_id, 0))
  WHERE grantee != 'link';
CREATE INDEX shares_object  ON shares (object_kind, object_id);
CREATE INDEX shares_grantee ON shares (grantee, grantee_id);
CREATE INDEX shares_expiry  ON shares (expires_at) WHERE expires_at IS NOT NULL;

-- §3.4: deleting an object deletes its shares; deleting a person or group deletes shares to them.
CREATE TRIGGER shares_gone_projects AFTER DELETE ON projects BEGIN
  DELETE FROM shares WHERE object_kind = 'calendar' AND object_id = OLD.id;
END;
CREATE TRIGGER shares_gone_events AFTER DELETE ON events BEGIN
  DELETE FROM shares WHERE object_kind = 'event' AND object_id = CAST(OLD.id AS TEXT);
END;
CREATE TRIGGER shares_gone_user_pages AFTER DELETE ON user_pages BEGIN
  DELETE FROM shares WHERE object_kind = 'page'
    AND object_id = CAST(OLD.user_id AS TEXT) || ':' || OLD.slug;
END;
CREATE TRIGGER shares_gone_sites AFTER DELETE ON sites BEGIN
  DELETE FROM shares WHERE object_kind = 'site' AND object_id = CAST(OLD.id AS TEXT);
END;
CREATE TRIGGER shares_gone_site_versions AFTER DELETE ON site_versions BEGIN
  DELETE FROM shares WHERE object_kind = 'site_version' AND object_id = CAST(OLD.id AS TEXT);
END;
CREATE TRIGGER shares_gone_drive_folders AFTER DELETE ON drive_folders BEGIN
  DELETE FROM shares WHERE object_kind = 'drive_folder' AND object_id = CAST(OLD.id AS TEXT);
END;
CREATE TRIGGER shares_gone_user_files AFTER DELETE ON user_files BEGIN
  DELETE FROM shares WHERE object_kind = 'drive_file' AND object_id = CAST(OLD.id AS TEXT);
END;
CREATE TRIGGER shares_gone_users AFTER DELETE ON users BEGIN
  DELETE FROM shares WHERE grantee = 'person' AND grantee_id = OLD.id;
  DELETE FROM shares WHERE object_kind = 'feed' AND object_id = CAST(OLD.id AS TEXT);
  DELETE FROM shares WHERE object_kind = 'calendar' AND object_id = 'me:' || OLD.id;
END;
CREATE TRIGGER shares_gone_groups AFTER DELETE ON groups BEGIN
  DELETE FROM shares WHERE grantee = 'group' AND grantee_id = OLD.id;
END;

-- §8, the backfill. Each keeps what is visible today visible to the same people.

-- Events: public ones get an `anyone` share; 'crew' ones get nothing (they inherit the calendar).
INSERT INTO shares (object_kind, object_id, grantee, role, created_by, created_at)
  SELECT 'event', CAST(id AS TEXT), 'anyone', 'read', created_by, created_at
  FROM events WHERE visibility = 'public';
-- An event shared with one person.
INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at)
  SELECT 'event', CAST(event_id AS TEXT), 'person', shared_with, 'read', shared_by, created_at
  FROM calendar_shares;
-- Project calendars: a `crew:<project>` grant at any level is crew of that calendar.
INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at)
  SELECT 'calendar', p.id, 'person', g.user_id, 'write', g.granted_by, g.created_at
  FROM grants g JOIN projects p ON g.scope = 'crew:' || p.id;
-- The calendar feed: the stored token is already the SHA-256 (since 12-16), so subscribed
-- calendar apps keep working. A year from today, as a new feed link would get.
INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, label, expires_at, created_by)
  SELECT 'feed', CAST(id AS TEXT), 'link', 'read', cal_token, 'calendar feed',
         unixepoch() + 365 * 86400, id
  FROM users WHERE cal_token IS NOT NULL AND length(cal_token) = 64;
-- Member pages: published ones are public.
INSERT INTO shares (object_kind, object_id, grantee, role, created_by)
  SELECT 'page', CAST(user_id AS TEXT) || ':' || slug, 'anyone', 'read', user_id
  FROM user_pages WHERE published = 1;
-- Member sites: owners manage, editors write, invitations stay invitations.
INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at, accepted_at)
  SELECT 'site', CAST(site_id AS TEXT), 'person', user_id,
         CASE role WHEN 'owner' THEN 'manage' ELSE 'write' END,
         invited_by, invited_at, accepted_at
  FROM site_people;
-- A site with a live version is public.
INSERT INTO shares (object_kind, object_id, grantee, role, created_by, created_at)
  SELECT 'site', CAST(id AS TEXT), 'anyone', 'read', host_user, created_at
  FROM sites WHERE live_version IS NOT NULL;
-- Site drafts: each draft link becomes a link share that may comment, same secret, same expiry.
INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, expires_at, created_by, created_at)
  SELECT 'site_version', CAST(id AS TEXT), 'link', 'comment', secret_hash, expires_at, made_by, made_at
  FROM site_versions WHERE state = 'draft' AND secret_hash IS NOT NULL AND expires_at IS NOT NULL;
