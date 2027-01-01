-- RS-145 step 5 (docs/design/SHARING.md §4.3): links to files in My Drive.
--
-- A file with a link has a key of its own. Its name and body are sealed with that key, and `key_ct` is
-- that key, sealed with the member's data key. NULL: the data key seals the file itself, as before.
ALTER TABLE user_files ADD COLUMN key_ct TEXT;
-- A link to a sealed thing, sealed with the data key of the member who made it, so that they can copy it
-- again. The server cannot open it.
ALTER TABLE shares ADD COLUMN owner_ct TEXT CHECK (owner_ct IS NULL OR grantee = 'link');

-- A link holds the file's key. With a different key, or with none, the old links open nothing, so they
-- end in the same statement.
CREATE TRIGGER links_end_with_their_key AFTER UPDATE OF key_ct ON user_files
WHEN OLD.key_ct IS NOT NEW.key_ct BEGIN
  DELETE FROM shares WHERE object_kind = 'drive_file' AND object_id = CAST(NEW.id AS TEXT)
    AND grantee = 'link';
END;
