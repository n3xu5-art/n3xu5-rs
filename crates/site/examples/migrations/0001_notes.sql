-- The example site's one table: a note per member, keyed on the provider's `sub`.
CREATE TABLE notes (sub TEXT PRIMARY KEY, body TEXT NOT NULL);
