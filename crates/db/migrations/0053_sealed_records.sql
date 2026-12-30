-- What a member's browser keeps here sealed, one row for each record. First used for podcast lists
-- (docs/design/PODCASTS.md §6). The server can't open one, and no time says when it changed.
CREATE TABLE sealed_records (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name    TEXT NOT NULL,
  key_no  INTEGER NOT NULL,            -- which key of the member's sealed it; 0: the data key
  body    TEXT NOT NULL,               -- IV || AES-256-GCM(key, padded JSON), base64url
  PRIMARY KEY (user_id, name)
) WITHOUT ROWID;
