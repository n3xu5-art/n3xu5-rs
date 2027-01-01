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

-- The number of a file can be used again. What a report said about the old one must not hide the new one.
CREATE TRIGGER reported_file_gone AFTER DELETE ON user_files BEGIN
  DELETE FROM hidden_pages WHERE slug = 'file:' || OLD.id;
  UPDATE intimate_items SET slug = 'gone:file:' || OLD.id WHERE slug = 'file:' || OLD.id;
  UPDATE notices SET slug = 'gone:file:' || OLD.id WHERE slug = 'file:' || OLD.id;
  UPDATE OR REPLACE report_names SET slug = 'gone:file:' || OLD.id WHERE slug = 'file:' || OLD.id;
  UPDATE OR REPLACE quiet_names SET slug = 'gone:file:' || OLD.id WHERE slug = 'file:' || OLD.id;
  UPDATE content_holds SET slug = 'gone:file:' || OLD.id WHERE slug = 'file:' || OLD.id;
END;
