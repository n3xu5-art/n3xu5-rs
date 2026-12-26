-- Games between people, kept on the server (docs/design/GAMES-WITH-FRIENDS.md §3).
CREATE TABLE game_tables (
  -- 128 random bits. The link with it in is the invitation.
  id          TEXT PRIMARY KEY CHECK (length(id) = 22),
  kind        TEXT NOT NULL,
  setup       TEXT NOT NULL,
  seats       INTEGER NOT NULL CHECK (seats BETWEEN 2 AND 6),
  seed        INTEGER NOT NULL,
  -- Goes up with every change, so a change made from an old page is refused.
  rev         INTEGER NOT NULL DEFAULT 1,
  -- The seat to act; NULL before the start and after the end.
  to_act      INTEGER,
  started_at  INTEGER,
  -- When the turn last passed, or anything else last changed.
  moved_at    INTEGER NOT NULL DEFAULT (unixepoch()),
  ended_at    INTEGER
);
CREATE INDEX game_tables_moved ON game_tables (moved_at);

-- The people at a table. A seat with no row is a computer's.
CREATE TABLE game_seats (
  table_id  TEXT NOT NULL REFERENCES game_tables(id) ON DELETE CASCADE,
  seat      INTEGER NOT NULL CHECK (seat BETWEEN 0 AND 5),
  user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  -- 1 while the computer plays for them.
  away      INTEGER NOT NULL DEFAULT 0 CHECK (away IN (0, 1)),
  PRIMARY KEY (table_id, seat),
  UNIQUE (table_id, user_id)
);
CREATE INDEX game_seats_user ON game_seats (user_id);

-- Every action in order, the computers' too. `roll` is the randomness drawn when it was played.
CREATE TABLE game_moves (
  table_id  TEXT NOT NULL REFERENCES game_tables(id) ON DELETE CASCADE,
  n         INTEGER NOT NULL,
  seat      INTEGER NOT NULL,
  action    TEXT NOT NULL,
  roll      INTEGER NOT NULL,
  PRIMARY KEY (table_id, n)
) WITHOUT ROWID;
