-- Reports of an intimate image that the person in it did not permit (docs/design/INTIMATE-IMAGES.md).
-- 0052 belongs to a pull request that was open when this was written. Nothing here needs it.

-- One row for each report: times and a decision, no words, no names and no address. It stays when its
-- ticket is deleted, for the count on /admin/safety, so `ticket_id` is a number and not a reference.
-- The number of a ticket is never used again.
CREATE TABLE intimate_reports (
  ticket_id   INTEGER PRIMARY KEY,
  at          INTEGER NOT NULL DEFAULT (unixepoch()),
  hide_at     INTEGER NOT NULL,             -- from then on, what it names is not served
  copies_at   INTEGER NOT NULL,             -- from then on, copies of the image are not served either
  alarms      INTEGER NOT NULL DEFAULT 0,   -- how many alarms went out after the first one
  decision    TEXT CHECK (decision IN ('removed', 'kept')),
  why         TEXT NOT NULL DEFAULT '',     -- for 'kept': one of our own reasons, by its short name
  decided_at  INTEGER,
  CHECK ((decision IS NULL) = (decided_at IS NULL))
);

-- What a report names, found by machine. Without `sha256`: a page, or a site (`slug` as in
-- `hidden_pages`). With it: one image, by its fingerprint. `slug` is then where the report found it.
-- The fingerprint stays when the account goes, so that the image cannot come back.
CREATE TABLE intimate_items (
  ticket_id  INTEGER NOT NULL REFERENCES intimate_reports(ticket_id) ON DELETE CASCADE,
  user_id    INTEGER REFERENCES users(id) ON DELETE SET NULL,
  slug       TEXT NOT NULL,
  sha256     TEXT CHECK (sha256 IS NULL OR length(sha256) = 64)
);
CREATE INDEX intimate_items_ticket ON intimate_items (ticket_id);
CREATE INDEX intimate_items_user ON intimate_items (user_id, slug);
CREATE INDEX intimate_items_sha ON intimate_items (sha256) WHERE sha256 IS NOT NULL;
-- A site's number may be used again.
CREATE TRIGGER intimate_site_gone AFTER DELETE ON sites BEGIN
  DELETE FROM intimate_items WHERE slug = 'site:' || OLD.id AND sha256 IS NULL;
END;

-- What nobody may see now. The time is part of the question, so no job has to run for it to be true.
CREATE VIEW hidden_now AS
  SELECT user_id, slug FROM hidden_pages
  UNION ALL
  SELECT i.user_id, i.slug FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
   WHERE i.sha256 IS NULL
     AND (r.decision = 'removed' OR (r.decision IS NULL AND r.hide_at <= unixepoch()));

-- Images that nobody may see now: only at `only_at`, or everywhere if that is NULL.
CREATE VIEW blocked_images AS
  SELECT i.sha256,
         CASE WHEN r.decision = 'removed' OR r.copies_at <= unixepoch() THEN NULL ELSE i.slug END AS only_at
    FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
   WHERE i.sha256 IS NOT NULL
     AND (r.decision = 'removed' OR (r.decision IS NULL AND r.hide_at <= unixepoch()));
