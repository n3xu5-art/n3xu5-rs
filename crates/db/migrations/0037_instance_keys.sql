-- D-44 follow-up (review of #67, 12-17): the fingerprint of the instance sealing key, recorded on
-- the first start whose key opens every sealed row it should, so a later start with another key
-- file is refused even when nothing sealed would show it. `purpose` is 'seal'; the fingerprint is
-- `SealKey::fingerprint`, a one-way hash under its own label that opens nothing.
CREATE TABLE instance_keys (
  purpose     TEXT PRIMARY KEY,
  fingerprint BLOB NOT NULL,
  first_seen  INTEGER NOT NULL
);
