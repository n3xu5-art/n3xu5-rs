-- Who may read the mail to a group of the reserved names (docs/design/ROLE-MAILBOXES.md). No account and no role has it
-- by itself: a person must be put on this list, with `n3x inbox hold`.
CREATE TABLE role_holders (
  grp        TEXT NOT NULL CHECK (grp IN ('general', 'safety', 'security', 'law', 'money')),
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  -- 1: their connector (Claude) may read it for them too.
  connector  INTEGER NOT NULL DEFAULT 0 CHECK (connector IN (0, 1)),
  since      INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (grp, user_id)
) WITHOUT ROWID;

ALTER TABLE role_mail ADD COLUMN grp TEXT NOT NULL DEFAULT 'general';

-- Each change is in the admins' log, by whatever way it was made. A number and not a name, as in the rest of the log.
CREATE TRIGGER role_holder_in AFTER INSERT ON role_holders BEGIN
  INSERT INTO admin_log (admin, did) VALUES ('(the server)', 'member ' || NEW.user_id || ' now holds the ' || NEW.grp
    || ' inbox' || CASE WHEN NEW.connector THEN ', and so does their connector' ELSE '' END);
END;
CREATE TRIGGER role_holder_changed AFTER UPDATE ON role_holders BEGIN
  INSERT INTO admin_log (admin, did) VALUES ('(the server)', 'member ' || NEW.user_id || ' holds the ' || NEW.grp
    || ' inbox, ' || CASE WHEN NEW.connector THEN 'and so does their connector' ELSE 'but not their connector' END);
END;
CREATE TRIGGER role_holder_out AFTER DELETE ON role_holders BEGIN
  INSERT INTO admin_log (admin, did) VALUES ('(the server)', 'member ' || OLD.user_id || ' no longer holds the '
    || OLD.grp || ' inbox');
END;
