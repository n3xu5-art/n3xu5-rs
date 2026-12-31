-- After a third review. If an intimate report has the exact page of a member, '*' only tells the admin whose page it is:
-- the other things of this member are not quiet.
DROP VIEW kept_quiet;
CREATE VIEW kept_quiet AS
  SELECT user_id, slug FROM content_holds
   WHERE lifted_at IS NULL OR event_id IN (SELECT event_id FROM child_reports)
  UNION ALL
  SELECT n.user_id, n.slug FROM report_names n JOIN child_reports c ON c.ticket_id = n.ticket_id
  UNION ALL
  SELECT n.user_id, n.slug FROM intimate_reports r
    JOIN (SELECT * FROM report_names UNION ALL SELECT * FROM quiet_names) n ON n.ticket_id = r.ticket_id
   WHERE r.quiet AND (n.slug != '*' OR NOT EXISTS (
     SELECT 1 FROM intimate_items i WHERE i.ticket_id = n.ticket_id AND i.user_id = n.user_id))
  UNION ALL
  SELECT user_id, slug FROM hidden_pages WHERE rule = 'none'
  UNION ALL
  SELECT i.user_id, i.slug FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
   WHERE r.quiet AND i.user_id IS NOT NULL;
