-- Children's profiles on a member's Jellyfin (docs/design/MEDIA-LINKS.md §11). Not n3xu5 accounts: a
-- profile is a Jellyfin account that belongs to the adult who made it, with the limits they set. A
-- name to call it by, and nothing else about the child.
CREATE TABLE media_kids (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  link_id   INTEGER NOT NULL,
  user_id   INTEGER NOT NULL,
  jf_user   TEXT NOT NULL CHECK (length(jf_user) = 32),
  name      TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 40),
  -- The highest rating shown, in Jellyfin's own scale, which is about an age.
  rating    INTEGER NOT NULL CHECK (rating BETWEEN 0 AND 17),
  -- Minutes after midnight, where the child is, between which it may play; the same twice is all day.
  opens     INTEGER NOT NULL CHECK (opens BETWEEN 0 AND 1439),
  closes    INTEGER NOT NULL CHECK (closes BETWEEN 0 AND 1439),
  -- Minutes a day; 1440 is no limit.
  minutes   INTEGER NOT NULL CHECK (minutes BETWEEN 1 AND 1440),
  -- How many minutes the clock there is ahead of UTC.
  ahead     INTEGER NOT NULL CHECK (ahead BETWEEN -720 AND 720),
  -- How much of which day (counted from 1970) is used. Only the latest day is kept.
  day       INTEGER NOT NULL DEFAULT 0,
  used      INTEGER NOT NULL DEFAULT 0,
  UNIQUE (link_id, jf_user),
  -- Gone with the adult's own place on the link.
  FOREIGN KEY (link_id, user_id) REFERENCES media_people (link_id, user_id) ON DELETE CASCADE
);
CREATE INDEX media_kids_user ON media_kids (user_id);
