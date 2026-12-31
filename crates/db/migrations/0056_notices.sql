-- What a member hears when something of theirs is hidden, removed or shown again after a report
-- (docs/design/NOTICES.md). A notice never says who reported it.

-- Which rule, when an admin hides something by hand: a short name of `RULES` in apps/notices.rs, `check` while an
-- admin looks at the report, or `none` for no notice.
ALTER TABLE hidden_pages ADD COLUMN rule TEXT NOT NULL DEFAULT 'check';
-- Nobody wrote down why these were hidden, and it can be a child. An admin can name the rule later.
UPDATE hidden_pages SET rule = 'none';
-- 1: the owner hears nothing, because a child is possibly in the image, or the police asked for this.
ALTER TABLE intimate_reports ADD COLUMN quiet INTEGER NOT NULL DEFAULT 0 CHECK (quiet IN (0, 1));

-- `slug` as in `hidden_pages`, and `path` is the address of one image on that site, or ''. `name` is the name of the
-- page or the site then. The last row for a thing is what its owner heard last.
CREATE TABLE notices (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  slug     TEXT NOT NULL,
  path     TEXT NOT NULL DEFAULT '',
  name     TEXT NOT NULL,
  state    TEXT NOT NULL CHECK (state IN ('hidden', 'removed', 'shown')),
  rule     TEXT NOT NULL,
  person   INTEGER NOT NULL CHECK (person IN (0, 1)),   -- 0: the machine did it
  at       INTEGER NOT NULL DEFAULT (unixepoch()),
  mailed   INTEGER NOT NULL DEFAULT 0 CHECK (mailed IN (0, 1)),
  seen_at  INTEGER
);
CREATE INDEX notices_thing ON notices (user_id, slug, path, id);

-- What is hidden or removed now, once for each thing. The strongest reason comes first.
CREATE VIEW to_tell AS
  SELECT user_id, slug, path, state, rule, person FROM (
    SELECT *, ROW_NUMBER() OVER (PARTITION BY user_id, slug, path
                                 ORDER BY state = 'removed' DESC, person DESC) AS n
      FROM (SELECT user_id, slug, '' AS path, 'hidden' AS state, rule, 1 AS person FROM hidden_pages
            UNION ALL
            SELECT i.user_id, i.slug, COALESCE(i.path, ''),
                   CASE WHEN r.decision IS NULL THEN 'hidden' ELSE 'removed' END, 'intimate', r.decision IS NOT NULL
              FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
             WHERE i.user_id IS NOT NULL AND (i.sha256 IS NULL OR i.path IS NOT NULL)
               AND (r.decision = 'removed' OR (r.decision IS NULL AND r.hide_at <= unixepoch()))))
   WHERE n = 1;

-- Things about which their owner hears nothing now.
CREATE VIEW kept_quiet AS
  SELECT user_id, slug FROM content_holds WHERE lifted_at IS NULL
  UNION ALL
  SELECT user_id, slug FROM hidden_pages WHERE rule = 'none'
  UNION ALL
  SELECT i.user_id, i.slug FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
   WHERE r.quiet AND i.user_id IS NOT NULL;
