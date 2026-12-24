-- How well each media link runs, by week (its Monday) and kind of request (docs/design/MEDIA-PERF.md).
-- No record of who watched, what, or when in the week.
CREATE TABLE media_perf (
  link_id     INTEGER NOT NULL REFERENCES media_links(id) ON DELETE CASCADE,
  week        TEXT NOT NULL,
  kind        TEXT NOT NULL CHECK (kind IN ('segment', 'file', 'subtitles', 'picture', 'page')),
  requests    INTEGER NOT NULL,
  -- Until the first byte, added up, and how many took over a second.
  first_ms    INTEGER NOT NULL,
  slow        INTEGER NOT NULL,
  -- Times the member's machine went quiet for two seconds or more halfway, and for how long.
  stalls      INTEGER NOT NULL,
  stalled_ms  INTEGER NOT NULL,
  failed      INTEGER NOT NULL,
  PRIMARY KEY (link_id, week, kind)
);
