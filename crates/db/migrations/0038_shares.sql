-- RS-145 step 1 (D-57, docs/design/SHARING.md §3 and §8): one `shares` table for who may see
-- what, its indexes, the delete triggers that keep it honest, the backfill from the columns it
-- replaces, and mirror triggers that keep it in step with those columns while they are still
-- written. Drops nothing: the old columns stay until a later migration removes them (SHARING
-- §8), so a rollback in between needs no data back.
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
  SELECT 'event', CAST(id AS TEXT), 'anyone', 'read', (SELECT u.id FROM users u WHERE u.id = created_by), created_at
  FROM events WHERE visibility = 'public';
-- An event shared with one person.
INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at)
  SELECT 'event', CAST(event_id AS TEXT), 'person', shared_with, 'read',
         (SELECT u.id FROM users u WHERE u.id = shared_by), created_at
  FROM calendar_shares;
-- Project calendars: a `crew:<project>` grant at any level is crew of that calendar. Never a
-- member's own calendar: `is_crew` never let a grant reach one.
INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at)
  SELECT 'calendar', p.id, 'person', g.user_id, 'write',
         (SELECT u.id FROM users u WHERE u.id = g.granted_by), g.created_at
  FROM grants g JOIN projects p ON g.scope = 'crew:' || p.id
  WHERE p.id NOT LIKE 'me:%';
-- The calendar feed: the stored token is already the SHA-256 (since 12-16), so subscribed
-- calendar apps keep working. Feed links never expired before, and nothing yet shows a member
-- their link's expiry or renews it, so they get ten years, not SHARING §4.1's one, until the
-- share sheet (RS-145 step 4) can.
INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, label, expires_at, created_by)
  SELECT 'feed', CAST(id AS TEXT), 'link', 'read', cal_token, 'calendar feed',
         unixepoch() + 3650 * 86400, id
  FROM users WHERE cal_token IS NOT NULL AND length(cal_token) = 64;
-- Member pages: published ones are public.
INSERT INTO shares (object_kind, object_id, grantee, role, created_by)
  SELECT 'page', CAST(user_id AS TEXT) || ':' || slug, 'anyone', 'read', user_id
  FROM user_pages WHERE published = 1;
-- Member sites: owners manage, editors write, invitations stay invitations.
INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at, accepted_at)
  SELECT 'site', CAST(site_id AS TEXT), 'person', user_id,
         CASE role WHEN 'owner' THEN 'manage' ELSE 'write' END,
         (SELECT u.id FROM users u WHERE u.id = invited_by), invited_at, accepted_at
  FROM site_people;
-- A site with a live version is public.
INSERT INTO shares (object_kind, object_id, grantee, role, created_by, created_at)
  SELECT 'site', CAST(id AS TEXT), 'anyone', 'read', host_user, created_at
  FROM sites WHERE live_version IS NOT NULL;
-- Site drafts: each draft link becomes a link share that may comment, same secret, same expiry.
INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, expires_at, created_by, created_at)
  SELECT 'site_version', CAST(id AS TEXT), 'link', 'comment', secret_hash, expires_at,
         (SELECT u.id FROM users u WHERE u.id = made_by), made_at
  FROM site_versions WHERE state = 'draft' AND secret_hash IS NOT NULL AND expires_at IS NOT NULL;

-- The mirror (until RS-145 step 6). Writes still go to the old columns, which the
-- reference-shaped output shows; these triggers keep `shares` in step in the same statement,
-- whoever writes (the routes, `n3x`, imports), so the two can't drift. Readers read `shares`
-- only (`crates/web/src/access.rs`). Step 6 moves the writers to `shares`, then drops the old
-- columns and these triggers together.

-- events.visibility: 'public' is an `anyone` share on the event.
CREATE TRIGGER mirror_events_insert AFTER INSERT ON events BEGIN
  DELETE FROM shares WHERE object_kind = 'event' AND object_id = CAST(NEW.id AS TEXT)
    AND grantee = 'anyone';
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, created_by)
    SELECT 'event', CAST(NEW.id AS TEXT), 'anyone', 'read', NEW.created_by
    WHERE NEW.visibility = 'public';
END;
CREATE TRIGGER mirror_events_visibility AFTER UPDATE OF visibility ON events BEGIN
  DELETE FROM shares WHERE object_kind = 'event' AND object_id = CAST(NEW.id AS TEXT)
    AND grantee = 'anyone';
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, created_by)
    SELECT 'event', CAST(NEW.id AS TEXT), 'anyone', 'read', NEW.created_by
    WHERE NEW.visibility = 'public';
END;

-- calendar_shares: an event shared with one person.
CREATE TRIGGER mirror_calendar_shares_insert AFTER INSERT ON calendar_shares BEGIN
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by)
    VALUES ('event', CAST(NEW.event_id AS TEXT), 'person', NEW.shared_with, 'read', NEW.shared_by);
END;
CREATE TRIGGER mirror_calendar_shares_delete AFTER DELETE ON calendar_shares BEGIN
  DELETE FROM shares WHERE object_kind = 'event' AND object_id = CAST(OLD.event_id AS TEXT)
    AND grantee = 'person' AND grantee_id = OLD.shared_with;
END;

-- `crew:<project>` grants: the crew may write to the project's calendar.
CREATE TRIGGER mirror_grants_insert AFTER INSERT ON grants WHEN substr(NEW.scope, 1, 5) = 'crew:' BEGIN
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by)
    SELECT 'calendar', p.id, 'person', NEW.user_id, 'write', NEW.granted_by
    FROM projects p WHERE p.id = substr(NEW.scope, 6) AND p.id NOT LIKE 'me:%';
END;
CREATE TRIGGER mirror_grants_delete AFTER DELETE ON grants WHEN substr(OLD.scope, 1, 5) = 'crew:' BEGIN
  DELETE FROM shares WHERE object_kind = 'calendar' AND object_id = substr(OLD.scope, 6)
    AND grantee = 'person' AND grantee_id = OLD.user_id;
END;
CREATE TRIGGER mirror_grants_scope AFTER UPDATE OF scope, user_id ON grants BEGIN
  DELETE FROM shares WHERE substr(OLD.scope, 1, 5) = 'crew:' AND object_kind = 'calendar'
    AND object_id = substr(OLD.scope, 6) AND grantee = 'person' AND grantee_id = OLD.user_id;
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by)
    SELECT 'calendar', p.id, 'person', NEW.user_id, 'write', NEW.granted_by
    FROM projects p WHERE substr(NEW.scope, 1, 5) = 'crew:' AND p.id = substr(NEW.scope, 6)
      AND p.id NOT LIKE 'me:%';
END;
-- A project made after its crew were granted.
CREATE TRIGGER mirror_projects_insert AFTER INSERT ON projects BEGIN
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by)
    SELECT 'calendar', NEW.id, 'person', g.user_id, 'write', g.granted_by
    FROM grants g WHERE g.scope = 'crew:' || NEW.id AND NEW.id NOT LIKE 'me:%';
END;

-- users.cal_token: the feed's link. A new token kills the old link (relink). Ten years, as the
-- backfill gives, until the share sheet shows expiry and renews.
CREATE TRIGGER mirror_users_insert AFTER INSERT ON users BEGIN
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, secret_hash, label, expires_at, created_by)
    SELECT 'feed', CAST(NEW.id AS TEXT), 'link', 'read', NEW.cal_token, 'calendar feed',
           unixepoch() + 3650 * 86400, NEW.id
    WHERE NEW.cal_token IS NOT NULL AND length(NEW.cal_token) = 64;
END;
CREATE TRIGGER mirror_users_cal_token AFTER UPDATE OF cal_token ON users BEGIN
  DELETE FROM shares WHERE object_kind = 'feed' AND object_id = CAST(NEW.id AS TEXT)
    AND grantee = 'link';
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, secret_hash, label, expires_at, created_by)
    SELECT 'feed', CAST(NEW.id AS TEXT), 'link', 'read', NEW.cal_token, 'calendar feed',
           unixepoch() + 3650 * 86400, NEW.id
    WHERE NEW.cal_token IS NOT NULL AND length(NEW.cal_token) = 64;
END;

-- user_pages.published: a published page is public. The insert trigger clears first, so an
-- INSERT OR REPLACE of an unpublished page doesn't keep the old page's share.
CREATE TRIGGER mirror_user_pages_insert AFTER INSERT ON user_pages BEGIN
  DELETE FROM shares WHERE object_kind = 'page'
    AND object_id = CAST(NEW.user_id AS TEXT) || ':' || NEW.slug AND grantee = 'anyone';
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, created_by)
    SELECT 'page', CAST(NEW.user_id AS TEXT) || ':' || NEW.slug, 'anyone', 'read', NEW.user_id
    WHERE NEW.published = 1;
END;
CREATE TRIGGER mirror_user_pages_published AFTER UPDATE OF published ON user_pages BEGIN
  DELETE FROM shares WHERE object_kind = 'page'
    AND object_id = CAST(NEW.user_id AS TEXT) || ':' || NEW.slug AND grantee = 'anyone';
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, created_by)
    SELECT 'page', CAST(NEW.user_id AS TEXT) || ':' || NEW.slug, 'anyone', 'read', NEW.user_id
    WHERE NEW.published = 1;
END;

-- site_people: owners manage, editors write; an editor's invitation until accepted.
CREATE TRIGGER mirror_site_people_insert AFTER INSERT ON site_people BEGIN
  DELETE FROM shares WHERE object_kind = 'site' AND object_id = CAST(NEW.site_id AS TEXT)
    AND grantee = 'person' AND grantee_id = NEW.user_id;
  INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at, accepted_at)
    VALUES ('site', CAST(NEW.site_id AS TEXT), 'person', NEW.user_id,
            CASE NEW.role WHEN 'owner' THEN 'manage' ELSE 'write' END,
            NEW.invited_by, NEW.invited_at, NEW.accepted_at);
END;
CREATE TRIGGER mirror_site_people_update AFTER UPDATE ON site_people BEGIN
  DELETE FROM shares WHERE object_kind = 'site' AND object_id = CAST(OLD.site_id AS TEXT)
    AND grantee = 'person' AND grantee_id = OLD.user_id;
  INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role, created_by, created_at, accepted_at)
    VALUES ('site', CAST(NEW.site_id AS TEXT), 'person', NEW.user_id,
            CASE NEW.role WHEN 'owner' THEN 'manage' ELSE 'write' END,
            NEW.invited_by, NEW.invited_at, NEW.accepted_at);
END;
CREATE TRIGGER mirror_site_people_delete AFTER DELETE ON site_people BEGIN
  DELETE FROM shares WHERE object_kind = 'site' AND object_id = CAST(OLD.site_id AS TEXT)
    AND grantee = 'person' AND grantee_id = OLD.user_id;
END;

-- sites.live_version: a site with a live version is public (an import inserts it set).
CREATE TRIGGER mirror_sites_insert AFTER INSERT ON sites BEGIN
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, created_by)
    SELECT 'site', CAST(NEW.id AS TEXT), 'anyone', 'read', NEW.host_user
    WHERE NEW.live_version IS NOT NULL;
END;
CREATE TRIGGER mirror_sites_live AFTER UPDATE OF live_version ON sites BEGIN
  DELETE FROM shares WHERE object_kind = 'site' AND object_id = CAST(NEW.id AS TEXT)
    AND grantee = 'anyone';
  INSERT OR IGNORE INTO shares (object_kind, object_id, grantee, role, created_by)
    SELECT 'site', CAST(NEW.id AS TEXT), 'anyone', 'read', NEW.host_user
    WHERE NEW.live_version IS NOT NULL;
END;

-- site_versions: an open draft link is a link share that may comment.
CREATE TRIGGER mirror_site_versions_insert AFTER INSERT ON site_versions BEGIN
  INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, expires_at, created_by)
    SELECT 'site_version', CAST(NEW.id AS TEXT), 'link', 'comment', NEW.secret_hash,
           NEW.expires_at, NEW.made_by
    WHERE NEW.state = 'draft' AND NEW.secret_hash IS NOT NULL AND NEW.expires_at IS NOT NULL;
END;
CREATE TRIGGER mirror_site_versions_link AFTER UPDATE OF state, secret_hash, expires_at ON site_versions BEGIN
  DELETE FROM shares WHERE object_kind = 'site_version' AND object_id = CAST(NEW.id AS TEXT)
    AND grantee = 'link';
  INSERT INTO shares (object_kind, object_id, grantee, role, secret_hash, expires_at, created_by)
    SELECT 'site_version', CAST(NEW.id AS TEXT), 'link', 'comment', NEW.secret_hash,
           NEW.expires_at, NEW.made_by
    WHERE NEW.state = 'draft' AND NEW.secret_hash IS NOT NULL AND NEW.expires_at IS NOT NULL;
END;
