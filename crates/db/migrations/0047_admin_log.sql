-- What admins open and do to members (docs/design/OPERATOR-BLIND.md). 0038 to 0040 and 0046 belong
-- to pull requests open when this was written; nothing here depends on them.

-- A row is written before the thing is shown or done, and holds no content: "opened ticket 12",
-- "disable member 5". `admin` is the handle then. Whoever wrote a ticket sees when it was opened.
CREATE TABLE admin_log (
  id     INTEGER PRIMARY KEY AUTOINCREMENT,
  admin  TEXT NOT NULL,
  did    TEXT NOT NULL,
  at     INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX admin_log_did ON admin_log (did);

-- Nothing in n3xu5d edits it, and the database refuses. Someone with a shell on the server could
-- still drop these two, so this stops a quiet edit, not a determined one. A year on, rows go.
CREATE TRIGGER admin_log_stays BEFORE UPDATE ON admin_log BEGIN
  SELECT RAISE(ABORT, 'the admin log is never edited');
END;
CREATE TRIGGER admin_log_keeps BEFORE DELETE ON admin_log WHEN OLD.at > unixepoch() - 31536000 BEGIN
  SELECT RAISE(ABORT, 'the admin log is kept for a year');
END;

-- What an admin took down after a report, without having to look at it. Not served; its owner can
-- still change or delete it, unlike a hold (0030), which preserves it. `slug` is a page's, or
-- `site:<id>`, as in `content_holds`.
CREATE TABLE hidden_pages (
  user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  slug     TEXT NOT NULL,
  at       INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (user_id, slug)
);
-- A site's number may be used again.
CREATE TRIGGER hidden_site_gone AFTER DELETE ON sites BEGIN
  DELETE FROM hidden_pages WHERE slug = 'site:' || OLD.id;
END;
