-- Members' files in a bucket away from the server (docs/design/STORAGE.md §5): one row for each
-- stored object that is there or on its way. Only `apps::files` and `apps::groups` files.
CREATE TABLE remote_objects (
  name        TEXT PRIMARY KEY CHECK (length(name) = 32),  -- random; its name in the bucket
  store_key   TEXT UNIQUE,                                 -- `user_files.r2_key`, `group_files.r2_key`
  sealed_key  BLOB,                                        -- its own key, sealed with the instance key
  size        INTEGER NOT NULL,                            -- before the seal
  -- copying: on its way, the server's disk has the file. both: checked, and the disk may still have
  -- it. there: only in the bucket. gone: deleted here, still to be hidden there.
  state       TEXT NOT NULL DEFAULT 'copying' CHECK (state IN ('copying', 'both', 'there', 'gone')),
  -- A deleted file's key is destroyed with its row, so what is left in the bucket can't be read.
  CHECK ((state = 'gone') = (store_key IS NULL)),
  CHECK ((state = 'gone') = (sealed_key IS NULL))
) WITHOUT ROWID;
CREATE INDEX remote_objects_open ON remote_objects(state) WHERE state != 'there';

-- However a file's row goes (a cascade included) or moves to a new object, in that transaction.
CREATE TRIGGER user_files_gone_there AFTER DELETE ON user_files BEGIN
  UPDATE remote_objects SET state = 'gone', store_key = NULL, sealed_key = NULL WHERE store_key = OLD.r2_key;
END;
CREATE TRIGGER user_files_saved_there AFTER UPDATE OF r2_key ON user_files WHEN OLD.r2_key != NEW.r2_key BEGIN
  UPDATE remote_objects SET state = 'gone', store_key = NULL, sealed_key = NULL WHERE store_key = OLD.r2_key;
END;
CREATE TRIGGER group_files_gone_there AFTER DELETE ON group_files BEGIN
  UPDATE remote_objects SET state = 'gone', store_key = NULL, sealed_key = NULL WHERE store_key = OLD.r2_key;
END;
CREATE TRIGGER group_files_saved_there AFTER UPDATE OF r2_key ON group_files WHEN OLD.r2_key != NEW.r2_key BEGIN
  UPDATE remote_objects SET state = 'gone', store_key = NULL, sealed_key = NULL WHERE store_key = OLD.r2_key;
END;
