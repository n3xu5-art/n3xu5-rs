-- When the owner of a hidden thing hears nothing (docs/design/NOTICES.md §3), after a separate review.

-- 1: the person who reported it asked for no notice, because it can put the person in the image in danger.
ALTER TABLE intimate_reports ADD COLUMN danger INTEGER NOT NULL DEFAULT 0 CHECK (danger IN (0, 1));
-- 1: written only so that the next state is compared with this one. Nobody sees it, and no letter goes out.
ALTER TABLE notices ADD COLUMN silent INTEGER NOT NULL DEFAULT 0 CHECK (silent IN (0, 1));

UPDATE intimate_reports SET quiet = 1
 WHERE ticket_id IN (SELECT ticket_id FROM safety_events WHERE category = 'csam-report');
UPDATE role_mail SET grp = CASE substr(address, 1, instr(address, '@') - 1)
  WHEN 'abuse' THEN 'safety' WHEN 'security' THEN 'security' ELSE grp END;

-- Reports about a child, until an admin closes one as a mistake or as false.
CREATE VIEW child_reports AS
  SELECT e.id AS event_id, e.ticket_id FROM safety_events e
   WHERE e.category = 'csam-report'
     AND NOT EXISTS (SELECT 1 FROM report_results r
                      WHERE r.ticket_id = e.ticket_id AND r.result IN ('mistake', 'false'));

-- Whom and what a quiet report names, after its ticket is deleted. The words of the person who reported go with the ticket.
CREATE TABLE quiet_names (
  ticket_id  INTEGER NOT NULL REFERENCES intimate_reports(ticket_id) ON DELETE CASCADE,
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  slug       TEXT NOT NULL,
  PRIMARY KEY (ticket_id, user_id, slug)
) WITHOUT ROWID;
CREATE TRIGGER quiet_names_stay BEFORE DELETE ON tickets
  WHEN EXISTS (SELECT 1 FROM intimate_reports r WHERE r.ticket_id = OLD.id AND r.quiet)
BEGIN
  INSERT OR IGNORE INTO quiet_names SELECT ticket_id, user_id, slug FROM report_names WHERE ticket_id = OLD.id;
END;

-- Things about which their owner hears nothing now. '*': nothing of theirs.
DROP VIEW kept_quiet;
CREATE VIEW kept_quiet AS
  SELECT user_id, slug FROM content_holds
   WHERE lifted_at IS NULL OR event_id IN (SELECT event_id FROM child_reports)
  UNION ALL
  SELECT n.user_id, n.slug FROM report_names n JOIN child_reports c ON c.ticket_id = n.ticket_id
  UNION ALL
  SELECT n.user_id, n.slug FROM intimate_reports r
    JOIN (SELECT * FROM report_names UNION ALL SELECT * FROM quiet_names) n ON n.ticket_id = r.ticket_id
   WHERE r.quiet
  UNION ALL
  SELECT user_id, slug FROM hidden_pages WHERE rule = 'none'
  UNION ALL
  SELECT i.user_id, i.slug FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
   WHERE r.quiet AND i.user_id IS NOT NULL;
-- The images of these reports, wherever a copy is.
CREATE VIEW quiet_images AS
  SELECT i.sha256 FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
   WHERE r.quiet AND i.sha256 IS NOT NULL;

-- A site's number may be used again by a different site, of a different member. A notice about the old one keeps its
-- name, and is never compared with the new one. What a report named follows the name, as in 0054.
CREATE TRIGGER notice_site_gone AFTER DELETE ON sites BEGIN
  UPDATE notices SET slug = 'gone:' || OLD.name WHERE slug = 'site:' || OLD.id;
  UPDATE OR REPLACE report_names SET slug = 'gone:' || OLD.name WHERE slug = 'site:' || OLD.id;
  UPDATE OR REPLACE quiet_names SET slug = 'gone:' || OLD.name WHERE slug = 'site:' || OLD.id;
END;
CREATE TRIGGER notice_site_back AFTER INSERT ON sites BEGIN
  UPDATE OR REPLACE report_names SET slug = 'site:' || NEW.id
   WHERE slug = 'gone:' || NEW.name AND user_id = NEW.host_user;
  UPDATE OR REPLACE quiet_names SET slug = 'site:' || NEW.id
   WHERE slug = 'gone:' || NEW.name AND user_id = NEW.host_user;
END;
